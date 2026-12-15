//! Commonware owns the virtual clock, link ordering, propagation and NIC contention.
//! The callback driver drains ready work in a single poll, so host work takes no
//! simulated time. The clock starts at zero after installing every endpoint.

use commonware_cryptography::ed25519::PublicKey;
use commonware_p2p::{Receiver as _, Recipients, Sender as _, simulated};
use commonware_runtime::{Clock, Quota, Runner, Supervisor, deterministic};
use commonware_utils::{NZU32, NZUsize};
use futures::{Stream, stream};
use regional_bft_sim::{
    COMMITTEE_SIZE,
    checker::validate_public_registry,
    experiment::test_committee,
    services::aws::{AwsTopology, BANDWIDTH_BYTES_PER_SECOND},
};
use std::{
    cmp::Reverse, collections::BinaryHeap, future::poll_fn, pin::pin, sync::LazyLock, task::Poll,
    time::Duration,
};

const N: usize = COMMITTEE_SIZE as usize;

// The pinned native Simplex fixture uses the same fixed, ordered identities
// for every workload seed. Only public network addresses are reused here.
static PEERS: LazyLock<Vec<PublicKey>> = LazyLock::new(|| {
    let (members, _) = test_committee();
    let registry = validate_public_registry(&members).expect("invalid native committee");
    assert_eq!(members.len(), N);
    registry.identities().iter().cloned().collect()
});

pub enum Input {
    Start,
    Receive(usize, Vec<u8>),
    Timer(u64),
}

pub enum Action {
    /// The caller handles its own copy. All other recipients use the sender's NIC.
    Send(Vec<usize>, Vec<u8>),
    /// Absolute time in nanoseconds from Start, followed by an opaque local token.
    At(u64, u64),
    Finish,
}

pub trait Machine: Send + 'static {
    fn step(&mut self, now: u64, event: Input) -> Vec<Action>;
}

/// Runs until any peer finishes (true) or the exclusive cutoff is reached (false).
/// Startup and transport errors invalidate the experiment and panic.
pub fn run<M: Machine>(
    mut machines: Vec<M>,
    split: bool,
    seed: u64,
    mbps: u64,
    cutoff_ns: u64,
) -> bool {
    assert_eq!(machines.len(), N);
    assert!(mbps > 0, "NIC bandwidth must be positive");
    let rate = mbps.checked_mul(125_000).expect("NIC bandwidth overflow");
    let topology = if split {
        AwsTopology::East1East2
    } else {
        AwsTopology::East1
    };
    let profile = topology.load().expect("invalid pinned AWS profile");
    let peers = PEERS.as_slice();

    let config = deterministic::Config::default()
        .with_seed(seed)
        .with_cycle(Duration::from_nanos(1));
    deterministic::Runner::new(config).start(move |clock| async move {
        let (network, oracle) = simulated::Network::new_with_peers(
            clock.child("network"),
            simulated::Config {
                max_size: simulated::MAX_SIZE,
                max_peers_per_set: NZUsize!(N),
                disconnect_on_block: true,
                tracked_peer_sets: NZUsize!(1),
            },
            peers.iter().cloned(),
        )
        .await;
        let _network = network.start();
        profile
            .install(&oracle, peers, &clock, clock.current())
            .await
            .expect("AWS NIC installation failed");
        if rate != BANDWIDTH_BYTES_PER_SECOND {
            let cap = Some(usize::try_from(rate).expect("NIC rate must fit usize"));
            for peer in peers {
                oracle
                    .limit_bandwidth(peer.clone(), cap, cap)
                    .await
                    .expect("NIC override failed");
            }
        }
        for (i, from) in peers.iter().enumerate() {
            for (j, to) in peers.iter().enumerate() {
                if i != j {
                    let link = profile.link(i as u32, j as u32).expect("missing AWS link");
                    oracle
                        .add_link(from.clone(), to.clone(), link)
                        .await
                        .expect("AWS link installation failed");
                }
            }
        }

        let mut senders = Vec::with_capacity(N);
        let mut inboxes = Vec::with_capacity(N);
        for peer in peers {
            let (sender, receiver) = oracle
                .control(peer.clone())
                .register(0, Quota::per_second(NZU32!(1_000_000)))
                .await
                .expect("peer registration failed");
            senders.push(sender);
            inboxes.push(Box::pin(stream::unfold(receiver, |mut rx| async move {
                let message = rx.recv().await.expect("peer channel closed");
                Some((message, rx))
            })));
        }

        let origin = clock.current();
        let mut wake_at = cutoff_ns;
        let mut alarm = pin!(clock.sleep_until(origin + Duration::from_nanos(wake_at)));
        let mut starts = 0..N;
        let mut timers = BinaryHeap::<Reverse<(u64, u64, usize, u64)>>::new();
        let mut sequence = 0_u64;
        poll_fn(|cx| {
            let now = clock.current().duration_since(origin).unwrap().as_nanos() as u64;
            if now >= cutoff_ns {
                return Poll::Ready(false);
            }
            // Ties: all Starts by peer index, then due timers by insertion
            // order, then ready inboxes by peer index and Commonware FIFO.
            let mut next_inbox = 0;
            loop {
                let (id, event) = if let Some(id) = starts.next() {
                    (id, Input::Start)
                } else if let Some(&Reverse((at, _, id, token))) = timers.peek()
                    && at <= now
                {
                    timers.pop();
                    (id, Input::Timer(token))
                } else {
                    let Some(inbox) = inboxes.get_mut(next_inbox) else {
                        // Arm only the earliest deadline, reusing the same
                        // sleeper across receives. No task per timer or send.
                        let deadline = timers.peek().map_or(cutoff_ns, |Reverse((at, ..))| *at);
                        if deadline != wake_at {
                            wake_at = deadline;
                            alarm
                                .as_mut()
                                .set(clock.sleep_until(origin + Duration::from_nanos(deadline)));
                        }
                        assert!(alarm.as_mut().poll(cx).is_pending());
                        return Poll::Pending;
                    };
                    let Poll::Ready(message) = inbox.as_mut().poll_next(cx) else {
                        next_inbox += 1;
                        continue;
                    };
                    let (from, bytes) = message.expect("peer stream ended");
                    let sender = peers.binary_search(&from).expect("unregistered sender");
                    (next_inbox, Input::Receive(sender, bytes.into()))
                };
                for action in machines[id].step(now, event) {
                    match action {
                        Action::Send(destinations, bytes) => {
                            let targets: Vec<_> = destinations
                                .into_iter()
                                .filter(|&to| to != id)
                                .map(|to| peers[to].clone())
                                .collect();
                            let count = targets.len();
                            if count > 0 {
                                let accepted =
                                    senders[id].send(Recipients::Some(targets), bytes, false);
                                assert_eq!(
                                    accepted.len(),
                                    count,
                                    "peer {id} send rejected or rate limited"
                                );
                            }
                        }
                        Action::At(at, token) if at < cutoff_ns => {
                            timers.push(Reverse((at.max(now), sequence, id, token)));
                            sequence += 1;
                        }
                        Action::At(..) => {}
                        Action::Finish => return Poll::Ready(true),
                    }
                }
            }
        })
        .await
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    const BODY: usize = 2 * 1024 * 1024 + 31;
    const ACK: usize = 1000;

    struct Probe(usize, Arc<Mutex<Vec<u64>>>);

    impl Machine for Probe {
        fn step(&mut self, now: u64, event: Input) -> Vec<Action> {
            match (self.0, event) {
                (0, Input::Start) => {
                    assert_eq!(now, 0);
                    vec![Action::Send(vec![0, 1], vec![42; BODY])]
                }
                (_, Input::Start) => vec![],
                (1, Input::Receive(0, bytes)) => {
                    assert_eq!(bytes.len(), BODY);
                    assert!(bytes.iter().all(|byte| *byte == 42));
                    self.1.lock().unwrap().push(now);
                    vec![Action::Send(vec![0], vec![7; ACK])]
                }
                (0, Input::Receive(1, bytes)) => {
                    assert_eq!(bytes, vec![7; ACK]);
                    self.1.lock().unwrap().push(now);
                    vec![Action::Finish]
                }
                _ => panic!("unexpected delivery"),
            }
        }
    }

    fn probe(split: bool, mbps: u64) -> Vec<u64> {
        let times = Arc::new(Mutex::new(Vec::new()));
        let peers = (0..N).map(|i| Probe(i, times.clone())).collect();
        assert!(run(peers, split, 42, mbps, 100_000_000));
        Arc::into_inner(times).unwrap().into_inner().unwrap()
    }

    #[test]
    fn aws_propagation_nic_and_replay() {
        for split in [false, true] {
            let (out_ms, back_ms) = if split { (7, 8) } else { (2, 2) };
            for mbps in [1000, 500] {
                let times = probe(split, mbps);
                assert_eq!(times, probe(split, mbps));
                // Commonware truncates the P50 one-way delays to ms, and
                // advancing between runnable tasks costs a few 1 ns cycles.
                let expected = |ms: u64, bytes: usize| ms * 1_000_000 + bytes as u64 * 8000 / mbps;
                let out = expected(out_ms, BODY);
                let back = expected(back_ms, ACK);
                assert!((out..out + 100).contains(&times[0]));
                assert!((back..back + 100).contains(&(times[1] - times[0])));
            }
        }
    }

    #[test]
    fn timers_are_fifo_at_ties_and_cutoff_is_exclusive() {
        struct Timers(usize, Arc<Mutex<Vec<u64>>>);
        impl Machine for Timers {
            fn step(&mut self, now: u64, event: Input) -> Vec<Action> {
                match event {
                    Input::Start if self.0 == 0 => (0..4096)
                        .rev()
                        .map(|i| Action::At(10, i))
                        .chain([Action::At(11, 4096)])
                        .collect(),
                    Input::Start => vec![],
                    Input::Timer(token) => {
                        assert_eq!(now, 10);
                        self.1.lock().unwrap().push(token);
                        vec![]
                    }
                    _ => unreachable!(),
                }
            }
        }
        let seen = Arc::new(Mutex::new(Vec::new()));
        let peers = (0..N).map(|i| Timers(i, seen.clone())).collect();
        assert!(!run(peers, false, 42, 1000, 11));
        assert!(seen.lock().unwrap().iter().copied().eq((0..4096).rev()));
    }
}
