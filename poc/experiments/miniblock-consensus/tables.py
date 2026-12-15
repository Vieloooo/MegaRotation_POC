"""Render selected matched contrasts and the decision grid directly from the measured CSV."""
import csv
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROUTES = {'low':'0.25 ms 单域','local2':'2 ms 单区','split':'8+7 跨区'}
PROTOCOLS = ('simplex','kudzu')

def load(path):
    with path.open() as stream: rows=list(csv.DictReader(stream))
    return {(r['protocol'],int(r['n']),r['topology'],int(r['bandwidth_gbps']),float(r['verify_ms']),int(r['k']),r['size']):r for r in rows}


def pair(data, *, n=15, topology='local2', bw=1, v=.25, k=1, size='4096'):
    return [data[p,n,topology,bw,v,k,size] for p in PROTOCOLS]


def result(r):
    cap=float(r['capacity_minis_s']); lat=float(r['p95_ms'])
    return f'{cap:.1f} / {lat:.1f}' + ('†' if cap<100 else '')


def tables(data):
    lines=['| K | 单区 Simplex | 单区 Kudzu | 跨区 Simplex | 跨区 Kudzu |','|---:|---:|---:|---:|---:|']
    for k in (1,2,5,10,20):
        rows=[r for t in ('local2','split') for r in pair(data,size='observed',topology=t,k=k,v=0)]
        lines.append('| '+str(k)+' | '+' | '.join(map(result,rows))+' |')
    yield 'trace','\n'.join(lines)
    lines=['| 改变的条件 | Simplex：mini/s / p95 ms | Kudzu：mini/s / p95 ms |','|---|---:|---:|']
    factors=[('基准：15 节点、4 KiB、单区 2 ms、1 Gbit/s、验证 0.25 ms、K=1',{}),('单程传播缩至 0.25 ms',dict(topology='low')),('改为跨区',dict(topology='split')),('9 节点',dict(n=9)),('21 节点',dict(n=21)),('32 KiB/mini',dict(size='32768')),('128 KiB/mini',dict(size='131072')),('128 KiB/mini，同时升到 10 Gbit/s',dict(size='131072',bw=10)),('每 mini 验证 0 ms',dict(v=0)),('每 mini 验证 1 ms',dict(v=1)),('每 mini 验证 4 ms',dict(v=4)),('每 mini 验证 12 ms',dict(v=12))]
    for label,kwargs in factors:lines.append('| '+label+' | '+' | '.join(map(result,pair(data,**kwargs)))+' |')
    yield 'sensitivity','\n'.join(lines)
    lines=['| mini 大小 | 布局 | 1 Gbit/s Simplex / Kudzu | 10 Gbit/s Simplex / Kudzu |','|---|---|---:|---:|']
    for size in ('4096','32768','131072'):
        for topology in ('local2','split'):
            values=[]
            for bw in (1,10):
                choices=[]
                for proto in PROTOCOLS:
                    qualify=[k for k in (1,2,5,10) if (float(data[proto,15,topology,bw,.25,k,size]['capacity_minis_s'])>=120 and float(data[proto,15,topology,bw,.25,k,size]['p95_ms'])<=50)]
                    choices.append(str(min(qualify)) if qualify else '—')
                values.append(' / '.join(choices))
            lines.append(f'| {int(size)//1024} KiB | {ROUTES[topology]} | '+' | '.join(values)+' |')
    yield 'choices','\n'.join(lines)

if __name__=='__main__':
    for name, table in tables(load(HERE/'results.csv')):print(name+'\n\n'+table+'\n')
