"""Pinned FS01-I evidence intake through the local fs04-e9-jsonl-index-v1 adapter."""

from dataclasses import dataclass
from hashlib import sha256
import json
import math
import os
from pathlib import Path
import re
import stat

from jsonschema import Draft202012Validator, validators
from jsonschema.exceptions import ValidationError

HERE = Path(__file__).resolve().parent
BASELINE = "64cf3edb88275b9bb62c617c7b5c427471b807b1"
E9 = "e9ecc486263df3ffa029baebfc8227409d1f893a"
R2 = "a0ce12ba328a6a83c39b447d8e84b627b5088609"
ADAPTER = "fs04-e9-jsonl-index-v1"
SOURCE_MANIFEST = "151edefe84d8eb22d71f6c077a3b4e91b3202bb5a489dc4faa2a6e079b9918e5"
ADAPTER_DECISIONS = "12b688343e4ea45264c842d694aee0662851d954e3be7c4cf3eced6460b7c89e"
PINS = {
    E9: {
        "contract": ("contract.md", "177561c8b383de0663665020b952af9e4ed60ebd7afe0d19d7215eb17dfd893b"),
        "evidence_schema": ("evidence-schema.json", "4eb0df2d120a85d36c2e5be0de5bfa1f9de5448980907c5dfbf775aeb090712d"),
    },
    R2: {
        "contract": ("contract.md", "8c2c2fad677a9a30299be489125bd5496d5264f6e5d52be087650acfda967e9b"),
        "evidence_schema": ("evidence-schema.json", "7bbd5e52152143fc6573a373f41926954ac3cadaa99b779f2ed1dd1128feeb01"),
    },
}
INPUT_SCHEMA_PIN = ("scenario-schema.json", "c59e833e36b8e2e9bd60e552f7a485569eab71ef9c5b005b09ef82ae78f566c9")
EXPECTATIONS = {
    "a15fd6758e9710c9bf58dbc39c4612cdda44eef8958c55b333f0e54ade765f41",  # source-v2 after r2 review
    "2f58d3e7f3e4d9caf687bf697b5363a26d5665be88a9e158a04d96a1d5b30d13",  # source-v2 before r2 review
    "5416002cb3faff663a9cfe2cd27d9f7deed02e6d3f162489c5b1dcaee43b1f39",  # d8f3745
    "0df263af1af01caaa133efe2a81ebba699d051e779802e3e37f1ab66064f8395",  # 32c8ef5
}
FIXED_SCHEDULE = "952aef95d287132936cba7c02bfbe1cc099f1afe722d43eae6f143a985a4d7c2"
PATH = re.compile(r"[A-Za-z0-9_-][A-Za-z0-9_.-]*(/[A-Za-z0-9_-][A-Za-z0-9_.-]*)*")
HASH = re.compile(r"[a-f0-9]{64}")
TRACE_KEYS = {
    "seq", "run_id", "event_id", "source", "source_seq", "produced_us", "delivered_us",
    "recipient", "kind", "raw_ref", "outcome",
}
OUTCOMES = ("COMMITTED", "WAIT", "REJECT", "REPLAY")


def digest(raw):
    return sha256(raw).hexdigest()


def uint(value):
    return type(value) is int and 0 <= value < 1 << 64


def _integer(_checker, value):
    return type(value) is int


def _numeric_keywords(keyword):
    def check(validator, expected, value, schema):
        options = [expected] if keyword == "const" else expected
        if type(value) is float and any(type(option) is int and value == option for option in options):
            yield ValidationError("expected an integer literal")
        else:
            yield from Draft202012Validator.VALIDATORS[keyword](validator, expected, value, schema)
    return check


StrictValidator = validators.extend(
    Draft202012Validator,
    type_checker=Draft202012Validator.TYPE_CHECKER.redefine("integer", _integer),
    validators={keyword: _numeric_keywords(keyword) for keyword in ("const", "enum")},
)


class Invalid(ValueError):
    def __init__(self, field, expected, observed):
        super().__init__(f"{field}: expected {expected!r}, observed {observed!r}")
        self.field, self.expected, self.observed = field, expected, observed


def require(condition, field, expected, observed):
    if not condition:
        raise Invalid(field, expected, observed)


def strict_json(raw, field):
    def unique(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise ValueError(f"duplicate key {key!r}")
            result[key] = value
        return result

    def finite(value):
        parsed = float(value)
        if not math.isfinite(parsed):
            raise ValueError(f"nonfinite number {value}")
        return parsed

    try:
        return json.loads(raw.decode("utf-8"), object_pairs_hook=unique, parse_float=finite, parse_constant=finite)
    except (ValueError, RecursionError) as error:
        raise Invalid(field, "strict UTF-8 JSON", str(error)) from error


def schema_check(value, schema, field, definition=None):
    if definition:
        schema = {**schema, "$ref": f"#/$defs/{definition}"}
    error = next(StrictValidator(schema).iter_errors(value), None)
    if error:
        place = "/".join(str(part) for part in error.absolute_path)
        raise Invalid(f"{field}/{place}" if place else field, "schema-valid value", error.message)


def _local_pin(path, expected):
    raw = path.read_bytes()
    require(digest(raw) == expected, str(path), expected, digest(raw))
    return raw


@dataclass(frozen=True)
class Artifact:
    path: str
    sha256: str
    raw: bytes

    def locate(self, locator):
        return {"artifact": self.path, "sha256": self.sha256, "locator": locator}


def _rooted_read(root, parts):
    directory = os.open(root, os.O_RDONLY | os.O_DIRECTORY)
    try:
        for part in parts[:-1]:
            child = os.open(part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=directory)
            os.close(directory)
            directory = child
        fd = os.open(parts[-1], os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=directory)
        with os.fdopen(fd, "rb") as stream:
            require(stat.S_ISREG(os.fstat(stream.fileno()).st_mode), "/".join(parts), "regular file", "special file")
            return stream.read()
    finally:
        os.close(directory)


class Intake:
    """Retain original bytes, checked artifacts, and first rejection or evidence gaps."""

    def __init__(self, path, candidate=None):
        self.root = path.parent.resolve()
        self.artifacts = {}
        self.bundle = None
        self.binding = None
        self.manifest = self.revision = None
        self.case_id = "unresolved"
        self.rows = {}
        self.known_empty = []
        self.gaps = []
        self.problem = self.position = None
        self.trace_complete = self.inputs_complete = False
        self.trace_raw_complete = True
        try:
            self.bundle = self._read(path.name)
            if self.bundle is not None:
                self.artifacts[path.name] = self.bundle
                self._inspect(candidate)
        except (Invalid, OSError) as error:
            self.problem = error if isinstance(error, Invalid) else Invalid("intake", "readable local pins", str(error))

    def gap(self, code):
        if code not in self.gaps:
            self.gaps.append(code)

    def _read(self, path):
        if path in self.artifacts:
            return self.artifacts[path]
        try:
            raw = _rooted_read(self.root, path.split("/"))
        except (FileNotFoundError, PermissionError):
            self.gap(f"ARTIFACT_UNAVAILABLE:{path}")
            return None
        except OSError as error:
            raise Invalid(path, "rooted nonsymlink file", error.strerror) from error
        return Artifact(path, digest(raw), raw)

    def ref(self, ref, field):
        require(isinstance(ref, dict) and set(ref) == {"path", "sha256"}, field, "FileRef", ref)
        path, declared = ref["path"], ref["sha256"]
        require(isinstance(path, str) and PATH.fullmatch(path), f"{field}.path", "rooted FileRef path", path)
        require(isinstance(declared, str) and HASH.fullmatch(declared) and declared != "0" * 64,
                f"{field}.sha256", "nonplaceholder SHA-256", declared)
        artifact = self._read(path)
        if artifact is not None:
            require(artifact.sha256 == declared, f"{field}.sha256", declared, artifact.sha256)
            self.artifacts[path] = artifact
        return artifact

    def _inspect(self, candidate):
        bundle = strict_json(self.bundle.raw, "bundle")
        require(isinstance(bundle, dict), "bundle", "object", bundle)
        self.position = "json:/provenance" if "provenance" in bundle else None
        require(bundle.get("provenance") == "recorded", "bundle.provenance", "recorded", bundle.get("provenance"))
        self.position = "json:/provenance"
        manifest = bundle.get("manifest")
        refs = manifest.get("inputs") if isinstance(manifest, dict) else None
        contract = refs.get("contract") if isinstance(refs, dict) else None
        contract_hash = contract.get("sha256") if isinstance(contract, dict) else None
        revision = next((revision for revision, pins in PINS.items() if pins["contract"][1] == contract_hash), None)
        require(revision is not None, "manifest.inputs.contract.sha256", "approved FS01-I contract", contract_hash)
        self.revision = revision
        pins = {**PINS[revision], "input_schema": INPUT_SCHEMA_PIN}
        pins_dir = HERE / "independent" / "fs01" / revision
        local_bytes = {role: _local_pin(pins_dir / name, expected) for role, (name, expected) in pins.items()}
        decision_path = HERE.parents[1] / "docs/commander/force-suite-20261128/interface-decisions.md"
        _local_pin(decision_path, ADAPTER_DECISIONS)
        _local_pin(HERE / "independent/p1/source-manifest.json", SOURCE_MANIFEST)
        schema_check(bundle, strict_json(local_bytes["evidence_schema"], "evidence schema"), "bundle")
        self.position = "json:/check_report"
        require(bundle["check_report"] is None, "bundle.check_report", None, bundle["check_report"])
        self.manifest = manifest = bundle["manifest"]
        inputs = self._inputs(manifest, strict_json(local_bytes["input_schema"], "scenario schema"), pins)
        self.position = "json:/manifest"
        require(candidate is None or manifest["candidate"] == candidate, "manifest.candidate", candidate, manifest["candidate"])
        require(not manifest["dirty"], "manifest.dirty", False, manifest["dirty"])
        for name, length in (("candidate", 40), ("config_hash", 64), ("run_id", 64)):
            value = manifest[name]
            require(re.fullmatch(r"[0-9a-f]+", value) and len(value) == length,
                    f"manifest.{name}", f"{length} lowercase hex characters", value)
            if name != "run_id":
                require(value != "0" * length, f"manifest.{name}", "nonplaceholder hash", value)
        self.inputs_complete = not self.gaps
        if manifest["stop_reason"] != "END_CONDITION":
            self.gap(manifest["stop_reason"])
        self._manifest_range()
        self._streams(bundle["streams"])
        self._cuts(bundle)
        if inputs is not None:
            for row, _, locator in self.rows.values():
                self.position = locator
                require(row["delivered_us"] <= inputs["end"]["hard_end_us"], "trace.delivered_us",
                        f"at most {inputs['end']['hard_end_us']}", row["delivered_us"])

    def _inputs(self, manifest, schema, pins):
        refs = manifest["inputs"]
        self.position = "json:/manifest/inputs"
        for role, (_, expected) in pins.items():
            require(refs[role]["sha256"] == expected, f"inputs.{role}.role", expected, refs[role]["sha256"])
        independent = refs["independent_expectations"]
        if independent is None:
            self.gap("MISSING_INPUT:independent_expectations")
        else:
            require(independent["sha256"] in EXPECTATIONS, "inputs.independent_expectations.role",
                    sorted(EXPECTATIONS), independent["sha256"])
        binding_roles = ("contract", "input_schema", "evidence_schema", "profile", "scenario", "independent_expectations")
        files = {key: self.ref(refs[key], f"inputs.{key}") for key in binding_roles if refs[key] is not None}
        profile_file, scenario_file = files["profile"], files["scenario"]
        if all(files.get(role) is not None for role in binding_roles):
            self.binding = {
                "baseline_sha": BASELINE, "fs01_contract_sha": self.revision, "candidate_sha": manifest["candidate"],
                "source_manifest_sha256": SOURCE_MANIFEST, "expectations_sha256": independent["sha256"],
                "adapter_decisions_sha256": ADAPTER_DECISIONS, "contract_sha256": refs["contract"]["sha256"],
                "input_schema_sha256": refs["input_schema"]["sha256"], "evidence_schema_sha256": refs["evidence_schema"]["sha256"],
                "scenario_sha256": scenario_file.sha256, "profile_sha256": profile_file.sha256,
                "manifest_sha256": self.bundle.sha256, "backend": {"native-15": "native", "region-model": "region-model"}[manifest["backend_kind"]],
                **{key: manifest[key] for key in ("run_id", "attempt_id", "seeds", "dirty")},
            }
        for role in ("binaries", "toolchain", "lockfile"):
            artifact = self.ref(refs[role], f"inputs.{role}")
            if artifact is not None and role != "lockfile":
                self._chunks(artifact, f"inputs.{role}")
        if profile_file is not None:
            profile = strict_json(profile_file.raw, "profile")
            schema_check(profile, schema, "profile", "SuiteProfile")
            require(profile_file.sha256 == manifest["config_hash"], "manifest.config_hash", profile_file.sha256, manifest["config_hash"])
            self._profile_refs(profile, manifest)
        if scenario_file is None:
            return None
        scenario = strict_json(scenario_file.raw, "scenario")
        schema_check(scenario, schema, "scenario", "ScenarioInput")
        self.case_id = scenario["case_id"]
        require(scenario["provenance"] == "scenario", "scenario.provenance", "scenario", scenario["provenance"])
        for field in ("run_id", "seeds"):
            require(scenario[field] == manifest[field], f"manifest.{field}", scenario[field], manifest[field])
        if profile_file is not None:
            require(profile == scenario["profile"], "scenario.profile", profile, scenario["profile"])
        else:
            self._profile_refs(scenario["profile"], manifest)
        schedule = scenario["schedule"]
        if schedule is not None:
            require(schedule["file"]["sha256"] == FIXED_SCHEDULE, "scenario.schedule.role", FIXED_SCHEDULE, schedule["file"]["sha256"])
            require(scenario["seeds"] == {"fault": 20261128, "scheduler": 42, "workload": 42},
                    "scenario.schedule.seeds", "20261128/42/42", scenario["seeds"])
            self.ref(schedule["file"], "scenario.schedule.file")
        return scenario

    def _profile_refs(self, profile, manifest):
        for field in ("backend_kind", "limits"):
            require(profile[field] == manifest[field], f"manifest.{field}", profile[field], manifest[field])
        for field in ("registry", "public_config", "policy_history", "dep", "workload", "clock_and_links"):
            self.ref(profile[field], f"profile.{field}")

    def _chunks(self, artifact, field):
        # The local adapter uses .json for an ordered index and .jsonl for direct records.
        if not artifact.path.endswith(".json"):
            return [artifact]
        index = strict_json(artifact.raw, field)
        require(isinstance(index, list), field, "ordered FileRef array", index)
        return [self.ref(ref, f"{field}[{offset}]") for offset, ref in enumerate(index)]

    def _streams(self, streams):
        self.position = "json:/streams"
        for name, ref in streams.items():
            field = f"streams.{name}"
            self.position = f"json:/streams/{name}"
            if ref is None:
                self.gap(f"MISSING_STREAM:{name}")
                continue
            artifact = self.ref(ref, field)
            if artifact is None:
                self.gap(f"MISSING_STREAM:{name}")
                continue
            chunks = self._chunks(artifact, field)
            if all(chunk is not None and not chunk.raw for chunk in chunks):
                self.known_empty.append(name)
            if name == "trace":
                self._trace(chunks)
            elif name not in self.known_empty:
                for chunk in chunks:
                    if chunk is not None and chunk.raw and chunk.path.endswith(".jsonl"):
                        lines = chunk.raw.split(b"\n")
                        require(lines[-1] == b"", f"{field}.LF", "LF-terminated records", chunk.path)
                        for line in lines[:-1]:
                            strict_json(line, field)
                self.gap(f"OPAQUE_STREAM:{name}")

    def _trace(self, chunks):
        previous_tick = -1
        previous_seq = 0
        consecutive = True
        events, origins = {}, {}
        for chunk in chunks:
            if chunk is None:
                consecutive = False
                continue
            if not chunk.raw:
                continue
            if not chunk.path.endswith(".jsonl"):
                self.gap("OPAQUE_STREAM:trace")
                consecutive = False
                continue
            lines = chunk.raw.split(b"\n")
            self.position = chunk.locate(f"bytes:0:{len(chunk.raw)}")
            require(lines[-1] == b"", "trace.LF", "LF-terminated records", chunk.path)
            for line_number, line in enumerate(lines[:-1], 1):
                self.position = chunk.locate(f"line:{line_number}")
                row = strict_json(line, f"{chunk.path}:line:{line_number}")
                field = f"trace[{previous_seq + 1}]"
                require(isinstance(row, dict) and set(row) == TRACE_KEYS, field, sorted(TRACE_KEYS), row)
                for key in ("seq", "source_seq", "produced_us", "delivered_us"):
                    require(uint(row[key]), f"{field}.{key}", "u64 integer", row[key])
                for key in ("event_id", "source", "recipient"):
                    require(uint(row[key]) or isinstance(row[key], str) and row[key], f"{field}.{key}", "nonempty ID or u64", row[key])
                require(isinstance(row["kind"], str) and row["kind"], f"{field}.kind", "nonempty port event name", row["kind"])
                require(row["run_id"] == self.manifest["run_id"], f"{field}.run_id", self.manifest["run_id"], row["run_id"])
                require(row["outcome"] in OUTCOMES, f"{field}.outcome", OUTCOMES, row["outcome"])
                seq, tick = row["seq"], row["delivered_us"]
                limit = self.manifest["limits"]["max_events"]
                require(seq <= limit, f"{field}.seq", f"at most {limit}", seq)
                require(previous_seq < seq and (not consecutive or seq == previous_seq + 1),
                        f"{field}.seq", previous_seq + 1 if consecutive else f"above {previous_seq}", seq)
                require(tick >= max(previous_tick, row["produced_us"]), f"{field}.delivered_us",
                        f"at least {max(previous_tick, row['produced_us'])}", tick)
                if self.ref(row["raw_ref"], f"{field}.raw_ref") is None:
                    self.trace_raw_complete = False
                event, origin = row["event_id"], (row["source"], row["source_seq"])
                # A single source event can have separate attempts at multiple recipients.
                identity = (*origin, row["kind"], row["produced_us"], row["raw_ref"]["sha256"])
                require(events.setdefault(event, identity) == identity, f"{field}.original_event", events[event], identity)
                require(origins.setdefault(origin, event) == event, f"{field}.source_seq", origins[origin], event)
                self.rows[seq] = row, digest(line + b"\n"), chunk.locate(f"line:{line_number}")
                previous_seq, previous_tick, consecutive = seq, tick, True
        self.trace_complete = len(self.rows) == previous_seq and all(chunk is not None for chunk in chunks) and "OPAQUE_STREAM:trace" not in self.gaps

    def _manifest_range(self):
        start, last = self.manifest["start"], self.manifest["last"]
        if start is not None:
            self.position = "json:/manifest/start"
            require(start["seq"] == 1, "manifest.start.seq", 1, start["seq"])
        if start is not None and last is not None:
            self.position = "json:/manifest/last"
            for key in ("seq", "tick_us"):
                require(start[key] <= last[key], f"manifest.last.{key}", f"at least {start[key]}", last[key])
            if start["seq"] == last["seq"]:
                require(start == last, "manifest.last", start, last)

    def _cuts(self, bundle):
        manifest = self.manifest
        for key in ("start", "last"):
            point = manifest[key]
            self.position = f"json:/manifest/{key}"
            if self.trace_complete:
                seq = (1 if key == "start" else len(self.rows)) if self.rows else None
                require((point["seq"] if point is not None else None) == seq, f"manifest.{key}.seq", seq, point)
            elif key == "last" and point is not None and self.rows:
                seq = max(self.rows)
                require(point["seq"] >= seq and point["tick_us"] >= self.rows[seq][0]["delivered_us"],
                        "manifest.last", "at or after all available rows", point)
            self._event_point(point, f"manifest.{key}")
        snapshot = bundle["snapshot"]
        if snapshot is not None:
            self.position = "json:/snapshot"
            for key in ("run_id", "config_hash"):
                require(snapshot[key] == manifest[key], f"snapshot.{key}", manifest[key], snapshot[key])
            self._event_point(snapshot["through"], "snapshot.through", committed=True)
            for name, ref in snapshot["components"].items():
                self.ref(ref, f"snapshot.components.{name}")
            self.gap("UNVERIFIED_GOVERNANCE_REPLAY")
        frozen = bundle["frozen_prefix"]
        if frozen is not None:
            self.position = "json:/frozen_prefix"
            self._event_point(frozen["through"], "frozen_prefix.through", committed=True)
            self.ref(frozen["rows"], "frozen_prefix.rows")
            self.gap("UNVERIFIED_FROZEN_PREFIX")

    def _event_point(self, point, field, committed=False):
        if point is None:
            return
        require(point["event_sha256"] != "0" * 64, f"{field}.event_sha256", "nonplaceholder SHA-256", point["event_sha256"])
        matching = self.rows.get(point["seq"])
        if matching is None:
            require(not self.trace_complete, f"{field}.seq", "existing trace row", point["seq"])
            self.gap(f"UNVERIFIED_EVENT_POINT:{field}")
            return
        row, row_hash, _ = matching
        require(point["tick_us"] == row["delivered_us"], f"{field}.tick_us", row["delivered_us"], point["tick_us"])
        require(point["event_sha256"] == row_hash, f"{field}.event_sha256", row_hash, point["event_sha256"])
        require(not committed or row["outcome"] == "COMMITTED", f"{field}.outcome", "COMMITTED", row["outcome"])
