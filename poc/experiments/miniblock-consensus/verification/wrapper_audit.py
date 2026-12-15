import csv
from itertools import product
import json
from math import floor, ceil, isclose
from pathlib import Path
from statistics import mean
import sys
import time

root = Path(sys.argv[1]).resolve()
sys.path.insert(0, str(root))
from model import simulate, quorum_profile

with (root/'mini_sizes.csv').open() as stream:
    sizes = [int(r['mini_header_signature_bytes'])+int(r['tx_envelope_bytes']) for r in csv.DictReader(stream)]
assert len(sizes) == 100
expected = {
    ('simplex',9):(2,None,7,None,7), ('simplex',15):(4,None,11,None,11),
    ('simplex',21):(6,None,15,None,15),
    ('kudzu',9):(2,1,6,8,6), ('kudzu',15):(4,1,10,14,10),
    ('kudzu',21):(6,1,14,20,14)
}
for (protocol, n), expected_quorum in expected.items():
    r = quorum_profile(protocol,n)
    assert tuple(r[k] for k in ('f','p','notar','first','final')) == expected_quorum
try:
    quorum_profile('kudzu',5)
except ValueError:
    pass
else:
    assert False, 'paper profile with n=5 allowed'

def approximate(a,b, d=1e-8):
    assert isclose(a,b,abs_tol=d,rel_tol=0),(a,b)

def oracle_stat(observations, p):
    ordered = sorted(observations)
    raw = ((len(ordered)-1)*p)/100
    a,b=floor(raw),ceil(raw)
    return ordered[a]*(1-(raw-a)) + ordered[b]*(raw-a)

for protocol in ('simplex','kudzu'):
    for topology, verify, group_size in (('local2', .25, 5), ('split', 12, 2)):
        measured,warmup=45,15
        out = simulate(protocol,15,topology,1,verify,group_size,sizes,warmup_groups=warmup,groups=measured,mode='open',seed=42,trace=True)
        t = out['group_trace']
        assert len(t) == measured+warmup
        assert out['measured_minis'] == measured*group_size
        assert out['measured_payload_bytes'] == sum(sizes[i%len(sizes)] for i in range(warmup*group_size, len(t)*group_size))
        approximate(out['mini_per_s'], measured * group_size * 10**9 / (t[-1]['all_delivery_ns']-t[warmup-1]['all_delivery_ns']))
        mini_rows=[]
        for i,h in enumerate(t):
            j=i*group_size
            assert h['mini_bytes']==[sizes[s%len(sizes)] for s in range(j,j+group_size)]
            assert h['mini_seal_ns']==[s*10**7 for s in range(j,j+group_size)]
            assert h['seal_ns']==max(h['mini_seal_ns'])
            assert h['leader']==(i+1)%15
            for s in h['mini_seal_ns']:
                fill=(h['seal_ns']-s)/10**6
                wait=(h['release_ns']-h['seal_ns'])/10**6
                leader=(h['proposal_ns']-h['release_ns'])/10**6
                consensus=(h['all_delivery_ns']-h['proposal_ns'])/10**6
                if i>=warmup:
                    approximate(fill+wait+leader+consensus,(h['all_delivery_ns']-s)/10**6)
                    mini_rows.append((fill,wait,leader,consensus,fill+wait+leader+consensus))
        for i,name in enumerate(('fill_ms','queue_ms','leader_verify_ms','consensus_ms','delivery_ms')):
            data=[row[i] for (index,row) in enumerate(mini_rows) if name in ('fill_ms','delivery_ms') or index%group_size==0]
            for pct in (50,95,99):
                approximate(out[name][f'p{pct}'],oracle_stat(data,pct))
        backlog=[]
        for s in range(warmup*group_size, len(t)*group_size):
            arrived=s+1
            released=sum(group_size for group in t if group['release_ns']<=s*10**7)
            backlog.append(arrived-released)
        assert out['input_backlog_peak_minis']==max(backlog)
        assert out['input_backlog_end_minis']==backlog[-1]
        queue=[(h['release_ns']-h['seal_ns'])/10**6 for h in t[warmup:]]
        approximate(out['queue_drift_ms'],mean(queue[-15:])-mean(queue[:15]))
        approximate(out['drain_ms'],(t[-1]['all_delivery_ns']-t[-1]['seal_ns'])/10**6)
        print(f'wrapper {protocol}/{topology} K={group_size}, verify={verify} ms: exact ordered mini input, sum, stage accounting, percentile, completed-cycle throughput and backlog ({backlog[-1]} end /{max(backlog)} peak)')

for protocol in ('simplex','kudzu'):
    for bw,k,cpu,sz,label in ((1,1,0,sizes,'observed'),(10,1,0,sizes,'observed'),(1,1,.25,sizes,'observed'),(1,2,.25,sizes,'observed'),(1,10,.25,131072,'128 KiB'),(1,2,12,4096,'4 KiB')):
        period = (300 if k == 1 else 150) if label=='observed' else 45
        stats=[]
        for repeat in (1,2):
            modes=[simulate(protocol,15,'split',bw,cpu,k,sz,warmup_groups=15,groups=period*repeat,mode=mode,seed=42) for mode in ('busy','open')]
            stats.append(modes)
        first,second=stats
        a,b=(repeat[0]['mini_per_s'] for repeat in stats)
        assert abs(b-a)/b < 0.001, (protocol,bw,k,cpu,label,a,b)
        print(f'double horizon {protocol}/{label} {bw} Gbps K{k} CPU{cpu}: capacity {a:.6f}/{b:.6f}, open p95 {first[1]["delivery_ms"]["p95"]:.6f}/{second[1]["delivery_ms"]["p95"]:.6f}, end backlog {first[1]["input_backlog_end_minis"]}/{second[1]["input_backlog_end_minis"]}')
