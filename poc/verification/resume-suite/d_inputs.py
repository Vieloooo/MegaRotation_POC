"""Replay through the first unresolved accepted DA obligation, including in-block cuts."""

from itertools import groupby

from archive import digest


def authenticate(bundle, authority_artifact):
    from authority import decode_deployment
    from catchup_receipts import verify_batch_args
    from verified_inputs import ResumeReceiptChecker

    class CatchupReceiptChecker(ResumeReceiptChecker):
        batch_args = verify_batch_args

    committee = decode_deployment(bundle, authority_artifact)
    decoder = CatchupReceiptChecker(bundle, committee)
    return committee, decoder, decoder.run()


def read_events(bundle, authority_artifact, da_index, archive, verified=None):
    """Reuse independent ABI and frame codecs without imposing a whole-block DA shortcut."""
    from catchup_frame import decode as decode_frame
    import independent_codec as crypto
    import receipt_checker as l1
    from verified_inputs import Batch, Resume

    committee, decoder, ledger = verified or authenticate(bundle, authority_artifact)
    headers = {l1.q(row["number"]): row for row in bundle["blocks"]}
    receipts = {row["transactionHash"].lower(): row for row in bundle["receipts"]}
    ledger = {**ledger, "events": [row for row in ledger["events"] if row["position"][0] in headers]}
    work = []
    for row in ledger["events"]:
        kind = row["kind"]
        if kind not in {"CursorAdvanced", "ResumeRecorded"}:
            continue
        position = tuple(row["position"])
        parent = headers[position[0]]
        transaction = parent["transactions"][position[1]]
        tx_hash = transaction["hash"].lower()
        receipt = receipts[tx_hash]
        log = receipt["logs"][position[2]]
        name, args = l1.decode_call(transaction)
        if kind == "CursorAdvanced":
            if name != "submitBatch":
                raise ValueError("CursorAdvanced did not come from submitBatch")
            _, (prev, next_cursor, commitment, _, first, last, gpos, _) = args
            commitment = crypto.hx(commitment)
            if commitment not in da_index:
                work.append((position, commitment))
                continue
            raw = archive.read(da_index[commitment])
            if crypto.hx(crypto.keccak256(raw.raw)) != commitment:
                raise ValueError("opened DA bytes do not match accepted commitment")
            records = decode_frame(raw.raw)
            if (first != prev[0] + 1 or last != next_cursor[0]
                    or [record["height"] for record in records] != list(range(first, last+1))
                    or records[-1]["origin"] != next_cursor[1]):
                raise ValueError("DA frame does not bind the accepted cursor transition")
            work.append((position, Batch(position, parent["hash"].lower(), tx_hash,
                                         l1.q(log["logIndex"]), commitment, gpos, prev[0], records, digest(raw.raw))))
        else:
            if name != "submitResume":
                raise ValueError("ResumeRecorded did not come from submitResume")
            rid, seq, policy, target, origin, packed = args
            _, signers = decoder.resume_signers(crypto.as_bytes(transaction["from"]), rid, seq, policy,
                                                target, origin, packed)
            marker = tuple(row["setPosition"])
            if marker[:2] != position[:2] or marker[2] >= position[2]:
                raise ValueError("ResumeRecorded and CursorSet came from different actual positions")
            work.append((marker, Resume(position, marker, tx_hash, parent["hash"].lower(),
                                         l1.q(receipt["logs"][marker[2]]["logIndex"]), l1.q(log["logIndex"]),
                                         crypto.hx(rid), seq, target, origin,
                                         {"enabled_mask": policy[0], "order": policy[1:4]}, policy[4],
                                         row["act"] * 1_000_000, signers)))
    work.sort(key=lambda row: row[0])
    return committee, ledger, headers, work


def advance(model, complete_l1, work):
    """Run completed blocks before any block-end fallback, stopping at exact missing log."""
    by_block = {number: list(rows) for number, rows in groupby(work, lambda row: row[0][0])}
    batches, resumes = [], []
    for number in range(complete_l1 + 1):
        for position, event in by_block.get(number, ()):
            if isinstance(event, str):
                return batches, resumes, (position, event)
            if hasattr(event, "records"):
                batches.append(event)
                model.pending.extend((event, index, record) for index, record in enumerate(event.records))
                model.drain()
            else:
                model.override(event)
                resumes.append(event)
        model.complete = number
        model.fallback()
        model.at_end[number] = model.meta[0]
    return batches, resumes, None
