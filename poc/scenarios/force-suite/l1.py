#!/usr/bin/env python3
"""Start the suite's private Anvil and prepare Authority bytes without sending RPC writes."""

import argparse
import json
import socket
import subprocess
import sys
import time
from pathlib import Path
from urllib.error import URLError
from urllib.request import Request, urlopen

from governance_port import GovernancePort, _m3, codec


READERS = ["public-a", "public-b", "signer-0", "signer-1", "signer-2",
           "batcher", "certifier", "d-a", "d-b", "slow-gfr-control"]
CHAIN_ID = 31337


def key(byte):
    return bytes([byte]) * 32


def save(path, value):
    with path.open("x", encoding="ascii") as stream:
        json.dump(value, stream, sort_keys=True)
        stream.write("\n")


def announce(value):
    print(json.dumps(value, separators=(",", ":")), flush=True)


def bootstrap(args, endpoint):
    caller_key, certifier_key, da_key = (key(n) for n in (1, 2, 3))
    caller = _m3.address(caller_key)
    authority = create_address(caller, 0)
    inbox = create_address(authority, 1)
    certifier, da = _m3.address(certifier_key), _m3.address(da_key)
    port = GovernancePort.fixture(args.output, config_ref=args.config_ref, authority=authority,
                                  caller_key=caller_key, chain_id=CHAIN_ID)
    members = [address for address, _ in port.committee]
    constructor = codec.abi_encode(
        ["bytes32", "uint256", "uint8", "address", "address", "address", "uint64", "uint64", "uint64"],
        [codec.as_bytes(args.config_ref), 9 * 32, 2, caller, certifier, da, 10, 0, args.genesis_origin],
    )
    constructor += codec.word(len(members)) + codec.abi_encode(["address"] * len(members), members)
    data = _m3.artifact(args.contracts, "CommitteeControlAuthority") + constructor
    fields = [0, 1_000_000_000, 8_000_000, b"", 0, data]
    digest = codec.keccak256(_m3.rlp([*fields, CHAIN_ID, 0, 0]))
    sig = codec.sign_digest(caller_key, digest)
    raw = _m3.rlp([*fields, CHAIN_ID * 2 + 35 + sig[64] - 27,
                   int.from_bytes(sig[:32], "big"), int.from_bytes(sig[32:64], "big")])
    config = {"chain_id": CHAIN_ID, "config_ref": args.config_ref, "authority": authority,
              "inbox": inbox, "submitter": caller, "genesis_height": 0,
              "genesis_origin": args.genesis_origin, "genesis_timestamp_seconds": 0,
              "slot_seconds": 2, "announcement_seconds": 10, "finality_delay_us": 1_500_000,
              "readers": READERS, "regional_policy": True}
    return port, {"endpoint": endpoint, "config": config, "committee": members,
                  "certifier": certifier, "da": da, "deployment_raw": codec.hx(raw),
                  "deployment_hash": codec.hx(codec.keccak256(raw))}


def create_address(sender, nonce):
    return codec.hx(codec.keccak256(_m3.rlp([codec.as_bytes(sender), nonce]))[-20:])


def reply(port, row):
    op = row["op"]
    if op == "digest":
        return codec.hx(port.request_digest(row["request"]))
    if op == "sign":
        return port.sign_request(row["signer"], row["request"])
    if op == "verify":
        address, signature = port.verify_signature(row["request"], row["signature"])
        return {"address": address, "signature": codec.hx(signature)}
    if op == "prepare":
        return port.prepare(row["request"], row["signatures"], row["nonce"])
    if op == "get":
        return port.get(row["request_id"], row["digest"])
    raise ValueError(f"unknown signing operation {op!r}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--anvil", required=True, type=Path)
    parser.add_argument("--contracts", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--config-ref", required=True)
    parser.add_argument("--genesis-origin", required=True, type=int)
    args = parser.parse_args()
    args.output.mkdir()
    with socket.socket() as reservation:
        reservation.bind(("127.0.0.1", 0))
        port_number = reservation.getsockname()[1]
    endpoint = f"127.0.0.1:{port_number}"
    gov, info = bootstrap(args, endpoint)
    save(args.output / "bootstrap.json", info)
    genesis = args.output / "anvil-genesis.json"
    forks = ("homestead", "eip150", "eip155", "eip158", "byzantium", "constantinople",
             "petersburg", "istanbul", "berlin", "london")
    save(genesis, {"config": {"chainId": CHAIN_ID, **{f"{fork}Block": 0 for fork in forks}, "shanghaiTime": 0},
                   "timestamp": "0x0", "gasLimit": hex(100_000_000), "difficulty": "0x0",
                   "alloc": {info["config"]["submitter"]: {"balance": hex(10**22)}}})
    argv = [str(args.anvil), "--host", "127.0.0.1", "--port", str(port_number), "--quiet", "--no-mining",
            "--order", "fifo", "--no-cors", "--accounts", "0", "--threads", "2", "--hardfork", "shanghai",
            "--timestamp", "0", "--chain-id", str(CHAIN_ID), "--gas-limit", "100000000",
            "--disable-default-create2-deployer", "--init", str(genesis)]
    save(args.output / "anvil-command.json", argv)
    with (args.output / "anvil.log").open("x") as log:
        with subprocess.Popen(argv, stdout=log, stderr=subprocess.STDOUT) as anvil:
            try:
                for _ in range(100):
                    if anvil.poll() is not None:
                        raise RuntimeError("Anvil exited during startup")
                    try:
                        request = Request(f"http://{endpoint}",
                                          data=b'{"jsonrpc":"2.0","id":1,"method":"eth_chainId","params":[]}',
                                          headers={"Content-Type": "application/json"})
                        with urlopen(request, timeout=0.5) as response:
                            if int(json.load(response)["result"], 16) == CHAIN_ID:
                                break
                    except (OSError, URLError):
                        time.sleep(0.025)
                else:
                    raise RuntimeError("Anvil timed out")
                announce(info)
                for line in sys.stdin:
                    try:
                        announce({"value": reply(gov, json.loads(line))})
                    except (KeyError, TypeError, ValueError) as error:
                        announce({"error": str(error)})
            finally:
                anvil.terminate()
                try:
                    anvil.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    anvil.kill()


if __name__ == "__main__":
    main()
