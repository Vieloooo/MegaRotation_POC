"""Verify actual signed Batcher releases and their original L1 receipt stages."""

from archive import decode, l1_position
from authorization import reconcile_submission, release_submission
from prefixes import hex_value

IDENTITY = ("action_id", "raw_tx_ref", "request_or_job_ref", "nonce", "release_seq", "range")


def verify_batches(archive, events, results, sealed_end):
    producer_rows = [event for event in events if event.raw is not None and event.row["outcome"] == "COMMITTED"
                     and event.row["kind"] in {"batch_release", "l1_transaction", "l1_reconcile"}]
    rows = [(event,decode(event.raw.raw)) for event in producer_rows]
    rows = [(event,row) for event,row in rows if row.get("lane") == "batch"]
    if not rows:
        return
    if results.l1_batch_context is None:
        event,_ = rows[0]
        results.add(event,"INCONCLUSIVE","batch/original-l1","l1","actual named batch lifecycle",
                    "authenticated driver, receipts and raw transactions",None,event.raw)
        return
    from check_m2_driver_and_crash import decode_rlp, transaction
    from receipt_checker import decode_call, q

    canonical, trace, ledger = results.l1_batch_context
    config = canonical["config"]
    commands = {line["command"]["id"]:line for line in trace if "command" in line and "id" in line["command"]}
    mined = {tx["hash"].lower():(block,tx) for block in canonical["blocks"] for tx in block["transactions"]}
    receipts = {row["transactionHash"].lower():row for row in canonical["receipts"]}
    states, actual_sends = {}, {}
    for line in commands.values():
        command = line["command"]
        if (command["op"] != "submit" or not any(r["request"]["method"] == "eth_sendRawTransaction"
                                                 for r in line["rpc"])):
            continue
        raw = bytes.fromhex(command["raw"].removeprefix("0x"))
        fields,_ = decode_rlp(raw)
        if not isinstance(fields,list) or len(fields) != 9 or hex_value(fields[3]) != hex_value(config["inbox"]):
            continue
        method = decode_call({"input":fields[5]})
        if method is not None and method[0] == "submitBatch":
            signed = transaction(command["raw"],config["chainId"],config["submitter"])
            actual_sends.setdefault(signed["hash"], []).append(command["id"])
    for event,row in rows:
        tx_hash = "0x" + hex_value(row["tx_hash"])
        try:
            if event.row["kind"] == "batch_release":
                command,reply,queue = release_submission(archive,event,row)
                if not compare_command(archive,commands,command["id"],row["driver"]["command_reply_ref"]):
                    raise ValueError("batch release driver command is not in the authenticated trace")
                raw_tx = archive.ref(row["raw_tx_ref"])
                signed = transaction(raw_tx.raw.hex(),config["chainId"],config["submitter"])
                method, (_,args) = decode_call({"input":signed["calldata"]})
                _,_,commitment,_,first,last,gpos,_ = args
                job = decode(archive.ref(row["request_or_job_ref"]).raw)
                span = row["range"]
                actual = (hex_value(span["commitment"]),span["first"],span["last"],hex_value(span["gpos"]))
                job_span = (hex_value(job["commitment"]),job["first"],job["last"],hex_value(job["gpos"]))
                if (method != "submitBatch" or signed["hash"] != tx_hash or signed["nonce"] != row["nonce"]
                        or signed["to"] != config["inbox"].lower() or tx_hash in states
                        or actual_sends.get(tx_hash) != [command["id"]]
                        or actual != (commitment.hex(),first,last,gpos.hex()) or job_span != actual):
                    raise ValueError("batch nonce, durable job, signed range or unique actual send differs")
                states[tx_hash] = event,row,command,reply,queue
                results.batch_evidence[tx_hash] = {"seq":event.row["seq"],"tick_us":event.tick,
                  "nonce":row["nonce"],"submit_command_id":command["id"],"raw_tx_sha256":raw_tx.sha256,
                  "source":event.raw.loc(),"stages":{},"reconciliations":[]}
                results.ok(event,"batch/signed-original","l1")
                continue
            if tx_hash not in states:
                raise FileNotFoundError("bound first batch release before included/finalized/reconcile")
            released, origin, command, reply, previous = states[tx_hash]
            proof = results.batch_evidence[tx_hash]
            if event.row["kind"] == "l1_reconcile":
                queue = reconcile_submission(archive,event,released,origin,command,reply,previous)
                states[tx_hash] = released,origin,command,reply,queue
                proof["reconciliations"].append(event.location)
                results.ok(event,"batch/original-reconcile","l1")
                continue
            if (any(row[key] != origin[key] for key in IDENTITY)
                    or row["release_ref"] != released.row["raw_ref"] or event.tick < released.tick):
                raise ValueError("batch receipt stage changed original release or nonce")
            block, tx = mined[tx_hash]
            receipt_blob = archive.ref(row["receipt_ref"])
            actual_receipt = receipts[tx_hash]
            height, index = q(block["number"]), q(tx["transactionIndex"])
            successful = actual_receipt["status"] == "0x1"
            cursor = next((entry for entry in ledger["events"] if entry["kind"] == "CursorAdvanced"
                           and tuple(entry["position"][:2]) == (height,index)),None)
            exact = tuple(cursor["position"]) if cursor else None
            marked = l1_position(row["position"]) if row["position"] else None
            if (decode(receipt_blob.raw) != actual_receipt or height != row["block"]["height"]
                    or hex_value(row["block"]["hash"]) != hex_value(block["hash"])
                    or q(tx["nonce"]) != row["nonce"] or index != row["transaction_index"]
                    or q(block["timestamp"]) != row["timestamp_s"] or row["successful"] is not successful
                    or successful != (exact is not None) or exact != marked or event.row["l1_position"] != row["position"]):
                raise ValueError("actual receipt, transaction nonce or CursorAdvanced position differs")
            stage, driver_id = row["stage"], row["driver_command_id"]
            if (row["driver_command_ref"] != event.row["committed_ack_ref"]
                    or not compare_command(archive,commands,driver_id,row["driver_command_ref"])
                    or stage in proof["stages"]):
                raise ValueError("batch receipt stage lacks its own unique original driver command")
            observed = commands[driver_id]["command"]
            if stage == "included":
                valid = observed["op"] == "mine" and observed["slot"] == height and results.l1_mined[height] == event.tick
            elif stage == "finalized":
                valid = (observed["op"] == "read" and observed["reader"] == "public-a"
                         and observed["query"] == {"kind":"block","height":height}
                         and "included" in proof["stages"] and results.l1_finalized[height] <= event.tick)
            else:
                valid = False
            if not valid:
                raise ValueError("batch stage does not match original mine or named finalized read")
            proof["stages"][stage] = {"seq":event.row["seq"],"tick_us":event.tick,"position":exact,
                                      "driver_command_id":driver_id,"receipt":receipt_blob.loc()}
            results.ok(event,f"batch/{stage}-original","l1")
        except (OSError,KeyError) as error:
            results.add(event,"INCONCLUSIVE","batch/original-l1","l1","actual signed batch lifecycle",
                        tx_hash,str(error),event.raw)
        except (ValueError,TypeError) as error:
            results.add(event,"FAIL","batch/original-l1","l1","unchanged signed batch and actual original receipt",
                        tx_hash,str(error),event.raw)
    if sealed_end is not None:
        for tx_hash,ids in actual_sends.items():
            if tx_hash not in states:
                event = rows[-1][0]
                results.add(event,"INCONCLUSIVE","batch/release-coverage","l1","every actual batch send has a release",
                            tx_hash,ids,event.raw)
                continue
            if tx_hash not in mined:
                continue
            height = q(mined[tx_hash][0]["number"])
            expected = {"included"}
            if results.l1_read.get("public-a",{}).get(height,sealed_end+1) <= sealed_end:
                expected.add("finalized")
            proof = results.batch_evidence[tx_hash]
            if not expected <= proof["stages"].keys():
                event = states[tx_hash][0]
                results.add(event,"INCONCLUSIVE","batch/stage-coverage","l1","all recorded original stages by endpoint",
                            sorted(expected),sorted(proof["stages"]),event.raw)


def compare_command(archive, commands, identifier, reference):
    original = decode(archive.ref(reference).raw)
    canonical = commands[identifier]
    return (original["command"] == canonical["command"] and original["reply"] == canonical["reply"]
            and original["command"]["id"] == identifier)
