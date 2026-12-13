//! Write-only observer taps. Only the harness termination predicate observes
//! other replicas. No payload, vote, commitment, or clock flows back.
use crate::{
    config::{Config, N},
    payload::Hash,
    wire::Header,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Observation {
    pub id: Hash,
    pub index: u64,
    pub proposal: u64,
    pub slot: u64,
    pub parent: u64,
    pub prestore: Option<u64>,
    pub issued: bool,
    pub vote: [Option<u64>; N],
    pub first_receipt: [Option<u64>; N],
    pub parent_id: Hash,
    pub leaf: Hash,
    pub fc_view: Option<u64>,
    pub window: u64,
    pub charge: u64,
    pub coded: bool,
    pub nc: [Option<u64>; N],
    pub ac: [Option<u64>; N],
    pub qualified: [Option<u64>; N],
    pub final_at: [Option<u64>; N],
    pub body: [Option<u64>; N],
    pub exec: [Option<u64>; N],
    pub signers: [u16; 4],
}

#[derive(Default)]
pub struct Trace {
    pub views: BTreeMap<u64, Observation>,
    pub dc: BTreeMap<u64, u64>,
    pub local_dc: BTreeMap<u64, [Option<u64>; N]>,
    pub wire: [u64; 10],
    pub egress: [u64; N],
    pub invalid: u64,
    pub end: u64,
}
impl Trace {
    pub fn proposed(&mut self, h: &Header, id: Hash, window: u64, charge: u64) {
        let v = Observation {
            id,
            index: h.index,
            proposal: h.p,
            issued: charge != 0,
            slot: h.k,
            parent: h.parent,
            parent_id: h.ph,
            leaf: h.leaf,
            prestore: if charge == 0 { Some(h.p) } else { None },
            window,
            charge,
            coded: h.coded,
            ..Default::default()
        };
        assert!(self.views.insert(h.v, v).is_none());
    }
    pub fn finish(&self, c: &Config, complete: bool) -> Value {
        let mut rows = Vec::new();
        let mut adopted = BTreeMap::new();
        for (v, r) in &self.views {
            if r.final_at.iter().any(Option::is_some) {
                assert!(
                    adopted.insert(r.index, *v).is_none(),
                    "conflicting finalized occurrences"
                );
            }
        }
        let mut selected = BTreeMap::new();
        for (&v, r) in &self.views {
            if r.issued {
                selected.insert(r.index, v);
            }
        }
        selected.extend(adopted);
        let mut failed = vec![];
        for (&v, r) in &self.views {
            let next = self
                .views
                .range((v + 1)..)
                .find(|(_, n)| n.issued)
                .map(|(_, n)| n.proposal);
            let all = if r.final_at.iter().flatten().count() == c.active() {
                r.final_at.iter().flatten().max().copied()
            } else {
                None
            };
            let hex = |digest: &Hash| {
                digest
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            };
            let record = json!({"view":v,"index":r.index,"id":hex(&r.id),"leader":c.leader,"bytes":c.size(r.index),
                "parent_id":hex(&r.parent_id),"leaf":hex(&r.leaf),"vote_by_node_ns":r.vote,
                "vote_receipt_by_node_ns":r.first_receipt,
                "obs0_vote_ns":r.vote[0],"obs0_fc_view":r.fc_view,"slot":r.slot,"parent_view":r.parent,
                "prestore_ns":r.prestore,"release_ns":c.release(r.index),"proposal_ns":r.issued.then_some(r.proposal),
                "nc_ns":r.nc[0],"nc_remote_ns":r.nc[1],"ac_ns":r.ac[0],"qualified_ns":r.qualified[0],
                "first_ns":r.final_at.iter().flatten().min(),"final_ns":r.final_at[0],"final_remote_ns":r.final_at[1],
                "all_ns":all,"next_ns":next,"window":r.window,"charge":r.charge,
                "profile":if r.coded{"coded"}else{"full"},"body_ns":r.body[0],"leader_executed_ns":r.exec[c.leader],
                "nc_by_node_ns":r.nc,"ac_by_node_ns":r.ac,"qualified_by_node_ns":r.qualified,"decision_by_node_ns":r.final_at,
                "body_by_node_ns":r.body,"executed_by_node_ns":r.exec,"obs0_nc_store_link_fc_masks":r.signers});
            if selected.get(&r.index) == Some(&v) {
                rows.push(record);
            } else {
                failed.push(record);
            }
        }
        let crypto_wait = matches!(
            c.mode,
            crate::config::Mode::Full | crate::config::Mode::Coded
        );
        let mut config = json!(c);
        config["lookahead"] = json!(c.lookahead);
        json!({"config":config,"complete":complete,"elapsed_ns":if complete{self.end}else{c.cutoff_ms*1_000_000},
          "wire_bytes":self.wire.iter().sum::<u64>(),"egress_bytes":self.egress,"wire_by_kind":self.wire,
          "invalid":self.invalid,"dummy_ns":self.dc,"dummy_by_node_ns":self.local_dc,"displaced":failed,"rows":rows,
          "data_gate":if crypto_wait{"local full verification"}else{"availability certificate"}})
    }
}
