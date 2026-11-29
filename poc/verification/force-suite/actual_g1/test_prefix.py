"""Small source vectors; no K3 runtime artifact is admitted here."""

from copy import deepcopy
import json
from pathlib import Path
import struct
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from intake import Archive, Missing, Rejected, _local_decoder, digest

prefix = _local_decoder("prefix")


def position(tag, key, value):
    kind = {"L1": "Force", "Height": "Expire", "Session": "SessionEnd", "Espresso": "Espresso"}[tag]
    return {"kind": kind, "key_us": key, "index": {tag: value}}


def recording(seq, trace, q, *intervals):
    return {"row": {"kind": "GfrReplayRecord", "seq": trace, "outcome": "COMMITTED", "delivered_us": 30_200_000},
            "data": {"causal_event_id": 700 + seq, "detail": {"id": [seq + 1] * 32, "source_seq": seq,
                     "position": position("Espresso", 30_100_000, q),
                     "append": [{"first": first, "last": last, "cid": [7] * 32, "physical_id": [q] * 32}
                                for first, last in intervals]}}, "loc": {"source_vector_trace": trace}}


def row_vector(parent, metadata, credits, transfers=()):
    former = parent["state"]
    old = [former["metadata"][k] for k in ("height", "timestamp_us", "origin")]
    current = [metadata[k] for k in ("height", "timestamp_us", "origin")]
    result = prefix.EXECUTION.execute(old, former["accounts"], bytes(parent["native_hash"]).hex(), current, credits, transfers)
    as_array = lambda item: list(bytes.fromhex(item))
    dep = [as_array(item) for item in result["dep"]]
    root = as_array(result["pre_state_root"])
    txs = [list(struct.pack(">BBBQQ", 1, *item)) for item in transfers]
    return {"height": metadata["height"], "physical_digest": None,
            "native_hash": as_array(result["native_hash"]), "state": {"metadata": metadata, "accounts": result["accounts"]},
            "virtual_block": {"metadata": metadata, "pre_state_root": root, "dep": dep, "transactions": txs},
            "native_block": {"metadata": metadata, "parent": parent["native_hash"], "dep": dep,
                             "post_state_root": as_array(result["post_state_root"]), "kept": [as_array(item) for item in result["kept"]]}}


class PrefixPreparation(unittest.TestCase):
    def test_no_freeze_uses_each_readers_bound_genesis_parent(self):
        adapter = _local_decoder("frozen_delivery")
        loc = {"height": 1}
        original = SimpleNamespace(loc=lambda: loc)
        genesis = {"anchor": {"block": {"height": 0}}, "native_hash": [42] * 32, "state": {"accounts": {"1": {"nonce": 0}}}}
        for name in ("d-a", "d-b"):
            wrapper = {"row": {"source": "batch-delivery", "recipient": name}}
            first = ({"reader": name}, {"parent": genesis}, original, wrapper)
            self.assertEqual(adapter._reader_genesis(name, first, [], genesis, True, prefix), loc)
            with self.assertRaisesRegex(Rejected, "genesis parent"):
                adapter._reader_genesis(name, first, [], {**genesis, "native_hash": [0] * 32}, True, prefix)
            other = "d-b" if name == "d-a" else "d-a"
            foreign = (*first[:3], {"row": {"source": "batch-delivery", "recipient": other}})
            with self.assertRaisesRegex(Rejected, "different reader"):
                adapter._reader_genesis(name, foreign, [], genesis, True, prefix)
            typed = deepcopy(genesis)
            typed["state"]["accounts"]["1"]["nonce"] = False
            with self.assertRaisesRegex(Rejected, "genesis parent"):
                adapter._reader_genesis(name, first, [], typed, True, prefix)
            with self.assertRaisesRegex(Missing, "original D row h1"):
                adapter._reader_genesis(name, None, [], genesis, True, prefix)
            event = {"data": {"detail": genesis}, "raw": loc}
            with self.assertRaisesRegex(Rejected, "no-freeze reader"):
                adapter._reader_genesis(name, first, [event], genesis, True, prefix)
            with self.assertRaisesRegex(Rejected, "genesis observations"):
                adapter._reader_genesis(name, first, [], genesis, False, prefix)
            self.assertEqual(adapter._reader_genesis(name, first, [event, event], genesis, False, prefix), loc)

    def test_no_freeze_terminal_heads_and_unused_tracker(self):
        adapter = _local_decoder("frozen_delivery")
        readers = [{"reader": name, "independent_terminal_head": {"native_hash": [pid], "state": {"accounts": {"1": {"nonce": 1}}}}}
                   for pid, name in enumerate(("d-a", "d-b"))]
        diagnostics = [{**dict.fromkeys(("matched_through", "matched_at_us", "last_matched_ref",
                                         "last_observed_height", "missing_height", "conflicting_height")),
                        "reader": reader["reader"]} for reader in readers]
        end = {"raw": {}, "data": {"detail": {"d_heads": [r["independent_terminal_head"] for r in readers],
                                              "end_state": {"readers": diagnostics}}}}
        adapter._check_no_freeze_heads(end, readers, prefix)
        for key, value, error in (("last_observed_height", 1, "coverage tracker"), ("reader", "d-a", "coverage tracker")):
            wrong = deepcopy(end)
            wrong["data"]["detail"]["end_state"]["readers"][1][key] = value
            with self.assertRaisesRegex(Rejected, error):
                adapter._check_no_freeze_heads(wrong, readers, prefix)
        wrong = deepcopy(end)
        wrong["data"]["detail"]["d_heads"][1]["state"]["accounts"]["1"]["nonce"] = True
        with self.assertRaisesRegex(Rejected, "terminal head"):
            adapter._check_no_freeze_heads(wrong, readers, prefix)
        end["data"]["detail"]["d_heads"].reverse()
        with self.assertRaisesRegex(Rejected, "terminal head"):
            adapter._check_no_freeze_heads(end, readers, prefix)

    def test_k3_force_observation_uses_the_independently_frozen_row(self):
        adapter = _local_decoder("frozen_delivery")
        predecessor = {"loc": {"seq": 10}}
        cases = [
            ("PHYSICAL", [14], 14, 2, "PASS"),
            ("PADDING", [], 1, 1, "FAIL"),
            (None, [], 1, 1, "FAIL"),
        ]
        for kind, contributions, anchor, r, verdict in cases:
            with self.subTest(kind=kind):
                frozen_rows = {} if kind is None else {14: {"kind": kind}}
                facts = {"controls": {}, "frozen": {"g": frozen_rows}, "espresso": {}}
                report = {"checked_prefix": facts, "protocol_assertions": []}
                force = {"predecessor": predecessor, "contributions": contributions,
                         "descriptor": {"anchor": {"block": {"height": anchor}}},
                         "expected": {"session": {"beta": 1, "r": r}, "source_region": 1,
                                      "region": 2, "window": {"h_min": 20, "h_max": 29}},
                         "record": {"loc": {"seq": 20}}}
                with patch.object(adapter, "_slow", return_value={"comparison": {"seq": 30}}):
                    adapter._check_k3(None, report, facts, [], [force], [(None, None, predecessor)],
                                      {}, {}, {}, {"genesis": {}}, prefix)
                actual, coverage, slow = report["protocol_assertions"]
                self.assertEqual(actual["verdict"], "PASS")
                self.assertEqual(coverage["verdict"], verdict)
                self.assertEqual(coverage["observed"]["actual_h14"], kind)
                self.assertEqual(slow["verdict"], "PASS")
                if verdict == "FAIL":
                    self.assertIs(report["first_difference"], coverage)

    def test_tick_freeze_includes_every_same_tick_replay_record(self):
        first = recording(0, 5, 7, (1, 18))
        later_wave = recording(1, 7, 8, (19, 20))
        future = recording(2, 10, 9, (21, 21))
        future["row"]["delivered_us"] += 1
        cut = prefix.last_replay_at_tick([first, later_wave, future], first["row"]["delivered_us"], first_source_seq=0)
        self.assertEqual((cut.trigger, cut.height, cut.trace_seq, cut.next_record_trace_seq), ("at_tick", 20, 7, 10))
        wrong = {"kind":"FrozenPrefix", "outcome":"COMMITTED", "seq":6, "delivered_us":cut.tick_us}
        with self.assertRaisesRegex(Rejected, "outside"):
            prefix.verify_frozen_index(None, cut, {"row":wrong,"loc":{}}, (json.dumps(wrong) + '\n').encode(), {}, {})

    def test_k2_unknown_reconciliation_binds_original_queue_and_retry_nonce(self):
        final = _local_decoder("final_cases")

        class Original:
            def __init__(self, data):
                self.data = data

            def json(self):
                return self.data

            def loc(self):
                return {"source_fixture": True}

        tx_hash = "0x" + "ab" * 32
        initial = {"nonce":2,"tx_hash":tx_hash,"release_seq":10}
        status = {"queue_seq":2,"tx_hash":tx_hash,"status":"unknown"}
        first = {"payload":{"request_id":1},"position":{"block":8,"tx":0,"log":0},"tx_hash":tx_hash,"nonce":2,
                 "observed":{"ForceIncluded":{"trace_seq":22}},"originals":{"receipt":{}}}
        release = {"request_id":1,"action":"Submit","queue_seq":2,"trace_seq":11,"tick_us":14_000_000,"receipt":status,"enqueue":initial,
                   "raw_transaction":{"sha256":digest(b'signed-source-fixture')},"original":{}}
        retry = {**release,"action":"Reconcile","trace_seq":20,"enqueue":{**initial,"release_seq":19}}
        files = {"runtime/l1/queue-00000002.json":Original({"queue_seq":2,"slot":8,"action":initial}),
                 "runtime/l1/queue-00000002-reply.json":Original(status)}
        self.assertEqual(final._lost_ack(files,[release,retry],first)["nonce"],2)
        with self.assertRaisesRegex(Rejected, "nonce or queue|nonce, hash or queue"):
            final._lost_ack(files,[release,{**retry,"enqueue":{**retry["enqueue"],"nonce":3}}],first)
        included_retry = {**retry,"trace_seq":23,"receipt":{**status,"status":"included"}}
        self.assertEqual(len(final._lost_ack(files,[release,included_retry],first)["retry_events"]),1)
        with self.assertRaisesRegex(Missing, "named receipt lookup"):
            final._lost_ack(files,[release],first)
        receipt = {"transactionHash":tx_hash}
        tx = {"hash":tx_hash,"nonce":"0x2"}
        header = {"hash":"canonical-block-8","transactions":[tx]}
        command = {"op":"read","reader":"signer-0","query":{"kind":"block","height":8}}
        l1_reply = {"status":"ready","reference_us":17_500_000,"result":{"block":{"number":8,"hash":header["hash"],
                    "header_and_transactions":header,"receipts":[receipt]}}}
        lookup = {"00000001-command.json":Original({"command":command,"reply":l1_reply})}
        found = final._lost_ack(files,[release],first,(lookup,{8:(header,{})},{tx_hash:receipt}))
        self.assertEqual(len(found["lookup_or_resend"]),1)
        with self.assertRaisesRegex(Rejected, "nonce, hash or queue"):
            final._lost_ack(files,[release,{**included_retry,"action":"Submit"}],first)

    def test_regular_transition_binds_same_record_physical_anchor(self):
        final = _local_decoder("final_cases")
        anchor = {"timestamp_us":10_000_000,"block":{"height":0,"origin":3,"block_id":[9]*32}}
        old = {"cid":[1]*32,"anchor":anchor,"plan":{"region":0,"session":{"beta":0,"r":0},"window":{"h_min":1,"h_max":10}}}
        initial = {"data":{"detail":{"descriptor":old}}}
        current = {"height":10,"origin":7,"timestamp_us":20_000_000}
        new_anchor = {"timestamp_us":current["timestamp_us"],"block":{"height":10,"origin":7,"block_id":[8]*32}}
        new = {"cid":[2]*32,"anchor":new_anchor,"plan":{"cause":"Handoff","reference_block":anchor["block"],"source_region":0,
               "region":1,"session":{"beta":0,"r":1},"window":{"h_min":11,"h_max":20}}}
        pos = position("Espresso", 20_200_000, 30)
        next_anchor = {"timestamp_us":30_000_000,"block":{"height":20,"origin":12,"block_id":[6]*32}}
        later = {"cid":[3]*32,"anchor":next_anchor,"plan":{"cause":"Handoff","reference_block":new_anchor["block"],"source_region":1,
                 "region":2,"session":{"beta":0,"r":2},"window":{"h_min":21,"h_max":30}}}
        appends = [{"last":10,"cid":old["cid"]},{"last":20,"cid":new["cid"]}]
        event = {"row":{"seq":10},"loc":{},"raw":{},"data":{"detail":{"append":appends,"position":pos,"events":[
            {"body":{"SessionClosed":{"reason":"Complete","session":old["plan"]["session"]}},"position":pos},
            {"body":{"SessionAssigned":{"descriptor":new}},"position":pos},
            {"body":{"SessionClosed":{"reason":"Complete","session":new["plan"]["session"]}},"position":pos},
            {"body":{"SessionAssigned":{"descriptor":later}},"position":pos}]}}}
        g = {10:{"state":{"metadata":current},"last_physical":"08"*32,"kind":"PHYSICAL","cid":"01"*32},
             20:{"state":{"metadata":{"height":20,"origin":12,"timestamp_us":30_000_000}},"last_physical":"06"*32,"kind":"PHYSICAL","cid":"02"*32}}
        cfg = {"genesis":{"timestamp_us":10_000_000},"l2_slot_us":1_000_000}
        result = final._regular([event],initial,g,cfg,8_000_000,prefix,[])
        self.assertEqual([(row["height"],row["to"]) for row in result],[(10,1),(20,2)])
        appends[1]["cid"] = old["cid"]
        with self.assertRaisesRegex(Rejected, "active CID"):
            final._regular([event],initial,g,cfg,8_000_000,prefix,[])
        appends[1]["cid"] = new["cid"]
        next_anchor["block"]["block_id"] = [7]*32
        with self.assertRaisesRegex(Rejected, "verified anchor"):
            final._regular([event],initial,g,cfg,8_000_000,prefix,[])

    def test_long_coverage_deficit_does_not_erase_violation(self):
        final = _local_decoder("final_cases")
        report = {"verdict":"INCONCLUSIVE","protocol_assertions":[],"missing_facts":[]}
        deficit = final._assert(report,"LONG_PROTOCOL_COVERAGE",3,2,{},"quota",coverage=True)
        self.assertEqual((deficit["verdict"],deficit["classification"]),("INCONCLUSIVE","COVERAGE_DEFICIT"))
        violation = final._assert(report,"LONG_PHYSICAL_G_GAP",33_101_000,33_102_000,{},"gap")
        final._assert(report,"LONG_SPARE_RECOVERY_WITHOUT_EXTRA_CONTROL",True,None,{},"coverage",coverage=True)
        final.finish(report,"long",20)
        self.assertEqual(report["case_acceptance"]["local_verdict"],"FAIL")
        self.assertIs(report["first_difference"],violation)

    def test_long_ordinary_incumbent_exclusion_is_not_reauthorization_coverage(self):
        final = _local_decoder("final_cases")
        initial = {"row":{"seq":1},"data":{"detail":{"descriptor":{"plan":{"region":0}}}}}
        constructor = SimpleNamespace(json=lambda:{"administrative_mask":7},loc=lambda:{})
        fault = {"batch":{"tick_us":12_000_000},"after":{"reachability":[0,31,7]}}
        releases = [{"request_id":rid,"trace_seq":10+rid,"tick_us":13_000_000+rid*1_000_000,"action":"Submit","original":{}} for rid in (1,2)]
        fresh = {(14,2):{"counted_pids":[10,11,12,13],"report":{}}}
        def admitted(first, second):
            controls = [{"control":{"payload":{"request_id":rid,"enabled_mask":mask}}} for rid,mask in ((1,first),(2,second))]
            return final._long_reenabled(controls,[(fault,{})],[],initial,releases,fresh,constructor)
        self.assertIsNone(admitted(6,1))
        self.assertEqual(admitted(2,4)["region"],2)
        fresh.clear()
        self.assertIsNone(admitted(2,4))

    def test_k4_halt_allows_prior_delivery_and_rejects_new_public_effects(self):
        ctrl = _local_decoder("controls")
        raw = SimpleNamespace(loc=lambda **keys:keys)
        old = [{"row":{"seq":seq,"kind":kind},"raw":raw,"data":{}} for seq,kind in enumerate(("ProofObserved","RegionalDelivered","BatchActionReleased","DeliveryEvent"),1)]
        allowed = ctrl._halt_suffix(old,0,allow_prior_prefix_delivery=True)
        self.assertEqual(sum(allowed.values()),4)
        with self.assertRaisesRegex(Rejected,"after PublicHalt"):
            ctrl._halt_suffix(old,0)
        bad = {"row":{"seq":5,"kind":"GfrReplayRecord"},"raw":raw,"data":{"detail":{"position":{"kind":"Resume"},"append":[],"events":[]}}}
        with self.assertRaisesRegex(Rejected,"after PublicHalt"):
            ctrl._halt_suffix([*old,bad],0,allow_prior_prefix_delivery=True)

    def test_slow_wait_and_commit_require_original_ordering_watermark(self):
        adapter = _local_decoder("frozen_delivery")
        reader = "slow-gfr-control"
        with tempfile.TemporaryDirectory(prefix="fs04-k3-ordering-fixture-") as tmp:
            archive = Archive(Path(tmp))
            events, indexed, records = [], {}, []
            for q, theta in enumerate((24_000_000, 26_000_000)):
                path = f"q{q}.bin"
                (archive.root / path).write_bytes(bytes([q]))
                blob = indexed[path] = archive.file(path)
                records.append({"theta_us": theta, "finalized_us": theta + 1_000, "original": blob.loc()})
                events.append({"row": {"kind": "SlowGfrOrderingDelivered", "seq": 1 + 2*q, "source": "ordering",
                                       "recipient": reader, "outcome": "COMMITTED", "produced_us": theta + 1_000,
                                       "delivered_us": theta + 5_000}, "loc": {"source_vector_q": q}, "raw": blob,
                               "data": {"q": q, "theta_us": theta, "raw_ref": {"path": path, "sha256": blob.sha256}}})
            wait = {"row": {"seq": 2}, "data": {"ordering_tip": [0, 24_000_000]}, "raw": events[0]["raw"]}

            def check(deliveries):
                return adapter._ordering_watermark(indexed, deliveries, [wait], reader, 4, 26_000_000, {"records": records})

            self.assertEqual(check(events)["q"], 1)
            with self.assertRaisesRegex(Rejected, "ordering watermark"):
                check(events[:1])
            wait["data"]["ordering_tip"] = [1, 26_000_000]
            with self.assertRaisesRegex(Rejected, "WAIT ordering tip"):
                check(events)

    def test_projection_raw_ref_requires_named_original_commit_and_capture(self):
        adapter = _local_decoder("frozen_delivery")
        pos = position("L1", 26_000_000, {"block": 8, "tx": 0, "log": 0})
        ref = {"path": "projection.json", "sha256": digest(b"source fixture")}
        tagged = {"kind": "IndependentGfrCommitted", "source": "batcher", "recipient": "hub", "outcome": "COMMITTED",
                  "raw_ref": ref, "delivered_us": 26_001_000}
        event = {"row": tagged, "data": {"reader": "batcher", "projection": {"pc": pos}}, "raw": {"source_vector": 2}}
        claim = {"reader": "batcher", "raw_ref": ref, "committed_us": tagged["delivered_us"]}

        def check(events, claim):
            return adapter._position_commit(events, claim, "healthy", "batcher", pos, {"source_vector": 3}, prefix)

        self.assertIs(check([event], claim), event)
        with self.assertRaisesRegex(Rejected, "healthy batcher commit"):
            check([], claim)
        with self.assertRaisesRegex(Rejected, "capture time"):
            check([event], {**claim, "committed_us": pos["key_us"]})

    def test_frozen_record_and_duty_ignore_post_cut_duplicate_position(self):
        adapter = _local_decoder("frozen_delivery")
        original = recording(0, 5, 7, (1, 20))
        suffix = recording(1, 9, 7)
        cut = prefix.first_covering([original, suffix], 20, first_source_seq=0)
        pos = original["data"]["detail"]["position"]
        old = (pos, {"source_vector": "selected"}, original)
        late = (pos, {"source_vector": "suffix"}, suffix)
        records, duties = adapter._through_freeze([original, suffix], [old, late], cut, prefix)
        self.assertIs(records[cut.position], original)
        self.assertEqual(duties, [old])

    def test_matching_force_cannot_apply_one_tick_before_its_public_key(self):
        adapter = _local_decoder("frozen_delivery")
        pos = position("L1", 26_000_000, {"block": 8, "tx": 0, "log": 0})
        control = {"act_us": pos["key_us"], "position": pos["index"]["L1"], "originals": {"receipt": {"source_vector": 1}}}
        original = {"data": {"detail": {"position": pos}}, "row": {"delivered_us": pos["key_us"] - 1}, "raw": {"source_vector": 2}}
        with self.assertRaisesRegex(Rejected, "original public Force application before activation"):
            adapter._applied([control], [original], [], {}, 51_510_250, [], prefix, {})

    def test_future_authorized_force_cannot_be_reported_as_applied(self):
        adapter = _local_decoder("frozen_delivery")
        position = {"kind": "Force", "key_us": 54_000_000, "index": {"L1": {"block": 22, "tx": 0, "log": 0}}}
        control = {"act_us": position["key_us"], "position": position["index"]["L1"], "originals": {"receipt": {"case": "source fixture"}}}
        terminal = 51_510_250
        self.assertEqual(adapter._applied([control], [], [], {}, terminal, [], prefix, {}), [])
        self.assertEqual(control["activation_status"], "INCLUDED_AND_FINALIZED_FUTURE_ACTIVATION")
        with self.assertRaisesRegex(Rejected, "application before activation"):
            adapter._applied([control], [{"data": {"detail": {"position": position}}}], [], {}, terminal, [], prefix, {})

    def test_full_positions_and_cross_key_receipt_conflict(self):
        force = position("L1", 100, {"block": 1, "tx": 2, "log": 3})
        resume = {**position("L1", 102, {"block": 1, "tx": 2, "log": 3}), "kind": "Resume"}
        expiry = position("Height", 100, 9)
        end = position("Session", 100, {"beta": 2, "r": 3})
        espresso = position("Espresso", 100, 7)
        for value, expected in ((force, "0001000000000000006400000000000000000100000000000000020000000000000003"),
                                (resume, "0001000000000000006601000000000000000100000000000000020000000000000003"),
                                (expiry, "00010000000000000064020000000000000009"),
                                (end, "000100000000000000640300000000000000020000000000000003"),
                                (espresso, "00010000000000000064040000000000000007")):
            self.assertEqual(prefix.encode_position(value).hex(), expected)
            self.assertEqual(prefix.decode_position(expected), value)
        self.assertLess(prefix.position_key(force), prefix.position_key(expiry))
        self.assertLess(prefix.compare_positions(expiry, end), 0)
        self.assertLess(prefix.compare_positions(end, espresso), 0)
        with self.assertRaisesRegex(Rejected, "receipt-local"):
            prefix.compare_positions(force, resume)
        with self.assertRaises(Rejected):
            prefix.decode_position(prefix.encode_position(espresso) + b"\0")

    def test_entire_append_and_original_marker_index(self):
        first = recording(0, 5, 7, (1, 18))
        # Diagnostics can run earlier in the same handler, including after the future cut.
        diagnostic = {"row": {"kind": "GAccepted", "seq": 6}, "data": {"detail": {"height": 24}}}
        covering = recording(1, 7, 8, (19, 20), (21, 23))
        later = recording(2, 9, 9, (24, 24))
        cut = prefix.first_covering([first, diagnostic, covering, later], 20, first_source_seq=0)
        self.assertEqual((cut.previous_height, cut.height, cut.source_seq, cut.trace_seq), (18, 23, 1, 7))
        with tempfile.TemporaryDirectory(prefix="fs04-g3-source-fixture-") as tmp:
            archive = Archive(Path(tmp))

            def save(name, value):
                raw = value if isinstance(value, bytes) else json.dumps(value, separators=(",", ":")).encode()
                (archive.root / name).write_bytes(raw)
                return {"path": name, "sha256": digest(raw)}

            genesis = save("genesis.bin", b"fixture genesis"); refs = [genesis]
            for item in cut.appends:
                for h in range(item.first, item.last + 1):
                    refs.append(save(f"h{h}.json", {"height": h, "entry_gpos": item.position.hex(), "position": prefix.decode_position(item.position),
                                                  "source": {"cid": item.cid, "block_hash": item.target}}))
            boundary = {"trigger": "first_g_covering", "target": 20, "previous_height": 18, "replay_record_sequence": 1,
                        "record_id": [2] * 32, "causal_event_id": 701, "wave": 3}

            def compare(refs, *, claimed_boundary=boundary, point_seq=8):
                frozen = {"gpos": cut.position.hex(), "height": 23, "rows": save("index.json", refs)}
                marker = {"row": {"kind": "FrozenPrefix", "seq": 8, "outcome": "COMMITTED", "delivered_us": cut.tick_us,
                                  "raw_ref": save("marker.json", {**frozen, "boundary": claimed_boundary})}, "loc": {"source_vector": 8}}
                line = json.dumps(marker["row"], separators=(",", ":")).encode() + b"\n"
                frozen["through"] = {"seq": point_seq, "tick_us": cut.tick_us, "event_sha256": digest(line)}
                return prefix.verify_frozen_index(archive, cut, marker, line, frozen, genesis)

            report = compare(refs)
            self.assertEqual((report["height"], len(report["original_rows"])), (23, 24))
            self.assertFalse(report["wave_verified"])
            self.assertEqual(report["declared_wave"], 3)
            with self.assertRaisesRegex(Rejected, r"exactly the complete H\*"):
                compare(refs[:21])
            with self.assertRaisesRegex(Rejected, "whole-Append boundary"):
                compare(refs, claimed_boundary={**boundary, "replay_record_sequence": True})
            with self.assertRaisesRegex(Rejected, "EventPoint differs"):
                compare(refs, point_seq=8.0)

    def test_later_resume_only_bounds_the_marker(self):
        first = recording(0, 5, 7, (1, 18))
        covering = recording(1, 7, 8, (19, 20), (21, 23))
        later = recording(2, 9, 9)
        resume = {**position("L1", 31_000_000, {"block": 9, "tx": 0, "log": 0}), "kind": "Resume"}
        later["data"]["detail"].update(position=resume, resume={"position": resume})
        initial = prefix.first_covering([first, covering], 20, first_source_seq=0)
        cut = prefix.first_covering([first, covering, later], 20, first_source_seq=0)
        self.assertEqual((cut.height, cut.position, cut.appends), (23, initial.position, initial.appends))
        self.assertEqual(cut.next_record_trace_seq, later["row"]["seq"])

    def test_anchor_relative_schedule_requires_original_coverage(self):
        anchor = {"block": {"height": 1, "origin": 3}, "timestamp_us": 11_000_000}
        headers = [{"block": n, "timestamp_seconds": n * 2} for n in range(6)]
        budget = {"l2_slot_us": 1_000_000, "t_dep_us": 5_000_000, "t_drift_us": 15_000_000}
        metadata = prefix.padding_metadata(anchor, 4, headers, **budget)
        self.assertEqual(metadata, {"height": 4, "timestamp_us": 14_000_000, "origin": 4, "scheduled_origin": 4})
        with self.assertRaisesRegex(Missing, "does not cover"):
            prefix.padding_metadata(anchor, 4, headers[:-1], **budget)
        with self.assertRaisesRegex(Missing, "height 4"):
            prefix.padding_metadata(anchor, 4, headers[:4] + headers[5:], **budget)

    def test_padding_and_physical_rows_use_independent_native_parent(self):
        parent = {"native_hash": [0x42] * 32, "state": {"metadata": {"height": 0, "timestamp_us": 10_000_000, "origin": 3},
                                                                    "accounts": {"1": {"nonce": 0, "balance": 10}}}}
        meta = {"height": 1, "timestamp_us": 11_000_000, "origin": 3}
        padding = row_vector(parent, meta, [(2, 1)])
        result = prefix.check_native_row(padding, meta, parent, [(2, 1)], physical_body=None)
        self.assertEqual((result["kind"], result["kept_indices"], result["state"]["accounts"]["2"]["balance"]), ("PADDING", [], 1))
        later = {"height": 2, "timestamp_us": 12_000_000, "origin": 3}
        next_row = row_vector(result, later, [], [(1, 2, 0, 2)])
        previous_physical = b"\x21" * 32
        tx = bytes(next_row["virtual_block"]["transactions"][0])
        body = b"\0\1" + previous_physical + struct.pack(">QQQ", 2, 12_000_000, 3) + bytes(next_row["virtual_block"]["pre_state_root"])
        body += struct.pack(">II", 1, len(tx)) + tx
        next_row["physical_digest"] = list(bytes.fromhex(prefix.WIRE.domain_hash("PoC/PhysicalBlock/v1", body)))
        ran = prefix.check_native_row(next_row, later, result, [], physical_body=body, physical_parent=previous_physical)
        self.assertEqual((ran["kind"], ran["kept_indices"], ran["state"]["accounts"]["2"]["balance"]), ("PHYSICAL", [0], 3))
        changed = deepcopy(next_row)
        changed["native_block"]["parent"] = list(previous_physical)
        with self.assertRaisesRegex(Rejected, "native_block"):
            prefix.check_native_row(changed, later, result, [], physical_body=body, physical_parent=previous_physical)
        with self.assertRaisesRegex(Rejected, "falsely claims"):
            prefix.check_native_row(next_row, later, result, [], physical_body=None)
        with self.assertRaises(Missing):
            prefix.check_native_row(padding, meta, parent, None, physical_body=None)
