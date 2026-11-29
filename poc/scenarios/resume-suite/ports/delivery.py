"""Own the independently stoppable Batcher child. The caller owns L1 and virtual time."""

from __future__ import annotations

from hashlib import sha256
import json
from pathlib import Path
import selectors
import subprocess
from typing import Any, Sequence


class BatcherProcess:
    """One private JSON-lines channel to the run's Batcher, with no RPC/mine endpoint.

    The child opens the same journal on every start and announces its PID and identity.
    The runner calls start/stop at committed virtual fault events and archives the returned
    receipts. The timeout is a host failure limit, independent of protocol time.
    """

    def __init__(
        self,
        command: Sequence[str],
        journal: Path,
        identity: str,
        evidence: Path,
        startup: dict[str, Any],
        timeout_s: float = 10.0,
    ):
        if not command or not identity or timeout_s <= 0:
            raise ValueError("invalid Batcher process configuration")
        self._command = tuple(command)
        self._journal = journal.resolve()
        self._identity = identity
        self._evidence = evidence.resolve()
        self._timeout_s = timeout_s
        self._startup = startup
        self._child: subprocess.Popen[bytes] | None = None
        self._channel = bytearray()
        self._generation = 0

    @property
    def pid(self) -> int | None:
        child = self._child
        return child.pid if child is not None and child.poll() is None else None

    def start(self, tick_us: int) -> dict[str, Any]:
        if self._child is not None:
            raise RuntimeError("reap the current Batcher child before reopening")
        self._generation += 1
        self._evidence.mkdir(parents=True, exist_ok=True)
        self._journal.mkdir(parents=True, exist_ok=True)
        self._channel.clear()
        stderr_path = self._evidence / f"batcher-{self._generation}.stderr"
        with stderr_path.open("xb") as diagnostics:
            self._child = subprocess.Popen(
                (*self._command, str(self._journal), self._identity),
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=diagnostics,
            )
        try:
            assert self._child.stdin is not None
            self._child.stdin.write(json.dumps(self._startup).encode() + b"\n")
            self._child.stdin.flush()
            hello = self._reply()
            if (
                hello.get("event") != "opened"
                or hello.get("pid") != self._child.pid
                or hello.get("identity") != self._identity
                or hello.get("journal") != str(self._journal)
            ):
                raise RuntimeError("Batcher reopened with conflicting identity")
            return self._receipt(tick_us, self._child.pid, "opened", hello=hello)
        except BaseException:
            self._reap()
            raise

    def request(self, seq: int, operation: str, material: dict[str, Any]) -> dict[str, Any]:
        child = self._child
        if child is None or child.poll() is not None:
            raise RuntimeError("Batcher is stopped")
        if seq <= 0 or not operation:
            raise ValueError("invalid controlled Batcher request")
        assert child.stdin is not None
        child.stdin.write(
            json.dumps({"seq": seq, "op": operation, "material": material}).encode() + b"\n"
        )
        child.stdin.flush()
        result = self._reply()
        if result.get("seq") != seq:
            raise RuntimeError("Batcher reply sequence differs")
        return result

    def stop(self, tick_us: int) -> dict[str, Any]:
        if self._child is None:
            raise RuntimeError("Batcher has no child to reap")
        pid, exit_code = self._reap()
        return self._receipt(tick_us, pid, "exited", exit_code=exit_code)

    def close(self) -> None:
        if self._child is not None:
            self._reap()

    def _reap(self) -> tuple[int, int]:
        child = self._child
        assert child is not None
        if child.poll() is None:
            child.kill()
        exit_code = child.wait(timeout=self._timeout_s)
        assert child.stdin is not None and child.stdout is not None
        child.stdin.close()
        child.stdout.close()
        self._child = None
        return child.pid, exit_code

    def _reply(self) -> dict[str, Any]:
        child = self._child
        assert child is not None and child.stdout is not None
        with selectors.DefaultSelector() as events:
            events.register(child.stdout, selectors.EVENT_READ)
            while b"\n" not in self._channel:
                if not events.select(self._timeout_s):
                    raise TimeoutError("Batcher host reply deadline")
                block = child.stdout.read1(65536)
                if not block:
                    raise RuntimeError(f"Batcher child closed its reply channel: {child.poll()}")
                self._channel.extend(block)
        row, _, self._channel = self._channel.partition(b"\n")
        reply = json.loads(row)
        if not isinstance(reply, dict):
            raise RuntimeError("invalid Batcher reply")
        return reply

    def _receipt(self, tick_us: int, pid: int, event: str, **extra: Any) -> dict[str, Any]:
        hashes = {
            str(path.relative_to(self._journal)): sha256(path.read_bytes()).hexdigest()
            for path in sorted(self._journal.rglob("*"))
            if path.is_file()
        }
        return {
            "event": event,
            "tick_us": tick_us,
            "generation": self._generation,
            "pid": pid,
            "identity": self._identity,
            "journal": str(self._journal),
            "journal_sha256": hashes,
            **extra,
        }
