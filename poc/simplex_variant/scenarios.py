"""Extra deterministic cases for the OS-1 consensus experiment."""
from pathlib import Path
import argparse
import fcntl

import evaluate


def extras(args):
    for t in ("r1", "r2"):
        base = dict(evaluate.DEFAULT, topology=t, blocks=16, bytes=4096)
        if args.group == "native-pair":
            for size in (4096,131072,1000000):
                # The official fixture is saturated and does not charge execution
                # to its virtual clock. Keep the 10 ms grid for the paced suite.
                for mode in evaluate.MODES:
                    yield dict(base, mode=mode, bytes=size, exec_us=0, pace_us=0,
                               grid_us=1000, adaptive=mode=="auto")
        elif args.group == "pacing":
            # Validate load-shedding suggestions with actual paced runs.
            for mode in ("os-full", "os-coded", "coded"):
                if t == "r2":
                    for size in (4096, 131072):
                        yield dict(base, mode=mode, bytes=size, blocks=48, pace_us=16_000)
                else:
                    yield dict(base, mode=mode, bytes=131072, blocks=48)
            for pace in (30_000, 40_000):
                for w in (2, 4):
                    yield dict(base, mode="os-coded", bytes=1_000_000, blocks=32,
                               pace_us=pace, window=w)
        elif args.group in ("lease", "lease-cross"):
            size = 4096 if (t == "r1") == (args.group == "lease") else 131072
            for mode in ("full", "coded", "os-full", "os-coded"):
                yield dict(base, mode=mode, bytes=size, blocks=500)
        elif args.group == "edge":
            for mode in ("os-full", "os-coded"):
                reference = dict(base, mode=mode, blocks=6)
                for config in (dict(silent=4),dict(lease=6,tail=1),
                               dict(withhold_view=1,timeout_us=60000),
                               dict(window=0),dict(byte_limit=2048)):
                    yield dict(reference, **config)
            for mode in ("os-full","os-coded","auto"):
                yield dict(base, mode=mode, burst_bytes=131072, window=4,
                           blocks=30, adaptive=mode=="auto")
        elif args.group == "robustness":
            for mode in evaluate.MODES:
                c = dict(base, mode=mode, bytes=131072, adaptive=mode=="auto")
                yield dict(c, seed=73, leader=1)
                yield dict(c, seed=47, encode_us=1000, decode_us=1000)
                yield dict(c, seed=91, bytes=4096, exec_us=4000)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("group",choices=("lease-cross","pacing","lease","native-pair","edge","robustness"))
    p.add_argument("--output",type=Path,required=True)
    p.add_argument("--jobs",type=int,default=1,choices=range(1,9))
    p.add_argument("--binary",type=Path,default=evaluate.BINARY)
    args=p.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    args.binary=args.binary.resolve()
    args.timeout=1200
    args.summarize_only=False
    evaluate.cases=extras
    with Path("/tmp/megaroation-poc-heavy.lock").open("a") as lock:
        fcntl.flock(lock,fcntl.LOCK_EX)
        return evaluate.run(args)


if __name__=="__main__":
    raise SystemExit(main())
