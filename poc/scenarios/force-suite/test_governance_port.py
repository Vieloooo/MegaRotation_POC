from pathlib import Path
import tempfile
import unittest

from governance_port import GovernancePort, codec


class GovernancePortTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.port = self.open_port()
        self.request = {"request_id": 1, "control_seq": 1, "target_beta": 0,
                        "enabled_mask": 6, "order": [0, 1, 2], "signed_floor": 3}

    def open_port(self, chain_id=31337):
        return GovernancePort.fixture(self.tmp.name, config_ref=b"\x0a" * 32,
                                      authority=b"\x11" * 20, caller_key=b"\x01" * 32,
                                      chain_id=chain_id)

    def signs(self, ids, request=None, port=None):
        return [(port or self.port).sign_request(signer, request or self.request) for signer in ids]

    def test_two_requests_and_reload(self):
        first = self.port.prepare(self.request, self.signs([1, 0]), 1)
        self.assertEqual([row["address"] for row in first["signers"]],
                         sorted(row["address"] for row in first["signers"]))
        self.assertEqual(codec.hx(codec.keccak256(codec.as_bytes(first["raw"]))), first["hash"])
        reloaded = self.open_port()
        self.assertEqual(reloaded.get(1, first["digest"]), first)
        self.assertEqual(reloaded.prepare(self.request, self.signs([1, 2]), 1), first)
        second_request = dict(self.request, request_id=2, control_seq=2, target_beta=1, enabled_mask=1)
        second = reloaded.prepare(second_request, self.signs([2, 1], second_request, reloaded), 2)
        self.assertNotEqual(second["hash"], first["hash"])
        self.assertEqual(self.open_port().get(2, second["digest"]), second)
        self.assertEqual(self.open_port().get(1, first["digest"]), first)

    def test_invalid_signatures_fail_even_on_cache_hit(self):
        self.port.prepare(self.request, self.signs([0, 1]), 1)
        invalid = self.signs([0, 1])
        invalid[0]["signature"] = "0x" + "00" * 65
        foreign_domain = self.signs([0, 1], port=self.open_port(chain_id=1))
        foreign_domain[0]["digest"] = codec.hx(self.port.request_digest(self.request))
        for signs in [self.signs([0]), self.signs([0, 0]), invalid, foreign_domain]:
            with self.subTest(signs=signs), self.assertRaises(ValueError):
                self.port.prepare(self.request, signs, 1)

    def test_conflict_and_corruption(self):
        valid = self.signs([0, 1])
        first = self.port.prepare(self.request, valid, 1)
        changed = dict(self.request, enabled_mask=4)
        with self.assertRaisesRegex(ValueError, "conflicting governance request"):
            self.port.prepare(changed, self.signs([0, 1], changed), 1)
        with self.assertRaisesRegex(ValueError, "conflicting durable governance transaction"):
            self.port.prepare(self.request, valid, 2)
        path = Path(self.tmp.name) / "governance-transactions" / "0000000000000001.json"
        good = path.read_text()
        path.write_text(good.replace(first["hash"], "0x" + "f0" * 32))
        with self.assertRaisesRegex(ValueError, "invalid durable governance transaction"):
            self.open_port().get(1, first["digest"])
        self.assertIsNone(self.port.get(2, first["digest"]))
