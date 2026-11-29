"""Check RS06's framed indexes against original pre-integration recorder bytes."""

from collections import defaultdict
import struct

from archive import decode, digest
from components import public_log, Originals, Difference
from replay import PROTO
from rules import issue


def archived_component(archive, manifest, results):
    """Verify the evidence that exists without manufacturing v1 Hub deliveries."""
    events = {}
    idx = manifest.get("original_files")
    if idx is None:
        return
    inventory = archive.ref(idx)
    indexed = {}
    for line in inventory.raw.splitlines():
        row = decode(line)
        if row["path"] in indexed:
            raise ValueError("duplicate RS06 original-file locator")
        indexed[row["path"]] = row

    def original(ref):
        blob = archive.ref(ref)
        index = indexed[blob.relative]
        if index["sha256"] != blob.sha256 or index["size_bytes"] != len(blob.raw):
            raise ValueError("RS06 source inventory disagrees with referenced original")
        return blob

    def trace(ref):
        key = ref["sha256"]
        if key not in events:
            blob = original(ref)
            events[key] = [decode(line) for line in blob.raw.splitlines()]
        return events[key]

    if manifest.get("recorded_positions"):
        file = archive.ref(manifest["recorded_positions"])
        for line in file.raw.splitlines():
            row = decode(line)
            if trace(row["trace"])[row["line"] - 1] != row["record"]:
                raise ValueError(f"RS06 recorded position at line {row['line']} differs from original trace")
        results.passed.add("component/rs06-position-index")
    if manifest.get("native_frames"):
        file = archive.ref(manifest["native_frames"])
        tapes, verified = {}, defaultdict(set)
        for line in file.raw.splitlines():
            row = decode(line)
            if row["tape"]["sha256"] not in tapes:
                blob = original(row["tape"])
                tapes[row["tape"]["sha256"]] = blob.raw
            tape = tapes[row["tape"]["sha256"]]
            offset, n = row["offset"], row["length"]
            if offset < 9 or offset + n > len(tape) or offset in verified[row["tape"]["sha256"]]:
                raise ValueError(f"invalid or duplicate original tape offset {offset}")
            frame = tape[offset:offset+n]
            outgoing, pid, size = struct.unpack_from(">BII", tape, offset - 9)
            tag = "Ack" if outgoing else "Grant"
            origin = trace(row["trace"])[row["line"] - 1]
            obj = PROTO.decode(tag, frame)
            if (digest(frame), pid, size, origin["tick_us"], origin["seq"], origin["detail"]["native_frame"]["offset"],
                    obj["event_id"], obj["logical_step_id"]) != (
                    row["payload_sha256"], row["pid"], n, row["tick_us"], row["trace_seq"], offset,
                    row["event_id"], row["logical_step_id"]):
                raise ValueError(f"RS06 framed native locator at payload offset {offset} differs from originals")
            verified[row["tape"]["sha256"]].add(offset)
        if sum(map(len, verified.values())) != manifest.get("native_frame_count"):
            raise ValueError("RS06 native frame index count differs")
        results.passed.add("component/rs06-native-frame-index")
    if manifest.get("case_id") == "E2" and (archive.root / "raw/upstream/espresso").is_dir():
        originals = Originals(archive.root)
        try:
            log = public_log(originals, "raw/upstream/espresso/*.pelg")
        except Difference as error:
            results.differences.append(issue("component/rs06-public-order", "espresso", error.fields["rule"],
                                             error.fields["expected"], error.fields["actual"],
                                             [inventory.loc("PELG")]))
            return
        cover = next(((block, blob) for block, blob in log.values() if block["key_us"] >= 24_000_000), None)
        if cover is not None:
            block, blob = cover
            original({"path": blob.relative, "sha256": blob.sha256})
            if block["finalized_us"] == 24_501_000:
                results.passed.add("component/rs06-E2-key24")
                results.prefix["espresso", "source"] = {
                    "stream": "espresso", "through": {"hub_tick_us": block["finalized_us"], "position": {"q": block["q"]},
                                                     "public_key_us": block["key_us"]},
                    "evidence": [blob.loc()],
                }
            else:
                results.differences.append(issue("component/rs06-E2-key24", "espresso",
                                                "first public key 24 coverage", 24_501_000, block["finalized_us"],
                                                [blob.loc()], {"hub_tick_us": block["finalized_us"]}))
