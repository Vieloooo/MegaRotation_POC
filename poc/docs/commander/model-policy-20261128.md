# Subagent model policy — 2026-11-28

User update: replace subagent `gpt-6.1-sol` with `gpt-6.2-sol`, and `gpt-6-astra` with `gpt-6.2-astra`. This supersedes the subagent model assignments in [the 2026-11-16 policy](model-policy-20261116.md). Role responsibilities, reasoning efforts, concurrency limits and verification gates stay unchanged.

| Role | Model | Reasoning effort |
| --- | --- | --- |
| Main coordinator / feature lead / merge lead | gpt-6.1-sol (unchanged; not a subagent) | ultra |
| Docer / bft_spec | gpt-6.2-astra | high |
| Independent Verifier / bft_verifier | gpt-6.2-sol | xhigh |
| Builder / bft_builder | gpt-6.2-sol | high |
| Tester / bft_simulator | gpt-6.2-sol | high |

Other subagents use `gpt-6.2-sol` and retain their existing reasoning effort. The main-chat default in `.codex/config.toml` is unchanged. The four role files in `.codex/agents/` specify the new models for future loading.

Subsequent user preference on 2026-11-28: disable Fast mode for future chats and subagents. Use explicit standard service tier `default`, rather than inheriting global `priority`. Feature/merge chats remain Ultra; subagent efforts stay as listed above. The repository config records this speed preference, and the coordinator verifies saved settings for dispatched chats. This speed change does not change model assignments.

At the next authorized subagent spawn, verify the effective model/effort. A host may retain an older fixed named-role catalog even after the files change. In that case use a generic agent with the same role instructions, explicit requested model/effort and `fork_turns=none`, or reload through supported means. Do not silently use the older model or claim that editing files changed an already-running agent.

Do not restart stopped/idle chats or agents merely to propagate this policy. Historical execution records, actual-turn metadata, archived prompts and experiment evidence retain the models actually used. Existing worktrees may have older local role files; future authorized work must read this policy and select the requested models explicitly.

Preserve source-first independent expectations, one writer per path, frozen contracts, same-revision verification and simulation. Five active user-chat slots, actual subagent concurrency slots and the single heavy-build lock are unchanged. Model configuration updates do not authorize starting new user chats, changing protocol behavior or rerunning benchmarks.
