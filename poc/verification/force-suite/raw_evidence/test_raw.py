"""Bounded semantic regressions using temporary copies of the pinned component archives."""

from pathlib import Path
import json
import shutil
import struct
import tempfile
import unittest

from common import Archive, Missing, Pins, Rejected, digest, shared_module
from inbox import check_inbox, gpos
from native import check_native


def copy_archive(source, target):
    shutil.copytree(source, target)
    return target


def replace(root, path, data):
    """Reseal only this fixture copy so a semantic test reaches the adapter."""
    (root / path).write_bytes(data)
    manifest = root / "SHA256SUMS"
    key = f"  ./{path}"
    lines = manifest.read_text().splitlines()
    assert sum(line.endswith(key) for line in lines) == 1
    manifest.write_text("\n".join(digest(data) + key if line.endswith(key) else line for line in lines) + "\n")


def encoded(value):
    return (json.dumps(value, separators=(",", ":")) + "\n").encode()


class P3Raw(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.pins = Pins()
        cls.native = Path(cls.pins.entry("fs01/r2a/verification/SHA256SUMS")["path"]).parent
        cls.inbox = Path(cls.pins.entry("fs03/tester-a952925/SHA256SUMS")["path"]).parent

    def mutated(self, section, within):
        source = self.native if section == "native" else self.inbox
        if not source.is_dir():
            self.skipTest(f"original {section} archive unavailable")
        return copy_archive(source, within)

    def open_fixture(self, root, section):
        return Archive(root, section, self.pins, fixture_inventory_sha256=digest((root / "SHA256SUMS").read_bytes()))

    def test_original_archives(self):
        if not self.native.is_dir() or not self.inbox.is_dir():
            self.skipTest("original component archives unavailable")
        native = check_native(Archive(self.native, "native", self.pins))
        self.assertEqual([len(t["commits"]) for t in native["tracks"]], [12, 12])
        self.assertEqual([[r["original_exchange"] for r in t["exact_replays"]] for t in native["tracks"]], [[7, 7], [7, 7]])
        self.assertEqual((native["archived_personal_notarize_rows"], native["distinct_personal_vote_bytes"]), (4, 2))
        old_terminal = next(iter(native["tracks"][1]["terminal"].values()))
        self.assertEqual(old_terminal["tick_us"], old_terminal["lease_end_tick_us"])
        inbox = check_inbox(Archive(self.inbox, "inbox", self.pins))
        self.assertEqual([(b["position"], b["rpc_log_index"], b["first"], b["last"]) for b in inbox["inbox_acceptances"]],
                         [([2, 1, 0], 1, 1, 1), ([63, 0, 0], 0, 2, 3), ([64, 0, 0], 0, 4, 5), ([65, 0, 0], 0, 6, 6)])
        self.assertEqual(inbox["fixture_g"][1]["entry_gpos"]["indexes"], [4])
        self.assertEqual(inbox["fixture_g"][1]["snapshot_gpos"]["indexes"], [6])
        self.assertEqual(inbox["d_readers_compared_through"], 7)
        self.assertEqual(inbox["d_rows"]["A"][-1]["native_hash"], "8e46ed9f330ad8e361c4de08ece0a5f72ff89988d9118e69d8791f3cd000ca57")
        self.assertEqual(inbox["recorded_reader_b_waits"]["count"], 64)

    def test_native_lengths_digests_and_identity_head(self):
        with tempfile.TemporaryDirectory(prefix="fs04-p3-native-fixture-") as tmp:
            root = self.mutated("native", Path(tmp) / "archive")
            for path, offset, error, length in (("root-step", 0, "first committed frame length", 16),
                                                ("root-step", 15, "length/complement", 16),
                                                ("root-step", 4293, "framed SHA-256", 4325),
                                                ("root-step.head", 87, "identity-bound head", 88)):
                key = f"t1-close/worker/{path}"
                raw = (root / key).read_bytes()
                changed = bytearray(raw)
                changed[offset] ^= 1
                replace(root, key, changed)
                with self.subTest(path=path, offset=offset):
                    with self.assertRaisesRegex(Rejected, error) as caught:
                        check_native(self.open_fixture(root, "native"))
                    location = caught.exception.locator
                    self.assertEqual((location["absolute_original_path"], location["sha256"],
                                      location["byte_offset"], location["byte_length"]),
                                     (str(root / key), digest(changed), 0, length))
                replace(root, key, raw)

    def test_native_cid_and_replay_resealed_mutations(self):
        with tempfile.TemporaryDirectory(prefix="fs04-p3-native-fixture-") as tmp:
            root = self.mutated("native", Path(tmp) / "archive")
            path = "t1-close/frames/006-a-work-input.bin"
            raw = (root / path).read_bytes()
            changed = bytearray(raw)
            changed[1] ^= 1
            replace(root, path, changed)
            with self.assertRaisesRegex(Rejected, "private input/cid/install hash"):
                check_native(self.open_fixture(root, "native"))
            replace(root, path, raw)
            for ext in ("input", "grant", "ack"):
                earlier = (root / f"t1-close/frames/006-a-work-{ext}.bin").read_bytes()
                replace(root, f"t1-close/frames/008-a-replay-before-b-{ext}.bin", earlier)
            with self.assertRaisesRegex(Rejected, "named fixture replay"):
                check_native(self.open_fixture(root, "native"))

    def test_resealed_witness_disagrees_with_ack_receipt(self):
        with tempfile.TemporaryDirectory(prefix="fs04-p3-witness-fixture-") as tmp:
            root = self.mutated("native", Path(tmp) / "archive")
            wire, _ = shared_module(self.pins, "verification/m2-healthy-force/wire.py", "fs04_witness_fixture_codec")
            key = "t1-close/worker/witness"
            raw = (root / key).read_bytes()
            at = 0
            while True:
                size = int.from_bytes(raw[at:at+8], "big")
                end = at + size + 48
                if end == len(raw):
                    break
                at = end
            row = json.loads(raw[at+16:end-32])
            row["entries"][0]["value"]["destination"] ^= 1
            payload = encoded(row).rstrip(b"\n")
            checksum = wire.h("I1b/witness-record/v1", payload)
            body = raw[:at] + struct.pack(">QQ", len(payload), (1 << 64) - 1 - len(payload)) + payload + checksum
            head = (root / (key + ".head")).read_bytes()
            prefix = head[:8] + struct.pack(">QQ", len(body), row["sequence"]) + checksum
            identity = row["identity"]
            seal = wire.h("I1b/witness-head/v1", bytes(identity["run_id"]), bytes(identity["config_hash"]),
                          identity["worker"].to_bytes(4, "big"), prefix)
            replace(root, key, body)
            replace(root, key + ".head", prefix + seal)
            with self.assertRaisesRegex(Rejected, "per-cid witness receipt mismatch"):
                check_native(self.open_fixture(root, "native"))

    def test_gpos_rejects_wrong_tag_width_and_trailing_bytes(self):
        raw = bytes.fromhex("000100000000003d3010040000000000000004")
        self.assertEqual(gpos(raw), {"key_us": 4010000, "kind": "ESPRESSO", "indexes": [4]})
        for value in (raw[:10] + b"\xff" + raw[11:], raw[:10] + b"\0" + raw[11:], raw + b"\0", raw[:-1]):
            with self.assertRaises(Rejected):
                gpos(value)

    def test_snapshot_mismatch_locates_changed_fixture_g_row(self):
        with tempfile.TemporaryDirectory(prefix="fs04-p3-inbox-fixture-") as tmp:
            root = self.mutated("inbox", Path(tmp) / "archive")
            stages_key = "run/stages.json"
            stages = json.loads((root / stages_key).read_bytes())
            stage = next(x for x in stages if x["stage"] == "G_COMMITTED" and x["first"] == 2)
            key = "run/" + stage["raw_ref"]["path"]
            body = json.loads((root / key).read_bytes())
            body["gpos"] = body["entry_gpos"]
            changed = encoded(body)
            replace(root, key, changed)
            stage["raw_ref"]["sha256"] = digest(changed)
            replace(root, stages_key, encoded(stages))
            with self.assertRaisesRegex(Rejected, "signed batch snapshot gpos") as caught:
                check_inbox(self.open_fixture(root, "inbox"))
            self.assertEqual(caught.exception.locator, {"absolute_original_path": str(root / key), "sha256": digest(changed),
                                                        "byte_offset": 0, "byte_length": len(changed), "height": 2})

    def test_receipt_stage_and_da_resealed_mutations(self):
        with tempfile.TemporaryDirectory(prefix="fs04-p3-inbox-fixture-") as tmp:
            root = self.mutated("inbox", Path(tmp) / "archive")
            stages_key = "run/stages.json"
            stages_raw = (root / stages_key).read_bytes()
            stages = json.loads(stages_raw)
            included = next(x for x in stages if x["stage"] == "INCLUDED")
            key = "run/" + included["raw_ref"]["path"]
            actual = (root / key).read_bytes()
            altered = json.loads(actual)
            altered["position"]["log"] = 1  # RPC block logIndex is 1; the transaction-local index is 0.
            replace(root, key, encoded(altered))
            included["raw_ref"]["sha256"] = digest(encoded(altered))
            replace(root, stages_key, encoded(stages))
            with self.assertRaisesRegex(Rejected, "transaction-local Inbox log index"):
                check_inbox(self.open_fixture(root, "inbox"))
            replace(root, key, actual)
            stages = json.loads(stages_raw)
            row = next(x for x in stages if x["stage"] == "D_EXECUTED" and x["reader"] == "A")
            other = next(x for x in stages if x["stage"] == "D_EXECUTED" and x["reader"] == "B")
            row["raw_ref"] = other["raw_ref"]
            replace(root, stages_key, encoded(stages))
            with self.assertRaisesRegex(Rejected, "different event/reader/range"):
                check_inbox(self.open_fixture(root, "inbox"))
            replace(root, stages_key, stages_raw)
            da = next((root / "run/delivery/da").glob("0x*.bin"))
            key = da.relative_to(root).as_posix()
            changed = bytearray(da.read_bytes())
            changed[-2] ^= 1
            replace(root, key, changed)
            with self.assertRaisesRegex(Rejected, "accepted commitment opening"):
                check_inbox(self.open_fixture(root, "inbox"))
            da.unlink()
            with self.assertRaises(Missing):
                check_inbox(self.open_fixture(root, "inbox"))


if __name__ == "__main__":
    unittest.main()
