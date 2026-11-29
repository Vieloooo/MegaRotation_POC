"""Pack any supported JSONL trace and its referenced payloads for offline import.

The resulting fs06-replay-v1 JSON can be opened in the same viewer as a local
trace. A supplied archive root permits reading hash-bound FileRefs within it.
"""

import argparse
from hashlib import sha256
import json
from pathlib import Path
from tempfile import NamedTemporaryFile
import os

from actual_companion import strict_json
from generate import compact


def pack(source, output, archive=None):
    root = archive.resolve(strict=True) if archive else None
    if root is not None and not source.resolve(strict=True).is_relative_to(root):
        raise ValueError("the source trace must be inside --archive")
    if output.exists():
        raise ValueError(f"output already exists: {output}")
    if root is not None and output.resolve().is_relative_to(root):
        raise ValueError("write the packed trace outside its sealed archive")
    digest = sha256()
    offset = count = 0
    run_id = None
    previous_seq = previous_time = -1
    with NamedTemporaryFile(
        mode="w", encoding="utf-8", dir=output.parent, delete=False
    ) as tmp:
        name = Path(tmp.name)
        try:
            tmp.write(
                '{"version":"fs06-replay-v1","title":'
                + json.dumps(source.name)
                + ',"events":['
            )
            with source.open("rb") as stream:
                for line in stream:
                    digest.update(line)
                    start, offset = offset, offset + len(line)
                    if not line.strip():
                        continue
                    event = strict_json(line)
                    seq = event.get("seq", count + 1)
                    tick = event.get("delivered_us", event.get("tick_us"))
                    if (
                        type(seq) is not int
                        or type(tick) is not int
                        or seq <= previous_seq
                        or tick < previous_time
                        or tick < 0
                        or not isinstance(event.get("kind"), str)
                        or not event["kind"]
                    ):
                        raise ValueError(f"invalid event at byte {start}")
                    previous_seq, previous_time = seq, tick
                    if event.get("run_id") is not None:
                        if run_id is not None and run_id != event["run_id"]:
                            raise ValueError("mixed run IDs")
                        run_id = event["run_id"]
                    entry = dict(event)
                    entry["original_span"] = {
                        "path": source.name,
                        "byte_offset": start,
                        "byte_length": len(line),
                        "line_sha256": sha256(line).hexdigest(),
                    }
                    ref = event.get("raw_ref")
                    if root is not None and ref is not None:
                        rel = Path(ref["path"])
                        path = root / rel
                        if (
                            rel.is_absolute()
                            or path.resolve() != path
                            or not path.is_relative_to(root)
                            or not path.is_file()
                        ):
                            raise ValueError(
                                f"invalid archive reference at byte {start}"
                            )
                        raw = path.read_bytes()
                        if sha256(raw).hexdigest() != ref["sha256"]:
                            raise ValueError(f"payload digest mismatch: {rel}")
                        if rel.suffix == ".json":
                            entry["payload"] = strict_json(raw)
                    tmp.write(("," if count else "") + compact(entry))
                    count += 1
            if not count:
                raise ValueError("empty trace")
            tmp.write(
                '],"original_trace":'
                + compact(
                    {"name": source.name, "bytes": offset, "sha256": digest.hexdigest()}
                )
                + "}\n"
            )
            tmp.flush()
            os.link(name, output)
        finally:
            name.unlink(missing_ok=True)
    print(f"{output}: {count} events")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--trace", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument(
        "--archive", type=Path, help="optional root for trace row raw_ref paths"
    )
    args = parser.parse_args()
    pack(args.trace, args.output, args.archive)
