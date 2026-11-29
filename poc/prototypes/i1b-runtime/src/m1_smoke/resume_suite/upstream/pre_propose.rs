use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use serde_json::{Value, json};
use sim_espresso::{FinalizedBlock, LogMessage};

use super::{Delivery, FileRef, PortResult, ResultKey, Upstream, UpstreamOutput, digest, problem};

#[derive(Clone, Debug)]
pub struct OrderingCandidate {
    pub offered_at: Delivery,
    pub origin: Option<Delivery>,
    pub empty_heartbeat: bool,
    pub raw_ref: FileRef,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderingRoute {
    Pass,
    HoldUntil(u64),
}

#[derive(Clone, Copy, Debug)]
pub struct OrderingDecision {
    pub origin: Delivery,
    pub route: OrderingRoute,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct OrderingFinalization {
    pub origin: Delivery,
    pub offer_ref: FileRef,
    pub q: u64,
    pub theta_us: u64,
    pub message_count: usize,
    pub raw_ref: FileRef,
}

pub struct OrderingStep {
    pub outputs: Vec<UpstreamOutput>,
    pub finalized: Vec<OrderingFinalization>,
}

pub(super) type Gate<'a> = dyn FnMut(OrderingCandidate) -> PortResult<OrderingDecision> + 'a;

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub(super) enum CandidateKey {
    Publication(ResultKey),
    Heartbeat(u64),
}

#[derive(Clone)]
pub(super) struct Offer {
    origin: Delivery,
    raw_ref: FileRef,
    payload_sha256: String,
    order: u64,
}

#[derive(Clone)]
pub(super) struct Held {
    pub until: u64,
    offer: Offer,
}

#[derive(Default)]
pub(super) struct GateState {
    pub enabled: bool,
    pub holds: BTreeMap<CandidateKey, Held>,
    origins: BTreeSet<u64>,
    next_order: u64,
}

impl GateState {
    pub fn due(&self, tick: u64) -> Vec<CandidateKey> {
        let mut ready = self
            .holds
            .iter()
            .filter(|(_, item)| item.until <= tick)
            .map(|(&key, item)| (item.offer.order, key))
            .collect::<Vec<_>>();
        ready.sort_unstable();
        ready.into_iter().map(|(_, key)| key).collect()
    }
}

impl Upstream {
    /// Create a real offer before the endpoint previews q or Publisher prepares
    /// an attempt. The caller supplies the immutable logical origin.
    pub(super) fn offer_ordering(
        &mut self,
        at: Delivery,
        key: CandidateKey,
        label: &str,
        basis: Value,
        messages: &[LogMessage],
        gate: &mut Gate<'_>,
    ) -> PortResult<Option<Offer>> {
        if self.gate.holds.contains_key(&key) {
            return Err(problem("a held ordering offer must be reoffered"));
        }
        let payload_sha256 = payload_digest(messages);
        let raw_ref = self.event(
            at,
            label,
            json!({"kind":key,"payload_sha256":payload_sha256,"basis":basis}),
        )?;
        let next = gate(OrderingCandidate {
            offered_at: at,
            origin: None,
            empty_heartbeat: matches!(key, CandidateKey::Heartbeat(_)),
            raw_ref: raw_ref.clone(),
        })?;
        if next.origin.produced_tick_us != at.delivered_tick_us
            || next.origin.delivered_tick_us != at.delivered_tick_us
            || !self.gate.origins.insert(next.origin.event_id)
        {
            return Err(problem("ordering offer lacks a unique original delivery"));
        }
        let order = self.gate.next_order;
        self.gate.next_order = order
            .checked_add(1)
            .ok_or_else(|| problem("ordering offer history exhausted"))?;
        self.commit_route(
            at,
            key,
            Offer {
                origin: next.origin,
                raw_ref,
                payload_sha256,
                order,
            },
            next.route,
            false,
        )
    }

    pub(super) fn reoffer_ordering(
        &mut self,
        at: Delivery,
        key: CandidateKey,
        gate: &mut Gate<'_>,
    ) -> PortResult<Option<Offer>> {
        let hold = self.gate.holds.get(&key).expect("selected held offer");
        let offer = hold.offer.clone();
        if at.delivered_tick_us < hold.until {
            return Err(problem(
                "ordering offer was reoffered before its hold expired",
            ));
        }
        let next = gate(OrderingCandidate {
            offered_at: at,
            origin: Some(offer.origin),
            empty_heartbeat: matches!(key, CandidateKey::Heartbeat(_)),
            raw_ref: offer.raw_ref.clone(),
        })?;
        if next.origin != offer.origin {
            return Err(problem("reoffered ordering identity changed"));
        }
        self.commit_route(at, key, offer, next.route, true)
    }

    fn commit_route(
        &mut self,
        at: Delivery,
        key: CandidateKey,
        offer: Offer,
        route: OrderingRoute,
        reoffer: bool,
    ) -> PortResult<Option<Offer>> {
        self.event(
            at,
            &format!("ordering-route-{}", offer.order),
            json!({"kind":key,"origin":offer.origin,"offer_ref":offer.raw_ref,"route":route,"reoffer":reoffer}),
        )?;
        match route {
            OrderingRoute::Pass => {
                if matches!(key, CandidateKey::Publication(_))
                    && self.gate.holds.iter().any(|(previous, held)| {
                        matches!(previous, CandidateKey::Publication(_))
                            && held.offer.order < offer.order
                    })
                {
                    return Err(problem(
                        "ordering route would overtake a retained publication",
                    ));
                }
                self.gate.holds.remove(&key);
                Ok(Some(offer))
            }
            OrderingRoute::HoldUntil(until) if until > at.delivered_tick_us => {
                self.gate.holds.insert(key, Held { until, offer });
                Ok(None)
            }
            OrderingRoute::HoldUntil(_) => {
                Err(problem("ordering hold must progress the retry tick"))
            }
        }
    }

    pub(super) fn link_ordering_finalization(
        &self,
        at: Delivery,
        offer: Offer,
        row: &FinalizedBlock,
        raw_ref: &FileRef,
    ) -> PortResult<OrderingFinalization> {
        offer.verify(&row.proposal.messages)?;
        let linked = OrderingFinalization {
            origin: offer.origin,
            offer_ref: offer.raw_ref,
            q: row.proposal.q,
            theta_us: row.proposal.theta_us.0,
            message_count: row.proposal.messages.len(),
            raw_ref: raw_ref.clone(),
        };
        self.event(
            at,
            &format!("ordering-finalized-{}", linked.q),
            json!({
                "link":linked,"payload_sha256":offer.payload_sha256,
            }),
        )?;
        Ok(linked)
    }
}

impl Offer {
    pub fn verify(&self, messages: &[LogMessage]) -> PortResult<()> {
        if self.payload_sha256 != payload_digest(messages) {
            return Err(problem(
                "actual proposal changed the released ordering payload",
            ));
        }
        Ok(())
    }
}

fn payload_digest(messages: &[LogMessage]) -> String {
    let mut bytes = Vec::new();
    for message in messages {
        bytes.extend_from_slice(&message.codec.to_be_bytes());
        bytes.extend_from_slice(&(message.bytes.len() as u64).to_be_bytes());
        bytes.extend_from_slice(&message.bytes);
    }
    digest(&bytes)
}
