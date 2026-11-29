# RESUME v1 公共接口冻结

上海时间 2026-11-30T01:09:22+08:00。协调者接受 RS01 候选 `6078652e6f44a7442894497990311e7d4aa5e33e` 和 RS05 首份来源预期 `051f1867ad92ead813f64b30ce45e0b4e54ab656`。两者以文档基线 `c8a923427f7778fef7885f4af2cc53f73ab308aa` 为父提交。本地 main 合并点为 `3b4bf715e30db3a50861602fcdd7fd8639499849`。

- 公共合同 SHA-256 为 `d295040ef8d7b4623f5bd01d330767a90d81130770eaebbe2c5599c3f85df111`，输入 schema 为 `ad42db794b57773d115bdcea5b30f3a9b6c702b45654bd7658bcbe766c30a7c4`。候选原文保留，其冻结状态由本决定登记。
- 已核对 Rust CLI 构建产物，使用 v1 synthetic P1 输入调用 `--resume-suite-check` 返回 INTERFACE_INPUT_BOUND、N=28；单独更改 DEP 字节后拒绝且无成功收据。独立重新验证 scenario 和 profile 子 schema。结构验证不代表执行了 P1。样本核验二进制 SHA-256 为 `34f6de7e42dd1160d3478e9860d86dbc75cb623051caff44244f5a5b99557a09`。
- 独立检查预期的五组 11 高度 origin 序列与规范复算一致，报告 JSON 示例符合其 schema。接口包括 per-reader 输入、排序与发布路径观测、链上位置绑定、G 合法 Replace、历史切面、不可见材料等待和统一 L1 出口。
- 放行 RS01 运行时、RS02 上游、RS03 下游、RS04 治理。RS05 与 RS06 按五槽排程消费接口。首个真实 E2/P1/B1 仍须在命名集成候选上复核，最终两层测试均未运行。后续接口缺项通过协调者冻结增量，现有各模块所有权继续适用。
