"""Extract checked coded-path controls from the pinned native benchmark archive."""
import argparse
import csv
import json
from pathlib import Path


def read(path):
    with path.open() as f:return list(csv.DictReader(f))


def extract(archive):
    for size in ('1kib', '1mb', '5mb'):
        d = archive / ('formal-' + size)
        for row in read(d/'summary.csv'):
            if row['mode'] != 'coded' or row['protocol'] not in ('simplex', 'kudzu'):continue
            case=d/'runs'/row['run_id'];check=json.loads((case/'check.json').read_text());assert row['checker_status']=='pass' and check['target_met'] and check['common_delivered']==100 and row['trace_digest']==check['trace_digest']
            stage, = [s for s in read(case/'stage_summary.csv') if s['stage']=='proposal_to_common_delivery' and s['leader_region']=='all']
            assert stage['observed']=='100' and stage['time_basis']=='virtual'
            yield {k:row[k] for k in ('protocol','topology','mode','payload_bytes','workload_seed','common_delivered','virtual_elapsed_ns','common_delivery_per_virtual_s','bound_status','overdue_frames','revision','trace_digest','run_id')}|{'p50_ms':int(stage['p50_ns'])/1e6,'p95_ms':int(stage['p95_ns'])/1e6}

if __name__ == '__main__':
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('archive',type=Path);parser.add_argument('output',type=Path);args=parser.parse_args()
    rows=list(extract(args.archive));assert len(rows)==12
    with args.output.open('w',newline='') as f:
        w=csv.DictWriter(f,fieldnames=rows[0],lineterminator='\n');w.writeheader();w.writerows(rows)
