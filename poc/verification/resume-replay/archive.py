"""Read byte-pinned archive inputs and preserve original event coordinates."""

import hashlib
import json
import re
from pathlib import Path, PurePosixPath


HASH = re.compile(r"[0-9a-f]{64}\Z")


def require(condition, message):
    if not condition:
        raise ValueError(message)


def safe_file(root, value):
    path = PurePosixPath(value)
    require(not path.is_absolute() and path.parts and ".." not in path.parts, f"source path outside archive: {value}")
    result = root.joinpath(*path.parts).resolve(strict=True)
    require(result.is_relative_to(root) and result.is_file(), f"source path outside archive: {value}")
    return result


def verified_file(root, ref):
    value = ref["path"]
    require(isinstance(value, str) and HASH.fullmatch(ref["sha256"]), f"invalid FileRef: {ref}")
    path = safe_file(root, value)
    size = path.stat().st_size
    require(ref.get("bytes", ref.get("size_bytes", size)) == size, f"size mismatch: {path}")
    return path, {"path": value, "sha256": ref["sha256"], "bytes": size}


def checked_bytes(root, ref):
    path, pin = verified_file(root, ref)
    data = path.read_bytes()
    require(hashlib.sha256(data).hexdigest() == pin["sha256"], f"SHA-256 mismatch: {path}")
    return data, pin


def checked_lines(root, ref):
    path, pin = verified_file(root, ref)
    digest = hashlib.sha256()
    start = 0
    with path.open("rb") as stream:
        for raw in stream:
            digest.update(raw)
            end = start + len(raw)
            require(raw.endswith(b"\n"), f"unterminated line: {path}:{start}")
            yield json.loads(raw), start, end, raw
            start = end
    require(start == pin["bytes"] and digest.hexdigest() == pin["sha256"], f"SHA-256 mismatch: {path}")


def check_order(row, tick, last):
    seq = row["seq"]
    require(type(seq) is int and type(tick) is int and seq > last[0] and tick >= 0 and tick >= last[1],
            f"sequence or virtual time out of order: {seq!r}, {tick!r} after {last}")
    return seq, tick


class Archive:
    def __init__(self, root, manifest):
        self.root = root
        self.used = {}
        self.index = {}
        self.verified = set()
        index = manifest["runtime_files"]
        for row, *_ in self.lines(index):
            path = row["path"]
            require(path not in self.index, f"duplicate archive member: {path}")
            self.index[path] = row

    def pin(self, ref):
        path, pin = verified_file(self.root, ref)
        if ref["path"] in self.index:
            trusted = self.index[ref["path"]]
            require(pin["sha256"] == trusted["sha256"] and pin["bytes"] == trusted["size_bytes"],
                    f"FileRef differs from runtime index: {path}")
        self.used[pin["path"]] = pin
        return path, pin

    def json(self, ref):
        path, pin = self.pin(ref)
        blob = path.read_bytes()
        require(hashlib.sha256(blob).hexdigest() == pin["sha256"], f"SHA-256 mismatch: {path}")
        self.verified.add((pin["path"], pin["sha256"]))
        return json.loads(blob)

    def lines(self, ref):
        self.pin(ref)
        return checked_lines(self.root, ref)

    def verify(self, ref):
        path, pin = self.pin(ref)
        key = pin["path"], pin["sha256"]
        if key not in self.verified:
            with path.open("rb") as stream:
                require(hashlib.file_digest(stream, "sha256").hexdigest() == pin["sha256"], f"SHA-256 mismatch: {path}")
            self.verified.add(key)
        return pin
