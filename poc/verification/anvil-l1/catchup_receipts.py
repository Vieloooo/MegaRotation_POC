"""Independent Inbox signature checks for the wider catch-up batch range."""

import independent_codec as codec
import golden_vectors as vectors
import receipt_checker as legacy

MAX_BATCH_RECORDS = 256


def verify_batch_args(checker, args, sender):
    request, batch = args
    prev, nxt, commitment, da_signature, first, last, gpos, signature = batch
    if last - first in (0, 1):
        return legacy.Checker.batch_args(checker, args, sender)

    legacy.need(sender == legacy.raw(checker.cfg["submitter"]), "unregistered submitter")
    legacy.cursor_valid(prev)
    legacy.cursor_valid(nxt)
    legacy.need(nxt[3] == 1 and nxt[4] == gpos and 1 <= len(gpos) <= 1024, "GLOBAL source != gpos")
    legacy.need(first == prev[0] + 1 and last == nxt[0] and 3 <= last - first + 1 <= MAX_BATCH_RECORDS,
                "invalid range")
    checker.signed("inbox", "DAReceipt", ["bytes32"], [commitment], da_signature, "da")
    values = [vectors.cursor_hash(prev)[1], vectors.cursor_hash(nxt)[1], commitment,
              codec.keccak256(da_signature), first, last, codec.keccak256(gpos)]
    body = checker.signed("inbox", "BatchAttestation", ["bytes32"] * 4 + ["uint64", "uint64", "bytes32"],
                          values, signature, "certifier")
    return request, body
