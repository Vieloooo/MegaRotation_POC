#!/usr/bin/env python3
"""Mine the RESUME signature rejection vectors through the existing L1 harness."""

import argparse
import importlib.util
import json
from pathlib import Path
import subprocess
import sys


REPO = Path(__file__).resolve().parents[4]


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def expect(value, message):
    if not value:
        raise AssertionError(message)


def save(path, value):
    with path.open("x") as output:
        json.dump(value, output, indent=2, sort_keys=True)
        output.write("\n")


def read(path):
    return json.loads(path.read_text())


def run():
    args = argparse.ArgumentParser(add_help=False)
    args.add_argument("--prepared", required=True, type=Path)
    args, trailing = args.parse_known_args()
    original = read(args.prepared)
    from hashlib import sha256

    m4 = load("rs02_boundary_m4", REPO / "poc/scenarios/m4-resume/l1.py")
    port = load("rs02_boundary_resume_authority", REPO / "poc/scenarios/resume-suite/ports/governance.py")
    for directory in ("m4-resume", "m3-auto-force", "batch-services", "anvil-l1"):
        sys.path.insert(0, str(REPO / "poc/verification" / directory))
    from authority import decode_deployment
    from verified_inputs import ResumeReceiptChecker
    codec = port.codec

    class Negative(m4.ResumeL1):
        def vectors(self):
            signer_root = self.out / "boundary-signer"
            signer_root.mkdir()
            signer = port.GovernancePort.fixture(
                signer_root, config_ref=self.bundle_config["configRef"],
                authority=self.authority, caller_key=m4.m3.baseline.FIXTURE_KEYS["caller"],
                chain_id=self.config["chain_id"],
            )
            request = original["request"]
            expect(signer.caller == self.caller == original["caller"], "fixture caller differs from prior actual deployment")
            digest = codec.hx(signer.request_digest(request))
            expect(digest == original["digest"], f"prepared domain differs: {digest} vs {original['digest']}")
            good = signer.sign_request(0, request)
            other = signer.sign_request(1, {**request, "control_seq": request["control_seq"] + 1})
            assert good["digest"] == original["digest"] and other["digest"] != good["digest"]
            result = {}
            for block, nonce, (name, proofs) in zip(
                (32, 33, 34), (1, 2, 3),
                (("one_signer", [good]), ("duplicate_member", [good, good]),
                 ("other_digest_sequence", [good, other])),
            ):
                packed = b"".join(codec.as_bytes(row["signature"]) for row in sorted(proofs, key=lambda row: row["address"]))
                calldata = signer.request_calldata(request, packed)
                fields = [nonce, 1_000_000_000, 1_000_000, codec.as_bytes(self.authority), 0, calldata]
                chain_id = signer.chain_id
                inner = codec.keccak256(m4.rlp([*fields, chain_id, 0, 0]))
                sig = codec.sign_digest(signer.caller_key, inner)
                raw = m4.rlp([*fields, chain_id * 2 + 35 + sig[64] - 27,
                              int.from_bytes(sig[:32], "big"), int.from_bytes(sig[32:64], "big")])
                result[block] = dict(name=name, request=request, digest=good["digest"], proofs=proofs,
                                     raw=codec.hx(raw), hash=codec.hx(codec.keccak256(raw)), nonce=nonce,
                                     calldata=codec.hx(calldata))
            return result

        def run_port(self):
            argv = [str(self.args.driver), f"127.0.0.1:{self.port}", str(self.out / "driver-config.json")]
            with (self.out / "driver.stderr").open("w") as errors, subprocess.Popen(
                argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=errors, text=True,
            ) as self.driver:
                try:
                    self.trace.append(json.loads(self.driver.stdout.readline()))
                    vectors = self.vectors()
                    save(self.out / "negative-inputs.json", vectors)
                    self.step({"op": "genesis", "tick_us": 0})
                    for block in range(1, 35):
                        tick = 2_000_000 * block
                        if block == 3:
                            self.step({"op": "deploy", "tick_us": tick - 500_000})
                        if block in vectors:
                            row = vectors[block]
                            self.ready(op="tick", reference_us=tick - 100_000)
                            response = self.ready(op="submit", raw=row["raw"])
                            expect(response["submitted_tx_hash"] == row["hash"], "driver submitted a different transaction")
                            self.expectations[row["hash"]] = {"case": row["name"], "status": 0, "logs": 0}
                        self.step({"op": "mine", "height": block, "tick_us": tick})
                    final_tick = 69_500_000
                    self.step({"op": "finalize", "height": 34, "tick_us": final_tick})
                    reads = {}
                    for block in range(31, 35):
                        reads[block] = self.step({"op": "deliver", "height": block, "reader": "A", "tick_us": final_tick})
                    self.record()
                    bundle = read(self.out / "raw-rpc-bundle.json")
                    contract = self.args.contracts / "CommitteeControlAuthority.sol/CommitteeControlAuthority.json"
                    checker = ResumeReceiptChecker(bundle, decode_deployment(bundle, contract))
                    checked = checker.run()
                    expect(not any(row["kind"] == "ResumeRecorded" for row in checked["events"]), "negative transaction created a RESUME")
                    rows = []
                    for block, vector in vectors.items():
                        tx = bundle["blocks"][block]["transactions"][0]
                        receipt = next(item for item in bundle["receipts"] if item["transactionHash"] == vector["hash"])
                        expect(tx["hash"] == vector["hash"] and tx["input"] == vector["calldata"], "mined bytes differ")
                        expect(int(tx["nonce"], 16) == vector["nonce"], "mined caller nonce differs")
                        expect(receipt["status"] == "0x0" and receipt["logs"] == [], "original RPC receipt did not revert atomically")
                        expect(checked["history"][str(block)] == checked["history"]["31"], "reverted RESUME changed canonical Inbox or control history")
                        expect(reads[block]["cursor_at_end"] == reads[31]["cursor_at_end"]
                               and reads[block]["last_control_seq"] == reads[31]["last_control_seq"],
                               "named reader observed a change after revert")
                        rows.append(dict(block=block, name=vector["name"], hash=vector["hash"], nonce=vector["nonce"]))
                    save(self.out / "rs02-resume-revert-verification.json", {
                        "status": "PASS", "layer": "component", "first_difference": None,
                        "cases": rows, "original_baseline_sha256": sha256(args.prepared.read_bytes()).hexdigest(),
                        "authority_sha256": sha256(contract.read_bytes()).hexdigest(),
                        "driver_sha256": sha256(self.args.driver.read_bytes()).hexdigest(),
                        "anvil_sha256": sha256(self.args.anvil.read_bytes()).hexdigest(),
                    })
                finally:
                    self.driver.stdin.close()
                    self.driver.wait(timeout=10)

    sys.argv[1:] = trailing
    m4.m3.baseline.main(Negative)


if __name__ == "__main__":
    run()
