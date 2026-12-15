"""Run the frozen paired matrix. Every summary row has one saturated and one 100/s run."""
import argparse
import csv
from dataclasses import asdict
import hashlib
import json
from pathlib import Path
import time

from matrix import cases, window

HERE = Path(__file__).resolve().parent


def inputs():
    with (HERE / 'mini_sizes.csv').open() as stream:
        return [int(r['mini_header_signature_bytes']) + int(r['tx_envelope_bytes']) for r in csv.DictReader(stream)]


def run_case(c):
    from model import simulate
    size = inputs() if c.size == 'observed' else int(c.size)
    warmup, groups = window(c)
    params = asdict(c)
    params.pop('size')
    measures = {}
    for mode in ('busy','open'):
        measures[mode] = simulate(**params, mini_bytes=size, groups=groups, warmup_groups=warmup,
                                  arrival_ms=10., mode=mode, seed=42)
    busy = measures['busy']; op = measures['open']
    row = dict(**asdict(c), warmup_groups=warmup, measured_groups=groups,
               capacity_minis_s=busy['mini_per_s'], open_minis_s=op['mini_per_s'],
               p50_ms=op['delivery_ms']['p50'], p95_ms=op['delivery_ms']['p95'], p99_ms=op['delivery_ms']['p99'],
               fill_p95_ms=op['fill_ms']['p95'], queue_p95_ms=op['queue_ms']['p95'],
               leader_verify_p95_ms=op['leader_verify_ms']['p95'], consensus_p95_ms=op['consensus_ms']['p95'],
               queue_drift_ms=op['queue_drift_ms'], backlog_peak_minis=op['input_backlog_peak_minis'])
    return row, measures


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, required=True)
    args=parser.parse_args(); args.output.mkdir(parents=True,exist_ok=False)
    cs=cases(); start=time.monotonic(); writer=None
    with (args.output/'results.csv').open('w',newline='') as stream,(args.output/'runs.jsonl').open('w') as raw:
        for i,c in enumerate(cs,1):
            row,metrics=run_case(c)
            if writer is None:
                writer=csv.DictWriter(stream,fieldnames=row,lineterminator='\n'); writer.writeheader()
            writer.writerow(row); stream.flush()
            raw.write(json.dumps({'case':asdict(c),'metrics':metrics},separators=(',',':'))+'\n'); raw.flush()
            if i%10==0 or i==len(cs): print(f'{i}/{len(cs)} paired cases, {time.monotonic()-start:.1f}s',flush=True)
    sources=[HERE / f for f in ('model_engine.cc','model.py','matrix.py','run_matrix.py','contract.md','mini_sizes.csv')]
    sha=lambda p:hashlib.sha256(p.read_bytes()).hexdigest()
    manifest={'paired_cases':len(cs),'seed':42,'elapsed_wall_s':time.monotonic()-start,'sources':{p.name:sha(p) for p in sorted(sources)},'files':{p.name:sha(p) for p in sorted(args.output.iterdir()) if p.is_file()}}
    (args.output/'manifest.json').write_text(json.dumps(manifest,indent=2)+'\n')


if __name__=='__main__': main()
