# FS02 Python 治理端口复核

候选 `298c5b40e8ceef3c9c5fc138e1a4a755cf6ab42b`。复核范围是 `poc/scenarios/force-suite/governance_port.py`、对应测试及其调用的既有 M3 codec。逐文件以 Git 对象读取，运行以 `git archive` 提取出的相同字节为输入。来源预期固定于 `513d7de76de6dee2c8ddcb1c8469cc4a6738dcac`；使用 [独立预期](source-expectations.md) 的 S01、R03–R07、A01／J02 中适用签名、原交易和格式边界。

**此候选在两个规定边界存在失败。**

| finding | 来源、位置与影响 | 最小重放 |
| --- | --- | --- |
| PORT-1 · 持久格式歧义 | FS01-I v1-r2 `force-suite-v1.md:28,81` 要求拒绝重复 JSON 字段、未知字段和无效版本。FS02-C §4 要求拒用错误版本或不完整状态。`governance_port.py:105–115,131–151` 将签名行额外字段原样留在重新构造的记录中，`json.load` 默认为最后一个重复键覆盖，最终比较又接受 `True == 1`。损坏或非规范记录可以被接纳为完整、可对账的持久原件。已验证的原交易 hash 在这三条输入中仍保持原值。 | `check_fs02_port.py` 分别给同一已写记录插入冲突的两个 `digest` 键（正确值在最后）、改 `version:1` 为 `version:true`，或在新签名行带 `unbound_field`。三种都成功经 `get` 读取。 |
| PORT-2 · 既有 codec 模块导入依赖进程顺序 | FS02-C §1 要求复用指定 M3 CommitteeL1 编码，FS01-I §§1、4 要求治理和批次端口共用 L1 driver。`governance_port.py:12–28` 临时隔离 `l1`，但 M3 `l1.py:16` 与 M2 `l1.py:15` 仍使用全局 `run_anvil`。仓库派生 fixture 具有同名模块。若组合进程先载入该模块，治理端口启动即失败。单独启动或仅预载统一 `l1` 在已测顺序正常。 | `import_collision.py` 先正常导入仓库 `poc/crates/derivation/tests/run_anvil.py` 模块，再导入治理端口。结果 `ImportError: cannot import name 'FIXTURE_KEYS'`，来源明确是派生目录。 |

三个候选自带 unittest 通过，覆盖两次不同请求与 reload、同请求替换合格签名组返回原交易、门槛不足/重复/坏签/跨域命中缓存仍拒绝、同 ID 内容或 nonce 冲突、原 hash 字段替换拒绝。读取固定 M3 digest 与签名包路径确认实际验签含恢复地址、成员集合、不同身份、65 字节、合法 v、low-s 以及地址排序。独立用 Foundry cast 的 Keccak 和原始 Solidity 类型字串重算 EIP-712 digest，用手工 ABI 展开核对 calldata，再用 cast 解码 EIP-155 chain ID、nonce、收件方及 input，重算 raw hash。上述正例均通过。`prepare` 的顺序为同步临时文件、创建不会覆盖同 request ID 的链接、同步目录，然后返回。端口未直接调用 enqueue、广播或出块。

## 重放与范围

数据盘归档在 `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/verifier/port-298c5b4/`。`replay.log` SHA-256 `e4be50cbe4f8d8cf15ba06602d7f8bb3b90cae842a454d8f2cc5ec8544c468f0`。`check_fs02_port.py` SHA-256 `afb25107e2a232522c0b81852dc7f4a58c11191801990d63195b8b73148fa387`。`import_collision.py` SHA-256 `7e3d921c9519637ad00c163b759a1e9bee91858a11a06e62623ba817ebe4a834`。重放无随机输入，Python `3.12.8`、Foundry cast `1.0.0-stable` `e144b82070619b6e10485c38734b4d4d45aebe04`。

```sh
review_dir=$(mktemp -d /tmp/fs02-port-298c5b4.XXXXXX)
archive=/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/verifier/port-298c5b4
git archive 298c5b40e8ceef3c9c5fc138e1a4a755cf6ab42b -- \
  poc/scenarios/force-suite/governance_port.py \
  poc/scenarios/force-suite/test_governance_port.py \
  poc/scenarios/m3-auto-force/l1.py poc/scenarios/m2-healthy-force/l1.py \
  poc/crates/l1-adapter/tests/run_anvil.py poc/crates/derivation/tests/run_anvil.py \
  poc/verification/anvil-l1/independent_codec.py \
  poc/verification/anvil-l1/golden_vectors.py | tar -x -C "$review_dir"
cp "$archive/check_fs02_port.py" "$archive/import_collision.py" "$review_dir/"
cd "$review_dir"
python3 -B -m unittest discover -s poc/scenarios/force-suite -p test_governance_port.py -v
python3 -B check_fs02_port.py
python3 -B import_collision.py
```

`sign_request` 只是按 signer ID 签固定 digest 的函数。逐 signer 私有观察、签署检查、subject 和动作先持久再 Ack、回传签名同样受控记录，需由接线证明。该检查未驱动 Unix 崩溃或断电，未运行真实 Anvil/Authority 收录、队列、跨请求 driver nonce 校验、确认/重组、GFR、Rust 组件、K1–K4 或长跑。真实合约签名/拒绝向量由 Tester 对后续同一命名候选执行；正常端口测试与 cast 字节检查限定为组件结果。
