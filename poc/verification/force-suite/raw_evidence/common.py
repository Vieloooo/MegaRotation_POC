"""Pinned original bytes and byte locators for the two finite P3 archives."""

from dataclasses import dataclass
from hashlib import sha256
import importlib.util
import json
import math
from pathlib import Path, PurePosixPath
import re
import sys

HERE = Path(__file__).resolve().parent
POC = HERE.parents[2]
SOURCE_PINS = HERE.parent / "independent/p3/source-bindings.json"
SOURCE_PINS_SHA = "f7a2f8d1ab1f3e44527860c7bd9320b11555e08aa4a44502e471926a97f9fbdc"
INVENTORIES = {"native": "fs01/r2a/verification", "inbox": "fs03/tester-a952925"}
HEX = re.compile(r"[0-9a-f]+")


class Missing(ValueError):
    pass


class Rejected(ValueError):
    def __init__(self, field, locator=None):
        super().__init__(field)
        self.locator = locator


def need(condition, field, location=None):
    if not condition:
        if isinstance(location, Artifact):
            location = location.loc() if location.raw else None
        raise Rejected(field, location)


def digest(raw):
    return sha256(raw).hexdigest()


def hex_bytes(value, width=None):
    if isinstance(value, str):
        text = value.removeprefix("0x")
        need(not text or HEX.fullmatch(text) and len(text) % 2 == 0, "noncanonical hexadecimal bytes")
        value = bytes.fromhex(text)
    elif isinstance(value, list):
        need(all(type(v) is int and 0 <= v <= 255 for v in value), "noncanonical byte array")
        value = bytes(value)
    need(isinstance(value, bytes) and (width is None or len(value) == width), f"expected bytes of width {width}")
    return value


def _unique(pairs):
    result = {}
    for key, item in pairs:
        need(key not in result, f"duplicate JSON key {key}")
        result[key] = item
    return result


def _finite(value):
    parsed = float(value)
    need(math.isfinite(parsed), "nonfinite JSON number")
    return parsed


DECODER = json.JSONDecoder(object_pairs_hook=_unique, parse_constant=_finite, parse_float=_finite)


def json_value(raw, location=None):
    try:
        return DECODER.decode(raw.decode("utf-8"))
    except (ValueError, RecursionError) as error:
        need(False, f"invalid JSON: {error}", location)


@dataclass(frozen=True)
class Artifact:
    path: Path
    raw: bytes
    sha256: str

    def loc(self, offset=0, length=None, **identity):
        if length is None:
            length = len(self.raw) - offset
        need(0 <= offset < offset + length <= len(self.raw), "invalid original byte locator")
        return {"absolute_original_path": str(self.path), "sha256": self.sha256,
                "byte_offset": offset, "byte_length": length, **identity}

    def json(self):
        return json_value(self.raw, self if self.raw else None)


def read(path):
    try:
        raw = path.read_bytes()
    except (FileNotFoundError, PermissionError) as error:
        raise Missing(str(path)) from error
    return Artifact(path, raw, digest(raw))


def json_array(artifact):
    """Return decoded array members and original UTF-8 spans, without re-encoding rows."""
    try:
        text = artifact.raw.decode("utf-8")
        ascii_only = text.isascii()
        at = len(text) - len(text.lstrip(" \t\r\n"))
        need(text[at:at+1] == "[", "expected a JSON array", artifact)
        at += 1
        rows = []
        while True:
            begin = at + len(text[at:]) - len(text[at:].lstrip(" \t\r\n"))
            if text[begin:begin+1] == "]" and not rows:
                at = begin
                break
            value, end = DECODER.raw_decode(text, begin)
            start_byte = begin if ascii_only else len(text[:begin].encode())
            length = end - begin if ascii_only else len(text[begin:end].encode())
            rows.append((value, artifact.loc(start_byte, length)))
            at = end + len(text[end:]) - len(text[end:].lstrip(" \t\r\n"))
            if text[at:at+1] == "]":
                break
            need(text[at:at+1] == ",", "invalid JSON array separator", artifact)
            at += 1
        need(not text[at+1:].strip(" \t\r\n"), "trailing JSON bytes", artifact)
        return rows
    except (UnicodeDecodeError, json.JSONDecodeError, RecursionError) as error:
        raise Rejected(f"invalid JSON array: {error}", artifact.loc() if artifact.raw else None) from error


class Pins:
    def __init__(self, path=SOURCE_PINS):
        blob = read(path.resolve())
        need(blob.sha256 == SOURCE_PINS_SHA, "P3 source bindings hash mismatch", blob)
        self.source = blob
        self.data = blob.json()

    def entry(self, suffix):
        entries = [item for item in self.data["files"] if item["path"].endswith("/" + suffix)]
        need(len(entries) == 1, f"no unique source pin for {suffix}", self.source)
        return entries[0]

    def bound(self, suffix, path):
        item = self.entry(suffix)
        blob = read(path.resolve())
        need((blob.sha256, len(blob.raw)) == (item["sha256"], item["bytes"]), f"source pin mismatch for {suffix}", blob)
        return blob


class Archive:
    """An explicitly supplied native or Inbox root with a sealed relative inventory."""

    def __init__(self, root, section, pins, *, fixture_inventory_sha256=None):
        self.root = root.resolve()
        self.section = section
        self.pins = pins
        self.prefix = INVENTORIES[section]
        self.fixture_only = fixture_inventory_sha256 is not None
        path = self.root / "SHA256SUMS"
        if self.fixture_only:
            self.inventory = read(path)
            need(self.inventory.sha256 == fixture_inventory_sha256, "fixture inventory hash mismatch", self.inventory)
        else:
            self.inventory = pins.bound(self.prefix + "/SHA256SUMS", path)
        self.entries = {}
        self.cache = {}
        for line in self.inventory.raw.decode("utf-8").splitlines():
            matched = re.fullmatch(r"([0-9a-f]{64})  \./(.+)", line)
            need(matched is not None, "malformed archive inventory row", self.inventory)
            checksum, key = matched.groups()
            self._path(key)
            need(key not in self.entries, "duplicate archive inventory locator", self.inventory)
            self.entries[key] = checksum

    def _path(self, relative):
        key = PurePosixPath(relative)
        need(relative == key.as_posix() and not key.is_absolute() and relative != "."
             and ".." not in key.parts and "\\" not in relative and "\0" not in relative,
             "escaped or ambiguous archive locator", self.inventory)
        return self.root.joinpath(*key.parts)

    def file(self, relative):
        path = self._path(relative)
        need(relative in self.entries, f"file absent from archive inventory: {relative}", self.inventory)
        need(path.resolve() == path, f"symlinked archive locator: {relative}", self.inventory)
        if relative not in self.cache:
            blob = read(path)
            need(blob.sha256 == self.entries[relative], f"archive file hash mismatch: {relative}", blob if blob.raw else self.inventory)
            if not self.fixture_only:
                matches = [item for item in self.pins.data["files"] if item["path"].endswith(f"/{self.prefix}/{relative}")]
                if matches:
                    need((blob.sha256, len(blob.raw)) == (matches[0]["sha256"], matches[0]["bytes"]), f"independently pinned bytes differ: {relative}", blob)
            self.cache[relative] = blob
        return self.cache[relative]

    def ref(self, ref, prefix=""):
        need(isinstance(ref, dict) and set(ref) == {"path", "sha256"}, "invalid stage FileRef", self.inventory)
        blob = self.file(prefix + ref["path"])
        need(blob.sha256 == ref["sha256"], "stage FileRef hash mismatch", blob)
        return blob


def shared_module(pins, path, name):
    bound = pins.bound(path, POC / path)
    spec = importlib.util.spec_from_file_location(name, bound.path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module, bound.loc()
