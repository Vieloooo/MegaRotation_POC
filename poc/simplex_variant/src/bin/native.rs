//! Healthy, saturated benchmark using the pinned Regional BFT adapters unchanged.
//! All timestamps come from the deterministic runtime, including the send tap.
use regional_bft_sim::{
    BENCHMARK_CUTOFF_NS, BlockId, COMMITTEE_SIZE, CanonicalBlock,
    backends::simplex,
    checker,
    experiment::{
        self, CheckedExperiment, ExperimentArtifact, ExperimentContext, ExperimentEvent,
        ExperimentScenario, ExperimentSettings, NativeBlockId, NativeProofKind, benchmark,
        data_delivery::DataDeliveryKind,
    },
    services::{aws::AwsTopology, bandwidth::check_installation},
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const N: usize = COMMITTEE_SIZE as usize;
type Observations = [Option<u64>; N];

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let [mode, layout, bytes, blocks, seed] = args.as_slice() else {
        return Err("usage: native full|coded r1|r2 bytes blocks seed".into());
    };
    let mode = match mode.as_str() {
        "full" => DataDeliveryKind::FullBlock,
        "coded" => DataDeliveryKind::Coded,
        _ => return Err("expected full or coded".into()),
    };
    let topology = match layout.as_str() {
        "r1" => AwsTopology::East1,
        "r2" => AwsTopology::East1East2,
        _ => return Err("expected r1 or r2".into()),
    };
    let settings = ExperimentSettings::aws(
        ExperimentScenario::Healthy,
        seed.parse()?,
        mode,
        topology,
        bytes.parse()?,
        blocks.parse()?,
        BENCHMARK_CUTOFF_NS,
    )?;
    let profile = topology.load()?;
    let (result, timing) = benchmark::measure(|| -> Result<_> {
        Ok(match mode {
            DataDeliveryKind::FullBlock => {
                let (run, network) = simplex::run_measured_with_network(settings, Some(&profile))?;
                (experiment::simplex::normalize(run, settings)?, network)
            }
            DataDeliveryKind::Coded => {
                let (run, network) =
                    simplex::run_coded_measured_with_network(settings, Some(&profile))?;
                (
                    experiment::simplex::normalize_coded(run, settings)?,
                    network,
                )
            }
        })
    });
    let (run, network) = result?;
    let ExperimentContext::SimplexV1(manifest) = &run.context else {
        return Err("unexpected native context".into());
    };
    let registry = checker::validate_public_registry(&manifest.descriptor.committee)?;
    let peers: Vec<_> = registry.identities().iter().cloned().collect();
    let first_frame = run
        .events
        .iter()
        .find(|e| matches!(e.kind, ExperimentEvent::Transport { .. }))
        .ok_or("missing network traffic")?;
    check_installation(
        &profile,
        network
            .installation
            .as_ref()
            .ok_or("missing network installation")?,
        &peers,
        first_frame.virtual_ns,
    )?;
    // Both code paths verify the sealed trace, proof signatures, transport and
    // local data ancestry. The coded benchmark summary alone is insufficient.
    let checked = experiment::simplex::check(&run)?;
    if !checked.complete || checked.common_delivered != settings.target_deliveries {
        return Err(format!(
            "incomplete native run: delivered {}/{}, virtual_ns={}, wall_deadline={}, unresolved={:?}",
            checked.common_delivered, settings.target_deliveries, run.summary.elapsed_ns,
            timing.wall_deadline, checked.unresolved
        ).into());
    }
    for row in rows(&run, &checked, &timing)? {
        println!("{row}");
    }
    Ok(())
}

/// Check each proposal tap against the exact attempted frame, as bench-check
/// does. Include each submitted transport frame once, across all channels.
fn submissions(
    run: &ExperimentArtifact,
    timing: &benchmark::Timing,
) -> Result<(BTreeMap<BlockId, u64>, u64)> {
    let mut missing = BTreeSet::new();
    let mut releases = BTreeMap::<BlockId, u64>::new();
    for p in &timing.submissions {
        let block =
            CanonicalBlock::decode(&run.body(p.block_id).ok_or("unbound submission")?.bytes)?;
        if p.view == 0 || p.view != block.proposal_view || p.replica != experiment::leader(p.view) {
            return Err("proposal tap does not match the scheduled proposal".into());
        }
        missing.insert((p.replica, p.virtual_ns, p.wire_sha256, p.wire_bytes));
        releases
            .entry(p.block_id)
            .and_modify(|ns| *ns = (*ns).min(p.virtual_ns))
            .or_insert(p.virtual_ns);
    }
    let mut bytes = 0_u64;
    for e in &run.events {
        if let ExperimentEvent::Transport {
            stage,
            sender,
            payload_hash,
            payload_bytes,
            transport_bytes,
            ..
        } = &e.kind
        {
            match stage.as_str() {
                "Attempted" => {
                    missing.remove(&(*sender, e.virtual_ns, *payload_hash, *payload_bytes));
                }
                "Submitted" => bytes += *transport_bytes as u64,
                _ => {}
            }
        }
    }
    if !missing.is_empty() {
        return Err("proposal tap lacks a matching transport attempt".into());
    }
    Ok((releases, bytes))
}

/// For coded delivery, the descriptor needed to map the native commitment
/// to an application ID can arrive *after* the proof. Join retrospectively,
/// retaining the original proof observation time. Never join by view alone.
fn proof_times(
    checked: &CheckedExperiment,
    block_id: BlockId,
    view: u64,
) -> Result<(Observations, Observations)> {
    let bindings: BTreeSet<NativeBlockId> = checked
        .completed_decisions
        .iter()
        .filter(|d| d.binding.block_id == block_id && d.binding.view == view)
        .map(|d| d.binding.native_id)
        .chain(
            checked
                .observations
                .iter()
                .filter(|o| o.app_target == Some(block_id) && o.view == view)
                .filter_map(|o| o.native_id),
        )
        .collect();
    if bindings.len() > 1 {
        return Err("ambiguous native commitment for application block".into());
    }
    let mut nc: Observations = [None; N];
    let mut fc: Observations = [None; N];
    for o in &checked.observations {
        if o.view != view
            || o.native_id.is_none_or(|id| !bindings.contains(&id))
            || o.app_target.is_some_and(|id| id != block_id)
        {
            continue;
        }
        let times = match o.kind {
            NativeProofKind::SimplexNotarization => &mut nc,
            NativeProofKind::SimplexFinalization => &mut fc,
            _ => continue,
        };
        let first = &mut times[usize::from(o.observer)];
        *first = Some(first.map_or(o.virtual_ns, |t| t.min(o.virtual_ns)));
    }
    Ok((nc, fc))
}

fn rows(
    run: &ExperimentArtifact,
    checked: &CheckedExperiment,
    timing: &benchmark::Timing,
) -> Result<Vec<Value>> {
    let (releases, bytes) = submissions(run, timing)?;
    let chain = &checked.delivered_prefixes[0];
    let mut rows = Vec::with_capacity(chain.len());
    let digest: String = run
        .trace_digest
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    for (index, block) in chain.iter().enumerate() {
        let id = block.block_id;
        let body = CanonicalBlock::decode(&run.body(id).ok_or("missing delivered block")?.bytes)?;
        let view = body.proposal_view;
        let proposal = *releases.get(&id).ok_or("missing proposal submission")?;
        let next = chain
            .get(index + 1)
            .and_then(|b| releases.get(&b.block_id))
            .copied();
        let (nc, fc) = proof_times(checked, id, view)?;
        let mut eligible = [0; N];
        let mut delivered = [0; N];
        let mut finals = [0; N];
        for observer in 0..N {
            let ready = &checked.eligible_prefixes[observer][index];
            let delivery = &checked.delivered_prefixes[observer][index];
            if ready.block_id != id || delivery.block_id != id {
                return Err("inconsistent checked prefix".into());
            }
            // An explicit completed decision for a descendant on this same
            // checked chain also covers the block. Exclude unrelated tips.
            let completed = checked
                .completed_decisions
                .iter()
                .filter(|d| {
                    usize::from(d.observer) == observer
                        && d.sequence <= delivery.sequence
                        && d.binding.height >= block.height
                        && chain
                            .get(d.binding.height as usize - 1)
                            .is_some_and(|b| b.block_id == d.binding.block_id)
                })
                .map(|d| d.virtual_ns)
                .min()
                .ok_or("missing completed decision for delivered block")?;
            eligible[observer] = ready.virtual_ns;
            delivered[observer] = delivery.virtual_ns;
            finals[observer] = completed.max(ready.virtual_ns);
            if finals[observer] < proposal || nc[observer].is_some_and(|t| t < proposal) {
                return Err("native proof or decision precedes proposal submission".into());
            }
        }
        rows.push(json!({
            "height": block.height, "view": view, "leader": experiment::leader(view),
            "proposal_ns": proposal, "next_ns": next,
            "interval_ns": next.map(|ns| ns.checked_sub(proposal).ok_or("out-of-order releases")).transpose()?,
            "nc_ns": nc[0], "first_nc_ns": nc.iter().flatten().min(),
            "all_nc_ns": nc.iter().all(Option::is_some).then(|| nc.iter().flatten().max()).flatten(),
            "final_ns": finals[0], "first_ns": finals.iter().min(), "all_ns": finals.iter().max(),
            "nc_by_observer_ns": nc, "direct_fc_by_observer_ns": fc,
            "eligible_by_observer_ns": eligible, "final_by_observer_ns": finals,
            "delivered_by_observer_ns": delivered,
            "submitted_bytes_total": bytes, "trace_digest": digest,
        }));
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    use experiment::NativeObservation;

    #[test]
    fn coded_nc_before_descriptor_keeps_its_time_and_observer() {
        let block = [7; 32];
        let early = NativeObservation {
            observer: 1,
            sequence: 10,
            virtual_ns: 50,
            kind: NativeProofKind::SimplexNotarization,
            view: 3,
            native_id: Some(NativeBlockId([8; 32])),
            app_target: None,
        };
        let bound = NativeObservation {
            sequence: 11,
            virtual_ns: 60,
            app_target: Some(block),
            ..early.clone()
        };
        let mut checked = CheckedExperiment {
            observations: vec![
                NativeObservation {
                    native_id: Some(NativeBlockId([9; 32])),
                    virtual_ns: 10,
                    ..early.clone()
                },
                NativeObservation {
                    view: 2,
                    virtual_ns: 20,
                    ..early.clone()
                },
                early,
                bound.clone(),
                NativeObservation {
                    observer: 0,
                    sequence: 12,
                    virtual_ns: 80,
                    kind: NativeProofKind::SimplexFinalization,
                    ..bound.clone()
                },
            ],
            ..Default::default()
        };
        let (nc, fc) = proof_times(&checked, block, 3).unwrap();
        assert_eq!((nc[0], nc[1]), (None, Some(50)));
        assert_eq!((fc[0], fc[1]), (Some(80), None));
        checked.observations.push(NativeObservation {
            native_id: Some(NativeBlockId([9; 32])),
            ..bound
        });
        assert!(proof_times(&checked, block, 3).is_err());
    }
}
