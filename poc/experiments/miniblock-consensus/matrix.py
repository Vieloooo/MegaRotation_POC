"""Matched healthy performance cases. Sizes include the mini header, not consensus framing."""
from dataclasses import dataclass, replace
from math import lcm

@dataclass(frozen=True)
class Case:
    protocol: str = 'simplex'
    n: int = 15
    topology: str = 'local2'
    bandwidth_gbps: int = 1
    verify_ms: float = 0
    k: int = 1
    size: str = 'observed'


def cases():
    rows = set()
    def add(**kwargs):
        for protocol in ('simplex', 'kudzu'):
            rows.add(replace(Case(), protocol=protocol, **kwargs))
    # Production trace and K x placement x bandwidth, paired with native Simplex.
    for topology in ('local2', 'split'):
        for bw in (1, 10):
            for k in (1, 2, 5, 10, 20):
                add(topology=topology, bandwidth_gbps=bw, k=k)
            for k in (1, 2):
                for cost in (.25, 1):
                    add(topology=topology, bandwidth_gbps=bw, k=k, verify_ms=cost)
    # Sustained nonempty workloads; bandwidth can rescue dissemination, batching can hide RTT.
    for topology in ('local2','split'):
        for bw in (1, 10):
            for size in ('4096','32768','131072'):
                for k in (1,2,5,10):
                    add(size=size, k=k, topology=topology, bandwidth_gbps=bw, verify_ms=.25)
    # Same payload & NIC when varying committee size, route or application verification.
    for topology in ('low','local2','split'):
        for n in (9,15,21):
            for k in (1,5):
                add(size='4096', n=n, k=k, topology=topology, verify_ms=.25)
    for topology in ('local2','split'):
        for cost in (0,.25,1,4,12):
            for k in (1,2,5,10):
                add(size='4096', k=k, topology=topology, verify_ms=cost)
    # Native fixed-body validation. One 80-byte outer header is added by the model.
    for topology in ('local2','split'):
        for size in ('1024','1000000'):
            add(topology=topology, size=size)
    return sorted(rows,key=lambda r:(r.size!='observed',r.size,r.n,r.topology,r.k,r.bandwidth_gbps,r.verify_ms,r.protocol))


def window(case):
    # Repeat the whole observed size trace and an integer number of 15-leader cycles.
    period = lcm(case.n,100 // case.k) if case.size=='observed' else case.n
    return case.n, max(period, ((3*case.n + period-1)//period)*period)
