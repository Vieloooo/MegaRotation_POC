# FS02 Python 治理端口修复复核

修复候选 `a4f32603a08f3a213ccfe8adc8039fa6160d38c2` 在已复核的 Python 端口范围内通过。[原报告](review-port-298c5b4.md)两项 finding 均在 exact SHA 的隔离重放中闭合。

- **PORT-1。** `governance_port.py:39–45,116–131,158–169` 对每层 JSON 对象拒绝重复键，分别检查持久版本的严格整数类型与签名行的固定字段。以同一真实 M3 签名和原交易重放，冲突重复 `digest`、`version:true`、未知签名字段均拒绝。被拒的第二笔没有写入持久记录，第一笔恢复后仍可核对原 bytes/hash。
- **PORT-2。** `governance_port.py:12–30` 在加载指定 codec 前暂存四个旧的同名模块，并在完成或异常后恢复模块和搜索路径。先导入实际派生 fixture 的 `run_anvil`，再加载治理端口，已验证四个模块槽与 `sys.path` 保持原值，签名端口成功建立。检查覆盖给定的串行启动顺序。

候选自带的五个 unittest 均通过。独立 Foundry cast 和手工 EIP-712/ABI 检查确认摘要、calldata、链 ID、nonce、目标地址和 raw hash 正例仍一致。命令从原报告的 `git archive` 提取步骤开始，替换为本候选 SHA，归档脚本换用下列两项。

```sh
python3 -B -m unittest discover -s poc/scenarios/force-suite -p test_governance_port.py -v
python3 -B check_fs02_port_fixed.py
python3 -B import_collision_fixed.py
```

复现目录为 `/mnt/reth/jy/megaroation_poc/.build/commander-jobs/force-suite-20261128/fs02/verifier/port-a4f3260/`。`replay.log` SHA-256 `c28086b1e6ec42baa2614611b9b5cdaec536d9c5d818821232b9bf888bf0df6a`。两个脚本分别为 `b7e20f41bee4b50f44b429e52068eb3ce3cc7c78399aaf4efc751bb2fb5ac80a`、`a286a0dc41674f8162ee31fe9b4b8e2681b583cd514b2fa72469f32c84e1f364`。Python 3.12.8、Foundry cast 1.0.0，向量为固定输入。

该范围只涉及离线端口的签名、格式、原交易持久记录和导入。驱动器仍须证明实际的每 signer 签署门禁、subject 与签名输出的持久 Grant/Ack、队列/nonce、Authority/Anvil 收录与终局、公共重放与恢复。此候选也未包含 Rust 状态机。
