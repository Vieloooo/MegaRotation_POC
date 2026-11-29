use poc_types::domain::L1Position;
use serde_json::{Value, json};

use super::{ControlIntent, ControlRequest, L1Transaction, PortResult, hex, problem};

/// Bind the transaction and normalized control to a verified block from the shared L1
/// driver. The driver validates contract emitters, receipt order, and the paired logs.
pub(crate) fn control_position(
    block: &Value,
    transaction: &L1Transaction,
    request: ControlRequest,
    caller: [u8; 20],
) -> PortResult<Option<L1Position>> {
    let identity = || problem("driver block or receipt disagrees with governance transaction");
    let hash = hex(transaction.tx_hash.as_bytes());
    let block_hash = hex(transaction.block.hash.as_bytes());
    let index = usize::try_from(transaction.transaction_index)?;
    let receipt = block["receipts"].get(index).ok_or_else(identity)?;
    if block["number"] != transaction.block.height
        || block["hash"] != block_hash
        || block["timestamp"] != transaction.timestamp_s
        || receipt["transactionHash"] != hash
        || receipt["blockHash"] != block_hash
        || receipt["blockNumber"] != format!("{:#x}", transaction.block.height)
        || receipt["transactionIndex"] != format!("{:#x}", transaction.transaction_index)
        || receipt["status"] != if transaction.successful { "0x1" } else { "0x0" }
    {
        return Err(identity());
    }
    let events = block["events"].as_array().ok_or_else(identity)?;
    let relevant = events
        .iter()
        .filter(|row| row["position"]["tx_hash"] == hash);
    let Some(act) = transaction.timestamp_s.checked_add(10) else {
        return Err(identity());
    };
    if !transaction.successful {
        return if relevant.count() == 0 {
            Ok(None)
        } else {
            Err(identity())
        };
    }

    let mut id = [0; 32];
    id[24..].copy_from_slice(&request.request_id.to_be_bytes());
    let request_id = hex(&id);
    let caller = hex(&caller);
    let bound_event = |event: &Value| {
        event["request_id"] == request_id
            && event["seq"] == request.control_seq
            && event["caller"] == caller
            && event["act"] == act
    };
    let position = |row: &Value| -> Option<L1Position> {
        let pos = &row["position"];
        (pos["block"] == transaction.block.height && pos["tx"] == transaction.transaction_index)
            .then_some(L1Position {
                block: transaction.block.height,
                tx: transaction.transaction_index,
                log: pos["log"].as_u64()?,
            })
    };
    let rows: Vec<_> = relevant.collect();
    let found = match (request.intent, rows.as_slice()) {
        (ControlIntent::Force(intent), [event])
            if event["event"] == "force"
                && bound_event(event)
                && event["branch"] == intent.target_beta
                && event["policy"]
                    == policy(intent.enabled_mask, intent.order, intent.signed_floor) =>
        {
            position(event)
        }
        (ControlIntent::Resume(intent), [set, event])
            if set["event"] == "cursor_set"
                && event["event"] == "resume"
                && bound_event(event)
                && event["height"] == intent.target_height
                && event["origin"] == intent.signed_origin
                && event["policy"]
                    == policy(intent.enabled_mask, intent.order, intent.signed_floor)
                && event["set"] == set["position"]
                && set["resume"] == event["position"]
                && position(set)
                    .zip(position(event))
                    .is_some_and(|(set, resume)| set.log < resume.log) =>
        {
            position(event)
        }
        _ => None,
    };
    found
        .map(Some)
        .ok_or_else(|| problem("driver control does not match the reserved request"))
}

fn policy(mask: u8, order: [u8; 3], floor: u64) -> Value {
    json!({"enabled_mask":mask,"order":order,"l1_floor":floor})
}
