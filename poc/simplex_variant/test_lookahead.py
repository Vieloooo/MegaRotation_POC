"""Exercise the checker against a real K=2 trace and targeted mutations."""
from copy import deepcopy
from pathlib import Path
import fcntl
import json
import subprocess
import unittest

from check_results import check
from evaluate import BINARY


def fixture(*args):
    command = [BINARY, "--topology", "r2", "--mode", "os-full", "--blocks", "4",
               "--lookahead", "2", "--timeout-us", "60000", *args]
    with Path("/tmp/megaroation-poc-heavy.lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        result = json.loads(subprocess.check_output(command, timeout=120))
    check(result)
    return result


class LookaheadChecks(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.clean = fixture()
        cls.lost = fixture("--withhold-view", "1")

    def test_early_header_but_no_early_vote(self):
        first, second = self.clean["rows"][:2]
        self.assertLess(second["proposal_ns"], first["nc_by_node_ns"][0])
        for i in (0, 1, 2, 14):
            with self.subTest(replica=i):
                d = deepcopy(self.clean)
                row = d["rows"][1]
                row["vote_by_node_ns"][i] = first["nc_by_node_ns"][i] - 1
                if not i:
                    row["obs0_vote_ns"] = row["vote_by_node_ns"][i]
                with self.assertRaises(ValueError):
                    check(d)

    def test_local_header_and_dummy_evidence(self):
        d = deepcopy(self.clean)
        child = d["rows"][1]
        child["vote_by_node_ns"][1] = child["proposal_ns"]
        with self.assertRaisesRegex(ValueError, "vote order"):
            check(d)
        d = deepcopy(self.lost)
        d["dummy_by_node_ns"]["2"][1] = None
        with self.assertRaisesRegex(ValueError, "premature retry vote"):
            check(d)
        d = deepcopy(self.lost)
        d["displaced"][1]["charge"] = 1
        with self.assertRaisesRegex(ValueError, "AC gap"):
            check(d)

    def test_remote_votes_need_time_to_reach_the_observer(self):
        d = deepcopy(self.clean)
        r = d["rows"][0]
        r["nc_by_node_ns"][4] = max(r["vote_by_node_ns"])
        with self.assertRaisesRegex(ValueError, "premature NC at 4"):
            check(d)

    def test_bound_and_execution(self):
        d = deepcopy(self.clean)
        d["config"]["lookahead"] = 1
        with self.assertRaisesRegex(ValueError, "no parent NC"):
            check(d)
        d = deepcopy(self.clean)
        # A grandchild may never start before the leader has NC1.
        rows = d["rows"]
        rows[0]["nc_by_node_ns"][0] = rows[2]["proposal_ns"] + 1
        with self.assertRaises(ValueError):
            check(d)
        d = deepcopy(self.clean)
        row = d["rows"][0]
        row["executed_by_node_ns"][0] = row["leader_executed_ns"] = None
        with self.assertRaisesRegex(ValueError, "parent execution"):
            check(d)
        d = deepcopy(self.clean)
        d["rows"][1]["parent_id"] = "00" * 32
        with self.assertRaisesRegex(ValueError, "ancestry"):
            check(d)

    def test_displaced_evidence(self):
        self.assertEqual(len(self.lost["displaced"]), 2)
        for view in ("1", "2"):
            d = deepcopy(self.lost)
            del d["dummy_ns"][view]
            with self.assertRaisesRegex(ValueError, "skip evidence"):
                check(d)
        d = deepcopy(self.lost)
        d["displaced"][1]["leaf"] = "00" * 32
        with self.assertRaisesRegex(ValueError, "conflicting retry"):
            check(d)
        d = deepcopy(self.lost)
        d["displaced"][1]["vote_by_node_ns"][2] = d["displaced"][1]["vote_receipt_by_node_ns"][2]
        with self.assertRaisesRegex(ValueError, "premature vote"):
            check(d)
        d = deepcopy(self.lost)
        d["displaced"].pop(0)
        with self.assertRaisesRegex(ValueError, "ancestry"):
            check(d)


if __name__ == "__main__":
    unittest.main()
