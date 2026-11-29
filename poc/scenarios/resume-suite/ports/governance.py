"""Authority signing and durable outbox for the unified RESUME suite driver."""

import argparse
import importlib.util
import json
from pathlib import Path
import sys


def _load(name, path, isolated=()):
    """Legacy scenario ports import their own L1 and fixture modules by filename."""
    loader = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(loader)
    saved_path = sys.path[:]
    saved = {key: sys.modules.pop(key) for key in isolated if key in sys.modules}
    try:
        loader.loader.exec_module(module)
    finally:
        for key in isolated:
            sys.modules.pop(key, None)
        sys.modules.update(saved)
        sys.path[:] = saved_path
    return module


_SCENARIOS = Path(__file__).resolve().parents[2]
_force = _load("rs04_force_outbox", _SCENARIOS / "force-suite" / "governance_port.py")
_m5 = _load(
    "rs04_m5_authority",
    _SCENARIOS / "m5-auto-resume" / "l1.py",
    ("l1", "run_anvil", "golden_vectors", "independent_codec"),
)
codec = _force.codec

_RESUME_FIELDS = {
    "request_id", "control_seq", "enabled_mask", "order", "signed_floor",
    "target_height", "signed_origin",
}


def _m5_request(request):
    if (
        not isinstance(request, dict)
        or set(request) != _RESUME_FIELDS
        or not all(_force._uint(request[key]) for key in _RESUME_FIELDS - {"order"})
        or request["request_id"] == 0
        or request["control_seq"] == 0
        or request["enabled_mask"] > 7
        or not isinstance(request["order"], list)
        or not all(_force._uint(region, 2) for region in request["order"])
        or sorted(request["order"]) != [0, 1, 2]
    ):
        raise ValueError("invalid RESUME request")
    return {
        **request,
        "resume": {"target": request["target_height"], "origin": request["signed_origin"]},
    }


class GovernancePort(_force.GovernancePort):
    """Reuse one transaction namespace and the registered Force/M5 member identities."""

    def request_digest(self, request):
        if isinstance(request, dict) and set(request) == _force._REQUEST_FIELDS:
            return super().request_digest(request)
        return _m5.AutomaticResumeL1.request_digest(self, _m5_request(request))

    def request_calldata(self, request, packed):
        if isinstance(request, dict) and set(request) == _force._REQUEST_FIELDS:
            return super().request_calldata(request, packed)
        return _m5.AutomaticResumeL1.request_calldata(self, _m5_request(request), packed)

    def verify_signature(self, request, row):
        if isinstance(request, dict) and set(request) == _force._REQUEST_FIELDS:
            return super().verify_signature(request, row)
        digest = self.request_digest(request)
        if not isinstance(row, dict) or set(row) != _force._SIGNATURE_FIELDS:
            raise ValueError("invalid governance signature fields")
        signer = row["signer"]
        _m5_request(row["request"])
        if (
            not _force._uint(signer, 2)
            or signer >= len(self.committee)
            or row["request"] != request
            or row["digest"] != codec.hx(digest)
            or not isinstance(row["signature"], str)
        ):
            raise ValueError("signature is for a different signer or RESUME request")
        signature = codec.as_bytes(row["signature"])
        recovered = codec.hx(codec.recover_address(signature, digest))
        if (
            codec.hx(signature) != row["signature"]
            or recovered != row["address"]
            or recovered != self.committee[signer][0]
        ):
            raise ValueError("signature does not recover the registered signer")
        return recovered, signature


def reply(port, row):
    op = row["op"]
    if op == "identity":
        return {
            "caller": port.caller, "authority": port.authority,
            "chain_id": port.chain_id, "config_ref": port.bundle_config["configRef"],
            "members": [address for address, _ in port.committee],
        }
    if op == "digest":
        return codec.hx(port.request_digest(row["request"]))
    if op == "sign":
        return port.sign_request(row["signer"], row["request"])
    if op == "verify":
        address, signature = port.verify_signature(row["request"], row["signature"])
        return {"address": address, "signature": codec.hx(signature)}
    if op == "prepare":
        return port.prepare(row["request"], row["signatures"], row["nonce"])
    if op == "get":
        return port.get(row["request_id"], row["digest"])
    raise ValueError(f"unknown Authority operation {op!r}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--config-ref", required=True)
    parser.add_argument("--authority", required=True)
    parser.add_argument("--chain-id", type=int, default=31337)
    args = parser.parse_args()
    port = GovernancePort.fixture(
        args.output, config_ref=args.config_ref, authority=args.authority,
        caller_key=b"\x01" * 32, chain_id=args.chain_id,
    )
    for line in sys.stdin:
        try:
            result = {"value": reply(port, json.loads(line))}
        except (KeyError, TypeError, ValueError) as error:
            result = {"error": str(error)}
        print(json.dumps(result, separators=(",", ":")), flush=True)


if __name__ == "__main__":
    main()
