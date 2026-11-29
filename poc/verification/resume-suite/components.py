"""Independent adapters for the sealed RS02 and RS01 component probes."""

import argparse
from collections import defaultdict
import json
from pathlib import Path

from archive import Archive, decode, digest
from replay import WIRE, h3rs, pelg

UPSTREAM = {
    "e1": ("stop_finalized", [(11_250_000, 13_000_000)], {2: 13_020_000}),
    "e1-frozen": ("freeze_theta", [(11_250_000, 13_000_000)], {2: 13_020_000}),
    "e2-stopped": ("stop_finalized", [(11_250_000, 24_500_000)], {}),
    "e2-frozen": ("freeze_theta", [(11_250_000, 24_500_000)], {}),
    "e3a": ("stop_finalized", [(11_250_000, 13_000_000), (13_100_000, 14_500_000),
                              (14_600_000, 16_000_000)], {2: 13_020_000, 3: 14_520_000, 4: 16_020_000}),
    "e3b": ("stop_finalized", list(zip(
        [11_250_000, 13_100_000, 16_100_000, 24_600_000, 63_600_000, 65_100_000, 66_600_000],
        [13_000_000, 16_000_000, 24_500_000, 63_500_000, 65_000_000, 66_500_000, 68_000_000],
    )), {}),
    "p1": (None, [], {}),
    "p1-signer-path-h69": (None, [], {69: 79_279_000}),
}


class Missing(ValueError):
    pass


class Difference(ValueError):
    def __init__(self, rule, at, expected, actual):
        super().__init__(rule)
        self.fields = dict(rule=rule, at=at, expected=expected, actual=actual)


def equal(rule, at, actual, expected):
    if actual != expected:
        raise Difference(rule, at, expected, actual)


class Originals(Archive):
    def __init__(self, root):
        super().__init__(root)
        self.inventory = {}

    def read(self, locator):
        blob = super().read(locator)
        self.inventory[locator] = blob.sha256
        return blob

    def glob(self, pattern):
        return [self.read(path.relative_to(self.root).as_posix()) for path in sorted(self.root.glob(pattern))]


def public_log(archive, pattern):
    logs = {}
    for blob in archive.glob(pattern):
        block = pelg(blob.raw, blob.relative)
        q = block["q"]
        equal("PELG q uniqueness", blob.relative, q in logs, False)
        if logs:
            prev = next(reversed(logs.values()))[0]
            equal("PELG extends same source and sequential q", blob.relative,
                  (block["source"], q), (prev["source"], prev["q"] + 1))
            equal("PELG key and finality are monotone", blob.relative,
                  block["key_us"] >= prev["key_us"] and block["finalized_us"] >= prev["finalized_us"], True)
        logs[q] = block, blob
    if not logs or next(iter(logs)) not in (0, 1):
        raise Missing("first PELG block or contiguous source prefix")
    return logs


def first_full(logs, target, descriptor, proof, chain):
    wanted = {(WIRE.decode_physical(body, "ancestry")["physical"], digest(body)) for body in chain}
    certificate = (target, digest(descriptor), digest(proof))
    received, seen_proof = set(), False
    for q, (log, blob) in logs.items():
        for tag, *values, index in log["objects"]:
            if tag == "body":
                received.add(tuple(values))
            elif tuple(values) == certificate:
                seen_proof = True
            if seen_proof and wanted <= received:
                return q, index, log, blob
    return None


def upstream(archive, arm):
    logs = public_log(archive, "raw/upstream/espresso/*.pelg")
    observed = [(decode(blob.raw), blob) for blob in archive.glob("raw/upstream/events/*.json")]
    if not observed:
        raise Missing("original queue and endpoint receipts")
    equal("arm identity", observed[0][1].relative, {row["run_id"] for row, _ in observed}, {arm})
    # Object identity includes cid even when heights repeat across branches.
    by_kind = defaultdict(list)
    for row, blob in observed:
        by_kind[row["kind"].split("-")[0]].append((row, blob))
        detail = row.get("detail", {})
        if detail.get("endpoint_ref"):
            endpoint_blob = archive.ref(detail["endpoint_ref"])
            endpoint = decode(endpoint_blob.raw)
            equal("same publisher/endpoint provenance", endpoint_blob.relative,
                  (endpoint["publisher_id"], endpoint["endpoint_id"]), (row["publisher_id"], row["endpoint_id"]))
        if detail.get("finalized_ref"):
            archive.ref(detail["finalized_ref"])
    full, queued = {}, {}
    for row, blob in by_kind["queued"]:
        detail = row["detail"]["regional"]
        refs = {key: archive.ref(detail[key]) for key in ("body_ref", "final_ref", "ancestry_ref", "ack_ref")}
        descriptor, body, proof, chain = h3rs(refs["ancestry_ref"].raw, blob.relative)
        physical = WIRE.decode_physical(body, blob.relative)
        key = bytes(detail["key"]["cid"]).hex(), physical["physical"]
        equal("H3RS/queue exact body/proof/height", blob.relative,
              (digest(body), digest(proof), physical["height"], key[1]),
              (refs["body_ref"].sha256, refs["final_ref"].sha256, detail["height"],
               bytes(detail["key"]["block_hash"]).hex()))
        equal("H3RS descriptor CID", blob.relative, descriptor[-32:].hex(), key[0])
        equal("one durable queue entry", blob.relative, key in queued, False)
        queued[key] = row
        found = first_full(logs, key[1], descriptor, proof, chain)
        if found:
            full[key] = (physical["height"], found)
    complete = {}
    for row, blob in by_kind["complete"]:
        detail = row["detail"]
        key = tuple(bytes(detail["key"][part]).hex() for part in ("cid", "block_hash"))
        equal("complete requires proof plus every physical ancestor", blob.relative, key in full, True)
        h, (q, index, block, original) = full[key]
        equal("earliest complete public position", blob.relative,
              (detail["height"], detail["first_complete_q"], detail["first_complete_message_index"],
               detail["finalized_tick_us"], detail["finalized_ref"]["sha256"]),
              (h, q, index, block["finalized_us"], original.sha256))
        equal("one completion per result", blob.relative, key in complete, False)
        complete[key] = (h, row)
    equal("all complete originals have one receipt", "raw/upstream/events", set(complete), set(full))
    submitted = defaultdict(list)
    for row, blob in by_kind["submitted"]:
        detail = row["detail"]
        key = tuple(bytes(detail["key"][part]).hex() for part in ("cid", "block_hash"))
        equal("submission matches original queue key", blob.relative, key in queued, True)
        submitted[key].append(row)
    for key in complete:
        equal("one submission per completed fixture result", "raw/upstream/events", len(submitted[key]), 1)
    mode, windows, expected_keys = UPSTREAM[arm]
    changes = [(row["delivery"]["delivered_tick_us"], row["detail"]["mode"],
                row["detail"]["last_proposed_theta_us"]) for row, _ in by_kind["ordering"]]
    equal("fault schedule", "raw/upstream/events",
          [(p, m) for p, m, _ in changes], [(p, m) for a, b in windows for p, m in ((a, mode), (b, "running"))])
    for (begin, end), (_, _, frozen) in zip(windows, changes[::2], strict=True):
        rows = [b for b, _ in logs.values() if begin <= b["finalized_us"] < end]
        if mode == "stop_finalized":
            equal("no new finalized records during stop", {"tick_us": begin}, len(rows), 0)
        else:
            equal("freeze: empty rows advance q with fixed theta", {"tick_us": begin},
                  bool(rows) and all(b["key_us"] == frozen and not b["objects"] for b in rows), True)
    actual = {h: hit[2]["key_us"] for h, hit in full.values() if h != 1}
    equal("first public complete slot for non-genesis arm results", "raw/upstream/espresso", actual, expected_keys)
    if arm == "e3b":
        for stop, _ in windows[1:]:
            opening = stop - 100_000
            rows = [b for b, _ in logs.values() if opening <= b["finalized_us"] < stop]
            equal("isolated window yields one empty finalized block", {"tick_us": opening},
                  [(b["key_us"], b["finalized_us"], len(b["objects"])) for b in rows],
                  [(opening, opening + 1000, 0)])
        observations = decode(archive.read("reader-observations.json").raw)
        stable = [b for b, _ in logs.values() if b["key_us"] in {68_000_000, 68_250_000, 68_500_000}]
        equal("each reader's three fresh observations", "reader-observations.json", observations, [
            [dict(q=b["q"], theta_us=b["key_us"], received_tick_us=b["finalized_us"] + delay)
             for b in stable] for delay in (0, 10_000)])
    coverage = next((b for b, _ in logs.values() if b["key_us"] >= 24_000_000), None)
    if arm.startswith(("e2", "p1")) or arm == "e3b":
        equal("actual first PELG coverage of public key 24s", "raw/upstream/espresso",
              coverage["finalized_us"] if coverage else None, 24_001_000 if arm.startswith("p1") else 24_501_000)
    if arm.startswith("p1"):
        service = {row["kind"]: row for row, _ in by_kind["queue"]}
        stop, reopen = service["queue-suspended"], service["queue-reopened"]
        equal("stop/reopen exact virtual coordinates", "raw/upstream/events",
              [row["delivery"]["delivered_tick_us"] for row in (stop, reopen)], [12_060_000, 30_000_000])
        left, right = stop["detail"], reopen["detail"]
        equal("same durable queue persisted across reopen", "raw/upstream/events",
              (right["queue"], right["store_generation"], right["tasks"]),
              (left["queue"], left["store_generation"], left["tasks"]))
        deferred, = [task for task in left["tasks"] if task["height"] == 2]
        h2 = tuple(bytes(deferred["key"][part]).hex() for part in ("cid", "block_hash"))
        equal("shared Publisher stopped before first h2 submission", "raw/upstream/events",
              (deferred["attempt_count"], deferred["phase"], h2 in submitted), (0, "queued", False))
    if arm == "p1-signer-path-h69":
        delivery_blob = archive.read("publisher-path-delivery.json")
        deliveries = decode(delivery_blob.raw)["deliveries"]
        seen = {}
        for row in sorted(deliveries, key=lambda item: item["delivered_tick_us"]):
            raw = archive.ref(row["raw_ref"])
            event = decode(raw.raw)
            detail = event["detail"]
            equal("same-reader Publisher path is bound to original endpoint event", raw.relative,
                  (row["region"], row["ready"], row["produced_tick_us"], row["publisher_id"], row["endpoint_id"]),
                  (detail["region"], detail["ready"], event["delivery"]["delivered_tick_us"],
                   event["publisher_id"], event["endpoint_id"]))
            if detail["ready"]:
                response = decode(archive.ref(detail["endpoint_ref"]).raw)
                equal("original endpoint challenge", raw.relative, response["basis"], detail["probe"])
            seen.setdefault(row["recipient"], []).append(row)
        ready = {who for who, rows in seen.items()
                 if any(row["ready"] and 30_000_000 <= row["delivered_tick_us"] <= 63_511_000 for row in rows)}
        equal("delayed path is local to a single signer before earlier eligibility", delivery_blob.relative,
              ready, {"signer-0"})
        second = next(row["delivered_tick_us"] for row in seen["signer-1"]
                      if row["ready"] and row["delivered_tick_us"] >= 30_000_000)
        equal("second signer path actual receipt", delivery_blob.relative, second, 65_610_000)
    return {"completions": {str(h): hit[2]["finalized_us"] for h, hit in full.values()},
            "first_cover_24_us": coverage["finalized_us"] if coverage else None,
            "finalized_through_q": next(reversed(logs))}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bundle", type=Path, required=True)
    parser.add_argument("--arm", choices=UPSTREAM, required=True)
    parser.add_argument("--report", type=Path)
    args = parser.parse_args()
    archive = Originals(args.bundle)
    report = {"arm": args.arm, "layer": "component",
              "scope": "RS02 Publisher/PELG; component keys and fixture Ack references"}
    try:
        report.update(status="PASS", result=upstream(archive, args.arm))
    except Difference as error:
        report.update(status="FAIL", first_difference=error.fields)
    except (Missing, OSError, ValueError, KeyError, TypeError) as error:
        report.update(status="INCONCLUSIVE", first_gap=str(error))
    report["raw_sha256"] = archive.inventory
    raw = json.dumps(report, ensure_ascii=False, indent=2, sort_keys=True, default=sorted) + "\n"
    if args.report:
        with args.report.open("x", encoding="utf-8") as stream:
            stream.write(raw)
    print(f"{args.arm} {report['layer']} {report['status']}")
    if report["status"] != "PASS":
        print(report.get("first_difference", report.get("first_gap")))
    return {"PASS": 0, "FAIL": 1, "INCONCLUSIVE": 2}[report["status"]]


if __name__ == "__main__":
    raise SystemExit(main())
