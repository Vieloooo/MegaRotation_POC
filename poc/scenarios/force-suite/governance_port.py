"""Force signing and durable transaction preparation for the unified L1 driver."""

import hashlib
import importlib.util
import json
import os
from pathlib import Path
import sys
import tempfile


def _committee_codec():
    # M3 imports its sibling M2 port as `l1`. Resolve that legacy import while
    # loading the codec, then restore the unified driver's module and search path.
    scenarios = Path(__file__).resolve().parents[1]
    spec = importlib.util.spec_from_file_location(
        "m3_committee_codec", scenarios / "m3-auto-force" / "l1.py"
    )
    module = importlib.util.module_from_spec(spec)
    names = ("l1", "run_anvil", "golden_vectors", "independent_codec")
    saved_modules = {name: sys.modules.pop(name) for name in names if name in sys.modules}
    saved_path = sys.path[:]
    try:
        spec.loader.exec_module(module)
    finally:
        for name in names:
            sys.modules.pop(name, None)
        sys.modules.update(saved_modules)
        sys.path[:] = saved_path
    return module


_m3 = _committee_codec()
codec = _m3.codec

_REQUEST_FIELDS = {"request_id", "control_seq", "target_beta", "enabled_mask", "order", "signed_floor"}
_SIGNATURE_FIELDS = {"signer", "address", "digest", "signature", "request"}


def _unique_keys(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate governance journal key {key!r}")
        result[key] = value
    return result


def _uint(value, bits=64):
    return type(value) is int and 0 <= value < (1 << bits)


def _check_request(request):
    if (not isinstance(request, dict) or set(request) != _REQUEST_FIELDS
            or not all(_uint(request[key]) for key in _REQUEST_FIELDS - {"order"})
            or request["request_id"] == 0 or request["control_seq"] == 0
            or request["enabled_mask"] > 7 or not isinstance(request["order"], list)
            or not all(_uint(region, 2) for region in request["order"])
            or sorted(request["order"]) != [0, 1, 2]):
        raise ValueError("invalid Force request")


def _fsync_directory(path):
    fd = os.open(path, os.O_DIRECTORY | os.O_RDONLY)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


class GovernancePort:
    """Use the Authority's registered identities and the caller's driver-resolved nonce.

    The unified driver owns enqueue, broadcast and mining. The port keeps one
    immutable record per reserved request so retries and restart can recover raw bytes.
    """

    threshold = 2
    policy = _m3.CommitteeL1.policy
    force_digest = _m3.CommitteeL1.force_digest
    request_calldata = _m3.CommitteeL1.request_calldata
    digest = _m3.baseline.L1.digest

    def __init__(self, output, *, config_ref, authority, caller_key, member_keys, chain_id=31337):
        config_ref = codec.as_bytes(config_ref)
        authority = codec.as_bytes(authority)
        if len(config_ref) != 32 or len(authority) != 20 or not _uint(chain_id) or chain_id == 0:
            raise ValueError("invalid Authority signing domain")
        self.committee = sorted((_m3.address(key), key) for key in member_keys)
        if len(self.committee) != 3 or len({member for member, _ in self.committee}) != 3:
            raise ValueError("Force suite requires three distinct governance members")
        self.caller = _m3.address(caller_key)
        self.caller_key = caller_key
        self.authority = codec.hx(authority)
        self.chain_id = chain_id
        self.bundle_config = {"chainId": chain_id, "configRef": codec.hx(config_ref),
                              "authority": self.authority}
        self.out = Path(output) / "governance-transactions"
        self.out.mkdir(exist_ok=True)
        _fsync_directory(self.out.parent)

    @classmethod
    def fixture(cls, output, *, config_ref, authority, caller_key, chain_id=31337):
        member_keys = [hashlib.sha256(f"PoC/M3/governance/member/{index}".encode()).digest()
                       for index in range(3)]
        return cls(output, config_ref=config_ref, authority=authority, caller_key=caller_key,
                   member_keys=member_keys, chain_id=chain_id)

    def request_digest(self, request):
        _check_request(request)
        return self.force_digest(request)

    def sign_request(self, signer, request):
        return _m3.CommitteeL1.sign_request(self, signer, request)

    def verify_signature(self, request, row):
        digest = self.request_digest(request)
        if not isinstance(row, dict) or set(row) != _SIGNATURE_FIELDS:
            raise ValueError("invalid governance signature fields")
        signer = row["signer"]
        _check_request(row["request"])
        if (not _uint(signer, 2) or signer >= len(self.committee)
                or row["request"] != request or row["digest"] != codec.hx(digest)
                or not isinstance(row["signature"], str)):
            raise ValueError("signature is for a different signer or request")
        signature = codec.as_bytes(row["signature"])
        recovered = codec.hx(codec.recover_address(signature, digest))
        if (codec.hx(signature) != row["signature"] or recovered != row["address"]
                or recovered != self.committee[signer][0]):
            raise ValueError("signature does not recover the registered signer")
        return recovered, signature

    def _transaction(self, request, signers, nonce):
        if not _uint(nonce) or len(signers) != self.threshold:
            raise ValueError("invalid sender nonce or signature count")
        recovered = [(self.verify_signature(request, row), row) for row in signers]
        recovered.sort(key=lambda item: item[0][0])
        if recovered[0][0][0] == recovered[1][0][0]:
            raise ValueError("duplicate governance signer")
        packed = b"".join(signature for (_, signature), _ in recovered)
        calldata = self.request_calldata(request, packed)
        fields = [nonce, 1_000_000_000, 1_000_000, codec.as_bytes(self.authority), 0, calldata]
        tx_digest = codec.keccak256(_m3.rlp([*fields, self.chain_id, 0, 0]))
        sig = codec.sign_digest(self.caller_key, tx_digest)
        raw = _m3.rlp([*fields, self.chain_id * 2 + 35 + sig[64] - 27,
                       int.from_bytes(sig[:32], "big"), int.from_bytes(sig[32:64], "big")])
        return {"version": 1, "caller": self.caller, "request": request, "nonce": nonce,
                "signers": [row for _, row in recovered], "digest": codec.hx(self.request_digest(request)),
                "signature_pack": codec.hx(packed), "calldata": codec.hx(calldata),
                "raw": codec.hx(raw), "hash": codec.hx(codec.keccak256(raw))}

    def _path(self, request_id):
        if not _uint(request_id) or request_id == 0:
            raise ValueError("invalid request id")
        return self.out / f"{request_id:016x}.json"

    def get(self, request_id, digest):
        path = self._path(request_id)
        try:
            with path.open() as journal:
                saved = json.load(journal, object_pairs_hook=_unique_keys)
        except FileNotFoundError:
            return None
        if not isinstance(saved, dict) or type(saved.get("version")) is not int or saved["version"] != 1:
            raise ValueError("invalid durable governance transaction version")
        if saved["request"]["request_id"] != request_id or saved["digest"] != digest:
            raise ValueError("conflicting governance request")
        if saved != self._transaction(saved["request"], saved["signers"], saved["nonce"]):
            raise ValueError("invalid durable governance transaction")
        return saved

    def prepare(self, request, signers, nonce):
        prepared = self._transaction(request, signers, nonce)
        request_id = request["request_id"]
        path = self._path(request_id)
        with tempfile.NamedTemporaryFile(mode="w", dir=self.out, prefix=".prepare-") as staged:
            json.dump(prepared, staged, sort_keys=True, separators=(",", ":"))
            staged.write("\n")
            staged.flush()
            os.fsync(staged.fileno())
            try:
                os.link(staged.name, path)
            except FileExistsError:
                previous = self.get(request_id, prepared["digest"])
                if previous is None or previous["nonce"] != nonce or previous["request"] != request:
                    raise ValueError("conflicting durable governance transaction")
                prepared = previous
        _fsync_directory(self.out)
        return prepared
