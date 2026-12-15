"""Additional small-committee examples, including the rotation PoC's Simplex size."""
import argparse
import csv
from dataclasses import asdict
from pathlib import Path
from matrix import Case
from run_matrix import run_case

if __name__ == '__main__':
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('output',type=Path);args=parser.parse_args()
    rows=[]
    for protocol,n in [('simplex',5),('kudzu',7)]:
        for topology in ('local2','split'):
            for k in (1,2,5):
                c=Case(protocol=protocol,n=n,topology=topology,k=k,size='4096',verify_ms=.25)
                row,results=run_case(c); q=results['busy']['quorum'];rows.append(dict(**row,notar_quorum=q['notar'],first_quorum=q['first'],final_quorum=q['final'],f=q['f'],p=q['p']))
    with args.output.open('w',newline='') as stream:
        w=csv.DictWriter(stream,fieldnames=rows[0],lineterminator='\n');w.writeheader();w.writerows(rows)
