"""Compare fresh native full-body capacity with the same healthy model input and window."""
import csv
from pathlib import Path
from model import simulate

HERE=Path(__file__).resolve().parent
if __name__=='__main__':
    with (HERE/'native_grouped.csv').open() as f:rows=list(csv.DictReader(f))
    assert len(rows)==16
    differences=[]
    for r in rows:
        k=int(r['k']); payload=int(r['benchmark_payload_bytes']);size,extra=divmod(payload,k)
        assert r['checker_status']=='pass' and r['common_delivered']==r['offered_heights']=='17'
        assert r['interval_start_height']=='2' and r['interval_end_height']=='17'
        native=float(r['cycle_delivery_minis_per_s']); model=simulate(r['protocol'],15,'local2' if r['region_profile']=='R1' else 'split',1,0,k,
                    [size+(i<extra) for i in range(k)],mode='busy',groups=15,warmup_groups=2,seed=42)['mini_per_s']
        differences.append(abs(100*(model/native-1)))
        print(r['protocol'],r['region_profile'],k,f'native {native:.3f}, model {model:.3f} mini/s')
    print(f'Maximum absolute capacity difference across 16 cases: {max(differences):.6f}%')
