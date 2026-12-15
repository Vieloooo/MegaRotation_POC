# 07　证据、复算与下一轮实验

[总览](README.md) · [时延解读](02-bottlenecks.md) · [配对数据 CSV](paired.csv)

## 本次做过哪些检查

2026-12-13，工作区 `b6f2e5e`，Regional BFT 子模块 `f5eb72437edbec19c5702e3c440b22da58a681d3`，Commonware 2026.10.0。本次只新增研究文档与从既有归档提取的 CSV。未修改协议实现或子模块，未启动新的性能仿真。理论部分经过独立源码推导、反例和另一轮交叉审阅，下方的小程序只检验组合计数，不是对异步状态机的形式化证明。

- **规范。** [v10 最终性与有效性契约](../../../formalization_v10/02_session_program_zh_v0_1.md#L301) 和 [v11 架构](../../../formalization_v11/00_arch_zh_v0_1.md)、[v11 区域性质](../../../formalization_v11/02_session_program_zh_v0_1.md)。后两份为当前工作区草案，SHA-256 分别为 `325e53b1d63b087a42f4dabf9bce9dfeb7bf6e5490114b1b083d8203a0a83e48`、`ce22e63ac21bac9d253b891dfaf7e93fccc941d8e586417aef8092e9d589510a`。单机误差 50 ms、完整提案首收预算 20 ms 属于 v11 假设，不能和旧 PoC 1 ms 时钟误差或模拟链路时延互换。
- **采样流。** [尺寸序列](../../experiments/miniblock-consensus/mini_sizes.csv) 来自 EVM 高度 33,557,053，100 份共 36,293 B。只回放字节大小。SHA-256 为 `9d4afeb55d6c61192387cbe6608214bb06b85955f371dff0f1df0b61ff24e9a7`。取 [Simplex 定速记录](../../experiments/miniblock-consensus/native_simplex_measured.csv) 的 K=1、10 ms、1 Gbit/s 两组。归档 manifest 指向主库 `765c3f3` 和子模块 `f5eb724`，带实验驱动。
- **固定尺寸。** [完整正文](../../experiments/miniblock-consensus/native_fixed_body.csv) 和 [编码](../../experiments/miniblock-consensus/native_coded.csv) 各取 1 KiB 与 1 MB、两拓扑、两协议，历史引擎版本 `93ccadcb063213a1a9a0d5760bc16ee11c568feb`。与 `f5eb724` 对比 `src/` 未见差异。输入 seed 42，单 seed、固定传播、健康虚拟链路。5 MB 的截止失败和传输超界另见[此前报告](../general-miniblock-batch-consensus-zh.md)，未混进下方两档统计。
- **计时。** 两种拓扑为同区 15 人和跨区 8+7，单程区内 2 ms，跨区 7/8 ms。18 组各 100 个提案，只有前 99 个有可观察的下一 leader。按下一位实际提案者、原提案身份、观察者和原生 subject 匹配。多个证明只取最早的完成决定。`height` 是实验提案序号，并非 v11 时间格。在这些无换轮样本里它与 view 恰好相同。
- **校验范围。** 核对归档检查器的完成状态、已记录的 trace digest 与输入表，另与原[分片提取结果](../../experiments/miniblock-consensus/quorum_fragments/next_leader.csv) 比对 792 组，观察者和两项时刻全部一致。没有重跑密码学检查器或重新生成归档。原始大文件在本机的 ignored 目录和独立归档中，v11 与既有实验表也属于工作区现有材料。离开本机仍可用随附 CSV 复算统计。

## 可先只用 CSV 复算

从仓库根目录执行。`B_ns` 为完整初收或重建，`Q_ns` 为已验证推进证，`L_ns` 为下一 leader 作观察者时首次完成本地决定。`first_ns/all_ns` 是本轮 15 人首次决定时刻的最小值和最大值，`next_ns` 为下一次提交。单位均为相对当前提案提交的虚拟 ns，不是交付给交易客户端的时间。

以下依次输出 B、Q、L、有符号差 B−Q、L−max(B,Q)、最早决定、最晚决定、下一提案间隔、最晚与最早决定之差的 p50/p95（ms），末列为 B 晚于 Q 超过 0.1 ms 的次数。用 nearest rank 的第 50、95 个值。CSV 的 SHA-256 应为 `21555b2f8de10f71d74d1b0ad9620e87dafb0694ebcf1f408ff5ffe140ea2917`。

```bash
python3 -B - <<'PY'
import csv, collections, pathlib, hashlib
path = pathlib.Path("poc/docs/miniblock-fast-confirmation/paired.csv")
print(hashlib.sha256(path.read_bytes()).hexdigest())
groups = collections.defaultdict(list)
for row in list(csv.reader(path.open()))[1:]:
    load,mode,proto,region = row[:4]
    h,j,B,Q,L,first,last,nxt = map(int,row[4:])
    groups[load,mode,proto,region].append((B,Q,L,B-Q,L-max(B,Q),first,last,nxt,last-first))
def stats(xs):
    return "/".join(f"{sorted(xs)[i]/1e6:.3f}" for i in (49,94))
assert len(groups)==18
for k,g in groups.items():
    assert len(g)==99
    print(*k,*(stats(xs) for xs in zip(*g)),sum(r[3]>100000 for r in g))
PY
```

## 门槛和配对核查

固定一个 q 人集合，按对称性枚举另一集合，求最坏交集。两种 Simplex 配置的排除门槛与双预订互斥门槛应分别为 `(3,4)`、`(9,10)`。Kudzu 10–14 张同对象 First 与 6 张异对象 First 的最小交集依次为 1–5。发生冲突时为何一定需要这些集合，须结合 [03 的协议推导](03-consensus.md)，单凭枚举不成立。最后一段需要原有实验表。

```bash
python3 -B - <<'PY'
from itertools import combinations

for n, f in [(5,1),(15,4)]:
    q = n-f
    # By symmetry fix the q signers. The <=f intersection can all be faulty.
    big = set(range(q))
    def least_overlap(m):
        return min(len(big.intersection(s)) for s in combinations(range(n),m))
    threshold = next(m for m in range(n+1) if least_overlap(m)>f)
    # Fix the first reservation signer set for the two-equal-sets test.
    exclusive = next(m for m in range(n+1)
                     if all(len(set(range(m)).intersection(s))>f
                            for s in combinations(range(n),m)))
    print(n, threshold, exclusive, least_overlap(threshold-1), least_overlap(threshold))
    assert (threshold,exclusive)=={5:(3,4),15:(9,10)}[n]

# Kudzu 15/4/1. How few double signers can a 6-person non-B First set use?
for m in range(10,15):
    first = set(range(m))
    overlap = min(len(first.intersection(s)) for s in combinations(range(15),6))
    assert overlap==m-9
    print(m, overlap, overlap<=4)

# Cross-check Q and B with the earlier, independently extracted coded rows.
import csv
from pathlib import Path
base = Path("poc")
with (base/"docs/miniblock-fast-confirmation/paired.csv").open() as f:
    paired = {(a["protocol"],a["topology"],a["load"],a["height"]):a
              for a in csv.DictReader(f) if a["mode"]=="coded"}
assert len(paired)==792
with (base/"experiments/miniblock-consensus/quorum_fragments/next_leader.csv").open() as f:
    for a in csv.DictReader(f):
        load = {"1024":"1kib","1000000":"1mb"}.get(a["payload_bytes"])
        if not load:
            continue
        b = paired.pop((a["protocol"],a["profile"],load,a["height"]))
        assert (a["observer"],a["Q_ns"],a["R_ns"])==(b["observer"],b["Q_ns"],b["B_ns"])
assert not paired
print("792 matched")
PY
```

## 从本机既有大归档重新提取

以下为本次使用的提取逻辑。`aws` 指向本机独立只读归档，目录名来自原实验。若归档位于其他地方，修改命令行参数。保留既有报告，不覆盖已交付的 CSV。

```bash
aws=/mnt/reth/jy/regional_BFT_sim/artifacts/simulation/aws-quick
out=$(mktemp)
python3 -B - "$aws" > "$out" <<'PY'
import csv, json, sys
from pathlib import Path

study = Path("poc/experiments/miniblock-consensus")
aws = Path(sys.argv[1])
paced = Path("poc/artifacts/minibatch-20261204/runs/paced")

def table(name):
    with (study / (name + ".csv")).open() as f:
        yield from csv.DictReader(f)

def cases():
    for c in table("native_simplex_measured"):
        if (c["k"], c["gbps"], c["pace_ms"]) == ("1","1","10"):
            yield "observed", "full", "simplex", c, paced / c["case"], "check.stdout.log"
    for mode, name in [("full","native_fixed_body"), ("coded","native_coded")]:
        for c in table(name):
            batch = {"1024":"1kib", "1000000":"1mb"}.get(c["payload_bytes"])
            if batch:
                d = aws / ("formal-" + batch) / "runs" / c["run_id"]
                yield batch, mode, c["protocol"], c, d, "check.json"

def earliest(store, key, t):
    store[key] = min(t, store.get(key, t))

out = csv.writer(sys.stdout, lineterminator="\n")
out.writerow("load mode protocol topology height observer B_ns Q_ns L_ns first_ns all_ns next_ns".split())
for batch, mode, proto, c, d, check in cases():
    report = json.loads((d/check).read_bytes())
    assert report["complete"] and report["target_met"] and report["common_delivered"] == 100
    assert report["trace_digest"] == c["trace_digest"] and report.get("checker_status","pass") == "pass"
    e = d/"evidence"
    s = {a["view"]: a for a in json.loads((e/"submissions.json").read_bytes())}
    assert sorted(s) == list(range(1,101)) and report["n"] == 15
    block = {h: bytes(a["block_id"]) for h,a in s.items()}
    native, local, q, body = {}, {}, {}, {}
    for a in report["completed_decisions"]:
        b = a["binding"]
        h = b["height"]
        assert h == b["view"] and bytes(b["block_id"]) == block[h]
        assert native.setdefault(h, bytes(b["native_id"])) == bytes(b["native_id"])
        earliest(local, (h,a["observer"]), a["virtual_ns"])
    for a in report["verified_observations"]:
        if a["kind"] == {"simplex":"simplex_notarization", "kudzu":"kudzu_notar"}[proto]:
            h = a["view"]
            assert bytes(a["native_id"]) == native[h]
            earliest(q, (h,a["observer"]), a["virtual_ns"])
    label = "body_received" if mode == "full" else "body_reconstructed"
    with (e/"events.ndjson").open("rb") as events:
        for line in events:
            if label.encode() not in line:
                continue
            a = json.loads(line)
            if a["kind"]["event"] == label:
                earliest(body, (bytes(a["kind"]["block_id"]),a["observer"]), a["virtual_ns"])
    for h in range(1,100):
        j = s[h+1]["replica"]
        t = s[h]["virtual_ns"]
        B, Q, L = body[block[h],j], q[h,j], local[h,j]
        assert t <= min(B,Q) and max(B,Q) <= L
        assert bytes(report["delivered_prefixes"][j][h-1]["block_id"]) == block[h]
        times = [local[h,i] for i in range(15)]
        out.writerow([batch,mode,proto,c["topology"],h,j] +
                     [v-t for v in [B,Q,L,min(times),max(times),s[h+1]["virtual_ns"]]])
PY
cmp "$out" poc/docs/miniblock-fast-confirmation/paired.csv
```

[06](06-delivery.md) 中的整组字节总和可单独复算。

```bash
python3 -B - /mnt/reth/jy/regional_BFT_sim/artifacts/simulation/aws-quick <<'PY'
from pathlib import Path
import csv, json, sys
root = Path(sys.argv[1])
study = Path("poc/experiments/miniblock-consensus")
for mode in ("fixed_body", "coded"):
    for c in csv.DictReader((study/("native_"+mode+".csv")).open()):
        if c["topology"] != "east1-15" or c["payload_bytes"] not in ("1024","1000000"):
            continue
        batch = "1kib" if c["payload_bytes"]=="1024" else "1mb"
        d = root/("formal-"+batch)/"runs"/c["run_id"]
        report = json.loads((d/"check.json").read_bytes())
        assert report["trace_digest"] == c["trace_digest"] and report["common_delivered"] == 100
        t = report["transport"]
        print(mode, batch, c["protocol"], sum(ch["accepted_transport_bytes"] for ch in t["channels"]), t["bound_status"])
PY
```

## 下一轮怎么证伪方案

以下是待跑的对照，重点是确认是否真的减少用户等待，且安全和尾部进展没有退化。

| 试验 | 匹配对照 | 必须观察到的结果或否决条件 |
|---|---|---|
| 生产忙时定位 | 同一交易流冷缓存、热缓存、去除外部等待的回放 | 分别记录入队、取数、静态验签、执行、状态读写、重放、生成根、落盘。按每个副本与每个阶段报告在途量、服务时间、排队、CPU 及墙钟，定位 >10 s 的主体 |
| 读端先行 | 单网关、并发取证、并发取证加成员开口，另影子记录 3/4 或 9/11 票 | 客户端独验同一对象。统计实际返回时间和覆盖率，任何把弱票当最终证的回答都失败 |
| 流式处理 | 同一输入分布，整份、分段预发、增量执行、首份短切，逐项打开 | 比较 L2a/L2b/L3、末封口耗时、重复执行、失效重算和普通流量 p99。错父和重启后不得复用错误状态 |
| 传输 | 五人完整基线单列。十五人测 1、4、32、52、128 KiB 和 1 MB，两布局、1/10 Gbit/s，K=1/2/5，配对测完整、编码、优先片和二次检查缓存 | 同时看第 q 张票、F、B、证书、实际决定、全员交付、每节点峰值和全网字节。重建次数、CPU 与统一 NIC 排队应可见 |
| 慢路与缺失 | 同一个和两个静默成员、恶意 leader、最后片丢失、坏编码、先证后体、祖先缺失、修复恢复 | 健康 leader 下区分 Kudzu 14/13 和 10 Final 的路径，快路缺证不直接报慢路成功。数据不全不能交付，缺恢复前提的停顿单列 |
| 位置权 | 同格重提、空实际块、跳两格、直接封口、竞争 nonce、缺填单、过期、跨 cid | 每个已决定子块满足预约或规定的可验证释放。不能重复履约，不能用旧预约约束新 cid。单列因预约而没有合法子块的次数 |
| 边界 | 错时 Enter、超时后迟到公证、签前崩溃恢复、stop、Force、RESUME | 保留首次齐备时刻和签名历史，禁止停签后生成新票，区分区域决定、封口、G 与 D |

每档同时给出输入到达率、成功样本分位数、未完成比例、过期与空格数、恢复时间，记录配置版本和 seeds。用同一套输入、同一组观察者、多个延迟与故障样本做配对。原生仿真显式注入校准后的工作成本，墙钟剖析单独保留。满足吞吐后才比较同层级时延，缺数据或超时的请求不从分母消失。
