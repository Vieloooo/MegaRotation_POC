# FS06：actual-G1 报告薄适配合同 v1

输入接口来自FS04提交90b65938cd32e3e33b719ea192ffb232335865fe中的 `poc/verification/force-suite/independent/actual-g1-630/fs06-handoff.md`。这是格式/语义接口checkpoint；当前checker仍在独立复核，最终具名checker与companion报告pin未交付，不能据此声称正式原件导入已验。

- 复用原FS06 `--bundle --report --fs04-root --output` 和同一viewer。按report_version显式分派，P2仍保持8a4d18及文件digest/validate_report原验证；不伪造P2 axes/coverage。
- actual格式为fs04-actual-g1-prefix-v1。最终只接受协调传来的已独立验收clean checker revision及文件pins；不能信任报告自行声明的revision或静默取消旧pin。通过已有check_prefix(bundle.parent)复算、与原JSON严格比较，宜用隔离Python进程避开bare evidence模块串用。CLI的合法scopedFAIL退出1、INC退出2，不可只认0。
- verdict FAIL、f1_suite_verdict INCONCLUSIVE、evidence_integrity CHECKED_AVAILABLE_PREFIX分开展示；保留原报告及首差expected42000000/observed32750000，不把导入成功称PASS。checker与producer SHA分开，按bundle/outer/run/attempt绑定，不能仅凭共享run_id或txhash合并不同包。
- protocol locator必须在原archive根内，经真实SHA、offset/length/trace_seq校验后转现有bytes:start:end。已明确的shared-code归因单列为代码引用文本，不当任意协议原件导入。原件出根、错hash/错范围/错report绑定拒绝。
- 复用分页/raw pane/定位，不逐case/attempt复制viewer，不增通用报告框架、服务或实时流。31907事件不是31907测试case/覆盖，原321浏览器测试不是31k容量证明。

独占实现路径仍FS06：poc/verification/force-suite/replay/{generate.py,test_generate.py,README.md}及必要poc/web/force-suite/{template.html,replay.js,replay.css}；可增加少量本目录自有helper/fixture，不能改FS04 checker/schema/report/API、FS01/FS02/FS03生产代码。先冻结映射/独立期望、一个Builder writer，做小格式fixture和旧P2直接回归。上游最终pins到达后，再绑定真正630报告并在该精确FS06候选同SHA做独立复核与少量Tester/一次实际31k分页和失败定位浏览器检查。不得无final pin先宣称真实导入验收完成。

原FS06 managed工作树保持clean后，从2d60e8709149b9ba4681b0f9bff6fe291628b5fb建立codex/force-fs06-actual-companion分支，原分支/证据保留，不新建聊天/worktree。功能lead6.1-sol/ultra/default，内部6.2按角色effort，Fast关闭。数据/target/TMPDIR在数据盘fs06/actual-companion，禁止Rustbuild/协议SUT运行。必要浏览器重资源测试避让G1；先最小可消费checkpoint，不扩全旧矩阵或服务。当前630真实bundle及hash已冻结：k4-control-630b5ef-1/evidence-bundle.json，b417f6d072aa8f1eaf4de92018019728a19fba371127b82875f2671e638e3f14；新009运行仍未封存，不读mutable prefix作正式输入。
