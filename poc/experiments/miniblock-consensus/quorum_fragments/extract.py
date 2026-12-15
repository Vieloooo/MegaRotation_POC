"""Compare validated local Notar, distinct available shards, and native reconstruction."""
import csv
import hashlib
import json
import statistics
import sys
from collections import defaultdict
from pathlib import Path

def load(p):
    return json.loads(p.read_bytes())

def examine(d, proto, region, size):
    c = load(d/'check.json')
    e = d/'evidence'
    assert c['common_delivered'] == 100 and c['target_met'] and c['complete']
    blocks = {bytes(a['binding']['native_id']):bytes(a['binding']['block_id']) for a in c['completed_decisions']}
    by_h = {a['binding']['height']:bytes(a['binding']['block_id']) for a in c['completed_decisions']}
    h_by = {b:h for h,b in by_h.items()}
    subs = {bytes(a['block_id']):a for a in load(e/'submissions.json')}
    following = {b:subs[by_h[h+1]]['replica'] for h,b in by_h.items() if h<100}
    q = {}
    for a in c['verified_observations']:
        if a['kind'] != {'simplex':'simplex_notarization','kudzu':'kudzu_notar'}[proto]:continue
        b=blocks[bytes(a['native_id'])]
        if following.get(b)==a['observer']:
            q[b]=min(q.get(b,(float('inf'),0)),(a['virtual_ns'],a['sequence']))
    ids={}
    with (e/'objects.bin').open('rb') as fp, (e/'records.ndjson').open('rb') as idx:
        for line in idx:
            a=json.loads(line); kind=a['kind']
            if kind not in ((40,) if proto=='simplex' else (2,3)):continue
            fp.seek(a['object']['offset']);raw=fp.read(173)
            if proto=='simplex':
                if raw[:4]!=b'\x00\x01\x00\x01' or raw[4] not in (1,2,4):continue
                b=raw[107:139]; shard=int.from_bytes(raw[171:173],'big')
            else:
                if raw[:2]!=bytes((kind,1)):continue
                b=blocks[hashlib.sha256(b'regional-bft/kudzu/v2/native-subject'+raw[1:110]).digest()];shard=None
            if b in following:ids[bytes(a['id'])]=(b,shard)
    times=defaultdict(dict); rtime={}; ftime={}; records=defaultdict(list)
    with (e/'events.ndjson').open('rb') as ev:
        for line in ev:
            if b'"event":"native_record_received"' not in line and b'"event":"body_reconstructed"' not in line: continue
            a=json.loads(line); k=a['kind'];t=(a['virtual_ns'],a['sequence']);obs=a['observer']
            if k['event']=='native_record_received':
                rid=bytes(k['record_id'])
                if rid not in ids: continue
                b,shard=ids[rid]
                if following[b]!=obs:continue
                if proto=='simplex':records[rid].append(t)
                else:times[b].setdefault(k['sender'],t)
            else:
                b=bytes(k['block_id'])
                if following.get(b)!=obs: continue
                assert b not in rtime
                rtime[b]=t
                if proto=='simplex':
                    # Use only checked inputs that actually fed this local reconstruction.
                    parts={}
                    for item in k['input_records']:
                        rid=bytes(item); rb,shard=ids[rid]
                        assert rb==b and len(records[rid])==1 and 0<=shard<15 and shard not in parts
                        parts[shard]=records[rid][0]
                    ftime[b]=sorted(parts.values())[4]
                else:
                    ftime[b]=sorted(times[b].values())[5]
    rows=[]
    for h in range(1,100):
        b=by_h[h];t0=subs[b]['virtual_ns'];f,qr,r=ftime[b],q[b],rtime[b]
        assert subs[by_h[h+1]]['view']==subs[b]['view']+1
        assert t0<=min(f[0],qr[0]) and f<=r
        if proto=='kudzu': assert qr<=r
        rows.append(dict(profile=region,protocol=proto,payload_bytes=size,height=h,view=subs[b]['view'],observer=following[b],F_ns=f[0]-t0,Q_ns=qr[0]-t0,R_ns=r[0]-t0,Q_minus_F_ns=qr[0]-f[0],R_minus_Q_ns=r[0]-qr[0],F_seq=f[1],Q_seq=qr[1],R_seq=r[1]))
    return rows

if __name__=='__main__':
    root,out=map(Path,sys.argv[1:3]);rows=[]
    for suite,size in [('1kib',1024),('1mb',1000000),('5mb',5000000)]:
        for prot in ('simplex','kudzu'):
            for region in ('east1-15','east1-8_east2-7'):
                d,=(root/f'formal-{suite}'/'runs').glob(f'{region}-{prot}-coded-*')
                rr=examine(d,prot,region,size);rows+=rr
                print(suite,prot,region,*[round(statistics.median(a[k] for a in rr)/1e6,5) for k in ['F_ns','Q_ns','R_ns','Q_minus_F_ns','R_minus_Q_ns']], [(sum(a[k]<0 for a in rr),sum(a[k]==0 for a in rr),sum(a[k]>0 for a in rr)) for k in ('Q_minus_F_ns','R_minus_Q_ns')],flush=True)
    with out.open('w') as f:
        w=csv.DictWriter(f,fieldnames=rows[0],lineterminator='\n');w.writeheader();w.writerows(rows)
