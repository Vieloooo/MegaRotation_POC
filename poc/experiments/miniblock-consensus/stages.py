"""Trace steady busy views and distinguish first delivery, all delivery and next proposal."""
import csv
from pathlib import Path
from statistics import median
from model import simulate


def readout(protocol, topology):
    warmup=15
    measured=45
    result=simulate(protocol,15,topology,1,.25,1,4096,mode='busy',seed=42,
                    groups=measured+1,warmup_groups=warmup,trace=True)
    trace=result['group_trace'][warmup:]
    rows=[]
    for g,child in zip(trace,trace[1:]):
        start=g['proposal_ns']; n=child['leader']; parent_ready=g['nodes'][n]['complete_ns']
        rows.append([(x-start)/1e6 for x in (parent_ready,child['proposal_ns'],g['first_delivery_ns'],g['all_delivery_ns'])]);
    return [median(col) for col in zip(*rows)]

if __name__=='__main__':
    import argparse
    a=argparse.ArgumentParser(description=__doc__);a.add_argument('output',type=Path);args=a.parse_args()
    with args.output.open('w',newline='') as f:
        w=csv.writer(f,lineterminator='\n');w.writerow(['protocol','topology','next_leader_parent_ready_p50_ms','next_proposal_p50_ms','first_delivery_p50_ms','all_delivery_p50_ms'])
        for p in ['simplex','kudzu']:
            for t in ['local2','split']:w.writerow([p,t,*readout(p,t)])
