"""File-backed views for verifying a complete long archive with the normal decoders."""
from array import array
from collections import Counter, defaultdict
from contextlib import ExitStack, contextmanager
from hashlib import sha256
import mmap
import re
import struct

from common import Artifact, hex_bytes, json_value, need
from evidence import OUTCOMES, TRACE_KEYS, uint


@contextmanager
def mapped(blob):
    """Open a seekable raw byte view of one previously pinned, immutable file."""
    with blob.path.open("rb") as stream:
        with mmap.mmap(stream.fileno(), 0, access=mmap.ACCESS_READ) as raw:
            original = Artifact(blob.path, raw, blob.sha256)
            need(sha256(raw).hexdigest() == blob.sha256, "mapped original differs from approved bytes", original)
            try:
                yield original
            finally:
                need(sha256(raw).hexdigest() == blob.sha256, "mapped original changed during verification", original)


class FileRef(Artifact):
    """Verify large/indexed file contents without retaining all sibling payloads."""
    def __init__(self, path, checksum, size):
        object.__setattr__(self, "path", path)
        object.__setattr__(self, "sha256", checksum)
        object.__setattr__(self, "size", size)

    def loc(self, offset=0, length=None, **fields):
        length = self.size - offset if length is None else length
        need(0 <= offset <= offset + length <= self.size, "byte range outside original")
        return {"absolute_original_path": str(self.path), "sha256": self.sha256,
                "byte_offset": offset, "byte_length": length, **fields}

    @property
    def raw(self):
        raw = self.path.read_bytes()
        need(len(raw) == self.size and sha256(raw).hexdigest() == self.sha256,
             "indexed original changed after lookup", self.loc())
        return raw

    def json(self):
        return json_value(self.raw, self.loc())


class _Event(dict):
    """Load a validated trace attachment only when the consumer uses that field."""
    def __init__(self, archive, row, loc):
        super().__init__(row=row, loc=loc)
        self.archive = archive

    def __missing__(self, field):
        if field == "raw":
            value = self.archive.ref(self["row"]["raw_ref"])
        elif field == "data":
            value = self["raw"].json()
        else:
            raise KeyError(field)
        self[field] = value
        return value


class TraceEvents:
    """Offsets into the LF-framed original; select a kind before resolving payloads."""
    def __init__(self, archive, tape, view):
        self.archive, self.tape, self.view = archive, tape, view
        self.by_kind = defaultdict(lambda: array("Q"))
        self.ordered = array("Q")

    def append(self, kind, offset):
        self.by_kind[kind].append(offset)
        self.ordered.append(offset)

    def _events(self, offsets):
        for at in offsets:
            end = self.view.find(b"\n", at)
            row = json_value(self.view[at:end])
            yield _Event(self.archive, row, self.tape.loc(at, end + 1 - at, trace_seq=row["seq"]))

    def select(self, *kinds):
        if len(kinds) == 1:
            offsets = self.by_kind[kinds[0]]
        else:
            from heapq import merge
            offsets = merge(*(self.by_kind[kind] for kind in kinds))
        return self._events(offsets)

    def __iter__(self):
        return self._events(self.ordered)


def trace(tape, archive, manifest, hard_end, wanted):
    """Validate the recorded G1 writer's sequence, monotone time, and every raw ref."""
    raw = tape.raw
    events = TraceEvents(archive, tape, raw)
    kinds, outcomes, source_seq = Counter(), Counter(), Counter()
    exceptions, points = [], {}
    seq, start, last_tick = 0, 0, -1
    while start < len(raw):
        seq += 1
        end = raw.find(b"\n", start)
        need(end >= start, "truncated controlled trace", tape.loc(start))
        line = raw[start:end + 1]
        loc = tape.loc(start, len(line), trace_seq=seq)
        row = json_value(line, loc)
        need(isinstance(row, dict) and set(row) == TRACE_KEYS, "trace row shape", loc)
        need(all(isinstance(row[k], str) and row[k] for k in ("kind", "source", "recipient"))
             and row["run_id"] == manifest["run_id"] and row["outcome"] in OUTCOMES,
             "trace source/recipient/outcome identity", loc)
        source_seq[row["source"]] += 1
        need(all(uint(row[k]) for k in ("event_id", "seq", "source_seq", "produced_us", "delivered_us"))
             and seq == row["seq"] == row["event_id"]
             and row["source_seq"] == source_seq[row["source"]]
             and row["produced_us"] <= row["delivered_us"] <= hard_end
             and last_tick <= row["delivered_us"], "trace sequence or time disagrees with writer format", loc)
        last_tick = row["delivered_us"]
        # Verify every material, including those not selected for semantic decoding.
        original = archive.ref(row["raw_ref"])
        original.json()
        kind = row["kind"]
        if kind in wanted:
            events.append(kind, start)
        kinds[kind] += 1
        outcomes[row["outcome"]] += 1
        if row["outcome"] != "COMMITTED":
            exceptions.append({"seq": seq, "kind": kind, "outcome": row["outcome"],
                               "tick_us": last_tick, "trace": loc, "detail": original.loc()})
        if seq == 1 or end + 1 == len(raw):
            point = {"seq": seq, "tick_us": last_tick, "event_sha256": sha256(line).hexdigest()}
            if seq == 1:
                points["start"] = point
            if end + 1 == len(raw):
                points["last"] = point
        start = end + 1
    need(points == {key: manifest[key] for key in ("start", "last")} and seq <= manifest["limits"]["max_events"],
         "long trace count/endpoint hash", tape.loc())
    return events, {**points, "original": tape.loc(), "outcomes": dict(outcomes),
                    "kinds": dict(kinds), "non_committed": exceptions}


def _witness_tables(indexed, wire, native):
    tables, checked = {}, set()
    pattern = re.compile(r"runtime/worker-(\d+)/witness(?:-([a-f0-9]{64}))?$")
    for name, blob in indexed.items():
        match = pattern.fullmatch(name)
        if not match:
            continue
        pid, suffix = int(match[1]), match[2]
        head = indexed.get(name + ".head")
        need(head is not None, "witness head unavailable", blob.loc())
        hashes = bytearray()
        with mapped(blob) as original:
            owner = None
            cid = None
            for seq, row, checksum, loc in native._ledger_records(original, wire, "witness"):
                identity = row["identity"]
                row_owner = hex_bytes(identity["run_id"], 32), hex_bytes(identity["config_hash"], 32), identity["worker"]
                if owner is None:
                    owner = row_owner
                    policy = row["entries"][0]
                    scope = policy["value"]["config"]
                    need(policy["entry"] == "policy" and (hex_bytes(scope["run_id"], 32),
                         hex_bytes(scope["config_hash"], 32), scope["worker"]) == owner, "witness initial policy", loc)
                    cid = hex_bytes(scope["cid"], 32).hex()
                need(row_owner == owner and row_owner[2] == pid, "witness record owner changed", loc)
                hashes.extend(checksum)
            need(owner is not None and suffix in (None, cid) and (pid, cid) not in tables, "wrong witness namespace", original)
            headloc = native._head(original, head, owner, "witness", len(hashes)//32, hashes[-32:], wire)
        tables[pid, cid] = hashes, owner, {"body": blob.loc(), "head": headloc, "records": len(hashes)//32}, suffix is None
        checked.update((name, name + ".head"))
    return tables, checked


def native_joins(tape, tape_path, indexed, events, wire, proto, run, native):
    """Walk frame and per-worker durable records once. Keep only the outstanding grant per worker."""
    witnesses, checked = _witness_tables(indexed, wire, native)
    roots, owners, last, pending = {}, {}, {}, {}
    chain, frame_count, joins = sha256(), 0, 0
    cursor = 0
    last_step = 0
    with ExitStack() as stack:
        for name, blob in indexed.items():
            match = re.fullmatch(r"runtime/worker-(\d+)/root-step", name)
            if match:
                pid = int(match[1])
                original = stack.enter_context(mapped(blob))
                roots[pid] = original, iter(native._ledger_records(original, wire, record_limit=32*1024*1024)), name
                checked.add(name)
        need(set(roots) == set(range(15)), "expected 15 original worker root journals")
        for event in events.select("Grant", "AckCommitted"):
            loc = tape.loc(cursor, min(9, len(tape.raw)-cursor))
            need(len(tape.raw) - cursor >= 9, "missing frame header", loc)
            direction, pid, size = struct.unpack_from(">BII", tape.raw, cursor)
            at = cursor + 9
            need(0 < size <= native.FRAME_LIMIT and at+size <= len(tape.raw), "frame size/extent", loc)
            slot = {at: (direction, pid, tape.raw[at:at+size])}
            key, item = native._frame_event(event, tape, tape_path, slot, proto, wire, run)
            need(not slot and event["row"]["outcome"] == "COMMITTED", "native frame pointer/outcome", loc)
            cursor, frame_count = at+size, frame_count+1
            if direction == 0:
                need(pid not in pending and uint(key[2]) and key[2] == last_step + 1,
                     "grant sequence or outstanding worker Ack", loc)
                last_step = key[2]
                pending[pid] = key, item
                continue
            previous = pending.pop(pid, None)
            need(previous and previous[0] == key and previous[1][0]["binding"] == item[0]["binding"],
                 "Ack does not match this worker's outstanding Grant", loc)
            original, records, name = roots[pid]
            seq, disk, checksum, root_loc = next(records, (None, None, None, None))
            pointer = item[1]["root_step"]
            need(seq is not None and pointer["path"] == name and pointer["record"] == seq and pointer["codec"] == native.ROOT_CODEC,
                 "missing or misbound indexed native root", loc)
            private = hex_bytes(disk["m1_dispatch"]["frame"])
            need(private and (len(private) <= native.FRAME_LIMIT or private[0] == 1 and len(private) <= 4*1024*1024)
                 and (root_loc["byte_length"] - 48 <= native.ROOT_LIMIT or private[0] == 1),
                 "long-only installation envelope/root-record bound", root_loc)
            joined = native._join_root(disk, checksum, root_loc, previous[1], item, key[3], wire)
            ident = item[0]["binding"]
            owner = hex_bytes(ident["run_id"], 32), hex_bytes(ident["config_hash"], 32), pid
            need(owners.setdefault(pid, owner) == owner, "worker root identity changed", loc)
            wt = witnesses.get((pid, key[3].hex()))
            receipt = joined["carried_witness_receipt"]
            wseq, whash = receipt["sequence"], receipt["hash"]
            need(wt is not None and wt[1] == owner and uint(wseq) and wseq > 0 and
                 wt[0][(wseq-1)*32:wseq*32].hex() == whash, "Ack witness CID/sequence/hash mismatch", loc)
            last[pid] = seq, checksum
            chain.update(struct.pack(">IQ", pid, seq) + checksum)
            joins += 1
        need(cursor == len(tape.raw) and not pending, "unconsumed frame or unacknowledged Grant", tape.loc())
        summary = []
        for pid, (original, records, name) in sorted(roots.items()):
            need(next(records, None) is None and pid in last, "unjoined original root record", original)
            seq, checksum = last[pid]
            head = indexed.get(name+".head")
            need(head is not None, "missing root head", original)
            headloc = native._head(original, head, owners[pid], "root-step", seq, checksum, wire)
            checked.add(name+".head")
            scopes = {cid: table[2] for (worker,cid), table in witnesses.items() if worker == pid}
            primary = next((table[2] for (worker,_), table in witnesses.items() if worker == pid and table[3]), None)
            summary.append({"pid":pid,"records":seq,"body":original.loc(),"head":headloc,
                            "witness":primary,"witnesses_by_cid":scopes})
    return {"frames":frame_count,"grants":joins,"ack_committed":joins,"ack_root_joins":joins,"roots":summary,
            "ordered_root_join_sha256":chain.hexdigest(),
            "join_hash_encoding":"per original Ack order: BE32 PID, BE64 root sequence, 32-byte root-record checksum",
            "unjoined_indexed_roots":[],"unpaired_grants":[],
            "other_identity_material_hash_bound_only":[blob.loc() for n,blob in indexed.items() if n not in checked],
            "native_binding_config_hashes":sorted({owner[1].hex() for owner in owners.values()}),
            "final_heads_witness_files_and_hub_release_verified":False}
