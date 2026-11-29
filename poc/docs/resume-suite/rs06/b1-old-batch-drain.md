# B1 旧批次清账授权

专项 §4 的 B1 长停和共用旧锚的变体在原 Scenario 外绑定旧游标首段授权。runner 将 `port-plan.json` 中显式选择的角色及恢复故障批次打包为 `inputs/boundary-plan.json`。封存同时包含原 Scenario 摘要和授权摘要，原 Scenario、profile、seed 和终点字节保持一致。

授权 `old_batch_drain.kind=first_committed_fifo_range` 允许从实际旧 cursor 后第一个合法已提交 G 范围选择一次。其它旧工作只按已经释放的原始交易对账。计划装载核对 N28、同一服务的停止与恢复及原 Scenario 摘要。裸 B1 使用 `old_batch_drain_only`。有边界 selector 的案例仍执行其原规则，并在同一计划中绑定 drain。Hub 用正在执行的恢复批次和服务查询 `Boundary::old_batch_drain_authorization`，并在同一个受控故障批次内安装 scope、恢复服务、归档实际处分。

Certifier 在批次 2 恢复并沿用已组好的原 job。Batcher 通常在批次 2 恢复，lost-batch-reply 在批次 3 恢复。整机 X02 在所选原 job 的真实阶段额外重开，仍续接同一工作。b61 的新区首批等号和 b62 的晚收各保留原 selector 与断言。及时 b30/b31、混合 E2、T11、P1 和 N64 沿用其原交付约束。

可离线生成实际授权文件和 manifest。每次使用新目录。

```sh
python3 -B poc/scenarios/resume-suite/prepare_inputs.py --check
python3 -B poc/scenarios/resume-suite/run.py prepare \
  --case poc/scenarios/resume-suite/cases/B1.json --output "$RS06_DATA/b1-drain-prepare-001"
python3 -B -m unittest discover -s poc/scenarios/resume-suite -v
```

这组命令记录 `PREPARED / NOT_RUN`。正式封包要求实际安装、恢复故障已提交、原批释放及具名清账材料。runner 索引原 EventRecord、RS03 scope/选中/终态和具名能力交付 FileRef。叠加 selector 的案例同时检查原 selector 回执。独立检查器按原收据、D 前缀和签署材料判定整案。
