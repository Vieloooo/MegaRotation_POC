"""Boundaries for final suite registration, numeric q order and file-backed traces."""
from hashlib import sha256
import json
from pathlib import Path
import struct
import tempfile
import unittest

from intake import Archive, Rejected, _espresso, _local_decoder
from common import read


class FinalBinding(unittest.TestCase):
    def test_mapped_original_and_release_are_independently_pinned(self):
        stream = _local_decoder("long_archive")
        policy = _local_decoder("final_binding")
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / "example"
            path.write_bytes(b"abc")
            blob = read(path)
            path.write_bytes(b"axc")
            with self.assertRaisesRegex(Rejected, "mapped original differs"), stream.mapped(blob):
                self.fail("changed middle bytes admitted")
            release = {"candidate":"a"*40,"status":"FINAL_CAPACITY_COMPONENT_ACCEPTED", "checkout_clean_at_seal": True,
                       "binary":{"sha256":"b"*64},"release_binary":{"sha256":"b"*64},"producer_recipe":{"path":str(path),"sha256":blob.sha256}}
            claims = {"producer_candidate":"a"*40,"producer_binary_sha256":"c"*64,"recipe":release["producer_recipe"]}
            with self.assertRaisesRegex(Rejected, "released binary"):
                policy.validate_release(claims,release,blob)
            claims["producer_binary_sha256"] = "b"*64
            claims["recipe"] = {"path":str(path),"sha256":"d"*64}
            with self.assertRaisesRegex(Rejected, "recipe differs"):
                policy.validate_release(claims,release,blob)

    def test_unapproved_input_fails_before_reading_external_paths(self):
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp)
            blob = directory / "evidence-bundle.json"
            blob.write_text("{}")
            final = _local_decoder("final_binding")
            with self.assertRaisesRegex(Rejected, "trusted input policy"):
                final.approved(Archive(directory), read(blob), "self-declared")
            with self.assertRaisesRegex(Rejected, "original FS05"):
                final.approved(Archive(directory), read(blob), "f"*64)

    def test_group_original_long_faults_in_same_tick(self):
        final = _local_decoder("final_binding")
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            original = Path(__file__).resolve().parents[3] / "scenarios/force-long-run/seed-20261128.jsonl"
            contents = original.read_bytes()
            (root/"schedule.jsonl").write_bytes(contents)
            schedule = {"path":"schedule.jsonl","sha256":sha256(contents).hexdigest()}
            raw = [json.loads(line) for line in contents.splitlines()]
            ticks = {}
            for pos, item in enumerate(raw[1:], 1):
                tick = item["tick_us"]
                if tick not in ticks:
                    ticks[tick] = {"batch":{"tick_us":tick,"batch_id":pos,"operations":[]}, "source_data_lines":[]}
                ticks[tick]["source_data_lines"].append(pos)
                ticks[tick]["batch"]["operations"] += [{"op":op,"mask":item["online_mask"],"region":item["region"]}
                                                         for op in ("reachability","participation")]
            plan = list(ticks.values())
            def prepare(rows):
                data=json.dumps(rows).encode()
                (root/"fault-plan.json").write_bytes(data)
                return {"path":"fault-plan.json","sha256":sha256(data).hexdigest()}
            scenario={"case_id":"long","schedule":{"format":"force-long-v1","file":schedule},"fault_batches":[]}
            outer={"references":{"schedule":{"declared":schedule,"archived":schedule}},"fault_batch_count":54}
            def verify(rows):
                return final.expected_faults(Archive(root),{},scenario,{"schedule":schedule,"fault_plan":prepare(rows)},outer)
            self.assertEqual(len(verify(plan)),54)
            group=next(row for row in plan if len(row["source_data_lines"])>1)
            group["batch"]["operations"].pop()
            with self.assertRaisesRegex(Rejected,"grouped schedule"):
                verify(plan)

    def test_q_order_is_numeric_across_filename_width(self):
        # The encoder prints q with a minimum, not maximum, of four digits.
        from common import Artifact
        source=b"M1/healthy/espresso/v1"
        def block(q):
            raw=(b"PELG\x01\x00" + struct.pack("<I",len(source)) + source +
                 struct.pack("<QQQBQI",q,q,q,1,q,0))
            return Artifact(Path(f"runtime/espresso/{q:04}.bin"),raw,sha256(raw).hexdigest())
        grouped={str(blob.path):blob for blob in (block(q) for q in range(10001))}
        ordered={name:grouped[name] for name in sorted(grouped)}
        self.assertEqual(_espresso(ordered)["records"][-1]["q"],10000)

    def test_long_trace_rejects_sequence_gap_and_selects_original_bytes(self):
        long = _local_decoder("long_archive")
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root/"raw.json").write_text("{}")
            ref={"path":"raw.json","sha256":sha256(b"{}").hexdigest()}
            def row(n):
                return {"seq":n,"event_id":n,"source_seq":n,"kind":"Poll","source":"s",
                        "recipient":"g","run_id":"fixture","outcome":"COMMITTED","produced_us":n,
                        "delivered_us":n,"raw_ref":ref}
            def check(numbers):
                lines=[(json.dumps(row(n))+"\n").encode() for n in numbers]
                (root/"trace.jsonl").write_bytes(b"".join(lines))
                tape=read(root/"trace.jsonl")
                def point(i):
                    return {"seq":numbers[i],"tick_us":numbers[i],"event_sha256":sha256(lines[i]).hexdigest()}
                manifest={"run_id":"fixture","start":point(0),"last":point(-1),"limits":{"max_events":5}}
                with long.mapped(tape) as mapped:
                    es,facts=long.trace(mapped,Archive(root),manifest,10,{"Poll"})
                    self.assertEqual([e["data"] for e in es.select("Poll")],[{},{}])
                    self.assertEqual(facts["kinds"]["Poll"],2)
            check([1,2])
            with self.assertRaisesRegex(Rejected,"sequence or time"):
                check([1,3])


if __name__ == "__main__":
    unittest.main()
