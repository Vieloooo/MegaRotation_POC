"""Steady and transient load envelopes for the healthy full-body committee model."""
import argparse
from bisect import bisect_left, bisect_right
import csv
from functools import lru_cache
import hashlib
from itertools import accumulate, product
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
import model

N, V, STEP, WARM = 15, 0.25, 10., 300
PROTOCOLS = ('simplex', 'kudzu')
LAYOUTS = ('local2', 'split')
SIZES = (4, 16, 32, 52, 64, 96, 128, 192, 256)
NS = 1_000_000


def compile_schedule(scratch):
    source = scratch / 'model_engine.cc'
    shutil.copyfile(HERE.parent / source.name, source)
    subprocess.run(['patch', '--batch', '--silent', '-p1', '-i', str(HERE / 'network_schedule.patch')], cwd=scratch, check=True)
    exe = scratch / 'engine'
    subprocess.run(['g++', '-O3', '-std=c++20', '-Wall', '-Wextra', '-Wpedantic', '-Werror', str(source), '-o', str(exe)], check=True)
    return exe


def run(exe, proto, layout, k, bw, sizes, changes=(), *, busy=False, verify=V):
    assert len(sizes) % k == 0
    q = model.quorum_profile(proto, N)
    payloads = [sum(sizes[i:i+k])*1024 for i in range(0,len(sizes),k)]
    wires = model.propagation_matrix(layout, N)
    args = [N, q['notar'], q['first'] or 0, k, 0, len(payloads), int(proto=='kudzu'), int(not busy), 0, 0,
            bw/8, verify*NS, STEP*NS, 42]
    args.extend(v*NS for row in wires for v in row)
    args.extend(payloads)
    args.append(len(changes))
    for at_ms,new_bw in changes: args.extend((at_ms*NS, new_bw/8))
    result=json.loads(subprocess.check_output([exe], input=' '.join(map(str,args)),text=True))['groups']
    assert len(result)==len(payloads)
    assert all(g['payload_bytes']==pay and g['view']==j and g['all_delivery_ns']>=g['seal_ns'] for j,(g,pay) in enumerate(zip(result,payloads),1))
    due=[g['all_delivery_ns']/NS for g in result];assert due==sorted(due)
    return due


@lru_cache(maxsize=None)
def steady(proto,layout,k,bw,size):
    args=(proto,N,layout,bw,V,k,size*1024)
    busy=model.simulate(*args,mode='busy',groups=60,warmup_groups=15,seed=42)
    paced=model.simulate(*args,mode='open',groups=60,warmup_groups=15,seed=42)
    return dict(protocol=proto,layout=layout,k=k,gbps=bw,mini_kib=size,capacity_minis_s=busy['mini_per_s'],
                p95_ms=paced['delivery_ms']['p95'],p99_ms=paced['delivery_ms']['p99'],
                passes_service_target=busy['mini_per_s']>=120 and paced['delivery_ms']['p95']<=50)


def quant(values,q):
    return model.percentiles(values)[q]


def run_bursts(exe):
    rows=[]
    for proto,layout,k,width in product(PROTOCOLS,LAYOUTS,(1,2,5),(50,200)):
        stop=WARM+width
        for initial,low in [(1,1),(10,10),(10,1)]:
            baseline=run(exe,proto,layout,k,initial,[4]*(stop+800))
            stable=steady(proto,layout,k,initial,4)['capacity_minis_s']>100
            for size in ((4,52,128) if initial!=low else (52,128)):
                schedule=[] if initial==low else [(WARM*STEP,low),(stop*STEP,initial)]
                offered=[4]*WARM+[size]*width+[4]*800
                due=run(exe,proto,layout,k,initial,offered,schedule)
                # Under overload, even pre-peak inputs may still be in flight at the rate change.
                prefix=bisect_left(baseline,WARM*STEP)
                assert max((abs(a-b) for a,b in zip(baseline[:prefix],due[:prefix])),default=0)<1e-6
                lat=[due[i//k]-i*STEP for i in range(WARM,stop)]
                at_end=stop-k*bisect_left(due,stop*STEP)
                control_end=stop-k*bisect_left(baseline,stop*STEP)
                peak=max(i+1-k*bisect_right(due,i*STEP) for i in range(WARM,stop))
                assert peak>=at_end>=0
                cumulative=list(accumulate(offered, initial=0))
                departures=[k*bisect_right(due,i*STEP) for i in range(WARM,len(offered))]
                max_pending=max(i+1-d for i,d in enumerate(departures,WARM))
                max_pending_kib=max(cumulative[i+1]-cumulative[d] for i,d in enumerate(departures,WARM))
                # Require an uninterrupted 15-view return to the same phase of the control.
                match=[abs(a-b)<=.1 for a,b in zip(due,baseline)]
                recovered=next((j for j in range(stop//k,len(due)-N+1) if all(match[j:j+N])),None)
                status='baseline_overloaded' if not stable else ('right_censored' if recovered is None else 'recovered')
                rows.append(dict(protocol=proto,layout=layout,k=k,normal_gbps=initial,peak_gbps=low,peak_kib=size,peak_duration_s=width*STEP/1000,
                                 pending_at_peak_end=at_end,control_pending=control_end,excess_pending=at_end-control_end,peak_pending=peak,
                                 max_pending_through_followup=max_pending,max_pending_payload_kib=max_pending_kib,
                                 burst_p95_ms=quant(lat,'p95'),burst_p99_ms=quant(lat,'p99'),burst_max_ms=max(lat),
                                 last_peak_mini_drain_ms=max(0,due[stop//k-1]-stop*STEP),
                                 recovery_status=status,recovery_ms=due[recovered]-stop*STEP if status=='recovered' else ''))
    return rows


def run_admission(exe):
    peak,stop=200,WARM+200
    offer=[4]*WARM+[128]*peak+[4]*1200
    rows=[]
    for proto,cap in product(PROTOCOLS,(None,32)):
        left=0;sealed=[];admission_peak=0
        for amount in offer:
            left+=amount;admit=left if cap is None else min(left,cap)
            sealed.append(admit);left-=admit;admission_peak=max(admission_peak,left)
        assert left==0 and sum(offer)==sum(sealed)
        due=run(exe,proto,'split',2,1,sealed)
        # Associate each 1-KiB unit with its original arrival, FIFO admission and batch delivery.
        arrival=[i for i,amount in enumerate(offer) for _ in range(amount)]
        original=[];seen=0;last_peak_delivery=None
        for i,amount in enumerate(sealed):
            for j in arrival[seen:seen+amount]:
                assert j<=i
                if WARM<=j<stop:
                    original.append(due[i//2]-j*STEP);last_peak_delivery=due[i//2]
            seen+=amount
        assert len(original)==peak*128 and seen==len(arrival)
        seal_lat=[due[i//2]-i*STEP for i in range(WARM,stop)]
        rows.append(dict(protocol=proto,per_mini_cap_kib=cap or 'uncapped',peak_offered_kib=peak*128,peak_deferred_kib=admission_peak,
                         peak_sealed_mini_p95_ms=quant(seal_lat,'p95'),peak_offered_unit_p95_ms=quant(original,'p95'),
                         peak_offered_unit_max_ms=max(original),last_peak_unit_delivered_after_end_ms=last_peak_delivery-stop*STEP,
                         dropped_units=0,offered_units=seen))
    return rows


def verify_engine(exe):
    opts=('simplex', 'local2', 2, 1, [52]*40)
    due=run(exe,*opts)
    original=model.simulate('simplex',N,'local2',1,V,2,52*1024,mode='open',warmup_groups=0,groups=20,trace=True,seed=42)
    assert due==[g['all_delivery_ns']/NS for g in original['group_trace']]
    no_op=run(exe,*opts,changes=[(20,1),(600,1)]);assert max(abs(a-b) for a,b in zip(due,no_op))<1e-6
    # In a zero-propagation, zero-work, saturated run every time is purely network service.
    # Integral of the varying NIC budget maps its completion times back to the 1-Gbps clock.
    zero=[[0]*N for _ in range(N)]
    for proto in PROTOCOLS:
        args=(exe,proto,zero,1,1,[128]*8)
        base=run(*args,busy=True,verify=0)
        switched=run(*args,changes=[(.11,.5),(.86,2)],busy=True,verify=0)
        service=lambda t:min(t,.11)+.5*max(0,min(t,.86)-.11)+2*max(0,t-.86)
        assert max(abs(service(t)-b) for t,b in zip(switched,base))<1e-6


def write(path, rows):
    with path.open('w',newline='') as f:
        w=csv.DictWriter(f,fieldnames=rows[0],lineterminator='\n');w.writeheader();w.writerows(rows)


def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('output',type=Path);args=parser.parse_args()
    args.output.mkdir(parents=True,exist_ok=False)
    with tempfile.TemporaryDirectory() as work:
        exe=compile_schedule(Path(work));verify_engine(exe)
        rows=[steady(*s) for s in product(PROTOCOLS,LAYOUTS,(1,2,5,10),(1,2.5,5,10),SIZES)]
        write(args.output/'steady.csv',rows);print('steady:',len(rows),flush=True)
        bursts=run_bursts(exe);write(args.output/'bursts.csv',bursts);print('bursts:',len(bursts),flush=True)
        admission=run_admission(exe);write(args.output/'admission.csv',admission)
    files=[*sorted(args.output.glob('*.csv')),Path(__file__),HERE/'network_schedule.patch',HERE/'CONTRACT.md',HERE.parent/'model.py',HERE.parent/'model_engine.cc']
    hashes={p.name:hashlib.sha256(p.read_bytes()).hexdigest() for p in files}
    (args.output/'manifest.json').write_text(json.dumps(hashes,indent=2)+'\n')

if __name__=='__main__':main()
