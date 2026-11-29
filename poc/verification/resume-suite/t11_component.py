"""Read the sealed RS03 T11 component archive through its independent raw oracle."""

import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

from archive import REPO, decode, position

PRODUCER = "66b6edce34150aec468317ff2df866cd17a4c8e7"
RUN_SHA = "3460fdb14b66eb168ab2fb04758a13b971f605b91d16065fde45cce7d4c7b07d"
AUTHORITY_SHA = "8a20178a83b5a1b7ba362bad7d84c4e4a9eee57588a617c6c66ceb7b8b6e23ae"
BINARY_SHA = "80a1e3b1a2107cef2afe5e952ed4bb6d2b05e00ec2d7d4140b45103e7641f0a0"
GENESIS_SHA = "be5327cff04fb42ddda75d5cba0994cc8669dbac1b5474675db3f39467fad925"
HELPERS = {
    "audit_t11.py": "2b70518b1b083b558e2f9e216075a72585f162d7f8be145229cd8118b10d0321",
    "raw_l1.py": "5121f4b26de64eaf84c6a8e542f389d44bb6c2ac237a8617c1085feee3cf4dda",
    "source_oracle.py": "bf0a847b2343d60b1deefb944f34a79444ec26ad73b32f78f29728915772a471",
}
ARMS = {
    "E2-t11-late-expired": ("late", "strict-expire", 41, 68, 39, 92),
    "E2-t11-expire-equality": ("equality", "equal-expire", 40, 67, 38, 90),
}


def verify(archive, manifest, scenario, profile, materials, results):
    """Validate the exact r4 inputs without requiring unrelated E2 scheduling evidence."""
    name = scenario["case_id"]
    if name not in ARMS:
        raise ValueError("unregistered directed T11 arm")
    arm, mode, block, target, origin, act = ARMS[name]
    if (manifest["candidate_commit"] != PRODUCER or manifest["layer"] != "component"
            or manifest["execution"] != "ARCHIVED_EXISTING" or manifest["termination"] != "complete"
            or manifest["synthetic"] is not False or manifest["verification_scope"] != "state_machine"
            or manifest["binary_sha256"] != {"authority_artifact": AUTHORITY_SHA, "rust_lib_test": BINARY_SHA}):
        raise ValueError("wrong named RS03 component scope or provenance")
    envelope = manifest["rs03_directed_t11"]
    original = archive.ref(envelope["run"])
    native = decode(original.raw)
    case = decode(archive.read("source/case.json").raw)
    if (original.sha256 != RUN_SHA or native["revision"] != PRODUCER or case not in native["arms"]
            or case["case_id"] != name or case["arm"] != arm
            or (native["sequence_window_blocks"], native["announcement_s"], native["grace_s"], native["expiry_s"])
            != (28, 10, 3, 12) or profile["sequence_window_blocks"] != 28
            or profile["session_end_grace_us"] != 3_000_000 or profile["expire_us"] != 12_000_000):
        raise ValueError("original arm or N28 timer binding differs")
    named = manifest["directed_resume"]
    input_ = decode(archive.ref(named["input"]).raw)
    if (input_["schema_version"] != 1 or input_["case_id"] != name or input_["run_id"] != scenario["run_id"]
            or input_["scenario_sha256"] != manifest["scenario"]["sha256"]):
        raise ValueError("the named original authorization belongs to a different scope")
    original_hashes = {}
    for field, path in (("raw_tx_ref", "authority-transaction.bin"), ("request_ref", "authority-request.json")):
        original_bytes = archive.read("source/" + path)
        if named[field] != input_[field] or archive.ref(named[field]) != original_bytes:
            raise ValueError("archived named authority bytes differ from original RS03 arm")
        original_hashes["raw_tx_sha256" if field == "raw_tx_ref" else "request_sha256"] = original_bytes.sha256
    if (case["directed_authorization"] != original_hashes
            or manifest["directed_authorization"] != {**original_hashes, "request_ref": named["request_ref"]}):
        raise ValueError("actual arm, raw transaction and request hash binding differs")
    for key, filename in (("public_config","config.bin"),("registry","registry.bin"),
                          ("dep","dep.bin"),("l1_headers","l1.bin")):
        if archive.read(f"source/runtime/{filename}").sha256 != materials[key].sha256:
            raise ValueError(f"actual component used different canonical {filename}")
    if archive.read("source/runtime/genesis.bin").sha256 != GENESIS_SHA:
        raise ValueError("actual component used different canonical genesis")
    authority = archive.ref(envelope["authority"])
    if authority.sha256 != AUTHORITY_SHA:
        raise ValueError("actual component Authority build differs")
    for filename, pin in HELPERS.items():
        if archive.read(f"audit/{filename}").sha256 != pin:
            raise ValueError(f"independent T11 oracle digest differs for {filename}")

    with TemporaryDirectory(prefix="rs05-t11-") as scratch:
        output = Path(scratch) / "audit.json"
        command = [sys.executable,"-B",str(archive.root/"audit/audit_t11.py"),"--repo",str(REPO),
                   "--case",str(archive.root/"source"),"--arm",mode,"--authority-artifact",str(authority.path),
                   "--out",str(output)]
        process = subprocess.run(command,capture_output=True,text=True,check=False,timeout=60)
        if process.returncode != 0:
            detail = process.stderr.strip().splitlines()[-1] if process.stderr.strip() else "no original audit output"
            if "Missing:" in detail or "FileNotFoundError:" in detail:
                raise FileNotFoundError(detail)
            raise ValueError(detail)
        proof = decode(output.read_bytes())
    indexed = decode(archive.ref(envelope["inventory"]).raw)
    if (proof["status"] != "PASS" or proof["layer"] != "component" or proof["case"] != mode
            or not proof["consumed_inputs_sha256"]
            or any(indexed.get(key) != value for key,value in proof["consumed_inputs_sha256"].items())):
        raise ValueError("independent replay does not bind the pinned original source inventory")
    facts = proof["facts"]
    pos, key = (block,0,1), act*1_000_000
    replay = archive.read("source/replay.jsonl")
    at_key = [pc for line in replay.raw.splitlines()
              if (pc := position(decode(line)["gpos"]))[0] == key]
    required = [(key,"resume",pos)]
    lifecycle = ["BranchClosed","Resumed","SessionClosed"]
    if arm == "equality":
        required.append((key,"expire",(target+1,)))
        lifecycle[-1] = "SessionAssigned"
    required.append((key,"espresso",(2,)))
    if (tuple(facts["position"]) != pos or facts["derived"]["target"] != target
            or facts["actual_origin"] != origin or facts["g"]["apply_key_us"] != key
            or facts["g"]["lifecycle"] != lifecycle or at_key != required
            or len(set(facts["raw_signers"])) != 2):
        raise ValueError("actual cut, lifecycle or exact same-key order differs from the frozen T11 rules")
    if arm == "late" and set(facts["target_failures"]) != {"equal","lower"}:
        raise FileNotFoundError("both actual failed targets and their unchanged cursor/control state")

    results.passed.update({"T11/actual-signed-pair","T11/positioned-cut","T11/same-key-order",
                           "T11/original-watermark","T11/expired" if arm == "late" else "T11/equality"})
    if arm == "late":
        results.passed.update({"T11/target-equal","T11/target-lower"})
    for stream, reader, height, locator, record in (
            ("l1","public-a",facts["verified_named_through"]["public-a"],"source/receipt.json",str(pos)),
            ("d","d-a",target,"source/cut.json",facts["cut_digest"]),
            ("g","public-a",target,replay.relative,f"line {facts['g']['resume_index']+1}")):
        results.prefix[stream,reader] = {"stream":stream,"through":{"reader_id":reader,"height":height,
                                         "public_key_us":key,"position":{"kind":"resume","index":list(pos)}},
                                         "evidence":[{"artifact":locator,"record":record}]}
