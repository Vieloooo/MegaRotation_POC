from dataclasses import asdict
from hashlib import sha256
from math import ceil, isclose
from pathlib import Path
import csv
import json
import subprocess
import sys

root = Path(sys.argv[1]).resolve()
code = root / 'poc/experiments/miniblock-consensus'
art = root / 'poc/artifacts/miniblock-consensus-model/run01'
aws = Path('/mnt/reth/jy/regional_BFT_sim/artifacts/simulation/aws-quick')
sys.path.insert(0, str(code))
from matrix import cases, window
from model import simulate

def parse(path):
    with path.open() as stream:
        return list(csv.DictReader(stream))

def fingerprint(p):
    return sha256(p.read_bytes()).hexdigest()

def near(x,y):
    assert isclose(float(x),float(y),rel_tol=1e-11,abs_tol=1e-11),(x,y)

manifest = json.loads((art / 'manifest.json').read_text())
assert manifest == json.loads((code/'model_manifest.json').read_text())
for name, h in manifest['sources'].items():
    assert fingerprint(code/name) == h, name
for name,h in manifest['files'].items():
    assert fingerprint(art/name) == h, name
assert (art/'results.csv').read_bytes() == (code/'results.csv').read_bytes()
rows = parse(art/'results.csv')
raw = [json.loads(line) for line in (art/'runs.jsonl').read_text().splitlines()]
assert len(rows) == len(raw) == len(cases()) == manifest['paired_cases'] == 268
sizes = [int(r['mini_header_signature_bytes'])+int(r['tx_envelope_bytes']) for r in parse(code/'mini_sizes.csv')]
public = {int(r['mini_block_number']):r for r in parse(root/'poc/artifacts/megaeth-miniblocks-20261204T031421Z.csv')}
for row in parse(code/'mini_sizes.csv'):
    p = public[int(row['mini_block_number'])]
    assert all(p[k] == row[k] for k in ('evm_block_number','mini_index'))
    assert int(p['tx_envelope_bytes_sum'] or 0) == int(row['tx_envelope_bytes'])
saved = {}
redo_count = 0
for raw_row, csv_row, case in zip(raw,rows,cases()):
    assert asdict(case) == raw_row['case']
    for label,value in asdict(case).items():
        assert float(csv_row[label]) == value if type(value) in (int,float) else csv_row[label] == value
    warmup,groups = window(case)
    op,busy = (raw_row['metrics'][m] for m in ('open','busy'))
    for m, r in (('open',op),('busy',busy)):
        assert r['engine_sha256'] == manifest['sources']['model_engine.cc']
        assert r['mode'] == m and r['seed'] == manifest['seed'] == 42
        assert r['warmup_groups'] == warmup and r['groups'] == groups
        assert r['measured_minis'] == groups*case.k and not r['repair']
        assert r['measured_payload_bytes'] == (
          sum(sizes[i%len(sizes)] for i in range(warmup*case.k,(warmup+groups)*case.k))
          if case.size=='observed' else int(case.size)*groups*case.k)
        assert r['network']['copies']['body'] == (case.n-1)*groups
        expected_body = (case.n-1)*(r['measured_payload_bytes']+(223 if case.protocol=='kudzu' else 142)*groups)
        assert r['network']['wire_bytes']['body'] == expected_body
        assert sum(r['decision'].values()) == groups*case.n
        near(r['mini_per_s'], groups*case.k*1000/r['measured_interval_ms'])
        near(r['verification_service_ms_per_node'], groups*case.k*case.verify_ms)
        assert r['input_backlog_end_minis'] is None if m=='busy' else r['input_backlog_end_minis'] >= 0
        assert r['queue_ms']['p95'] >= 0
        if m == 'busy':
            assert r['fill_ms']['max'] == r['queue_ms']['max'] == 0
        else:
            near(r['fill_ms']['max'], (case.k-1)*10)
    for key,r in (('warmup_groups',warmup),('measured_groups',groups),
                  ('capacity_minis_s',busy['mini_per_s']),('open_minis_s',op['mini_per_s']),
                  ('p50_ms',op['delivery_ms']['p50']),('p95_ms',op['delivery_ms']['p95']),
                  ('p99_ms',op['delivery_ms']['p99']),('fill_p95_ms',op['fill_ms']['p95']),
                  ('queue_p95_ms',op['queue_ms']['p95']),('leader_verify_p95_ms',op['leader_verify_ms']['p95']),
                  ('consensus_p95_ms',op['consensus_ms']['p95']),('queue_drift_ms',op['queue_drift_ms']),
                  ('backlog_peak_minis',op['input_backlog_peak_minis'])):
        near(csv_row[key],r)
    saved[(case.protocol, case.topology, case.size, case.bandwidth_gbps, case.k, case.verify_ms)] = csv_row
    if ((case.size == 'observed' and case.topology == 'split' and case.bandwidth_gbps==1 and case.k in (1,2) and case.verify_ms in (0,.25))
        or (case.size in ('1024','1000000') and case.k == 1)
        or (case.topology,case.size,case.bandwidth_gbps,case.k,case.verify_ms) in [('split','131072',1,10,.25),('split','4096',1,2,12),('low','4096',1,1,.25)]):
        args = dict(raw_row['case'])
        args['mini_bytes'] = sizes if case.size == 'observed' else int(case.size)
        del args['size']
        for m,r in (('open',op),('busy',busy)):
            out = simulate(**args,warmup_groups=warmup,groups=groups,mode=m,seed=42)
            assert r == out, (case,m)
            redo_count += 1
print(f'formal integrity: {len(rows)} pairs / {2*len(rows)} raw runs, all portable metrics, all runtime source and result hashes, runtime binary source ID, exact {redo_count} fresh selected replays')

native = {}
for size in ('formal-1kib','formal-1mb','formal-5mb'):
    for r in parse(aws/size/'summary.csv'):
        if r['mode']=='full_block' and r['protocol'] in ('kudzu','simplex'):
            native[r['run_id']] = r
native_rows = parse(code/'native_fixed_body.csv')
assert len(native_rows) == len(native) == 12
for r in native_rows:
    x = native[r['run_id']]
    run = Path(x['directory'])
    base_values = ['revision','binary_sha256','topology','protocol','payload_bytes','workload_seed','network_seed',
        'engine_seed','height_limit','cutoff_ns','stop_reason','target_met','complete','checker_status','trace_digest',
        'virtual_elapsed_ns','common_delivered','common_delivery_per_virtual_s','pending_frames','overdue_frames']
    assert all(r[h] == x[h] for h in base_values),(r['run_id'],{h:(r[h],x[h]) for h in base_values if r[h]!=x[h]})
    search = subprocess.run(['rg','proposal_to_common_delivery',str(run/'block_stages.csv')],text=True,capture_output=True)
    assert search.returncode in (0,1)
    if int(r['latency_samples']) == 0:
        assert search.returncode == 1 or ',observed,' not in search.stdout
        continue
    dur = {}
    for line in csv.reader(search.stdout.splitlines()):
        if line[25]=='observed':
            dur[int(line[1])] = int(line[22])
    assert len(dur) == int(r['latency_samples'])
    durs = sorted(dur.values())
    for pct in (50,95,99):
        q = durs[ceil(len(durs)*pct/100)-1]
        assert q == int(r[f'p{pct}_ns']),(r['run_id'],pct,q,r[f'p{pct}_ns'])
    first,last = int(r['interval_start_height']),int(r['interval_end_height'])
    assert last-first==int(r['cycles'])*15
    proposal = {int(x['view']):int(x['virtual_ns']) for x in json.loads((run/'evidence/submissions.json').read_text())}
    for h in range(first,last):
        assert h in proposal and (h+1) in proposal
    near(r['cycle_proposal_blocks_per_s'], (last-first)*10**9/(proposal[last]-proposal[first]))
    near(r['cycle_delivery_blocks_per_s'], (last-first)*10**9/(proposal[last]+dur[last]-proposal[first]-dur[first]))
    if r['payload_bytes'] in ('1024','1000000'):
        toy = saved[(r['protocol'],'local2' if r['region_profile']=='R1' else 'split',r['payload_bytes'],1,1,0)]
        model_latency = float(toy['consensus_p95_ms'])
        native_latency = float(r['p95_ns'])/10**6
        model_rate = float(toy['capacity_minis_s'])
        native_rate = float(r['cycle_delivery_blocks_per_s'])
        print(f"archive {r['region_profile']}/{r['protocol']}/{r['payload_bytes']} B: p95 model/native {model_latency:.6f}/{native_latency:.6f} ms, cycle rate model/native {model_rate:.6f}/{native_rate:.6f}/s")
print('native fixed-body port: 12 rows checked, including 10 completed n=15 rows and both partial 5 MB Kudzu trajectories')
