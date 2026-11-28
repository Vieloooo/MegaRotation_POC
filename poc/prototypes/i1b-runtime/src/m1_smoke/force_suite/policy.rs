use poc_authorization::RegionalPolicy;
use poc_core::metadata::l2_timestamp_us;
use poc_types::domain::{PublicConfig, RegionId};
use serde::{Deserialize, Serialize};

const REGIONS: u8 = 0b111;
const ANNOUNCEMENT_US: u64 = 10_000_000;
const INIT_US: u64 = 3_000_000;
const RECOVERY_US: u64 = 6_750_000;
const AFTER_FIRST_SLOT_US: u64 = 2_750_000;

/// Resolved, historically verified inputs to candidate selection. Each mask has a
/// different source. A previous Force's enabled mask is never administrative authority.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PolicyBasis {
    pub authorized_mask: u8,
    pub proposer_mask: u8,
    pub active_mask: u8,
    pub order: [u8; 3],
    pub floor: u64,
}

pub(super) fn candidates(
    basis: PolicyBasis,
    fresh_online: u8,
    incumbent: Option<RegionId>,
    source: Option<RegionId>,
) -> Result<(RegionalPolicy, Option<RegionId>), &'static str> {
    let [a, b, c] = basis.order;
    RegionalPolicy::from_parts([basis.active_mask, a, b, c], basis.floor)
        .map_err(|_| "AUTHORIZATION_UNRESOLVED")?;
    if (basis.authorized_mask | basis.proposer_mask | fresh_online) & !REGIONS != 0 {
        return Err("AUTHORIZATION_UNRESOLVED");
    }
    let excluded = incumbent.map_or(0, |region| 1 << region.get());
    let mask = basis.authorized_mask & basis.proposer_mask & fresh_online & !excluded;
    let policy = RegionalPolicy::from_parts([mask, a, b, c], basis.floor)
        .map_err(|_| "AUTHORIZATION_UNRESOLVED")?;
    let selected = policy
        .select(source)
        .map_err(|_| "AUTHORIZATION_UNRESOLVED")?;
    Ok((policy, selected))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RecoveryBudget {
    pub act_max_us: u64,
    pub earliest_missing_expiry_us: u64,
    pub projected_first_height: u64,
    pub projected_session_end_us: u64,
    pub completion_max_us: u64,
}

impl RecoveryBudget {
    pub fn timely(self) -> bool {
        self.completion_max_us < self.earliest_missing_expiry_us
            && self.completion_max_us < self.projected_session_end_us
    }
}

pub(super) fn budget(
    config: &PublicConfig,
    next_height: u64,
    inclusion_max_s: u64,
    expiry_us: u64,
    grace_us: u64,
) -> Option<RecoveryBudget> {
    let act_max_us = inclusion_max_s
        .checked_mul(1_000_000)?
        .checked_add(ANNOUNCEMENT_US)?;
    let earliest_missing_expiry_us = l2_timestamp_us(config, next_height)
        .ok()?
        .checked_add(expiry_us)?;

    // Same window projection as viewer-gfr at Force activation, using the latest
    // committed inclusion bound and the locally verified current G head.
    let prepare_us = act_max_us.checked_add(INIT_US)?;
    let elapsed = prepare_us.saturating_sub(config.genesis.timestamp_us);
    let first_after_prepare = config
        .genesis
        .block
        .height
        .checked_add(elapsed.checked_div(config.l2_slot_us)?)?
        .checked_add(1)?;
    let projected_first_height = next_height.max(first_after_prepare);
    let first_slot_us = l2_timestamp_us(config, projected_first_height).ok()?;
    let projected_session_end_us = l2_timestamp_us(config, projected_first_height.checked_add(10)?)
        .ok()?
        .checked_add(grace_us)?;
    let completion_max_us = act_max_us
        .checked_add(RECOVERY_US)?
        .max(first_slot_us.checked_add(AFTER_FIRST_SLOT_US)?);
    Some(RecoveryBudget {
        act_max_us,
        earliest_missing_expiry_us,
        projected_first_height,
        projected_session_end_us,
        completion_max_us,
    })
}
