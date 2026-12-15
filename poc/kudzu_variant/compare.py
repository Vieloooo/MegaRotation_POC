"""Join independently checked native, OS-1 and OK-1 summaries without mixing clocks."""
import argparse
import csv
from pathlib import Path

HERE = Path(__file__).resolve().parent


def read(name):
    with (HERE / name).open() as f:
        return list(csv.DictReader(f))


def index(rows, key):
    tab = {key(row): row for row in rows}
    if len(tab) != len(rows):
        raise ValueError("ambiguous input")
    return tab


def values(row, fields):
    return " / ".join(f"{float(row[key]):.2f}" for key in fields.split())


def tables():
    main = read("results/summary.csv")
    ok = index(main, lambda row: row["case"])
    native = index(read("native/results/summary.csv"),
                   lambda r: (r["topology"], r["mode"].removesuffix("_block"), r["bytes"]))
    fixed = dict(suite="matched", seed="42", blocks="16", mbps="1000", grid_us="10000",
                 pace_us="10000", exec_us="250", window="2", leader="0", adaptive="False",
                 ac_delay_us="0", tail="0")
    os1 = index([r for r in read("../simplex_variant/results/measurements.csv")
                 if r["mode"] in ("os-full", "os-coded") and r["bytes"] in ("4096", "131072")
                 and all(r[k] == v for k, v in fixed.items())],
                lambda r: (r["topology"], r["mode"].removeprefix("os-"), r["bytes"]))
    if len(native) != 8 or set(native) != set(os1):
        raise ValueError("expected eight matched controls")
    lines = [
        "# Control comparisons",
        "",
        "Each row uses 16 blocks with fixed proposer 0. Values in virtual ms are means at the proposer unless marked otherwise. R2 is one committee in two regions. PC and NC have different conditions. See the [report](REPORT.md) for interpretation.",
        "",
        "## 10 ms releases",
        "",
        "Each cell gives **offer gap / conditional confirmation / regional decision / arrival to regional decision**. The two confirmation latencies start at issue. Arrival starts at the scheduled input time and includes queueing. OS-1 uses its conditional NC. OK-1 uses PC and the earliest covering regional decision.",
        "",
        "| Layout, mode, size | OS-1 W2 | OK-1 W1 | OK-1 W2 | OK-1 W4 |",
        "|---|---:|---:|---:|---:|",
    ]
    def label(k):
        t, m, size = k
        return f"{t.upper()} {m} {int(size)//1024} KiB"

    keys = sorted(native, key=lambda k: (k[0], int(k[2]), k[1] == "coded"))
    for k in keys:
        stem = "-".join(k)
        groups = [values(os1[k], "gap_mean_ms proposal_nc_mean_ms proposal_final_mean_ms release_final_mean_ms")]
        groups += [values(ok[f"paced-{stem}-w{w}"],
                          "gap_mean_ms issue_pc_mean_ms issue_cover_mean_ms release_cover_mean_ms")
                   for w in (1, 2, 4)]
        lines.append(f"| {label(k)} | " + " | ".join(groups) + " |")
    lines += [
        "", "## Saturated input", "",
        "Native and OK-1 cells give **offer gap / issue to regional decision / issue to decision at all 15 observers**. The next column gives mean and p95 leader gaps between consecutive OK-1 decisions. Last column is the absolute last decision time measured from first offer, including the initial pipeline fill. The native stop event censors trailing slow evidence. Only first decisions are compared.",
        "",
        "| Layout, mode, size | Native Kudzu | OK-1 W4 | OK-1 decision gaps | Last of 16, native / OK-1 |",
        "|---|---:|---:|---:|---:|",
    ]
    for k in keys:
        a, b = native[k], ok["saturated-" + "-".join(k) + "-w4"]
        heights = [r for r in read("native/results/heights.csv") if
                   (r["topology"], r["mode"].removesuffix("_block"), r["bytes"]) == k]
        if len(heights) != 16 or any(int(r["height"]) != i for i, r in enumerate(heights, 1)):
            raise ValueError(k)
        last = (int(heights[-1]["final_ns"]) - int(heights[0]["proposal_ns"])) / 1e6
        lines.append(f"| {label(k)} | {values(a, 'gap_ms final_ms all_ms')} | "
                     f"{values(b, 'gap_mean_ms issue_cover_mean_ms issue_cover_all_mean_ms')} | "
                     f"{values(b, 'cover_gap_mean_ms cover_gap_p95_ms')} | "
                     f"{last:.2f} / {float(b['cover_last_ms']):.2f} |")
    lines += [
        "", "## OK-1 resources at 10 ms pacing, W4", "",
        "Application frame KiB per offer. All senders includes A. A's sent bytes include both control and body traffic. Controls exclude body, assigned shard and echo frames.",
        "",
        "| Layout, mode, size | A | All senders | Controls | Leader PC | All observers decided |",
        "|---|---:|---:|---:|---:|---:|",
    ]
    for k in keys:
        b = ok["paced-" + "-".join(k) + "-w4"]
        sizes = [f"{float(b[field + '_bytes_per_issue'])/1024:.1f}" for field in ("leader", "wire", "control")]
        lines.append(f"| {label(k)} | " + " | ".join(sizes) + " | "
                     f"{float(b['issue_pc_mean_ms']):.2f} ms | {float(b['issue_cover_all_mean_ms']):.2f} ms |")
    lines += [
        "", "## Sensitivity and long leases", "",
        "Mid uses W3. Half reduces each NIC to 500 Mbit/s. Exec sets serial execution to 12 ms. Long runs use 500 offers. Other inputs are unchanged from the 10 ms cases. Times in ms.",
        "",
        "| Case | Offer gap | Decision gap mean / p95 | Issue to PC / decision | Input to decision | Missing |",
        "|---|---:|---:|---:|---:|---:|",
    ]
    for b in read("results/probes/summary.csv") + read("results/long/summary.csv"):
        lines.append(f"| {b['case']} | {values(b, 'gap_mean_ms')} | "
                     f"{values(b, 'cover_gap_mean_ms cover_gap_p95_ms')} | "
                     f"{values(b, 'issue_pc_mean_ms issue_cover_mean_ms')} | "
                     f"{values(b, 'release_cover_mean_ms')} | {b['missing']} |")
    lines += [
        "", "Inputs include [native Kudzu](native/results/summary.csv), [OS-1](../simplex_variant/results/measurements.csv), "
        "[OK-1](results/summary.csv), [probes](results/probes/summary.csv) and [long leases](results/long/summary.csv).",
        "", "Matched OS-1 case IDs are " + ", ".join(os1[k]["case"] for k in keys) + ".",
    ]
    return "\n".join(lines) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    args = parser.parse_args()
    out = HERE / "COMPARISON.md"
    if args.check:
        if out.read_text() != tables():
            raise SystemExit("comparison differs from joined results")
        print("All tables reproduced")
    else:
        out.write_text(tables())
