"""Reproduce the comparison tables from the recorded Commonware runs."""
import argparse
import csv
import gzip
import hashlib
import json
import math
import statistics as stats
from pathlib import Path

from check_results import inspect
from evaluate import case_id, measure, write_csv


def archive(group):
    """Read a run directory or the portable compressed copy committed with it."""
    paths = sorted((group / "runs").glob("*.json"))
    if paths:
        for p in paths:
            r = json.loads(p.read_bytes())
            if p.stem != case_id(r["config"]):
                raise ValueError(f"{p}: wrong case ID")
            yield r
    else:
        with gzip.open(group / "records.jsonl.gz") as src:
            for line in src:
                yield json.loads(line)


def portable(group, records):
    raw = group / "runs"
    if not raw.is_dir():
        return
    with (group / "records.jsonl.gz").open("wb") as out:
        with gzip.GzipFile(filename="", fileobj=out, mode="wb", mtime=0) as stream:
            for r in records:
                stream.write(json.dumps(r, sort_keys=True, separators=(",", ":")).encode() + b"\n")


def table_row(implementation, topo, size, mode, rows, total):
    ref = dict(engine=implementation, topology=topo, bytes=size, mode=mode, samples=len(rows))
    for label, end in [("gap", "next"), ("nc", "nc"), ("final", "final"), ("all", "all")]:
        values = sorted((r[end+"_ns"] - r["proposal_ns"]) / 1e6
                        for r in rows if r[end+"_ns"] is not None)
        if len(values) != len(rows) - (label == "gap") or values[0] < 0:
            raise ValueError(f"missing or inconsistent timing for {ref}")
        ref[label+"_ms"] = round(stats.mean(values), 6)
        ref[label+"_p95_ms"] = round(values[math.ceil(len(values)*.95)-1], 6)
    ref["submitted_bytes_per_proposal"] = total/len(rows)
    return ref


def native(root):
    records = []
    for suite in ("native", "stable"):
        for f in sorted((root/suite).glob("*.jsonl")):
            topo, mode, size = f.stem.split("-")
            rows = [json.loads(line) for line in f.read_bytes().splitlines()]
            if len(rows) != 16 or len({r["trace_digest"] for r in rows}) != 1:
                raise ValueError(f"unexpected native trace {f}")
            for i, r in enumerate(rows, 1):
                expected = 0 if suite == "stable" else r["view"] % 15
                if r["leader"] != expected or r["height"] != i:
                    raise ValueError(f"unexpected native schedule {f}")
            row = table_row(suite, topo, int(size), mode, rows, rows[0]["submitted_bytes_total"])
            records.append(dict(row, trace_digest=rows[0]["trace_digest"], case=f.name))
    return records


def summarize(root, pack):
    refs = native(root)
    all_cases = []
    for group in sorted(p.parent for p in root.glob("*/manifest.json")):
        manifest = json.loads((group/"manifest.json").read_bytes())
        records = list(archive(group))
        if not records:
            raise ValueError(f"no records in {group}")
        ids = set()
        for record in records:
            status, desc = inspect(record, False)
            if status != "PASS" or record["binary_sha256"] != manifest["binary_sha256"]:
                raise ValueError(f"{group}: {desc} or wrong binary")
            c, result = record["config"], record["result"]
            ident = case_id(c)
            if ident in ids:
                raise ValueError(f"duplicate {ident}")
            ids.add(ident)
            rows = result["rows"]
            leading = c["leader"]
            score = measure(c, result)
            stats_row = dict(suite=group.name, case=ident, **c,
                             peak_charge=max(r["charge"] for r in rows),
                             coded_count=sum(r["profile"] == "coded" for r in rows),
                             displaced=len(result["displaced"]),
                             overlap_count=sum(r["next_ns"] is not None and
                                               r["next_ns"] < r["ac_by_node_ns"][leading]
                                               for r in rows),
                             mean_body_holders=stats.mean(sum(t is not None for t in r["body_by_node_ns"])
                                                          for r in rows),
                             leader_bytes_per_block=result["egress_bytes"][leading]/len(rows),
                             **score)
            all_cases.append(stats_row)
            if group.name == "native-pair":
                refs.append(dict(table_row("matched", c["topology"], c["bytes"], c["mode"],
                                           rows, result["wire_bytes"]), case=ident))
        if pack:
            if len(ids) < sum(1 for _ in csv.DictReader((group/"summary.csv").open())):
                raise ValueError("partial run directory")
            portable(group, records)
        print(f"{group.name}: {len(records)} cases, {sum(len(r['result']['rows']) for r in records)} decisions")
    write_csv(root/"comparison.csv", sorted(refs, key=lambda r:(r["topology"],r["bytes"],
                                                              r["engine"],r["mode"])), [])
    columns = ["suite","case","topology","mode","bytes","blocks","window","adaptive","pace_us"]
    columns += sorted(set().union(*(r.keys() for r in all_cases)).difference(columns))
    write_csv(root/"measurements.csv", all_cases, columns)
    print(f"{len(all_cases)} checked variant cases, {sum(r['engine']!='matched' for r in refs)} native references")
    if pack:
        with (root/"SHA256SUMS").open("w") as fp:
            for f in sorted(root.rglob("*")):
                if f.is_file() and f.name != "SHA256SUMS" and f.parent.name != "runs":
                    fp.write(f"{hashlib.sha256(f.read_bytes()).hexdigest()}  {f.relative_to(root)}\n")


def charts(root):
    import matplotlib.pyplot as plt
    from matplotlib.ticker import MaxNLocator
    colors = {"full":"#87949f", "coded":"#365374", "os-full":"#00876c","os-coded":"#ad5420"}
    names = ["Full","Coded","OS full","OS coded"]
    data = list(csv.DictReader((root/"measurements.csv").open()))
    core = [r for r in data if r["suite"]=="matched" and r["bytes"]=="131072"
            and r["mbps"]=="1000" and r["exec_us"]=="250" and r["window"]=="2"
            and r["pace_us"]=="10000" and r["ac_delay_us"]=="0"]
    plt.rcParams.update({"font.size":10, "axes.spines.top":False, "axes.spines.right":False,
                         "axes.spines.left":False,"axes.spines.bottom":False,
                         "axes.titleweight":"semibold","text.color":"#162f43"})
    fig, axs=plt.subplots(2, 3, figsize=(12,5.9), sharex=True)
    for i, topology in enumerate(("r1","r2")):
        series={r["mode"]:r for r in core if r["topology"]==topology}
        for col, (title, key) in enumerate((("Proposal gap","gap_mean_ms"),
                          ("Fast · proposal to NC","proposal_nc_mean_ms"),
                          ("Regional · proposal to decision","proposal_final_mean_ms"))):
            ax=axs[i,col]
            if i==0:
                ax.set_title(title,pad=12)
            vals=[float(series[name][key]) for name in colors]
            bars=ax.barh(names,vals,color=list(colors.values()),height=.64)
            ax.invert_yaxis()
            ax.bar_label(bars,fmt="%.1f",padding=4)
            ax.set_axisbelow(True)
            ax.grid(axis="x",color="#e3e9ef")
            ax.set_xlim(0,37)
            ax.set_xticks([0,10,20,30])
            ax.tick_params(length=0,pad=4,labelcolor="#355269")
            if col:
                ax.tick_params(axis="y",labelleft=False)
            else:
                ax.set_ylabel(["R1 · one region","R2 · 8 + 7"][i],labelpad=12,weight="bold")
                ax.axvline(10,ls=":",color="#181818",lw=1)
    fig.suptitle("128 KiB per block   /   Earlier notarization and the cost of finality",
                 x=.03,y=.98,ha="left",weight="bold",fontsize=16)
    fig.subplots_adjust(top=.79,left=.12,right=.97,bottom=.15,hspace=.38,wspace=.14)
    fig.text(.03,.88,"Mean virtual ms    •    15 voters, leader and observer 0    •    1 Gbit/s    •    16 inputs at 10 ms spacing    •    OS-1 W = 2")
    fig.text(.03,.04,"Matched single-lease controls. Dotted line = offered interval. NC is conditional. Decision does not imply delivery to all replicas.",color="#486477")
    fig.savefig(root/"latency.png",dpi=160)
    plt.close(fig)
    fig,axes=plt.subplots(1,2,figsize=(12,4.5))
    for ax,key,title in zip(axes,["proposal_ns","final_ns"],["Time waiting to propose","Input to regional decision"]):
        for k, label in zip(colors,names):
            r=next(r for r in archive(root/"lease") if r["config"]["topology"]=="r2" and r["config"]["mode"]==k)
            rows=r["result"]["rows"]
            ax.plot([x["index"] for x in rows],[(x[key]-x["release_ns"])/1e9 for x in rows],
                    color=colors[k],lw=2.6,ls="--" if k=="os-coded" else "-",label=label)
        ax.set_title(title)
        ax.grid(color="#e3e9ef")
        ax.yaxis.set_major_locator(MaxNLocator(6))
        ax.set_ylabel("Virtual seconds")
        ax.set_xlabel("Input number")
        ax.tick_params(length=0)
    fig.suptitle("R2   /   A 10 ms input stream outpaces the 8 + 7 committee",fontsize=16,
                 weight="bold",x=.03,ha="left")
    fig.subplots_adjust(left=.075,right=.98,top=.78,wspace=.22,bottom=.25)
    axes[0].legend(ncol=4,loc="lower left",bbox_to_anchor=(.0,-.44),frameon=False)
    fig.text(.57,.044,"128 KiB, 500 blocks. The two OS-1 curves almost coincide.",color="#486477")
    fig.savefig(root/"lease.png",dpi=160)
    plt.close(fig)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--results",type=Path,default=Path(__file__).resolve().parent/"results")
    p.add_argument("--pack",action="store_true")
    p.add_argument("--charts",action="store_true")
    args = p.parse_args()
    summarize(args.results, False)
    if args.charts:
        charts(args.results)
    if args.pack:
        summarize(args.results, True)
