//! Export the canonical Anvil history from the SuiteL1 command and RPC archive.

use std::{
    collections::BTreeSet,
    fs::{self, File},
    io,
    path::Path,
};

use batch_services::crypto::{decode_fixed, decode_hex};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{PortResult, api::FileRef};
use crate::m1_smoke::{check, problem, worker::durable_file};

struct Block {
    header: Value,
    receipts: Vec<Value>,
}

/// Seal the contiguous committed driver archive after the sole L1 writer stops.
/// An incomplete archive keeps its originals and does not assert an L1 binding.
pub(crate) fn seal(attempt: &Path) -> PortResult<Option<(FileRef, FileRef)>> {
    let root = attempt.canonicalize()?;
    let source = root.join("runtime/l1");
    let (Some(bootstrap), Some(startup)) = (
        read_optional(&source.join("bootstrap.json"))?,
        read_optional(&source.join("00000000-rpc.json"))?,
    ) else {
        return Ok(None);
    };
    let rpc = array(&startup, "startup RPC")?;
    let Some(genesis) = rpc_result(rpc, "eth_getBlockByNumber").next() else {
        return Ok(None);
    };
    let config = &bootstrap["config"];
    check(
        quantity(&genesis["number"])? == 0
            && array(&genesis["transactions"], "genesis transactions")?.is_empty()
            && rpc_result(rpc, "eth_chainId")
                .next()
                .map(quantity)
                .transpose()?
                == Some(number(&config["chain_id"], "bootstrap chain ID")?)
            && rpc_result(rpc, "anvil_getAutomine").next() == Some(&Value::Bool(false)),
        "invalid SuiteL1 startup chain or mining evidence",
    )?;
    let mut blocks = vec![Block {
        header: genesis.clone(),
        receipts: Vec::new(),
    }];
    let mut trace = vec![json!({"startup_rpc": startup})];
    let mut cursor_reads = Vec::new();
    let mut ids = BTreeSet::new();
    for entry in fs::read_dir(&source)? {
        let name = entry?.file_name();
        if let Some(id) = name.to_str().and_then(record_id) {
            if id != 0 {
                ids.insert(id);
            }
        }
    }

    for (index, id) in ids.into_iter().enumerate() {
        if id != u64::try_from(index)? + 1 {
            return Ok(None);
        }
        let (Some(record), Some(rpc_record)) = (
            read_optional(&source.join(format!("{id:08}-command.json")))?,
            read_optional(&source.join(format!("{id:08}-rpc.json")))?,
        ) else {
            return Ok(None);
        };
        let command = &record["command"];
        let reply = &record["reply"];
        let op = string(&command["op"], "command operation")?;
        let status = string(&reply["status"], "reply status")?;
        check(
            command["id"].as_u64() == Some(id) && reply["id"].as_u64() == Some(id),
            format!("SuiteL1 command or reply identity differs from archive id {id}"),
        )?;
        let rpc = array(&rpc_record, "command RPC")?;
        if status == "ready" {
            match op {
                "mine" => {
                    let slot = number(&command["slot"], "mine slot")?;
                    let included = &reply["result"]["included_block"];
                    let header = &included["header_and_transactions"];
                    let receipts = array(&included["receipts"], "included receipts")?;
                    check(
                        slot == u64::try_from(blocks.len())?
                            && reply["included_height"].as_u64() == Some(slot)
                            && included["number"].as_u64() == Some(slot)
                            && quantity(&header["number"])? == slot
                            && header["hash"] == included["hash"]
                            && header["parentHash"]
                                == blocks.last().expect("genesis").header["hash"],
                        "SuiteL1 mine reply does not extend the canonical block prefix",
                    )?;
                    let transactions = array(&header["transactions"], "full block transactions")?;
                    check(
                        transactions.len() == receipts.len(),
                        "SuiteL1 mined block lacks complete receipts",
                    )?;
                    let block_observed =
                        rpc_result(rpc, "eth_getBlockByNumber").any(|value| value == header);
                    let receipts_observed =
                        transactions.iter().zip(receipts).all(|(tx, receipt)| {
                            tx["hash"].is_string()
                                && receipt["transactionHash"] == tx["hash"]
                                && rpc_result(rpc, "eth_getTransactionReceipt")
                                    .any(|value| value == receipt)
                        });
                    if !block_observed || !receipts_observed {
                        return Ok(None);
                    }
                    blocks.push(Block {
                        header: header.clone(),
                        receipts: receipts.to_vec(),
                    });
                }
                "read" if command["query"]["kind"] == "block" => {
                    let height = number(&command["query"]["height"], "block read height")?;
                    let block = block_at(&blocks, height)?;
                    let delivered = &reply["result"]["block"];
                    check(
                        delivered["header_and_transactions"] == block.header
                            && array(&delivered["receipts"], "named read receipts")?
                                == block.receipts.as_slice(),
                        "SuiteL1 finalized block read differs from the mined RPC originals",
                    )?;
                }
                "read" if command["query"]["kind"] == "cursor" => {
                    let result = &reply["result"];
                    let evidence = &result["read_evidence"];
                    let height = number(&command["query"]["height"], "cursor read height")?;
                    let block_hash = &block_at(&blocks, height)?.header["hash"];
                    let writing = &result["written_at"];
                    let returned = &evidence["return_data"];
                    check(
                        result["as_of"].as_u64() == Some(height)
                            && evidence["block_hash"] == *block_hash
                            && evidence["inbox"] == config["inbox"]
                            && returned.is_string(),
                        "SuiteL1 historical cursor read lacks its actual block binding",
                    )?;
                    if !rpc.iter().any(|call| {
                        call["request"]["method"] == "eth_call"
                            && call["request"]["params"][0]["to"] == config["inbox"]
                            && call["request"]["params"][1]["blockHash"] == *block_hash
                            && call["request"]["params"][1]["requireCanonical"] == true
                            && call["response"]["result"] == *returned
                    }) {
                        return Ok(None);
                    }
                    cursor_reads.push(json!({
                        "height": height,
                        "returnData": returned,
                        "writtenAt": [
                            number(&writing["block"], "cursor write block")?,
                            number(&writing["tx"], "cursor write transaction")?,
                            number(&writing["log"], "cursor write log")?,
                        ],
                    }));
                }
                _ => {}
            }
        }
        trace.push(json!({"command":command,"reply":reply,"rpc":rpc_record}));
    }

    let Some(config) = bundle_config(&bootstrap, &blocks)? else {
        return Ok(None);
    };
    let bundle = json!({
        "config": config,
        "blocks": blocks.iter().map(|block| &block.header).collect::<Vec<_>>(),
        "receipts": blocks.iter().flat_map(|block| &block.receipts).collect::<Vec<_>>(),
        "historicalCursorReads": cursor_reads,
    });
    let bundle_ref = publish(&root, "runtime/l1-bundle.json", &bundle)?;
    let trace_ref = publish(&root, "runtime/l1-driver-trace.json", &json!(trace))?;
    Ok(Some((bundle_ref, trace_ref)))
}

fn bundle_config(bootstrap: &Value, blocks: &[Block]) -> PortResult<Option<Value>> {
    let mut deployments = blocks
        .iter()
        .flat_map(|block| {
            array(&block.header["transactions"], "canonical transactions")
                .expect("validated transactions")
                .iter()
                .zip(&block.receipts)
        })
        .filter(|(_, receipt)| receipt["contractAddress"] == bootstrap["config"]["authority"]);
    let Some((tx, receipt)) = deployments.next() else {
        return Ok(None);
    };
    let cfg = &bootstrap["config"];
    check(
        deployments.next().is_none()
            && receipt["status"] == "0x1"
            && tx["hash"] == bootstrap["deployment_hash"]
            && tx["from"] == cfg["submitter"]
            && tx["to"].is_null(),
        "SuiteL1 archive does not bind one successful Authority deployment",
    )?;
    let committee = array(&bootstrap["committee"], "bootstrap committee")?;
    check(
        (1..=16).contains(&committee.len()),
        "invalid bootstrap committee size",
    )?;
    let input = string(&tx["input"], "Authority deployment input")?;
    let init = decode_hex(input, input.len() / 2, "Authority deployment input")?;
    // The frozen constructor ends in a nine-word head and its single dynamic member array.
    let tail_len = (10 + committee.len()) * 32;
    let offset = init
        .len()
        .checked_sub(tail_len)
        .filter(|offset| *offset > 0)
        .ok_or_else(|| problem("missing Authority constructor bytes"))?;
    let tail = &init[offset..];
    let word = |index: usize| &tail[index * 32..(index + 1) * 32];
    let threshold = abi_number(word(2))?;
    let config_ref = decode_fixed::<32>(string(&cfg["config_ref"], "configRef")?, "configRef")?;
    check(
        abi_number(word(1))? == 9 * 32
            && abi_number(word(9))? == u64::try_from(committee.len())?
            && (1..=u64::try_from(committee.len())?).contains(&threshold)
            && word(0) == config_ref.as_slice()
            && abi_number(word(6))? == number(&cfg["announcement_seconds"], "announcement")?
            && abi_number(word(7))? == number(&cfg["genesis_height"], "genesis height")?
            && abi_number(word(8))? == number(&cfg["genesis_origin"], "genesis origin")?,
        "Authority constructor disagrees with SuiteL1 bootstrap",
    )?;
    for (index, value) in [
        (3, &cfg["submitter"]),
        (4, &bootstrap["certifier"]),
        (5, &bootstrap["da"]),
    ]
    .into_iter()
    .chain(
        committee
            .iter()
            .enumerate()
            .map(|(i, member)| (10 + i, member)),
    ) {
        let address =
            decode_fixed::<20>(string(value, "Authority identity")?, "Authority identity")?;
        check(
            word(index)[..12] == [0; 12] && word(index)[12..] == address,
            "Authority constructor address differs from bootstrap",
        )?;
    }
    Ok(Some(json!({
        "chainId": cfg["chain_id"],
        "configRef": cfg["config_ref"],
        "authority": cfg["authority"],
        "inbox": cfg["inbox"],
        "submitter": cfg["submitter"],
        "genesisHeight": cfg["genesis_height"],
        "genesisOrigin": cfg["genesis_origin"],
        "genesisTimestampSeconds": cfg["genesis_timestamp_seconds"],
        "slotSeconds": cfg["slot_seconds"],
        "announcementSeconds": cfg["announcement_seconds"],
        "committee": committee,
        "threshold": threshold,
        "signers": {"certifier": bootstrap["certifier"], "da": bootstrap["da"]},
    })))
}

fn record_id(name: &str) -> Option<u64> {
    let digits = name
        .strip_suffix("-command.json")
        .or_else(|| name.strip_suffix("-rpc.json"))?;
    let id = digits.parse().ok()?;
    (digits == format!("{id:08}")).then_some(id)
}

fn read_optional(path: &Path) -> PortResult<Option<Value>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => check(
            meta.is_file() && path.canonicalize()? == path,
            "unrooted SuiteL1 archive file",
        )?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    }
    Ok(Some(serde_json::from_slice(&fs::read(path)?)?))
}

fn rpc_result<'a>(records: &'a [Value], method: &'a str) -> impl Iterator<Item = &'a Value> {
    records
        .iter()
        .filter(move |call| call["request"]["method"] == method)
        .filter_map(|call| call["response"].get("result"))
}

fn block_at(blocks: &[Block], height: u64) -> PortResult<&Block> {
    blocks
        .get(usize::try_from(height)?)
        .ok_or_else(|| problem("SuiteL1 read outside mined history"))
}

fn array<'a>(value: &'a Value, label: &str) -> PortResult<&'a [Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| problem(format!("expected array for {label}")))
}

fn string<'a>(value: &'a Value, label: &str) -> PortResult<&'a str> {
    value
        .as_str()
        .ok_or_else(|| problem(format!("expected string for {label}")))
}

fn number(value: &Value, label: &str) -> PortResult<u64> {
    value
        .as_u64()
        .ok_or_else(|| problem(format!("expected unsigned number for {label}")))
}

fn quantity(value: &Value) -> PortResult<u64> {
    let raw = string(value, "RPC quantity")?
        .strip_prefix("0x")
        .ok_or_else(|| problem("invalid RPC quantity"))?;
    Ok(u64::from_str_radix(raw, 16)?)
}

fn abi_number(word: &[u8]) -> PortResult<u64> {
    check(
        word[..24] == [0; 24],
        "Authority constructor integer overflows u64",
    )?;
    Ok(u64::from_be_bytes(word[24..].try_into()?))
}

fn publish(root: &Path, name: &str, value: &Value) -> PortResult<FileRef> {
    let bytes = serde_json::to_vec(value)?;
    let path = root.join(name);
    let parent = path.parent().expect("known runtime artifact parent");
    check(
        parent.canonicalize()? == parent,
        "unrooted L1 capture destination",
    )?;
    let temp = path.with_extension("json.tmp");
    durable_file(&temp, &bytes)?;
    fs::hard_link(&temp, &path)?;
    fs::remove_file(temp)?;
    File::open(parent)?.sync_all()?;
    Ok(FileRef {
        path: name.into(),
        sha256: poc_types::hex(&Sha256::digest(bytes)),
    })
}
