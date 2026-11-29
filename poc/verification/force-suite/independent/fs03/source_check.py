"""Recompute selected FS03 source vectors with the Python standard library."""

import hashlib
import json
from pathlib import Path
from struct import pack, unpack


def digest(domain, data):
    domain = domain.encode("ascii")
    return hashlib.sha256(pack(">Q", len(domain)) + domain + pack(">Q", len(data)) + data).hexdigest()


def encode_vector(values):
    return pack(">I", len(values)) + b"".join(pack(">I", len(value)) + value for value in values)


def state_root(metadata, accounts):
    rows = [pack(">BQQ", account, *state) for account, state in sorted(accounts.items()) if any(state)]
    encoded = b"\0\1" + pack(">QQQ", *metadata) + pack(">I", len(rows)) + b"".join(rows)
    return digest("PoC/ExecutionState/v1", encoded)


def check_execution(case):
    anchor = case["genesis"]
    accounts = {account: (nonce, balance) for account, nonce, balance in anchor["accounts"]}
    previous_root = state_root(anchor["metadata"], accounts)
    assert previous_root == anchor["state_root"]
    previous_native = anchor["native_hash"]
    previous_physical = anchor["physical_anchor_id"]

    for row in case["rows"]:
        assert row["pre_root"] == previous_root
        assert row["native_parent"] == previous_native
        metadata = pack(">QQQ", *row["metadata"])
        forced = [bytes.fromhex(item) for item in row["dep_hex"]]
        assert forced[0] == b"\3" + metadata
        for credit in forced[1:]:
            opcode, receiver, amount = unpack(">BBQ", credit)
            assert opcode == 2
            nonce, balance = accounts.get(receiver, (0, 0))
            accounts[receiver] = nonce, balance + amount

        raw = [bytes.fromhex(item) for item in row["raw_ordinary_hex"]]
        kept = []
        for transfer in raw:
            opcode, sender, receiver, tx_nonce, amount = unpack(">BBBQQ", transfer)
            assert opcode == 1 and sender != receiver
            nonce, balance = accounts.get(sender, (0, 0))
            if tx_nonce == nonce and amount <= balance:
                accounts[sender] = nonce + 1, balance - amount
                receiver_nonce, receiver_balance = accounts.get(receiver, (0, 0))
                accounts[receiver] = receiver_nonce, receiver_balance + amount
                kept.append(transfer)

        assert [item.hex() for item in kept] == row["kept_hex"]
        assert [[key, *state] for key, state in sorted(accounts.items()) if any(state)] == row["post_accounts"]
        current_root = state_root(row["metadata"], accounts)
        assert current_root == row["post_root"]
        native = (
            b"\0\1" + bytes.fromhex(previous_native) + metadata
            + encode_vector(forced) + encode_vector(kept) + bytes.fromhex(current_root)
        )
        previous_native = digest("PoC/NativeBlock/v1", native)
        assert previous_native == row["native_hash"]
        if row["kind"] == "physical":
            assert row["physical_parent"] == previous_physical
            physical = (
                b"\0\1" + bytes.fromhex(previous_physical) + metadata
                + bytes.fromhex(previous_root) + encode_vector(raw)
            )
            previous_physical = digest("PoC/PhysicalBlock/v1", physical)
            assert previous_physical == row["physical_hash"]
        previous_root = current_root
        print(f"D06 h{row['metadata'][0]} root={current_root} native={previous_native}")


def main():
    vectors = json.loads(Path(__file__).with_name("vectors.json").read_text(encoding="utf-8"))
    commits = vectors["D01"]["commits"]
    jobs = vectors["D01"]["jobs"]
    assert [row[0] for commit in commits for row in commit["rows"]] == list(range(1, 9))
    assert [job["prev_height"] for job in jobs] == [0, 1, 3, 5, 7]
    assert [height for job in jobs for height in job["heights"]] == list(range(1, 9))
    print("D01 contiguous heights 1–8 across five cursor transitions")

    window = vectors["sequence_window_blocks"]
    parent_origin = vectors["D03"]["genesis"]["origin"]
    for row in vectors["D03"]["rows"]:
        assert row["batch_origin_deadline"] == row["batch_origin"] + window
        assert row["parent_origin_deadline"] == parent_origin + window
        assert row["h1"].startswith("fallback") == (row["inclusion_block"] > row["parent_origin_deadline"])
    print("D03 actual-parent deadline 74 and batch-origin deadlines 74/75")
    check_execution(vectors["D06"])


if __name__ == "__main__":
    main()
