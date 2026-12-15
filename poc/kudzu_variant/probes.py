"""Additional OK-1 sensitivity runs sharing the exact main campaign checker."""
import argparse
from pathlib import Path
import evaluate


def cases():
    for mode in ("full", "coded"):
        base = evaluate.PLAN[f"paced-r2-{mode}-131072-w4"]
        yield f"mid-r2-{mode}-131072-w3", dict(base, window=3)
        for window in (2, 4):
            yield f"half-r2-{mode}-131072-w{window}", dict(base, window=window, mbps=500)
        yield f"exec-r2-{mode}-4096-w4", dict(base, bytes=4096, exec_us=12000)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("run", "check"))
    parser.add_argument("--output", type=Path, default=evaluate.HERE / "results/probes")
    parser.set_defaults(binary=evaluate.BINARY, long=False, case=[], jobs=4)
    opts = parser.parse_args()
    evaluate.PLAN = dict(cases())
    if opts.action == "run":
        evaluate.run(opts)
    checked = evaluate.check(opts.output)
    evaluate.require(set(checked) == set(evaluate.PLAN), "missing probes")
    for name, result in checked.items():
        values = evaluate.summarize(name, result)
        print(f"{name} gap {values['gap_mean_ms']:.3f}, decision gap "
              f"{values['cover_gap_mean_ms']:.3f}, issue to decision "
              f"{values['issue_cover_mean_ms']:.3f} ms")


if __name__ == "__main__":
    main()
