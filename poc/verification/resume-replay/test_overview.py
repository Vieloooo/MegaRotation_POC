import json
import unittest

from project_overview import OUTPUT, TRACKS


def latest(points, tick):
    return next((h for time, h, _ in reversed(points) if time <= tick), None)


class OverviewIndex(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        payload = OUTPUT.read_text().removeprefix("const resumeOverview = ").removesuffix(";\n")
        cls.data = json.loads(payload)
        cls.runs = {run["id"]: run for run in cls.data["runs"]}

    def test_distinct_run_bindings_and_initial_heads(self):
        self.assertEqual(len(self.runs), 15)
        manifests = set()
        for run in self.runs.values():
            self.assertEqual(run["reports"][0]["status"], "PASS")
            self.assertNotIn(run["manifest"]["sha256"], manifests)
            manifests.add(run["manifest"]["sha256"])
            self.assertEqual(set(run["tracks"]), set(TRACKS))
            self.assertTrue(all(latest(rows, 0) is None for rows in run["tracks"].values()))
            for rows in run["tracks"].values():
                self.assertTrue(all(a[0] <= b[0] for a, b in zip(rows, rows[1:])))
        e2 = self.runs["E2"]["tracks"]
        self.assertEqual((latest(e2["d_a"], 7499999), latest(e2["d_a"], 7500000)), (None, 0))
        self.assertEqual((latest(e2["d_b"], 7509999), latest(e2["d_b"], 7510000)), (None, 0))
        self.assertEqual((latest(e2["gfr_a"], 11073999), latest(e2["gfr_a"], 11074000)), (None, 1))
        self.assertEqual((latest(e2["gfr_b"], 11078999), latest(e2["gfr_b"], 11079000)), (None, 1))
        self.assertIsNone(self.runs["E2"]["wall_pause_us"])
        self.assertEqual(self.runs["E2-pause"]["wall_pause_us"], 650811)

    def test_replacements_and_endpoint_differ_from_latest_heads(self):
        b1 = self.runs["B1"]["tracks"]
        self.assertIn([76001000, 70, "e73051"], b1["gfr_a"])
        self.assertIn([76006000, 70, "e73092"], b1["gfr_b"])
        self.assertEqual(latest(b1["gfr_a"], 76000999), 65)
        self.assertEqual(latest(b1["gfr_b"], 76005999), 65)
        for name, endpoint, head in (("E2", 79, 81), ("B1-recovery-b61", 81, 123)):
            run = self.runs[name]
            self.assertEqual(run["endpoint"]["height"], endpoint)
            for track, rows in run["tracks"].items():
                self.assertEqual(latest(rows, run["end"]), head if track.startswith("gfr") else endpoint)

    def test_zero_control_and_boundaries(self):
        self.assertEqual({run["id"] for run in self.runs.values() if run["zero_control"] == "PASS"},
                         {"E1", "E3a", "B1-batcher-b31"})
        fourth = {row[1]: row for row in self.runs["E2-fourth-enter"]["events"]}
        self.assertEqual(fourth["38888"], [80937500, "38888", "state", "恢复首个补位 · h69", "GPadding"])
        self.assertEqual(fourth["38889"], [80937500, "38889", "state", "恢复首个实体 · h70", "GAccepted"])
        b61 = {row[1]: row for row in self.runs["B1-recovery-b61"]["events"]}
        self.assertEqual(b61["b1"][0], 81150000)
        self.assertEqual(b61["b2"][0], 122000000)
        self.assertTrue(b61["e126719"][3].endswith("b61/tx0/log0 · h71"))
        self.assertTrue(b61["e129106"][3].endswith("b62/tx0/log0 · h72–h73"))

    def test_recorded_phase_coordinates_and_public_activation_key(self):
        expected = [
            ("broadcast", 63530502, "e27541", "control_release"),
            ("inclusion", 64000000, "e27708", "GovernanceIncluded"),
            ("finalized", 65500000, "e28416", "GovernanceFinalized"),
            ("public_activation", 74001000, "33354", "ResumeActivated"),
            ("application", 74001000, "e32417", "g_replace"),
            ("application", 74006000, "e32455", "g_replace"),
        ]
        for name in ("E2", "E2-pause"):
            rows = self.runs[name]["milestones"]
            self.assertEqual([(m["phase"], m["tick"], m["seq"], m["kind"]) for m in rows], expected)
            self.assertEqual(rows[3]["public_key_us"], 74000000)
            self.assertEqual(rows[3]["position"], {"block": 32, "tx": 0, "log": 1})
            self.assertEqual(rows[4]["reader"], "gfr_a")
            self.assertEqual(rows[5]["reader"], "gfr_b")
            self.assertEqual(rows[0]["tx_hash"], rows[1]["tx_hash"])
            self.assertEqual(rows[1]["position"], rows[2]["position"])
        for run in self.runs.values():
            with self.subTest(case=run["id"]):
                if run["zero_control"] == "PASS":
                    self.assertEqual(run["milestones"], [])
                    continue
                self.assertEqual({m["phase"] for m in run["milestones"]}, {fields[0] for fields in expected})
                references = {(row[0], row[1], row[4]) for row in run["events"]}
                self.assertTrue(all((m["tick"], m["seq"], m["kind"]) in references for m in run["milestones"]))
