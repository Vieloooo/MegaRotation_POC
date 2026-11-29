"""Read the frozen v1 evidence envelope and retain original evidence locations."""

import hashlib
import json
import re
from dataclasses import dataclass
from pathlib import Path, PurePosixPath

from jsonschema import Draft202012Validator

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
HASH = re.compile(r"[0-9a-f]{64}")
NONZERO = "0" * 64
U64 = (1 << 64) - 1
OUTCOMES = {"COMMITTED", "WAIT", "REJECT", "REPLAY"}
KINDS = ("force", "resume", "expire", "session_end", "espresso")
NEXT_REGULAR_STOP = "both_d_verify_next_regular"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def uint(value):
    return type(value) is int and 0 <= value <= U64


def unique(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("duplicate JSON field")
    return result


def decode(data):
    def invalid(token):
        raise ValueError(f"nonfinite JSON number {token}")

    return json.loads(data.decode("utf-8"), object_pairs_hook=unique, parse_constant=invalid)


@dataclass(frozen=True)
class Original:
    path: Path
    relative: str
    raw: bytes
    sha256: str

    def loc(self, record="whole file"):
        return {"artifact": self.relative, "record": record}


class Archive:
    def __init__(self, root):
        self.root = root.resolve(strict=True)

    def read(self, locator):
        relative = PurePosixPath(locator)
        if (not re.fullmatch(r"[A-Za-z0-9._/-]+", locator) or relative.is_absolute()
                or ".." in relative.parts or relative.as_posix() != locator or locator == "."):
            raise ValueError(f"noncanonical artifact path {locator!r}")
        path = self.root / relative
        if path.resolve() != path or not path.is_file():
            raise FileNotFoundError(locator)
        data = path.read_bytes()
        return Original(path, locator, data, digest(data))

    def ref(self, ref):
        if not isinstance(ref, dict) or set(ref) != {"path", "sha256"}:
            raise ValueError("expected exact FileRef")
        claimed = ref["sha256"]
        if not isinstance(claimed, str) or not HASH.fullmatch(claimed) or claimed == NONZERO:
            raise ValueError("expected nonzero SHA-256")
        result = self.read(ref["path"])
        if result.sha256 != claimed:
            raise ValueError(f"SHA-256 mismatch at {result.relative}: got {result.sha256}")
        return result


def l1_position(value):
    if (not isinstance(value, dict) or set(value) != {"block", "tx", "log"}
            or not all(uint(x) for x in value.values())):
        raise ValueError("expected L1 block/tx/log position")
    return tuple(value[key] for key in ("block", "tx", "log"))


def position(value):
    if not isinstance(value, str) or not re.fullmatch(r"[0-9a-f]+", value):
        raise ValueError("expected canonical lowercase position hex")
    raw = bytes.fromhex(value)
    if len(raw) < 11 or raw[:2] != b"\x00\x01":
        raise ValueError("position codec version")
    key, tag = int.from_bytes(raw[2:10], "big"), raw[10]
    widths = (3, 3, 1, 2, 1)
    if tag >= len(widths) or len(raw) != 11 + 8 * widths[tag]:
        raise ValueError("position tag or index length")
    indexes = tuple(int.from_bytes(raw[i:i+8], "big") for i in range(11, len(raw), 8))
    return key, KINDS[tag], indexes


def order(pos):
    key, kind, indexes = pos
    return key, (0, 0, 1, 2, 3)[KINDS.index(kind)], indexes


@dataclass
class Event:
    row: dict
    location: dict
    raw: Original | None = None
    ack: Original | None = None
    outcome: Original | None = None
    position: tuple | None = None

    @property
    def tick(self):
        return self.row["delivery"]["delivered_tick_us"]

    @property
    def reader(self):
        return self.row["recipient"]

    def at(self):
        result = {"event_id": str(self.row["delivery"]["event_id"]), "hub_tick_us": self.tick,
                  "reader_id": self.reader}
        if self.position:
            key, kind, indexes = self.position
            result.update(public_key_us=key, position={"kind": kind, "index": list(indexes)})
        return result


def event_row(row, run_id, location):
    fields = {"schema_version", "run_id", "seq", "producer", "recipient", "kind", "delivery",
              "tie_rank", "public_key_us", "replay_position", "l1_position", "local_clock",
              "raw_ref", "committed_ack_ref", "outcome", "outcome_ref"}
    if (not isinstance(row, dict) or set(row) != fields or type(row["schema_version"]) is not int
            or row["schema_version"] != 1 or row["run_id"] != run_id or not uint(row["seq"])
            or any(not isinstance(row[k], str) or not row[k] for k in ("producer", "recipient", "kind"))
            or row["outcome"] not in OUTCOMES or not HASH.fullmatch(row["tie_rank"])):
        raise ValueError("invalid EventRecord v1 identity or shape")
    delivery = row["delivery"]
    if (not isinstance(delivery, dict) or set(delivery) != {
            "event_id", "producer_seq", "produced_tick_us", "delivered_tick_us", "causal_wave"}
            or not all(uint(x) for x in delivery.values())
            or delivery["produced_tick_us"] > delivery["delivered_tick_us"]):
        raise ValueError("invalid delivery coordinates")
    clock = row["local_clock"]
    if clock is not None and (
            not isinstance(clock, dict) or set(clock) != {"local_us", "sample_seq", "lease_end_tick_us"}
            or type(clock["local_us"]) is not int or not -(1 << 63) <= clock["local_us"] < 1 << 63
            or not uint(clock["sample_seq"]) or not uint(clock["lease_end_tick_us"])):
        raise ValueError("invalid local clock coordinates")
    result = Event(row, location)
    key = row["public_key_us"]
    if key is not None and not uint(key):
        raise ValueError("invalid public key")
    if row["l1_position"] is not None:
        l1_position(row["l1_position"])
    if row["replay_position"] is not None:
        result.position = position(row["replay_position"])
        if key != result.position[0]:
            raise ValueError("public key differs from replay position")
        if result.position[1] in ("force", "resume") and (
                row["l1_position"] is None or l1_position(row["l1_position"]) != result.position[2]):
            raise ValueError("control replay identity differs from L1 position")
    return result


def scenario_files(archive, locator):
    schema = decode((REPO / "poc/scenarios/resume-suite/schema.json").read_bytes())
    scenario_blob = archive.ref(locator)
    scenario = decode(scenario_blob.raw)
    if scenario.get("end", {}).get("stop") == NEXT_REGULAR_STOP:
        stops = schema["$defs"]["End"]["properties"]["stop"]["enum"]
        if NEXT_REGULAR_STOP not in stops:
            stops.append(NEXT_REGULAR_STOP)
    Draft202012Validator(schema).validate(scenario)
    profile_blob = archive.ref(scenario["profile"])
    profile = decode(profile_blob.raw)
    Draft202012Validator(schema).evolve(schema=schema["$defs"]["Profile"]).validate(profile)
    materials = {key: archive.ref(ref) for key, ref in profile["materials"].items()}
    binding = {"scenario": scenario_blob.sha256, "profile": profile_blob.sha256,
               "materials": {key: blob.sha256 for key, blob in materials.items()}}
    input_sha = digest(json.dumps(binding, sort_keys=True, separators=(",", ":")).encode("utf-8"))
    return scenario, profile, materials, input_sha
