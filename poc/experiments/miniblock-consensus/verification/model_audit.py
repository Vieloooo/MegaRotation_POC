from collections import Counter, defaultdict
from math import isclose
from pathlib import Path
import json
import subprocess
import sys
from reference import phases, links

EXE = Path(sys.argv[1]).resolve()
EPS = 0.01 # ns, allowing the candidate's 15 significant JSON digits
MS = 10**6

def equal(a, b, tolerance=EPS):
    assert isclose(a, b, abs_tol=tolerance, rel_tol=0), (a, b)

def profile(n, protocol):
    f = (n - 1) // 3
    if protocol == 'simplex':
        return n - f, 0, f, 0
    pairs = [(f, p) for f in range(1, n // 3 + 1) for p in range(n)
             if 3*f + 2*p + 1 == n]
    f, p = max(pairs)
    return n - f - p, n - p, f, p

def solve(protocol, n, delays_ms, chunks, v_ms=0, bw=1, open_=True, warmup=0):
    q, q_fast, _, _ = profile(n, protocol)
    width = len(chunks[0])
    assert all(len(c)==width for c in chunks)
    header = (n,q,q_fast,width,warmup,len(chunks),int(protocol=='kudzu'),int(open_),1,0,bw/8,v_ms*MS,10*MS,42)
    body = (x * MS for row in delays_ms for x in row)
    request = ' '.join(str(x) for x in (*header, *body, *(sum(c) for c in chunks))) + '\n'
    run = subprocess.run([EXE], input=request, text=True, check=True, capture_output=True)
    return json.loads(run.stdout), run.stdout

def independent_shares(packet_ids, packets):
    # Increase every unfrozen flow's rate by the largest jointly feasible
    # increment, freezing each flow on an edge incident to a saturated cap.
    rates = dict.fromkeys(packet_ids, 0.)
    capacity = {}
    pending = set(packet_ids)
    endpoints = {i: (('out', packets[i][2]), ('in', packets[i][3])) for i in packet_ids}
    while pending:
        degree = Counter(endpoint for i in pending for endpoint in endpoints[i])
        increment = min(capacity.get(endpoint, 1.) / count for endpoint, count in degree.items())
        for endpoint, count in degree.items():
            capacity[endpoint] = capacity.get(endpoint, 1.) - increment * count
        saturated = {r for r in degree if abs(capacity[r]) < 1e-11}
        assert saturated
        for i in set(pending):
            rates[i] += increment
            if saturated.intersection(endpoints[i]):
                pending.remove(i)
    return rates

def audit_network(trace, delays, bw):
    packets = trace['packets']
    starts, ends = defaultdict(set), defaultdict(set)
    for i, (kind, view, s, r, length, send, transfer, arrival, bitmap) in enumerate(packets):
        assert s != r and length > 0
        equal(arrival-transfer, MS*delays[s][r])
        assert transfer-send+EPS >= length/(bw/8)
        starts[send].add(i)
        ends[transfer].add(i)
    active = set()
    transfer_bytes = [0.] * len(packets)
    contention_out = contention_in = duplex = False
    last = 0
    for end in sorted(set(starts) | set(ends)):
        dt = end - last
        if dt > EPS and active:
            shares = independent_shares(active, packets)
            for i, rate_fraction in shares.items():
                transfer_bytes[i] += dt*rate_fraction*(bw/8)
            out = Counter(packets[i][2] for i in active)
            inp = Counter(packets[i][3] for i in active)
            contention_out |= max(out.values()) > 1
            contention_in |= max(inp.values()) > 1
            duplex |= bool(set(out) & set(inp))
        active.difference_update(ends[end])
        active.update(starts[end] - ends[end])
        last = end
    assert not active
    for i, (_, _, _, _, length, *_rest) in enumerate(packets):
        equal(transfer_bytes[i], length, max(.1, length*1e-6))
    assert contention_out and contention_in and duplex

def audit_protocol(trace, protocol, delays, width, chunks, v_ms=0, open_=True, warmup=0):
    groups = trace['groups']
    n = len(delays)
    q, q_fast, _, _ = profile(n, protocol)
    assert len(groups) == len(chunks)
    messages = defaultdict(list)
    counters, bytes_ = Counter(), Counter()
    for kind, view, s, r, length, send, transfer, arrival, bitmap in trace['packets']:
        messages[view,kind,r].append((s,arrival,bitmap,send))
        if view > warmup:
            counters[kind] += 1
            bytes_[kind] += length
        if kind == 'body':
            assert length == sum(chunks[view-1]) + (223 if protocol=='kudzu' else 142)
            assert s == view%n
    for name in trace['network']['copies']:
        assert counters[name] == trace['network']['copies'][name]
        assert bytes_[name] == trace['network']['wire_bytes'][name]
    last_cpu = [0] * n
    for j, (g, chunk) in enumerate(zip(groups, chunks), 1):
        assert len(chunk) == width
        assert g['leader'] == j%n
        assert g['view'] == j
        assert g['payload_bytes'] == sum(chunk)
        assert g['canonical_bytes'] == sum(chunk)+80
        assert g['proposal_ns'] >= g['release_ns'] >= g['seal_ns']
        if open_:
            equal(g['seal_ns'], (j*width-1)*10*MS)
        if j > 1:
            parent = groups[j-2]['nodes'][g['leader']]['complete_ns']
            equal(g['release_ns'], max(parent, g['seal_ns']))
        assert g['all_delivery_ns'] == max(own['delivery_ns'] for own in g['nodes'])
        assert g['first_delivery_ns'] == min(own['delivery_ns'] for own in g['nodes'])
        for i, own in enumerate(g['nodes']):
            local_body = own['body_ns']
            assert local_body >= 0
            if i != g['leader']:
                equal(local_body, min(m[1] for m in messages[j,'body',i]))
                assert len(messages[j,'body',i]) == 1
            else:
                equal(local_body, g['release_ns'])
            prior = groups[j-2]['nodes'][i]['complete_ns'] if j>1 else 0
            equal(own['verify_start_ns'], max(prior, local_body, last_cpu[i]))
            equal(own['validated_ns'], own['verify_start_ns'] + width*v_ms*MS)
            last_cpu[i] = own['validated_ns']
            assert own['complete_ns'] >= own['validated_ns'] >= prior
            notar_valid = own['notar_cert_ns']
            if protocol == 'simplex':
                valid_certs = [own[k] for k in ('notar_cert_ns', 'final_cert_ns') if own[k]>=0]
                notar_valid = min(valid_certs)
            equal(own['complete_ns'], max(notar_valid, own['validated_ns']))
            start = own['first_vote_ns']
            if start >= 0:
                assert start >= max(own['validated_ns'], own['metadata_ns'], prior)
            end = own['final_vote_ns']
            if end >= 0:
                equal(end, own['complete_ns'])
            for kind, attr, field, vote_kind, vote_field, need in (
                ('notar_cert','notar_cert_ns','notar_signers','first','first_vote_ns',q),
                ('first_cert','first_cert_ns','first_signers','first','first_vote_ns',q_fast),
                ('final_cert','final_cert_ns','final_signers','final_vote','final_vote_ns',q)):
                at = own[attr]
                bm = own[field]
                if at < 0:
                    assert bm == 0
                    continue
                assert need > 0 and bm.bit_count() == need and bm.bit_length() <= n
                support = {s for s in range(n) if bm >> s & 1}
                assert all(0<=g['nodes'][s][vote_field]<=at for s in support)
                direct = {s for s, t, _, _ in messages[j,vote_kind,i] if t<=at+EPS}
                if 0<=own[vote_field]<=at:
                    direct.add(i)
                relay = any(t<=at+EPS and relayed==bm for _,t,relayed,_ in messages[j,kind,i])
                assert relay or support <= direct, (protocol, j, i, kind, support, direct, bm)
            decision_view = own['decision_view']
            chosen = groups[decision_view-1]['nodes'][i]
            kind = own['decision_kind']
            required = q_fast if kind=='first_cert' else q
            assert decision_view >= j
            assert kind in ('first_cert','final_cert')
            assert own['decision_signers'].bit_count() >= required
            assert own['decision_signers'] == chosen['first_signers' if kind=='first_cert' else 'final_signers']
            assert own['delivery_ns'] >= own['complete_ns']
            equal(own['delivery_ns'], max(chosen['complete_ns'], chosen[kind+'_ns']))

same = links((0,)*15, ((2,),))
split = links(tuple(i%2 for i in range(15)), ((2,7),(8,2)))
for protocol in ('simplex','kudzu'):
    _, _, f, p = profile(15,protocol)
    for name, topology in (('local2',same),('split',split)):
        gr = [(0,)]*16
        actual, data = solve(protocol,15,topology,gr,bw=10**5,open_=False)
        for group in actual['groups']:
            leader = group['leader']
            comp, delivery = phases(leader, topology, protocol, f, p)
            for node, expected_comp, expected_delivery in zip(group['nodes'],comp,delivery):
                equal((node['complete_ns']-group['proposal_ns'])/MS, expected_comp, .001)
                equal((node['delivery_ns']-group['proposal_ns'])/MS, expected_delivery, .001)
        cycle_ms = (actual['groups'][-1]['proposal_ns']-actual['groups'][0]['proposal_ns'])/MS
        equal(cycle_ms, 60 if name=='local2' else 148, .002)
        print(f'{protocol} {name} high-bandwidth phase oracle passed; n=15 leader cycle={cycle_ms:.6f} ms')
    for n in (9,15,21):
        topology = links(tuple(i%2 for i in range(n)), ((2,7),(8,2)))
        chunks = [(4096,100,1000,654,223), (76,4097,812,101,257), (131072,18,399,4196,182), (11,1209,3000,350,418)]
        actual, first_run = solve(protocol,n,topology,chunks,v_ms=.25,open_=True)
        audit_protocol(actual,protocol,topology,5,chunks,v_ms=.25,open_=True)
        audit_network(actual,topology,1)
        _, second_run = solve(protocol,n,topology,chunks,v_ms=.25,open_=True)
        assert first_run==second_run
        print(f'{protocol} n={n} groups=4 K=5: exact body/threshold/CPU/fanout/duplex/max-min and deterministic replay passed ({len(actual["packets"])} packets)')
    delayed = [list(row) for row in same]
    delayed[1][14] = 50
    actual, _ = solve(protocol,15,delayed,[(1024,)],v_ms=1,open_=False)
    audit_protocol(actual,protocol,delayed,1,[(1024,)],v_ms=1,open_=False)
    x=actual['groups'][0]['nodes'][14]
    relevant = 'first_cert' if protocol=='kudzu' else 'final_cert'
    assert x[relevant+'_ns'] < x['body_ns'] < x['validated_ns']
    equal(x['delivery_ns'], x['validated_ns'])
    print(f'{protocol} proof-before-body: {x[relevant+"_ns"]/MS:.6f} ms proof, {x["body_ns"]/MS:.6f} ms body, {x["delivery_ns"]/MS:.6f} ms validated delivery')
