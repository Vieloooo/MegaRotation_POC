"""Focused contract and omission vectors for the independent checker."""

from copy import deepcopy
import json
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from jsonschema import Draft202012Validator

from archive import Archive, Event, HERE, NEXT_REGULAR_STOP, REPO, decode, digest, event_row, position, scenario_files
from authorization import request_slot
from check import check
from d_inputs import advance
from pair_evidence import verify_streams
from prefixes import projection
from regular_stop import capture_pc, chain_coordinates, terminal_slot, verify_stop
from replay import WIRE, g_cut_projection, pelg
from rules import GState, Results, motion, recovery_reason, target_height
from suite import Case, FREEZE_US, cross_progress, directed_t11, fourth_enter_coverage, frozen_g
from suite import long_coverage, long_schedule, recovered_enter_coverage, recovery_stop_case, terminal, wall_pair, window

SAMPLES = REPO / "poc/docs/resume-suite/rs01/interface-samples"


class CheckerTest(unittest.TestCase):
    def setUp(self):
        working = tempfile.TemporaryDirectory()
        self.addCleanup(working.cleanup)
        self.root = Path(working.name)
        shutil.copytree(SAMPLES, self.root, dirs_exist_ok=True)
        ref = self.ref("scenario.synthetic.json")
        self.run_id = decode((self.root / ref["path"]).read_bytes())["run_id"]
        self.rows = decode((self.root / "resume-order.synthetic.json").read_bytes())["events"]
        for row in self.rows:
            row["run_id"] = self.run_id
        self.manifest = {"schema_version": 1, "scenario": ref, "candidate_commit": None,
                         "binary_sha256": {}, "capture_argv": [], "layer": "independent_replay",
                         "termination": "complete"}

    def put(self, name, data):
        (self.root / name).write_bytes(data if isinstance(data, bytes) else json.dumps(data).encode())
        return self.ref(name)

    def ref(self, name):
        return {"path": name, "sha256": digest((self.root / name).read_bytes())}

    def add(self, kind, recipient, ref):
        row = deepcopy(self.rows[-1])
        seq = row["seq"] + 1
        row.update(seq=seq, kind=kind, recipient=recipient, raw_ref=ref, outcome="COMMITTED",
                   replay_position=None, l1_position=None, public_key_us=None,
                   outcome_ref=None, committed_ack_ref=None)
        row["delivery"].update(event_id=10_000 + seq, producer_seq=10_000 + seq)
        self.rows.append(row)
        return row

    def seal(self):
        events = b"".join(json.dumps(row).encode() + b"\n" for row in self.rows)
        self.manifest["events"] = self.put("events.jsonl", events)
        self.put("manifest.json", self.manifest)

    def report(self, scope):
        self.seal()
        report = check(self.root, scope, ["rs05-test"])
        Draft202012Validator(decode((HERE / "report.schema.json").read_bytes())).validate(report)
        return report

    def test_interface_and_cli(self):
        self.assertEqual(self.report("interface")["status"], "PASS")
        out = self.root / "report.json"
        process = subprocess.run([sys.executable, "-B", str(HERE / "check.py"), "--bundle",
                                  str(self.root), "--report", str(out), "--scope", "interface"],
                                 capture_output=True, text=True, check=False)
        self.assertEqual(process.returncode, 0, process.stderr)
        self.assertEqual(decode(out.read_bytes())["status"], "PASS")

    def test_same_block_cut_mismatch_is_first_difference(self):
        self.rows[0]["outcome_ref"] = self.ref("materials/order-cut-two.json")
        self.manifest["termination"] = "truncated"
        report = self.report("case")
        self.assertEqual(report["status"], "FAIL")
        self.assertEqual(report["first_difference"]["check_id"], "T10/G-cut")
        self.assertEqual(report["first_difference"]["at"]["position"]["index"], [33, 1, 1])

    def test_native_g_reset_binds_source_and_position(self):
        marker = {"block":32, "tx":0, "log":0}
        resume = {**marker, "log":1}
        raw_pos = "0001" + (74_000_000).to_bytes(8, "big").hex() + "01" + "".join(
            resume[k].to_bytes(8, "big").hex() for k in ("block", "tx", "log"))
        delivery = {"delivered_tick_us":74_001_000}
        cut = self.put("nested-cut.json", {"resume_position":resume, "cursor_set_position":marker,
                       "target_height":68, "target_anchor":{"anchor":{"block":{"height":68,"origin":32}},
                       "native_hash":[1]*32}, "evidence":{"cursor_set_rpc_log_index":0,"resume_rpc_log_index":1}})
        archive = Archive(self.root)
        cd = WIRE.domain_hash("PoC/Derivation/ResumeCutCheckpoint/v1", archive.ref(cut).raw)
        record = self.put("native-reset.json", {"reader":"gfr_a","position":raw_pos,"effects":[
            {"kind":"reset","cut_ref":cut,"cut_digest":cd,"resume_position":resume,"target_height":68}]})
        witness = {"source_reader":"d_a","cut_ref":cut,"produced":{"delivered_tick_us":65_500_000},
                   "delivered":{"delivered_tick_us":65_600_000},"verified":{"delivered_tick_us":65_700_000}}
        evidence = {"l1_position":resume,"target_height":68,"cut_digest":cd,"cut":witness,
                    "native_hash":[1]*32,"post_state_root":[2]*32,"applied":delivery}
        event = Event({"recipient":"gfr_a","delivery":delivery,"l1_position":resume}, {}, archive.ref(record),
                      outcome=archive.ref(self.put("nested-witness.json", evidence)), position=position(raw_pos))
        projection, _ = g_cut_projection(archive, event)
        self.assertEqual((projection["target_height"], projection["actual_origin"]), (68, 32))
        witness["source_reader"] = "d_b"
        event.outcome = archive.ref(self.put("wrong-witness.json", evidence))
        with self.assertRaisesRegex(ValueError, "named G apply and cut identity"):
            g_cut_projection(archive, event)

    def test_recovery_timely_four_final_does_not_cover_stagger(self):
        facts = Results()
        for h in range(69, 80):
            row = {"native_hash":f"h{h}","post_state_root":f"s{h}","metadata":[h,(h+10)*1_000_000,33],
                   "kept":["transfer"],"cause":["batch",[40,0,0]],"tick_us":(h+10)*1_000_000,
                   "cid":"first" if h<79 else "regular","session":[1,int(h==79)],"physical_hash":f"p{h}"}
            for role in ("gfr_a","gfr_b"):
                facts.g_verified[role,h] = row
        for role in ("d_a","d_b"):
            facts.d_frontiers[role] = SimpleNamespace(by_height={h:facts.g_verified["gfr_a",h] for h in range(69,80)})
        case = Case(facts, {"case_id":"E2"})
        for pid in range(10, 15):
            facts.native_enter["first"][pid] = {"tick_us":74_001_500,"seq":pid,"native_config_hash":"config",
                                                "genesis_digest":"genesis","epoch":1}
        facts.native_finals["first","p69"] = {
            "seq":100,"tick_us":79_070_000,"source":{"artifact":"h69","record":"whole file"},
            "signers":[{"pid":pid,"sign_seq":pid+50} for pid in range(10,14)],
        }
        resume = SimpleNamespace(target=68, act_us=74_000_000, position=(32,0,1))
        window(case, 69, 79, resume)
        recovered_enter_coverage(case, resume)
        self.assertEqual([g["check_id"] for g in facts.gaps], ["case/R2-enter-stagger"])
        self.assertIn("case/R2-fourth-enter", facts.passed)
        self.assertIn("case/R2-final-after-enter", facts.passed)
        self.assertIn("case/regular", facts.passed)
        self.assertFalse(facts.differences)
        facts.gaps.clear()
        for pid,row in facts.native_enter["first"].items():
            row["tick_us"] += (pid-10)*3_000
        recovered_enter_coverage(case, resume)
        self.assertFalse(facts.gaps or facts.differences)
        self.assertEqual(facts.recovery_enter["native_active_counts"][-3:],
                         [(74_007_500,3),(74_010_500,4),(74_013_500,5)])

    def regular_inputs(self):
        archive = Archive(self.root)
        facts, events = Results(), []
        resume = SimpleNamespace(target=68,position=(32,0,1),act_us=74_000_000)
        expected_anchor = "a1"*32
        first, regular = "11"*32, "22"*32
        for index, reader in enumerate(("gfr_a","gfr_b")):
            base = (index+1)*100
            at = (74_000_000,"resume",resume.position)
            for offset,kind,anchor,cid,r,h,tick in (
                    (1,"Resume",expected_anchor,first,0,69,74_001_000),
                    (2,"Handoff","78"*32,regular,1,79,88_041_000)):
                descriptor = {"cid":cid,"anchor":{"block":{"block_id":anchor}},
                              "plan":{"cause":kind,"session":{"beta":1,"r":r},"window":{"h_min":h,"h_max":h+9}}}
                raw = self.put(f"{reader}-{kind}.json",{"events":[{"body":{"SessionAssigned":{"descriptor":descriptor}}}]})
                e = Event({"seq":base+offset,"delivery":{"delivered_tick_us":tick+index*5_000}},
                          {"artifact":"events.jsonl","record":f"line {base+offset}"},archive.ref(raw))
                events.append(e)
                if r == 0:
                    facts.g_history[reader].append(GState(base+offset,e.tick,[],None,None,at,1,e.location))
            for height in range(69,80):
                facts.g_verified[reader,height] = {"state_observed":True,"native_hash":f"h{height}",
                   "post_state_root":f"root{height}","metadata":[height,(10+height)*1_000_000,32],"kept":[],
                   "physical":True,"physical_hash":f"{height}"*32,"physical_parent":f"{height-1}"*32,
                   "cid":first if height<79 else regular,"session":(1,int(height==79))}
            for height,offset,tick in ((78,2,88_041_000),(79,3,89_074_000)):
                facts.g_history[reader].append(GState(base+offset,tick+index*5_000,[],None,
                    facts.g_verified[reader,height],(tick,"espresso",(height,)),1,
                    {"artifact":"events.jsonl","record":f"line {base+offset}"}))
        for index,reader in enumerate(("d_a","d_b")):
            facts.d_cuts[reader,resume.position] = (0,{"derived_anchor_id":expected_anchor},resume)
            by_height = {h:{**facts.g_verified["gfr_a",h],"cause":("batch",(45,0,0))}
                         for h in range(69,80)}
            facts.d_history[reader].append(SimpleNamespace(event_seq=301+index,tick_us=91_500_000+index*10_000,
                by_height=by_height,source={"artifact":f"{reader}.json","record":"whole file"}))
        return archive, events, resume, facts

    def test_regular_stop_reads_both_dual_routes_and_finds_wrong_parent(self):
        _, events, resume, facts = self.regular_inputs()
        case = Case(facts,{})
        rows = chain_coordinates(events,facts,resume,case)
        self.assertFalse(facts.differences or facts.gaps)
        self.assertEqual(max(rows.values(),key=lambda r:r["seq"])["tick_us"],91_510_000)
        facts.g_verified["gfr_b",79]["physical_parent"] = "bad"
        chain_coordinates(events,facts,resume,case)
        self.assertEqual(facts.differences[0]["check_id"],"stop/gfr_b/regular")
        facts.d_history["d_b"].clear()
        with self.assertRaisesRegex(FileNotFoundError,"d_b independently executed"):
            chain_coordinates(events,facts,resume,case)

    def test_delayed_fourth_checks_ordinary_on_actual_first_physical(self):
        for padding in (False,True):
            with self.subTest(padding=padding):
                _,_,resume,facts = self.regular_inputs()
                for reader in ("gfr_a","gfr_b"):
                    for h in range(69,80):
                        facts.g_verified[reader,h].update(tick_us=(10+h)*1_000_000+1_000,
                            physical=h!=69 or not padding,kept=[] if h==69 else ["ordinary"])
                for reader in ("d_a","d_b"):
                    facts.d_frontiers[reader] = SimpleNamespace(by_height={h:{**facts.g_verified["gfr_a",h],
                        "cause":("batch",(41,0,0))} for h in range(69,80)})
                window(Case(facts,{"case_id":"E2-fourth-enter"}),69,79,resume)
                self.assertFalse(facts.gaps)
                if padding:
                    self.assertFalse(facts.differences)
                    self.assertIn("case/first-ordinary",facts.passed)
                else:
                    self.assertEqual([row["check_id"] for row in facts.differences],["case/first-ordinary"])

    def test_delayed_fourth_binds_first_final_to_actual_four_member_history(self):
        archive,events,resume,facts = self.regular_inputs()
        facts.g_verified["gfr_a",69]["physical"] = False
        first = facts.g_verified["gfr_a",70]
        first.update(region=2,position=(80_936_500,"espresso",(241,)))
        facts.releases["tx"] = {"tick_us":63_530_000}
        resume.tx_hash = "tx"
        for pid,tick in enumerate((74_002_500,74_005_500,74_008_500,79_400_500),10):
            facts.native_enter[first["cid"]][pid] = {"seq":300+pid,"tick_us":tick,"epoch":1,
                                                      "genesis_digest":"genesis","native_config_hash":"config"}
        facts.native_finals[first["cid"],first["physical_hash"]] = {
            "seq":500,"tick_us":80_931_500,"source":{"artifact":"h70","record":"whole file"},
            "signers":[{"pid":pid,"sign_seq":400+pid} for pid in range(10,14)],
        }
        case = Case(facts,{})
        scenario = {"profile":self.put("late-profile.json",{"expire_us":12_000_000})}
        with patch("late_fourth.proposal_slot",return_value={"cid":first["cid"],"local_time_us":80_909_000}):
            fourth_enter_coverage(case,resume,{3:63_541_000,4:79_400_000},archive,events,scenario)
            self.assertFalse(facts.differences or facts.gaps)
            self.assertEqual(facts.recovery_enter["first_slot_padding_heights"],[69])
            facts.native_finals[first["cid"],"earlier"] = {"seq":312}
            fourth_enter_coverage(case,resume,{3:63_541_000,4:79_400_000},archive,events,scenario)
            self.assertEqual([d["check_id"] for d in facts.differences],["case/fourth-enter-quorum"])

    def test_regular_stop_does_not_trust_reported_last_tick_or_hub_flag(self):
        archive, events, resume, facts = self.regular_inputs()
        events = [Event({"seq":i,"kind":"g_commit","recipient":name,"outcome":"COMMITTED",
                 "delivery":{"delivered_tick_us":91_510_000},"public_key_us":91_500_000,
                 "replay_position":None,"l1_position":None}, {"artifact":"events.jsonl","record":f"line {i}"},
                 position=(91_500_000,"espresso",(20,))) for i,name in ((1,"gfr_a"),(2,"gfr_b"))]
        capture_positions = {role:{"key_us":91_500_000,"kind":"Espresso","index":{"Espresso":20}}
                             for role in ("gfr_a","gfr_b")}
        declared = {"seq":2,"tick_us":91_510_000,"reader":"gfr_b","public_key_us":91_500_000,
                    "replay_position":None,"l1_position":None}
        manifest = {"positions":capture_positions,"last_committed_event":declared,"last_tick_us":91_510_000,
                    "termination":"complete",
                    "event_count":2,"limits":{"max_events":1_000_000},"stop_reason":"hub_says_complete"}
        scenario = {"case_id":"E2","end":{"hard_end_us":160_000_000,"stop":NEXT_REGULAR_STOP,"freeze":{"kind":"none"}}}
        profile = {"limits":{"max_events":1_000_000}}
        facts.d_frontiers["d_a"] = SimpleNamespace(resumes=[resume])
        with (
                patch("regular_stop.chain_coordinates",return_value={"d_b":{"seq":2,"tick_us":91_510_000}}),
                patch("regular_stop.terminal_slot",return_value={"seq":2,"tick_us":91_510_000}),
        ):
            verify_stop(archive,manifest,scenario,profile,events,Case(facts,manifest))
            self.assertFalse(facts.differences or facts.gaps)
            manifest["last_tick_us"] -= 10_000
            verify_stop(archive,manifest,scenario,profile,events,Case(facts,manifest))
            self.assertEqual(facts.differences[0]["check_id"],"stop/last-committed")
            facts.differences.clear()
            manifest.update(last_tick_us=160_000_000,event_count=3,positions=None,termination="truncated")
            events.append(Event({"seq":3,"outcome":"WAIT","recipient":"gfr_a"},
                                {"artifact":"events.jsonl","record":"line 3"}))
            verify_stop(archive,manifest,scenario,profile,events,Case(facts,manifest))
        self.assertFalse(facts.differences)
        self.assertEqual({g["check_id"] for g in facts.gaps},{"stop/clock-and-commit","stop/final-public-cursors"})
        self.assertEqual(capture_pc({"key_us":24,"kind":"SessionEnd","index":{"Session":{"beta":0,"r":0}}}),
                         (24,"session_end",(0,0)))
        with self.assertRaisesRegex(ValueError,"cursor variant"):
            capture_pc({"key_us":24,"kind":"Espresso","index":{"Height":9}})
        self.assertTrue(recovery_stop_case(scenario))
        for name in ("E1","DA-reader-wait","E2-quorum-after-expire","resume-long-v2"):
            self.assertFalse(recovery_stop_case({**scenario,"case_id":name}))
        input_ = decode(archive.ref(self.manifest["scenario"]).raw)
        input_["end"]["stop"] = NEXT_REGULAR_STOP
        self.assertEqual(scenario_files(archive,self.put("early-stop.json",input_))[0]["end"]["stop"],NEXT_REGULAR_STOP)

    def test_regular_stop_terminal_slot_needs_each_original_signer(self):
        archive, _, resume, facts = self.regular_inputs()
        cfg, tx, block_hash = "aa"*32,"0x"+"bb"*32,"0x"+"cc"*32
        resume.tx_hash, resume.block_hash = tx, block_hash
        actual_pos = {"block":32,"tx":0,"log":1}
        applied = {"key_us":74_000_000,"kind":"Resume","index":{"L1":actual_pos}}
        observations, events = [], []
        for member in range(3):
            birth = {"run_id":self.run_id,"source":"live-signer","recipient":f"signer-{member}",
                     "event_id":100+member,"seq":51+member,"source_seq":100+member,
                     "produced_us":90_000_000,"delivered_us":90_000_000}
            source = self.put(f"live-{member}.json",{"kind":"live_signer_observation","reader":f"signer{member}",
                     "trace_seq":51+member,"input_receipts":[],
                     "delivery":{"event_id":100+member,"producer_seq":100+member,
                                 "produced_tick_us":90_000_000,"delivered_tick_us":90_000_000}})
            obs = {"signer_id":member,"delivered_event":{**birth,"raw_ref":source}}
            observations.append({"observation":obs})
            ref = self.put(f"decision-{member}.json",{"decision":{"observation":obs}})
            events.append(Event({"seq":member+1,"kind":"governance_evidence","run_id":self.run_id,
                                  "outcome":"COMMITTED","delivery":{"delivered_tick_us":90_000_000}},
                                {"artifact":"events","record":str(member)},archive.ref(ref)))
        checkpoint = {"binding":{"run_id":self.run_id,"config_hash":cfg},"state":{
            "last_tick":90_000_000,"applied_floor":applied,"signers":observations,"outbox":None,
            "sign_at":[None]*3,"sign_refs":[None]*3,"send_at":None,"eligible_at":None,
            "requests":{"active":None,"history":{"1":{
                "payload":{"request_id":1,"control_seq":1,"target_height":68},
                "stage":{"APPLIED":applied},"released":True,"prepared":{"hash":tx,"nonce":2},
                "finalized":{"hash":tx,"block_hash":block_hash,"block":32,"tx":0,"control":actual_pos,
                             "timestamp_s":64,"succeeded":True}}}}}}
        ref = self.put("terminal-slot.json",checkpoint)
        events.append(Event({"seq":4,"kind":"governance_frontier","run_id":self.run_id,"outcome":"COMMITTED",
                             "delivery":{"delivered_tick_us":91_510_000}},{"artifact":"events","record":"line 4"},
                            archive.ref(ref)))
        facts.releases[tx] = {"verified":True}
        case = Case(facts,{})
        with patch("regular_stop.slot_release_binding"), patch("regular_stop.terminal_clock",return_value=None):
            slot = terminal_slot(archive,events,{"config_ref":cfg},resume,case)
            self.assertFalse(facts.gaps or facts.differences)
            self.assertEqual(set(slot["signers"]),{"signer0","signer1","signer2"})
            terminal_slot(archive,[events[0],events[1],events[3]],{"config_ref":cfg},resume,case)
            old = observations[2]["observation"]["delivered_event"]
            new_source = self.put("new-signer2.json",{"kind":"live_signer_observation","reader":"signer2",
                     "trace_seq":54,"input_receipts":[],
                     "delivery":{"event_id":105,"producer_seq":105,
                                 "produced_tick_us":91_000_000,"delivered_tick_us":91_000_000}})
            newer = {"signer_id":2,"delivered_event":{**old,"seq":54,"source_seq":105,"event_id":105,
                     "produced_us":91_000_000,"delivered_us":91_000_000,"raw_ref":new_source}}
            new_ref = self.put("new-terminal-decision.json",{"decision":{"observation":newer}})
            event = Event({"seq":4,"kind":"governance_evidence","outcome":"COMMITTED","run_id":self.run_id,
                           "delivery":{"delivered_tick_us":91_000_000}},
                          {"artifact":"events","record":"line 4"},archive.ref(new_ref))
            events[-1].row["seq"] = 5
            terminal_slot(archive,[*events[:3],event,events[-1]],{"config_ref":cfg},resume,case)
            self.assertEqual(facts.differences[-1]["check_id"],"stop/signer2/terminal")
            checkpoint["state"]["sign_at"] = []
            events[-1].raw = archive.ref(self.put("short-terminal-slot.json",checkpoint))
            with self.assertRaisesRegex(ValueError,"three durable signer slots"):
                terminal_slot(archive,events,{"config_ref":cfg},resume,case)
        self.assertEqual(facts.gaps[-1]["check_id"],"stop/signer2/terminal")

    def test_pair_projections_reject_equal_but_unbound_stream(self):
        original = self.put("source.bin",b"source")
        sequence = [
            ("native_grant","hub","worker-1"),("native_ack","worker-1","hub"),
            ("control_release","committee","anvil"),("batch_release","batcher","anvil"),
            ("g_append","gfr","gfr_a"),("d_snapshot","derivation","d_a"),("d_snapshot","derivation","d_b"),
        ]
        events = [{"seq":i,"kind":kind,"producer":producer,"recipient":recipient,"outcome":"COMMITTED",
                   "raw_ref":original,"committed_ack_ref":None,"outcome_ref":None}
                  for i,(kind,producer,recipient) in enumerate(sequence,1)]
        event_ref = self.put("pair-events.jsonl",b"".join(json.dumps(row).encode()+b"\n" for row in events))
        normalized = [{**row,"raw_ref":original["sha256"]} for row in events]
        frames = b"".join(struct.pack(">BII",direction,1,6)+b"source" for direction in (0,1))
        result = {"frames":self.put("test-tape.bin",frames)}
        for name,records in (("controls",normalized[2:3]),("batches",normalized[3:4]),
                             ("g_rows",normalized[4:5]),("d_rows",normalized[5:])):
            result[name] = self.put(f"{name}-projected.jsonl",b"".join(json.dumps(r).encode()+b"\n" for r in records))
        fault = {"operations_ref":original,"hit_ref":None,"before_after_ref":None}
        fault_ref = self.put("fault-source.jsonl",json.dumps(fault).encode()+b"\n")
        result["fault_receipts"] = self.put("fault-pair.jsonl",
            json.dumps({**fault,"operations_ref":original["sha256"]}).encode()+b"\n")
        manifest = {"events":event_ref,"fault_receipts":fault_ref,"pair_streams":result}
        archive, facts = Archive(self.root), Results()
        verify_streams(archive,manifest,Case(facts,manifest),"baseline")
        self.assertEqual(len(facts.passed),6)
        self.assertFalse(facts.differences or facts.gaps)
        optional = {**manifest,"case_id":"P1","pair_streams":{"batches":result["batches"]}}
        partial = Results()
        wall_pair(archive,optional,Case(partial,optional))
        self.assertEqual(partial.passed,{"pair/baseline/batches-original"})
        self.assertFalse(partial.differences or partial.gaps)
        result["batches"] = self.put("bad-but-repeatable.jsonl",b'{"verdict":"PASS"}\n')
        verify_streams(archive,manifest,Case(facts,manifest),"baseline")
        self.assertEqual(facts.differences[0]["check_id"],"pair/baseline/batches-original")
        self.assertEqual(facts.differences[0]["evidence"][0]["record"],"line 4")

    def test_named_pair_streams_are_only_required_for_pair_cases(self):
        archive = Archive(self.root)
        for case_id in ("P1","B1","E2","resume-long-v2"):
            manifest = {"case_id":case_id,"events":{"path":"original-events.jsonl"}}
            with patch("suite.verify_streams") as verify:
                wall_pair(archive,manifest,Case(Results(),manifest))
            self.assertEqual(verify.called,case_id in {"E2","resume-long-v2"})

    def test_missing_ack_and_does_not_credit_truncated_case(self):
        self.add("regional_result", "publisher", self.put("region.bin", b"H3RS"))
        self.rows = self.rows[-1:]
        self.manifest.update(termination="truncated", last_tick_us=100_000_000)
        report = self.report("case")
        self.assertEqual(report["status"], "INCONCLUSIVE")
        self.assertEqual(report["reason"], "truncated")
        self.assertEqual(report["first_gap"]["check_id"], "Final/ack")

    def test_publisher_path_is_reader_local(self):
        approvals = [{"reader": r, "digest": "same", "sample_seq": 1, "local_us": 76_001_000}
                     for r in ("signer0", "signer1")]
        self.add("publisher_path", "signer0", self.put("publisher.json", {
            "reader": "signer0", "region": 2, "ready": True,
        }))
        self.add("governance_release", "hub", self.put("release.json", {
            "region": 2, "digest": "same", "approvals": approvals,
        }))
        report = self.report("case")
        self.assertEqual(report["status"], "INCONCLUSIVE")
        self.assertTrue(any(row == {"check_id": "P1/publisher-path", "status": "INCONCLUSIVE"}
                            for row in report["coverage"]))
        self.rows[-2]["recipient"] = "signer1"
        report = self.report("case")
        self.assertEqual(report["first_difference"]["check_id"], "P1/reader")

    def test_reject_g_source_as_d_and_prefix_only_case(self):
        self.assertEqual(self.report("case")["status"], "INCONCLUSIVE")
        ref = self.put("regional.json", {"cid": "fixture", "height": 69})
        self.add("g_commit", "gfr_a", ref)
        self.add("d_l1_prefix", "d_b", ref)
        report = self.report("case")
        self.assertEqual(report["first_difference"]["check_id"], "D/source")

    def test_motion_and_reason_boundaries(self):
        observations = [(q * 100_000, q, q * 100_000, q * 100_000, 0) for q in range(3)]
        self.assertTrue(motion(observations, 1_200_000, 0))
        self.assertFalse(motion(observations, 1_200_001, 0))
        self.assertFalse(motion([*observations[:2], observations[1]], 200_000, 0))
        self.assertFalse(motion([*observations, (300_000, 3, 200_000, 300_000, 0)], 300_000, 0))
        self.assertIsNone(recovery_reason(["h0"], ["h0", "h1"], None))
        self.assertEqual(recovery_reason(["h0"], ["h0", "h1"], 0), ("HALTED_D_ADVANCED", 0))
        self.assertEqual(recovery_reason(["h0", "a"], ["h0", "b"], 0), ("HASH_DIVERGENCE", 1))
        self.assertEqual(target_height(64_000_000, 66_000_000, 5, 500_000), 68)
        self.assertIsNone(target_height(64_000_000, 66_000_000, 68, 500_000))

    def test_pelg_finalized_heartbeat(self):
        def little(n, size=8):
            return n.to_bytes(size, "little")
        raw = b"PELG\x01\x00" + little(1, 4) + b"E" + little(1) + little(24_000_000)
        raw += little(24_000_000) + b"\x01" + little(24_001_000) + little(0, 4)
        self.assertEqual(pelg(raw, "heartbeat")["key_us"], 24_000_000)
        with self.assertRaises(ValueError):
            pelg(raw + b"\0", "trailing byte")

    def test_case_gates_can_pass_and_require_dual_execution(self):
        results = Results()
        results.l1_finalized = {7: 15_500_000}
        results.release_frontier = 16_000_000
        results.signing_frontier = 16_000_000
        row = {"native_hash": "abc", "post_state_root": "def", "metadata": [2, 12_000_000, 4],
               "kept": ["transfer"], "tick_us": 13_021_000}
        for reader in ("d_a", "d_b"):
            results.d_frontiers[reader] = SimpleNamespace(
                block=7, by_height={2: row}, resumes=[], controls=[], source={"artifact": "D", "record": "h2"})
        for reader in ("gfr_a", "gfr_b"):
            results.g_verified[reader, 2] = row
        scenario = {"case_id": "E1", "end": {"hard_end_us": 16_000_000}}
        case = Case(results, {"termination": "complete", "last_tick_us": 16_000_000})
        terminal(case, scenario)
        self.assertFalse(results.gaps or results.differences)
        self.assertIn("case/independent-window", results.passed)
        del results.d_frontiers["d_b"]
        terminal(case, scenario)
        self.assertEqual(results.gaps[-1]["check_id"], "D/d_b/frontier")

    def test_unopened_in_block_da_preserves_earlier_cut(self):
        cut1, cut2 = SimpleNamespace(target=3, position=(9, 0, 1)), SimpleNamespace(target=5, position=(9, 2, 1))
        cuts, falls = [], []
        model = SimpleNamespace(complete=-1, meta=[0], at_end={},
                                override=lambda r: cuts.append(r.position), fallback=lambda: falls.append(model.complete))
        _, resumes, pending = advance(model, 9, [
            ((9, 0, 0), cut1), ((9, 1, 0), "0xunopened"), ((9, 2, 0), cut2)])
        self.assertEqual(resumes, [cut1])
        self.assertEqual(pending, ((9, 1, 0), "0xunopened"))
        self.assertEqual(cuts, [(9, 0, 1)])
        self.assertEqual(falls[-1], 8)

    def test_reader_prefix_projection_is_exact_and_local(self):
        root = self.put("root.json", dict(reader="signer0", previous=None,
                        genesis={"anchor": {"block": {"height": 0}}, "native_hash": [1]*32}, rows=[]))
        item = {"native_block": {"parent": [1]*32, "metadata": {"height": 1}}, "native_hash": [2]*32}
        tip = self.put("tip.json", dict(reader="signer0", previous=root, genesis=None, rows=[item]))
        projected = self.put("projection.json", dict(source_ref=tip, genesis_height=0, hashes=[[1]*32, [2]*32]))
        archive = Archive(self.root)
        self.assertEqual(projection(archive, tip, projected, "signer0"), [item])
        with self.assertRaises(ValueError):
            projection(archive, tip, projected, "signer1")
        with self.assertRaises(ValueError):
            projection(archive, projected, None, "signer0")
        (self.root / "root.json").unlink()
        with self.assertRaises(FileNotFoundError):
            projection(archive, tip, None, "signer0")

    def test_original_n64_schedule(self):
        scenario = decode((REPO / "poc/scenarios/resume-suite/cases/resume-long-v2.json").read_bytes())
        results = Results()
        long_schedule(scenario, Case(results, {}))
        self.assertEqual(results.passed, {"long/schedule"})
        self.assertFalse(results.differences)

    def test_force_and_resume_share_one_persisted_slot(self):
        run, cfg = "01" * 32, "02" * 32
        force = {"payload": {"request_id": 1, "control_seq": 1, "target_beta": 0},
                 "stage": "PROPOSED", "released": False}
        resume = {"payload": {"request_id": 2, "control_seq": 2, "target_height": 68},
                  "stage": "PROPOSED", "released": False}
        state = {"last_tick": 8, "requests": {"active": 1, "history": {"1": force}}, "outbox": None}
        checkpoint = {"binding": {"run_id": run, "config_hash": cfg}, "state": state}
        history, releases = request_slot(checkpoint, run, cfg, 8)
        self.assertEqual(releases, {})
        changed = deepcopy(checkpoint)
        changed["state"]["requests"]["history"]["2"] = resume
        with self.assertRaises(ValueError):
            request_slot(changed, run, cfg, 8, history)
        changed["state"]["requests"]["history"]["1"]["stage"] = {"ABANDONED": "EXPIRED"}
        changed["state"]["requests"]["active"] = 2
        request_slot(changed, run, cfg, 8, history)

    def e1_signature_capture(self, signer_count, signatures):
        scenario = decode((self.root / self.manifest["scenario"]["path"]).read_bytes())
        scenario["case_id"] = "E1"
        scenario["end"]["hard_end_us"] = 16_000_000
        self.manifest["last_tick_us"] = 16_000_000
        self.manifest["scenario"] = self.put("e1.signature.json", scenario)
        profile = decode((self.root / scenario["profile"]["path"]).read_bytes())
        self.rows = self.rows[:1]
        self.rows[0].update(kind="setup", replay_position=None, l1_position=None, public_key_us=None, outcome_ref=None)
        self.rows[0]["delivery"].update(produced_tick_us=0, delivered_tick_us=0)
        signers = []
        for signer in range(signer_count):
            raw = self.put(f"signer{signer}.json", {"input": signer})
            row = self.add("signer_observation", f"signer{signer}", raw)
            row["delivery"].update(produced_tick_us=15_000_000, delivered_tick_us=15_000_000)
            signers.append({"observation": {"signer_id": signer, "delivered_event": {
                "run_id": self.run_id, "recipient": f"signer-{signer}", "raw_ref": raw,
                "event_id": row["delivery"]["event_id"], "delivered_us": 15_000_000,
            }}})
        signers += [{"observation": None}] * (3 - signer_count)
        history = {}
        if signatures:
            history["1"] = {"payload": {"request_id": 1, "control_seq": 1, "target_height": 68},
                            "stage": {"ABANDONED": "SEND_GUARD_LOST"}, "released": False,
                            "digest": [1]*32, "signatures": {
                                str(signer): {"signer": signer, "address": [signer]*20,
                                              "digest": [1]*32, "bytes": [2]*65}
                                for signer in range(signatures)}}
        raw = self.put("governance.json", {
            "binding": {"run_id": self.run_id, "config_hash": profile["config_ref"]},
            "state": {"last_tick": 16_000_000, "requests": {"active": None, "history": history},
                      "signers": signers, "outbox": None, "sign_refs": [None, None, None]},
        })
        end = self.add("governance_frontier", "hub", raw)
        end["delivery"].update(produced_tick_us=16_000_000, delivered_tick_us=16_000_000)

    def test_e1_durable_unreleased_signatures_fail(self):
        for signatures in (1, 2):
            with self.subTest(signatures=signatures):
                self.e1_signature_capture(3, signatures)
                report = self.report("case")
                self.assertEqual(report["status"], "FAIL")
                first = report["first_difference"]
                self.assertEqual(first["check_id"], "case/zero-signatures")
                self.assertEqual(first["actual"]["request_id"], 1)
                self.assertEqual(first["at"]["hub_tick_us"], 16_000_000)

    def test_e1_empty_history_needs_all_three_original_observations(self):
        for signers, expected in ((2, "INCONCLUSIVE"), (3, "PASS")):
            with self.subTest(signers=signers):
                self.e1_signature_capture(signers, 0)
                coverage = {row["check_id"]: row["status"] for row in self.report("case")["coverage"]}
                self.assertEqual(coverage["case/zero-signatures"], expected)

    def e1_named_signature_capture(self, *, drop_member=False, due_at_end=False, wait_at_end=False):
        self.e1_signature_capture(3, 0)
        end = self.rows[-1]
        durable = decode((self.root / end["raw_ref"]["path"]).read_bytes())
        state = durable["state"]
        state["last_tick"] = 15_000_000
        state["requests"].update(last_request_id=0, last_control_seq=0)
        state["sign_at"] = [None, None, end["delivery"]["delivered_tick_us"] if due_at_end else None]
        for member, row in enumerate(self.rows[1:-1]):
            reader = f"signer{member}"
            delivery = {**row["delivery"], "event_id": 20_000 + member, "producer_seq": 20_000 + member}
            raw = self.put(f"live-{reader}.json", {"kind":"live_signer_observation", "reader":reader,
                           "trace_seq":100+member, "delivery":delivery, "input_receipts":[]})
            observation = state["signers"][member]["observation"]
            terminal_outcome = "WAIT" if wait_at_end and member == 2 else "COMMITTED"
            observation["delivered_event"].update(source="live-signer", kind="SignerObservation", outcome=terminal_outcome,
                                                 raw_ref=raw, seq=100+member, event_id=20_000+member,
                                                 source_seq=20_000+member, produced_us=15_000_000)
            evidence = self.put(f"decision-{reader}.json", {"kind":"signer_decision",
                                "decision":{"observation":observation}})
            row.update(producer="committee", recipient="hub", kind="governance_evidence", raw_ref=evidence)
        (self.root / "rs04-governance").mkdir(exist_ok=True)
        end["raw_ref"] = self.put("rs04-governance/checkpoint.json", durable)
        if drop_member:
            del self.rows[-2]

    def test_e1_live_signer_decisions_close_the_durable_frontier(self):
        for gaps in ({}, {"drop_member":True}, {"due_at_end":True}, {"wait_at_end":True}):
            with self.subTest(**gaps):
                self.e1_named_signature_capture(**gaps)
                coverage = {row["check_id"]:row["status"] for row in self.report("case")["coverage"]}
                self.assertEqual(coverage["case/zero-signatures"], "INCONCLUSIVE" if gaps else "PASS")

    def frozen_sample(self, mutation=None):
        def pc(key, q):
            return (b"\x00\x01" + key.to_bytes(8, "big") + b"\x04" + q.to_bytes(8, "big")).hex()
        first, last = pc(FREEZE_US-1_000, 11), pc(FREEZE_US-500, 12)
        template = self.ref("scenario.synthetic.json")
        projections = []
        for kind, key in (("g_append", first), ("g_commit", last)):
            row = self.add(kind, "gfr_a", template)
            row.update(replay_position=key, public_key_us=position(key)[0])
            row["delivery"].update(produced_tick_us=FREEZE_US, delivered_tick_us=FREEZE_US)
            projections.append(row)
        hashes = ["01"*32, "02"*32]
        mark = {"tick_us": FREEZE_US, "branch": 1, "height": 1, "native_hash": hashes[-1],
                "replay_position": last, "g_event_seq": projections[-1]["seq"]}
        if mutation:
            mutation(mark)
        ref = self.put("frozen.json", mark)
        marker = self.add("g_freeze", "gfr_a", ref)
        marker["delivery"].update(produced_tick_us=FREEZE_US, delivered_tick_us=FREEZE_US)
        raw_archive = Archive(self.root)
        events = []
        results = Results()
        for row in (*projections, marker):
            event = event_row(row, self.run_id, {"artifact": "events", "record": f"line {row['seq']}"})
            event.raw = raw_archive.ref(row["raw_ref"])
            events.append(event)
        for index, e in enumerate(events[:2]):
            results.g_history["gfr_a"].append(GState(
                e.row["seq"], e.tick, hashes, None, {} if index == 0 else None, e.position, 1, e.location))
        manifest = {"frozen_prefix": ref}
        frozen = frozen_g(raw_archive, manifest, Case(results, manifest), events)
        return results, frozen

    def test_freeze_uses_last_lifecycle_commit_and_requires_position(self):
        results, frozen = self.frozen_sample()
        self.assertIsNotNone(frozen)
        self.assertEqual(frozen.position[2], (12,))
        self.assertFalse(results.gaps or results.differences)
        results, frozen = self.frozen_sample(lambda mark: mark.pop("replay_position"))
        self.assertIsNone(frozen)
        self.assertEqual(results.gaps[0]["check_id"], "long/frozen-pc")

    def test_freeze_wrong_branch_with_correct_hash_is_contradiction(self):
        results, frozen = self.frozen_sample(lambda mark: mark.update(branch=0))
        self.assertIsNone(frozen)
        self.assertEqual(results.differences[0]["check_id"], "long/frozen-pc")

    def test_short_stop_counts_control_after_actual_restore_to_next_round(self):
        scenario = decode((REPO / "poc/scenarios/resume-suite/cases/resume-long-v2.json").read_bytes())
        hits = {batch["id"]: batch["trigger"]["tick_us"] for batch in scenario["fault_batches"]}
        results = Results()
        results.release_frontier = FREEZE_US
        results.l1_finalized = {1: 1}
        results.d_frontiers["d_a"] = SimpleNamespace(block=1, controls=[], batches=[], resumes=[])
        after = hits[6]+400_000
        results.g_history["gfr_a"].append(GState(1, after, ["01"*32], None, {"metadata": [0]},
                                                    (after, "espresso", (2,)), 0,
                                                    {"artifact": "G", "record": "post restore"}))
        public = {str(q): {"q": q, "source": "E", "key_us": key, "finalized_us": key+1000, "live": True}
                  for q, key in [(1, hits[5]-5_000), (2, after-2_000)]}
        results.control_releases["late"] = {"tick_us": after}
        long_coverage(Case(results, {}), hits, [], public)
        self.assertFalse(results.long_rounds[2]["zero_control_short"])
        self.assertEqual(results.long_rounds[2]["releases"], ["late"])
        self.assertTrue(results.long_rounds[3]["intermittent_complete"])
        del hits[10]
        results.control_releases.clear()
        long_coverage(Case(results, {}), hits, [], public)
        self.assertTrue(results.long_rounds[2]["zero_control_short"])
        self.assertEqual(results.long_rounds[3]["status"], "fault-or-observation-boundary-unavailable")

    def test_cross_round_needs_restored_paths_and_can_progress_without_reason(self):
        results = Results()
        start, restored, stop = 1000, 2000, 3000
        results.d_frontiers["d_a"] = SimpleNamespace(resumes=[])
        self.assertEqual(cross_progress(results, start, stop, None, None, restored, ["unrelated"], [], True, []),
                         "original-restoration-or-control-prefix-missing")
        events = []
        for i, who in enumerate(("signer0", "signer1")):
            seq = 2*i+1
            source = {"artifact": "journal", "record": who}
            results.g_history[who].append(GState(seq, 1900, ["h0"], None, None,
                                                (1800, "espresso", (1,)), 0, source))
            results.d_history[who].append(SimpleNamespace(event_seq=seq+1, tick_us=1950,
                                                         by_height={}, source=source, block=1))
            results.l1_read[f"signer-{i}"] = {1: 1950}
            events.append(SimpleNamespace(reader=who, tick=1900,
                                          row={"seq": seq, "kind": "g_commit", "outcome": "COMMITTED"}))
        results.g_history["gfr_a"].append(GState(5, 2500, ["h0", "h1"], None, {"metadata": [1]},
                                                     (2400, "espresso", (2,)), 0, {}))
        espresso, batcher = {"tick_us": 2200}, {"tick_us": 2700}
        self.assertEqual(cross_progress(results, start, stop, espresso, batcher, restored, ["unrelated"], [], True, events),
                         "no-causally-linked-recovery-control")
        self.assertEqual(cross_progress(results, start, stop, espresso, batcher, restored, [], [], True, events),
                         "recovered-without-eligible-control")

    def test_t11_directed_boundary_is_not_an_automatic_recovery(self):
        for equality in (False, True):
            with self.subTest(equality=equality):
                target, block, act = (67, 40, 90_000_000) if equality else (68, 41, 92_000_000)
                name = "E2-t11-expire-equality" if equality else "E2-t11-late-expired"
                l1pos = (block, 0, 1)
                pos = (act, "resume", l1pos)
                tx = "0x" + "11"*32
                apply = {"branch_after": 1,
                         "effects": [{"kind": "reset", "resume_position":dict(zip(("block","tx","log"),l1pos)),
                                      "target_height":target}],
                         "events": [{"body": {kind: payload}} for kind, payload in (
                             ("BranchClosed", {}), ("Resumed", {}),
                             ("SessionAssigned", {}) if equality else ("SessionClosed", {"reason":"Expired"}),
                         )]}
                raw_ref = self.put("directed-apply.json", apply)
                auth_ref = self.put("authorized.json", {"target":target})
                archive = Archive(self.root)
                loc = {"artifact":"directed-apply.json","record":"whole file"}
                event = SimpleNamespace(reader="gfr_a", tick=act+1000, position=pos,
                                        row={"outcome":"COMMITTED","kind":"g_replace","seq":1},
                                        raw=archive.ref(raw_ref), location=loc)
                match = SimpleNamespace(target=target, position=l1pos, tx_hash=tx, act_us=act)
                results = Results()
                results.l1_raw_tx[tx] = "ab"*32
                results.d_frontiers["d_a"] = SimpleNamespace(resumes=[match], source=loc)
                results.d_cuts["d_a",l1pos] = (0, {"native_hash":"ab"}, match)
                results.g_history["gfr_a"].append(GState(1,event.tick,["ab"],None,None,pos,1,loc))
                events = [event]
                if equality:
                    timer = (act,"expire",(target+1,))
                    events.append(SimpleNamespace(reader="gfr_a",tick=event.tick,position=timer,
                                                  row={"outcome":"COMMITTED","kind":"g_expire","seq":2},
                                                  raw=None,location=loc))
                    results.g_history["gfr_a"].append(GState(2,event.tick,["ab"],target,None,timer,1,loc))
                manifest = {"last_tick_us":act+2000,"directed_authorization":{
                    "raw_tx_sha256":"ab"*32,"request_sha256":auth_ref["sha256"],"request_ref":auth_ref}}
                directed_t11(archive,manifest,{"case_id":name},Case(results,manifest),events,{"expire_us":12_000_000})
                self.assertFalse(results.gaps or results.differences)
                self.assertNotIn("governance/eligible-release",results.passed)


if __name__ == "__main__":
    unittest.main()
