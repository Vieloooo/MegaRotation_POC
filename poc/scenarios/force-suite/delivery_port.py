"""Release a prepared FS03 outbox effect to the shared FS01 L1 queue."""

from collections.abc import Callable, Mapping
from typing import Any


def release_batch(
    enqueue: Callable[..., Any],
    action: Mapping[str, Any],
) -> Any:
    """Called by the host after the corresponding output Ack is committed."""
    release_seq = action["release_seq"]
    if (
        action["lane"] != "batch"
        or type(release_seq) is not int
        or not 1 <= release_seq <= 2**64 - 1
    ):
        raise ValueError("expected a batch effect and a committed release sequence")
    return enqueue(
        lane="batch",
        action_id=action["action_id"],
        raw_tx_ref=action["raw_tx_ref"],
        tx_hash=action["tx_hash"],
        nonce=action["nonce"],
        request_or_job_ref=action["request_or_job_ref"],
        release_seq=release_seq,
    )
