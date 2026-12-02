# Workspace agent 启动目录

状态：已实现并通过自动化验收。用户已接受下述目录、配置、布局和已有环境边界。

## 目标与已确认决定

- cmux、Herdr 统一以 Workspace 根目录作为 agent 的启动目录，不再根据 Workspace repository 数量切换目录。
- 不新增启动目录配置项。
- Zellij 整体保持现状，包括内置默认布局、按 repository 数量分流 agent 的规则和自定义模板能力。需要根目录启动时，用户通过已有模板能力调整；本次不强制覆盖模板指定的 cwd。
- cmux、Herdr 的 agent 位置也统一到 Workspace 层级，repository 的 pane 保留普通 shell。
- 新规则仅应用于新建 Terminal environment。已有环境继续采用，不迁移或重启现有 agent。

## 布局合同

带 agent 请求且需要新建 Terminal environment 时：

| Adapter | 一个 repository | 多个 repository | Agent 启动目录 |
| --- | --- | --- | --- |
| cmux | group anchor 右侧 terminal | group anchor 右侧 terminal | Workspace 根目录 |
| Herdr | overview tab 右侧 primary pane | overview tab 右侧 primary pane | Workspace 根目录 |
| Zellij | 沿用现有 repo placeholder 分流 | 沿用现有 overview placeholder 分流 | 沿用所选模板 |

cmux 的各 repo workspace 继续使用现有 50/50 分栏和三个 terminal，原左侧 agent-or-shell terminal 始终使用普通 shell，cwd 为对应 repository worktree。Herdr 的各 repo tab 继续保留 primary shell 和右侧上下两个 shell，cwd 为对应 repository worktree。overview 或 anchor 的 info pane 继续运行 `zootree info`。

不带 agent 请求时，沿用现有 shell fallback 和目录；本次不增加任何自动启动 agent 的入口。

## 生命周期边界

- `create --run-agent`、`start --run-agent`、`reopen --run-agent` 通过现有启动路径应用上述规则，前提是本次确实需要新建 Terminal environment。
- 已有环境继续采用。再次激活不重建布局，不移动或重启 agent；即使其中的旧 agent 仍位于单 repository 目录，也不执行迁移。
- `open` 继续不请求启动 agent；环境丢失后的重建也不因历史 `agent_cli` 自动启动 agent。
- `--no-multiplexer` 继续跳过终端环境及 agent 启动。
- `add-repo` 继续只追加 repository 对应的终端单元，不启动或移动 agent。从一个 repository 增加到多个 repository 后，新规则创建的 agent 仍在 Workspace 根目录。
- 不改变 agent 命令、alias、prompt、持久化配置和终端恢复状态的合同。

## 实现前已核对的现状

- Zellij、cmux、Herdr 都会根据 repository 数量选择 agent 所在 pane。单 repository 使用对应 repository 的 pane，多个 repository 使用 overview 或 group anchor 的 pane；启动目录随该 pane 变化。
- Zellij 支持自定义 KDL layout，模板可以指定 `$workspace_dir` 或 `$worktree_path` 作为 cwd。cmux 当前只接受 `default` 布局，Herdr 使用内置 topology。
- 采用已有 Terminal environment 时不会迁移 agent，也不会根据本次 agent 请求重新启动它。
- `create --run-agent` 进入 `start` 流程；`start` 和 `reopen` 可请求启动 agent。`--no-multiplexer` 不启动 agent，`open` 不请求启动 agent。
- Workspace instruction index 已在 Workspace 根目录生成；`start`、`reopen`、`add-repo` 会同步，`open` 不同步。
- `add-repo` 不启动或移动 agent，包括从一个 repository 增加为多个 repository 的场景。

事实依据：`src/core/terminal_environment/zellij.rs`、`src/core/layout.rs`、`src/core/terminal_environment/cmux.rs`、`src/core/cmux_layout.rs`、`src/core/multiplexer/herdr.rs`、`src/service/start.rs`、`src/service/reopen.rs`、`src/core/workspace_instruction_index.rs`，以及 ADR-0003 的 repository transaction 合同。

## 实现与验证范围

实现只调整 cmux 的 agent command 路由、Herdr 的 agent pane 选择，以及跟随 agent 位置的相关呈现逻辑。保留通用 layout renderer 的模板能力，不删除现有占位符，不修改 Zellij 的分流规则。

验收条件：

1. cmux 单 repository 与多 repository 的真实 activation 结果均只在 anchor 启动一次 agent，cwd 为 Workspace 根目录；各 repo workspace 不含 agent command，并保留 worktree cwd 和现有布局。
2. Herdr 单 repository 与多 repository 的真实环境创建命令均只在 overview primary pane 启动一次 agent，该 pane 的 cwd 为 Workspace 根目录；各 repo tab 仅运行 shell。新建后的呈现逻辑与 agent 新位置一致，不因单 repository 规则落到旧 agent 位置。
3. 没有 agent 请求时，两个 adapter 的现有 shell fallback 继续有效。
4. 已有 cmux、Herdr 环境继续采用，不创建第二个 agent，不重建或迁移布局。
5. Zellij 内置默认布局、自定义模板和单/多 repository 的既有 agent 分流测试继续保持原断言。
6. `open`、`--no-multiplexer` 和 `add-repo` 的既有启动边界不变。

测试优先覆盖实际 terminal lifecycle facade 和 adapter 命令，不通过在测试中复制新的 repository 数量规则来证明实现。外部命令使用 MockRunner，配置使用临时 ConfigManager；不修改用户的真实终端环境。

已同步 `README.md`、`README.zh-CN.md`、`skills/zootree-usage/references/layouts.md` 中的布局说明，以及 `skills/zootree-dev/SKILL.md` 中受影响的行为约定。执行聚焦测试及仓库要求的 `cargo fmt --check`、`cargo clippy -- -D warnings`、`cargo test`。

## 验收记录

- cmux、Herdr 的单 repository 用例先在旧实现上失败，再在新实现上通过；断言实际 activation 产生的 layout 或外部命令，而非复制数量分流规则。
- `cargo check --tests`、`cargo fmt --check`、`cargo clippy -- -D warnings` 均通过。
- `cargo test --test terminal_environment_test`：24 项通过，覆盖单/多 repository、无 agent 请求、已有环境采用等边界。
- Herdr 私有 adapter 命令测试：20 项通过，包括单/多 repository 的 agent 路由、cwd、命令和创建失败回滚。
- `cargo test`：813 项通过，0 失败。首次运行因沙箱禁止绑定本地 Unix socket，在 CLI/Daemon 用例中失败；允许本地 socket 后完整重跑通过。
- 规范审查和设计符合性审查均无发现。
- 外部终端命令通过 MockRunner 验证；未创建真实 cmux、Herdr 会话进行 UI 验收。

## 讨论结论

Q1 确定不新增配置，并保留已有模板能力；Q2 确定 Zellij 整体不改；Q3 确定 cmux、Herdr 连同 pane 位置一起统一；Q4 确定不迁移已有环境。用户随后通过 implement 授权实现，当前没有未决产品问题。
