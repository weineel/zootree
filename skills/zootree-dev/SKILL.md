---
name: zootree-dev
description: >
  帮助开发者理解和修改 zootree 的 Rust 源代码，遵循项目架构和编码约定。
  当用户提到开发 zootree、添加命令/子命令、修改 zootree 配置或核心逻辑、
  编写 zootree 测试、或需要理解 zootree 代码架构时，使用此 skill。
---

# zootree 开发指南

## 项目架构

```
src/
├── main.rs          # 入口点: CLI 解析 + config recovery 提前路由 + tracing 初始化 + 常规命令路由
├── lib.rs           # 模块声明
├── cli/             # CLI 命令定义和处理
│   ├── mod.rs       # Cli struct + Commands enum (clap derive)
│   ├── config.rs    # config path/show/edit recovery + agents 人类/JSON 输出
│   ├── repo.rs      # repo add/list/edit/remove
│   ├── edit.rs      # edit [name] [--path]: 打开 Workspace configuration 并在编辑后校验
│   ├── add_repo.rs  # add-repo 参数、交互选择、结果输出与 core transaction 调用
│   ├── daemon.rs    # daemon start|stop|status 与隐藏的前台入口 daemon run
│   ├── remote.rs    # 命令行客户端模式：发现 Daemon（三态探测 + 协议/能力检查）、事件流等待、Ctrl-C、环境快照
│   ├── operations.rs # operations cancel <id>：显式取消 Daemon 里的 Operation
│   ├── create_flow.rs # create draft、当前 repo 发现、校验与 WorkspaceConfig 转换
│   ├── workspace.rs # create/start/list/open/reopen/done/merge/cancel
│   ├── template.rs  # template list/save
│   ├── prune.rs     # prune 清理
│   ├── completions.rs # 生成 shell 补全脚本 (completions 子命令)
│   └── info.rs      # info [name] [--watch]
├── config/          # 配置管理
│   ├── mod.rs       # ConfigManager: 配置读写中枢
│   ├── name.rs      # config-backed repo/workspace/template 名称 slug 校验
│   ├── global.rs    # GlobalConfig + HooksConfig + HookValue
│   ├── repo.rs      # RepoConfig + LazyGitConfig
│   ├── workspace.rs # WorkspaceConfig + Event + WorkspaceStatus
│   └── template.rs  # TemplateConfig
├── core/            # 核心功能
│   ├── mod.rs
│   ├── agent_cli.rs # agent 默认值、alias 解析与共享 catalog
│   ├── git.rs       # GitOps: worktree/merge/push 等 git 操作
│   ├── hook.rs      # HookEngine + typed HookInvocation
│   ├── layout.rs    # LayoutRenderer: KDL 模板变量替换
│   ├── logging.rs   # tracing 日志目录、daily rotation 与保留策略初始化
│   ├── multiplexer/
│   │   ├── mod.rs      # crate-private adapter command 模块
│   │   ├── zellij.rs   # crate-private Zellij 命令翻译
│   │   ├── cmux.rs     # crate-private cmux group 命令翻译与 rollback
│   │   └── herdr.rs    # crate-private Herdr JSON CLI 命令翻译与创建事务
│   ├── terminal_environment/
│   │   ├── mod.rs      # 稳定 activate/close 门面、opaque stored state 解释与 adapter 路由
│   │   ├── cmux.rs     # cmux group reconciliation、layout/agent placement 与规范状态
│   │   ├── zellij.rs   # Zellij session reconciliation、KDL/agent placement 与规范状态
│   │   └── herdr.rs    # Herdr workspace reconciliation、内置 topology、agent 与规范状态
│   ├── cmux_layout.rs  # cmux JSON layout renderer
│   ├── copy_files.rs # 文件复制逻辑
│   ├── editor.rs    # $VISUAL/$EDITOR/vi 解析与 CommandRunner 交互式启动
│   ├── name_gen.rs  # 工作空间名称生成器
│   ├── repo_names.rs # repo 名称冲突处理
│   ├── repo_status.rs # 注册 repo 配置路径存在性检查
│   ├── reopen.rs   # archived workspace 的全量恢复计划、Git worktree 执行与回滚
│   ├── worktree_status.rs # workspace repo worktree 路径存在性检查
│   ├── workspace_allocation.rs # create/CLI preview/start 共用的名称、目录、精确本地分支与 pending 分支预留检查
│   ├── workspace_instruction_index.rs # workspace 根 AGENTS.md/CLAUDE.md 派生索引与 best-effort 原子替换
│   ├── workspace_repository.rs # in-progress workspace 增加 repo 的跨 Git/hook/terminal/config 事务
│   └── completers.rs # 动态补全候选生成器 (workspace/repo/template/agent alias)
├── daemon/          # 可选本机 Daemon（ADR-0006）：unix socket 上的 HTTP + JSON，核心保持同步
│   ├── mod.rs       # start()/DaemonHandle、DaemonOptions、协议版本/能力串常量、单实例 flock、陈旧端点接管、Activity（空闲退出）、inspect()
│   ├── endpoint.rs  # 端点命名（按大版本）、0600 发现文件、三态存活探测 Liveness
│   ├── server.rs    # axum 路由与中间件（活动计数 → 鉴权 → 版本协商）、/status、/shutdown、只读端点、done/merge/cancel（submit）、GET /events、空闲/信号退出
│   ├── mutations.rs # start/reopen/add-repo/create/cleanup/prune/repo 登记与移除等其余修改端点
│   ├── operations.rs # Operation 注册表（忙碌判定、保留策略）、OperationHandle/OperationSink、RunnerFactory/DynRunner、done/merge/cancel 请求体与 Job
│   ├── cancel.rs    # POST /operations/{id}/cancel 与取消结果说明（canceled_info）
│   ├── events.rs    # 全局事件流 GET /events（SSE）：EventHub 环形缓冲、序号、续传、resync、DaemonEvent、EventProducer、subscribe
│   ├── watcher.rs   # 外部变化检测：ChangeDetector trait、FsDetector、Watcher 线程
│   ├── auth.rs      # 可替换的鉴权层：Authenticator trait + BearerToken + require_auth 中间件
│   ├── transport.rs # 监听器传输枚举 Listener（目前仅 Unix；回环 TCP 仅预留）
│   ├── api.rs       # 只读接口的同步 body 构造，复用 cli::json_view / AgentCatalog，不改字段
│   ├── error.rs     # ApiError 与稳定错误码常量 ERROR_CODES
│   └── client.rs    # 阻塞式 unix socket HTTP 客户端（CLI 与测试共用）
├── tui_app/         # TUI 应用框架（ratatui + crossterm）
│   ├── mod.rs       # Event / App trait / run_app 事件循环
│   ├── create_wizard/
│   │   ├── mod.rs        # 稳定门面、公共 re-export 与 wizard 运行入口
│   │   ├── state.rs      # wizard 状态、页面模型与步骤导航数据
│   │   ├── navigation.rs # 键盘事件、校验、提交与取消状态转换
│   │   ├── render.rs     # wizard 页面与 review/draft 面板渲染
│   │   ├── repo_page.rs  # 仓库列表交互与显示标签
│   │   └── text_field.rs # 基于 tui-textarea 的文本字段状态
│   ├── info.rs      # InfoApp + 格式化辅助函数
│   └── prompt.rs    # TUI 通用确认 prompt
├── runner.rs        # CommandRunner trait + RealRunner + MockRunner
├── service/         # 服务层：生命周期“请求进、结果出”（context.rs 事件接口/EnvSnapshot/EnvRunner，lifecycle.rs done/merge/cancel（done 分阶段：预检 → 全部合并 → 全部清理，ADR-0007），start.rs start/open/AttachRequest，reopen.rs，create.rs，add_repo.rs，cleanup.rs 归档 worktree 精确确认清理并保留配置，prune.rs，repos.rs 仓库注册/移除保护，workspace_query.rs 展示过滤/排序/keyset分页）
└── tui.rs           # dialoguer 封装的交互式 UI 工具函数
```

## 核心设计模式

### CommandRunner 依赖注入

所有外部命令调用通过 `CommandRunner` trait 进行，支持测试时用 `MockRunner` 替换：

```rust
// runner.rs
pub trait CommandRunner {
    fn run(&self, spec: &CommandSpec) -> Result<Output>;
}

pub struct RealRunner;      // 真实执行命令（run_streaming 边读边回调）
pub struct MockRunner {     // 测试用
    pub calls: RefCell<Vec<CommandSpec>>,
    pub responses: RefCell<Vec<Output>>,
}
```

`run_streaming(spec, &mut FnMut(OutputLine))` 在整体捕获之外逐行转发 stdout/stderr（失败时仍返回完整输出）；默认实现先 `run` 再回放，所以 `MockRunner` 无需改动，回放顺序为先 stdout 后 stderr。`HookEngine::execute_streaming` 与 `GitOps::with_output` 使用它；服务层据此发出 `ServiceEvent::StepStarted/Log/StepFinished`，CLI 适配层仅在 `-v/--verbose`（debug 级）下显示，默认输出不变。

所有 `core/` 模块的函数接受 `&R: CommandRunner` 泛型参数。

### Hook invocation 门面

`src/service/` 是 CLI 与 Daemon 共用的服务层：函数接收请求对象和 `RequestContext`（`EventSink` 事件接口 + `EnvSnapshot` 环境快照），不得打印、不得进入交互、不依赖 clap 类型；缺少决定时返回错误（如 cancel 的 `UncommittedConfirmationRequired`，由 CLI 适配层提示后带 `confirmed_changes`（各仓库未提交改动的指纹）重试，旧客户端仍用 `confirmed_uncommitted`）。子进程经 `EnvRunner` 套用快照白名单变量。`cli::workspace::handle_done` / `handle_merge` / `handle_cancel` / `handle_start` / `handle_open` / `handle_reopen` / `handle_create`、`cli::add_repo`、`cli::prune`、`cli::repo` 只做参数解析、交互向导/选择和事件打印（`CliEventSink`）；create 向导产出 `CreateDraft` 后交给 `create_workspace_from_draft`，缺 title/repos 时 `create_workspace` 直接报错。start/open/reopen（`start.rs`、`reopen.rs`）不进入前台 attach：终端环境的 `run_interactive` 被 `DeferInteractive` 记录，服务返回 `SessionOutcome.attach: Option<AttachRequest>`，由命令行用 `AttachRequest::run` 执行（Herdr attach 失败为警告，其他为错误）。终端环境的“是否已在 zellij/herdr 会话内”由 `TerminalEnvironment::with_caller(.., &CallerContext)` 注入，服务层从请求的 `EnvSnapshot` 构造（`CallerContext::from_vars`）；`TerminalEnvironment::new` 仍读本进程环境，仅供未经服务层的调用方。Zellij 的提示行经 `Activation.notices` 返回，不再直接 `println!`。start 失败回滚（`StartRollback`）随 start 迁入服务层。测试见 `tests/service_lifecycle_test.rs`、`tests/service_create_repo_test.rs`、`tests/service_start_test.rs`（临时配置目录 + `MockRunner`）。

`done` 与 `merge` 在只读预检阶段收集需要切换分支的仓库，通过 `BranchSwitchConfirmationRequired` 返回清单。CLI 展示整份清单，用户同意后携带 `confirmed_switches` 重试，服务端重新校验。全局 `--yes` 直接授权分支切换，并映射到 `cancel` 的 `confirmed_uncommitted`。`reopen` 的覆盖授权由 `--overwrite <repo>` 或其交互确认处理。

`src/core/hook.rs` 以类型化 `HookInvocation` 作为 Hook module 的唯一执行 interface。Workspace 与 repo invocation 分别通过 `for_workspace` / `for_repository` 构造；`HookStage`、`HookOperation` 和 `WorkspaceStatus` 明确执行阶段与持久化状态。repo 构造器接收 repo/global 两个候选 Hook，在 module 内统一执行 repo-first/global-fallback 并生成配置来源，调用者不能单独伪造 provenance。

`HookEngine::execute` 根据 invocation 统一派生 cwd 和环境变量。每次执行先通过 `CommandSpec.env_remove` 清除所有官方 `ZOOTREE_*` Hook 变量，再只注入当前 scope 适用的值；普通父进程环境仍继承。repo invocation 同时暴露注册仓库 Source checkout 与 Workspace worktree，workspace invocation 不暴露 repo-only 变量。完整环境合同和 lifecycle 矩阵记录在 `docs/adr/0005-make-hook-environments-deterministic.md`。

### Terminal environment 生命周期门面

`src/core/terminal_environment/mod.rs` 定义 workspace caller 最终使用的同步生命周期门面。它直接持有 `ConfigManager`、`GlobalConfig` 和 `CommandRunner`，公开稳定的 `activate` / `close`；crate 内还为 `core::workspace_repository` 提供 adapter-neutral、opaque 的 repo `prepare` / `apply` / `rollback` seam：

```rust
pub struct TerminalEnvironment<'a, R: CommandRunner> {
    config_manager: &'a ConfigManager,
    global_config: &'a GlobalConfig,
    runner: &'a R,
    in_zellij: bool,
    herdr_caller: HerdrCallerContext,
}
```

两个 caller-context 字段都在 facade 构造时捕获，仅影响对应 adapter 的呈现行为；它们不参与 Terminal environment 的目标选择或持久化 identity。

`WorkspaceConfig.multiplexer_state` 的 TOML 字段名保持不变，但 Rust 类型是内部字段私有的 `StoredTerminalEnvironmentState`。配置层只负责 serde round-trip，只有 Terminal environment module 内部的私有类型解释 legacy state 或 `version + adapter + payload` envelope；未知版本同样必须可读并无损保存。配置层不公开 legacy state 结构。

cmux、Zellij 与 Herdr 均通过 `TerminalEnvironment::activate` / `close` 路由。adapter 优先使用可信 stored ref，失败后按确定性 display name 唯一恢复，无匹配时创建，歧义时拒绝猜测。成功 activate 返回 `version = 1` 的 opaque state；复用已有 terminal environment 时不会注入 agent，并通过 `Activation.warnings` 报告被忽略的请求。workspace caller 只保存返回 state 和记录 warning，不解释 adapter outcome/runtime refs。

`start` 与 `open` 共用同一个 activate caller seam：成功后保存 opaque state 并呈现 warning；`start` 在 worktree 与 `in_progress` 已完成后若激活失败，返回可由 `open` 重试的 partial-success 错误且不回滚。`done` / `cancel` 先完成 event 和最终状态归档，再调用 best-effort close；close warning 不改变最终 workspace 状态。`CloseReport.closed` 表示 adapter 是否确认目标已关闭，warning 只补充恢复过程信息；`reopen --overwrite` 必须检查 `closed`，成功 fallback 即使带 warning 也可继续。`--no-multiplexer` 只跳过当次 `start` / `reopen` 的 activate。

`core::reopen` 把 archived workspace 恢复封装为两段式边界：`build_reopen_plan` 完成全部只读 Git、路径和用户决策检查，`execute_reopen_plan` 才创建或覆盖 worktree、复用 `copy_files` / `post_create`、写 `reopened` event 并迁移状态，最后复用既有 `post_start`。reopen 的目标 Workspace 必须通过 `ReopenPlan::apply_current_terminal_config` 使用当前 global `[multiplexer]` 快照，应用 `ReopenOptions.multiplexer` 的可选 kind 覆盖并清空 archived `multiplexer_state`；若 overwrite 需要先关闭旧环境，close caller 应重新加载 archived Workspace，仅把旧 config/state 用于定位旧 runtime。状态迁移前失败必须保留原 archived config 且 best-effort 回滚本次新建 worktree；迁移后的 hook/terminal 失败是可用 `open` 重试的 partial success。

`core::multiplexer` 是 crate-private 命令翻译实现，不提供通用 trait，也不暴露 launch、identity 或 outcome 类型。其私有模块单元测试直接验证精确 argv、环境变量清理、输出解析和 rollback；integration tests 只通过 `TerminalEnvironment` 验证生命周期 contract。

`core::workspace_repository::add` 是给 `in_progress` Workspace 增加 repo 的唯一事务入口。它在副作用前完成状态、repo、Target branch、Workspace branch、worktree path 和 terminal plan 校验；成功顺序是 worktree、`copy_files`、repo-first/global-fallback `post_create`、membership/event 原子保存、Workspace instruction index 同步、terminal apply，并仅在 terminal outcome 改变 opaque state 时再次原子保存。后半段失败时按已产生副作用的逆序清理本次 terminal unit（如有）、恢复旧 Workspace config/index，再清理 worktree 和 branch；不会执行 global `post_start`、创建缺失终端或操作 agent。CLI 只负责参数/交互和用户输出，不解释 adapter runtime ref。

`core::workspace_instruction_index::sync` 是 Workspace instruction index 的唯一写入 seam。它按 `WorkspaceConfig.repos` 顺序只检测各 worktree 根目录的精确 `AGENTS.md` / `CLAUDE.md`，并直接原子替换 workspace 根目录的同名文件。两者始终保留 workspace 文件边界规则；`AGENTS.md` 还始终保留提交后 rebase、解决冲突并验证的流程，以及全部 repo 的已记录 Target branch，即使没有仓库级 `AGENTS.md`；缺失目标时要求确认。`CLAUDE.md` 没有匹配项时仅含边界规则。两个文件独立 best-effort，失败通过 `tracing::warn!` 报告但不返回错误。`start`、`reopen` 与 `add-repo` 只在状态或 membership 成功持久化后调用；`open` 和其他命令不调用。

`terminal_environment::zellij` 负责 session 恢复、KDL layout 准备、agent placement 和规范状态；`src/core/multiplexer/zellij.rs` 只翻译 Zellij 命令。外部 Zellij 时前台创建/attach，内部 Zellij 时后台创建或提示已存在；close 先确认 session，目标不存在视为成功，list/delete 失败进入 `CloseReport.warnings`。

`src/core/multiplexer/cmux.rs` 中的 cmux helper 只负责 group-aware 命令翻译和 rollback：第一个 repo workspace 先创建，再通过 `workspace-group create --from <first-repo>` 创建 group；cmux 会自动生成一个默认 header/anchor，所以 zootree 随后创建自己的 anchor workspace、`set-anchor` 到它、并关闭 cmux 自动生成的默认 anchor。后续 repo workspaces 加入同一 group。group 恢复决策、agent 终端位置和运行时引用解释集中在 `terminal_environment::cmux`。新建环境的 agent 始终在 anchor 右侧、Workspace 根目录启动，各 repo workspace 仅保留 worktree 中的普通 shell。

Herdr mode 把一个 zootree workspace 映射为显式 named session 中的一个 Herdr workspace；规范 state 保存 `session`、`workspace_id` 和 `label`。`terminal_environment::herdr` 负责按 stored ID/精确 label 恢复、内置 overview/repo tab topology、单 agent placement 与 caller session 判断；`multiplexer::herdr` 只通过 `CommandRunner` 构造 `herdr --session <session> ...`、解码 JSON 并在结构创建失败时关闭整个新 workspace。新建环境的 agent 始终在 overview 右侧 primary pane、Workspace 根目录启动，带 agent 时初始落点也位于该 pane；各 repo tab 保留 worktree 中的普通 shell。zootree 不管理 Herdr server/session，也不修复已有 topology。

cmux、Herdr 的 agent 位置不随 repo 数量变化，AgentIntent 仅在新建环境时生效；采用已有环境不迁移或重启 agent。Zellij 继续保留单 repo 使用 repo placeholder、多 repo 使用 overview placeholder 的既有规则与模板 cwd。

### ConfigManager 模式

`ConfigManager` 是配置读写的中枢，不依赖外部命令（不需要 runner）。
- 初始化: `ConfigManager::new()` → `~/.config/zootree/`；home 为相对路径时先按当前目录绝对化
- 测试: `ConfigManager::with_base_dir(temp_path)` 指向临时目录
- `global_config_path()` 是全局 `config.toml` 路径的唯一定位入口
- config recovery 的原样读取、按需创建和强制解析分别使用 `read_global_config_source()`、`ensure_global_config_file()`、`parse_global_config_file()`，CLI 不直接读写配置文件
- `load_global_config()` 仅用于常规运行时加载；文件缺失时返回 `GlobalConfig::default()`
- 所有 save/load 使用 `toml` crate 进行序列化
- workspace 列表读取使用稳定排序：按传入 status 顺序遍历，每个 status 内按 workspace name 排序
- 需要同时使用 workspace status 和配置时，优先用 `list_workspaces_with_status`，避免先 `list_workspaces` 再逐个 `load_workspace`

- `locate_workspace_config()` 只定位不解析，使损坏的 Workspace configuration 仍可被找到并修复；`check_edited_workspace_config()` 仅校验可解析且 `name` 与文件名一致

### Workspace 分配与启动预检

`service::create::prepare_create` 先解析仓库/模板、目标与显式分支，再通过 `allocate_draft_name` 选择候选。CLI `draft_from_args` 复用同一只读分配检查；`create_workspace_from_draft` 接收 runner，并在保存前重新校验。`core::workspace_allocation` 统一检查全部状态的名称/目录占用、精确本地 `refs/heads/<branch>` 和共享仓库的 pending/in_progress 分支预留；Git 查询错误直接传播。`NameGenerator::select_available` 接受有限候选序列和 fallible 校验，后缀候选同样受检，耗尽返回错误。

跨进程 `ConfigManager::lock_workspace_allocation` 保护分配到 pending 配置保存，锁文件为 `workspaces/.locks/.allocation.lock`，与合法 Workspace 名的锁文件分离。同时需要两种锁时按 allocation → Workspace 顺序获取。Daemon 自动创建把持锁的 `PreparedCreate` 从预分配传到 Operation worker，`create_prepared_workspace` 再次校验后保存，busy key 与最终名称一致；拒绝/失败自动释放锁。

`start` 在 allocation 与 Workspace 锁内完成全部仓库的 branch/path/target 预检，再释放 allocation 锁，保留 Workspace 锁执行 worktree 和 hook。pending 配置在执行期间继续预留分支。`StartRollback` 只登记成功 `worktree add -b` 创建的资源，移除 worktree 成功后才删除该次创建的分支；失败 add 对应的分支没有 ownership，保留原状。状态提交前失败保持 pending，清理错误与原始错误一起返回。真实临时 Git、旧分支 SHA、外部竞争与重试验收见 `tests/workspace_allocation_test.rs`，命令与 HTTP 接缝分别见 create/start/daemon 的服务测试。

### 机器可读输出

`list --json`、`info <name> --json`、`repo list --json` 的结构由 `src/cli/json_view.rs` 的纯函数构建，属于对外稳定契约（Paseo 插件等调用方依赖）。`info --json` 带有已解析的 `agent_command`（argv）。交互式提示在 stdin 不是终端时（`run_inline`）直接报错，保证被程序调用时不会挂起。

`service::workspace_query::query_workspaces` 是 CLI/Daemon 共用的只读展示查询门面：`WorkspaceQueryRequest` 过滤状态、任一关联 repo、unassigned 并集与 title/name/description 关键词；按真实 created_at 绝对时间倒序、name 升序（坏时间最后）排序，再做 keyset 分页。`WorkspaceQueryPage` 保留配置对象，JSON 适配由 `json_view::workspace_query` 构造 `{items, total, next_cursor, has_more}`；摘要字段保持不变。cursor 绑定规范化过滤条件、不绑定 limit，错误使用 `InvalidWorkspaceQuery` 映射 HTTP400；limit 是任意正 usize，缺省30。新 CLI `list --repo/--query/--unassigned` 筛选不分页时 JSON 仍为全量匹配数组，显式 `--limit/--cursor` 才变成分页对象。旧无新参数 list 和 SSE snapshot 不走展示查询，完整读取与生命周期范围不能被 UI 分页裁剪。公开 HTTP/CLI 验收在 `tests/workspace_query_test.rs`，旧 Daemon 降级在 `tests/cli_client_test.rs`。

### Daemon（`src/daemon/`，ADR-0006）

可选的本机进程，核心保持同步，tokio/axum 只承载传输。线上协议（端点、请求体、Operation 视图、错误码、事件、版本与能力规则、环境快照、令牌与文件权限）的唯一参考是 `docs/daemon-protocol.md`；用户用法在 README “Daemon” 一节。改协议行为时必须同步这两处与本节。

**模块职责**

- `mod.rs`：`start()` 返回 `DaemonHandle`；单实例 flock、陈旧端点接管（只删确认已死的 socket）、`Claim::release` 只清理自己发布的文件；常量 `PROTOCOL_VERSION`、`MIN_COMPATIBLE_PROTOCOL_VERSION`、`CAPABILITIES`、`DEFAULT_IDLE_TIMEOUT`；`DaemonOptions`（端点名、空闲超时、`runner`、`operation_retention`、`event_retention`、`scan_interval`、`detector` 均可由测试替换）；`Activity`（打开的请求/事件流与运行中的 Operation 阻止空闲退出）；`inspect()`。
- `endpoint.rs`：按大版本的端点名、0600 发现文件（原子写）、三态存活探测 `Liveness`（只有 refused/不存在算已死，超时与权限错误是 Unknown，绝不据此删除）。
- `server.rs`：路由与中间件顺序（`track_activity` → `require_auth` → `negotiate_version`）、`/status`、`/shutdown`、只读处理器、`done`/`merge`/`cancel` 与 `submit`、`GET /events`、空闲与信号退出。
- `api.rs`：只读 body 构造，复用 `cli::json_view` 与 `AgentCatalog`，不改字段。
- `GET /workspace-query` 由 `workspace_query` 能力门控并复用上述查询服务；`api.rs` 校验 URL 参数、将查询输入错误映射为稳定 bad_request 信封。Consumer 检查能力后调用新端点，不可把参数发往会忽略未知参数的旧 `/workspaces`。
- `mutations.rs`：其余修改端点（start/reopen/add-repo/create/prune/repo 登记与移除），统一走其中的 `spawn`。
- `src/service/cleanup_recovery.rs` 保存 Done 和 Cancel 的清理进度，核对 worktree 归属及原授权，再恢复清理。CLI 和 Daemon 共用此逻辑。
- `operations.rs`：Operation 注册表（状态、累计输出、结果/错误、原子忙碌判定、保留最近 100 条或 24 小时、仅存内存）、`OperationHandle`（句柄未显式结束就被丢弃，即 worker panic，记为失败，Workspace 不会卡在忙碌）、`OperationSink`、`DynRunner`/`RunnerFactory`、`done`/`merge`/`cancel` 请求体与 `Job`。服务错误映射：`WorkspaceBusy` → `busy`，`UncommittedConfirmationRequired` → `confirmation_required`（带 `repos`，请求带 `confirmed_changes` 时另带 `changes`），其余 `operation_failed`（`message` 为完整错误链）。
- `cancel.rs`：`POST /operations/{id}/cancel` 与取消结果说明 `canceled_info`。
- `events.rs`：`EventHub`（环形缓冲 1000 条/10 分钟、序号、续传、resync）、`DaemonEvent`、`EventProducer` 接口、`subscribe`、`announce_workspace`/`announce_outcome`。
- `watcher.rs`：外部变化检测，`ChangeDetector` trait（默认 `FsDetector`）、`Watcher` 线程。
- `auth.rs` / `transport.rs`：可替换的鉴权层（`Authenticator` + `BearerToken`）与监听器枚举 `Listener`（目前仅 Unix）；Web 扩展点仅预留，见 `docs/daemon-extension-points.md`，改这些位置不得改变现有 unix socket 与令牌校验行为，也不得加入未使用的运行时代码。
- `error.rs`：`ApiError` 与稳定错误码常量 `ERROR_CODES`。码只增不改名、不复用。
- `client.rs`：阻塞式 unix socket HTTP 客户端与 SSE `EventStream`（命令行与测试共用）。

**开发约定**

- 只读接口的 body 必须与对应 `--json` 完全相同；能力串 `read_api`。新增行为用新的能力串门控，新增字段/错误码/能力不升协议版本，删除方法、改字段语义或改鉴权才升。
- 新增修改端点：构造 `operations::Job`（环境快照 + 同步服务调用）。`done`/`merge`/`cancel` 经 `server::submit`（先校验 Workspace 存在），其余放进 `mutations.rs` 并在 `routes()` 注册、经其薄包装 `spawn`；二者最终都走唯一的 `server::spawn`，所以所有 Operation 种类自动获得取消令牌与取消感知的收尾（`fail_with`）。流程：校验 → `OperationRegistry::start`（原子忙碌判定 + `Activity::begin_operation`）→ `spawn_blocking`；服务事件经 `OperationSink` → `OperationRegistry::record_event` 进入输出并扇出到事件流；调用 `events::announce_outcome` 先发 `workspace.changed`/`workspace.removed`/`repo.changed` 再发 `operation.finished`，所以新端点自动获得事件，不依赖扫描。请求体未知字段 400，缺必填字段在登记 Operation 前 400，绝不进入向导或提示。忙碌键：Workspace 名，或 `repo:<名>`。
- 服务层不得提示、不得打印；缺少决定时返回类型化错误，由调用方带确认字段重试。Daemon 绝不执行前台 attach，`AttachRequest` 放进结果的 `attach`。
- 环境快照：请求体 `env` 经 `EnvSnapshot::from_pairs` 过滤到 `SNAPSHOT_ENV_VARS` 白名单（7 个变量）；省略时用 `operations::snapshot` 里的 `EnvSnapshot::capture()`（Daemon 自身环境），不能得到空 PATH（`snapshot` 只有这一份，mutations 复用）。`EnvRunner` 对白名单变量按请求覆盖：快照缺失的变量在子进程里移除，`PATH` 例外保持继承（ADR-0005）；白名单之外的变量（`HOME` 等）沿用 Daemon 环境。`TerminalEnvironment` 的调用方上下文一律用 `with_caller` + `RequestContext::caller()`（done/cancel 关闭终端、add-repo 都是），不要在服务层用 `TerminalEnvironment::new`。
- 终端状态落盘：start/open/reopen 激活终端后经 `start::persist_terminal_state` 保存，在 Workspace 锁内重新加载最新配置、确认仍为 in_progress、只改 `multiplexer_state`；前台 attach 不在服务层执行，所以不会长期持锁。reopen 已持锁，传入自己的锁。
- 取消：`runner::CancelToken` 经 `DynRunner::with_cancel` 作用于每个 Operation 的每条子进程命令（`RealRunner` 子进程独立进程组、整组 SIGKILL）；令牌只消费一次，之后的回滚命令不会再被打断。所有 Operation 种类共用 `server::spawn`，只有 start 有回滚（`cleanup: rolled_back`），其余为 `none`。新增 Operation 种类务必走 `spawn`，不要另写提交逻辑。
- 事件订阅顺序是先监听、再建基线与快照、最后 `ready`：`subscribe` 在读快照前调用 `EventHub::ensure_baseline`（`Watcher` 注册的钩子，同步让 `ChangeDetector` 记基线，已有则跳过），消除“快照之后、首次扫描之前”的丢事件窗口；`resync` 的原因是 `unknown_position`/`gap_too_large`/`lagged`；`ChangeDetector` 在 `reset` 或新建后的第一次 `scan` 只记基线。检测器与扫描窗口由 `Watcher` 内的 `Core` 互斥量共享。`Watcher` 丢弃有运行中 Operation 的目标和与 Daemon 自己刚发布内容相同的发现（`own_workspace_since`/`own_repo_since`），扫描器自己发布走 `publish_external`。
- 新增 `DaemonEvent` 时同步 `name()`、`data()`、协议文档第 8 节与 `tests/daemon_events_test.rs`。

### 命令行客户端模式（`src/cli/remote.rs`、`cli/daemon.rs`、`cli/operations.rs`）

`daemon start`（拉起隐藏的前台入口 `daemon run` 为独立进程组，日志写 `<端点名>.log`，等就绪最多 10 秒）、`daemon stop`（`POST /shutdown`，等最多 10 秒）、`daemon status`、`operations cancel <id>`。

`list`、`info --json`、`start`、`done`、`cancel`、`reopen`、`add-repo`、`create`、`prune`、`repo add|list|remove` 在 Daemon 运行时经由它执行，输出与本地一致；`edit`、`config *`、`repo edit`、`info`（文本与 `--watch`）、`open`、`logs`、`template *`、向导和选择器始终本地（ADR-0002/0006）。规则：

- 发现：`remote::discover` 先 stat 发现文件与 socket（都不存在即本地），再 `daemon::inspect`（发现文件 + 三态探测，只有 accepting 才用），再 `GET /status` 检查协议区间（`min_compatible ≤ 本客户端 PROTOCOL_VERSION ≤ daemon.protocol_version`）与能力（`read_api`/`operations`/`events`）。无 Daemon、not-listening、unproven、缺能力一律静默本地；协议不兼容在 stderr 给一行提示后本地。普通命令绝不启动 Daemon。所有请求带 `X-Zootree-Protocol-Version`（`daemon::client` 的 `request_with_body` / `EventStream::connect` 默认自动带；`request_raw` / `connect_raw` 不带，供测试验证缺头行为）。Daemon 对缺头返回 426 `protocol_version_required`（`/status` 除外）。`EventStream` 的非 200 应答是带 `error_code()` 的 `HttpStatusError`，调用方按码分支，不匹配消息文本。
- 提交前先订阅 `/events` 并等到 `ready`，再提交；按 `operation_id` 过滤 `operation.progress|log|finished` 并按 `CliEventSink` 同样的规则输出（step 到 stdout，warning 走日志，log/step_started/step_finished 仅 `-v`）。流中断或 `resync` 时改为轮询 `GET /operations/{id}`。`done`/`cancel` 的收尾行取 Operation 输出的最后一行（事件流没有对应帧）。
- 回退只发生在请求完整写出之前（连不上、写失败、426）。请求体写完之后的任何失败（响应超时、连接被切断、响应无法解析）都带 `client::RequestSent` 标记，`DaemonClient::execute` 据此报错并提示 `zootree operations`，绝不回退本地；已接受（202）后同样绝不再本地重跑；忙碌（409）直接报错。只读请求出任何错误都回退本地，由本地产生权威结果或错误。
- 环境快照：`EnvSnapshot::capture()` 作为请求体 `env` 发送。
- Ctrl-C：等待期间 SIGINT 只置标志，命令以 `Interrupted` 错误结束（stderr 提示 Operation id 与 `zootree operations cancel <id>`，退出码 130），Operation 不受影响。`operations cancel <id>` 调 `POST /operations/{id}/cancel` 并等它结束（最多 15 秒）。
- 需要交互的命令先在本地完成选择/向导再发完整请求：`cancel` 遇 `confirmation_required` 在本地逐个 repo 确认后带 `confirmed_changes` 重发（Daemon 未声明 `scoped_cancel_confirmation` 且没有 `--yes`/`--force`/`--no-clean` 时改在本地执行）；`reopen` 经 Daemon 时若返回需要 `--from`/`--overwrite` 的错误且 stdin 是终端，则本地重跑以便交互（规划阶段先于任何修改）；`create` 的草稿若 workspace_dir 或 multiplexer 设置无法用请求体表达则本地创建；带 start/run-agent 时用一个 `create`+`start` Operation。start/reopen/create 的前台 attach 用 Operation 结果里的 `attach` 在本地执行。`prune` 对残余 worktree 先发 `cleanup`（空 `confirmed_changes`），再逐个 Workspace 发 `DELETE`，丢弃每个 Operation 的合计行，自己打印总数；缺少 `archived_workspace_cleanup` 或无 Daemon 时走相同本地服务，dirty 安全报错不丢弃。`repo add` 先把路径转成绝对路径（Daemon 的 cwd 不同）。
- `serde_json` 启用 `preserve_order`，使经 Daemon 的 `--json` 输出与本地的键顺序一致。
- `list` 使用新查询参数时另检查 `supports_workspace_query`；旧 Daemon 缺能力就使用同一个本地查询服务，不改变旧协议数组或通过忽略参数伪装成功。

### 命令路由

`main.rs` 先识别 `config path/show/edit` 并在全局配置解析与文件日志初始化前调用 `handle_bootstrap_command`，保证配置缺失或损坏时仍可恢复。其余命令完成常规初始化后匹配 `Commands` 枚举并调用对应的 `handle_*` 函数：

```rust
match cli.command {
    Commands::Config(args) => zootree::cli::config::handle_config_command(&args.command, &global)?,
    Commands::Repo(args) => zootree::cli::repo::handle_repo_command(&args.command)?,
    Commands::Create(args) => zootree::cli::workspace::handle_create(&args)?,
    Commands::Info(args) => zootree::cli::info::handle_info(&args)?,
    Commands::Completions(args) => zootree::cli::completions::handle_completions(&args)?,
    // ...
}
```

## 添加新命令

### 添加顶级命令

1. 在 `src/cli/mod.rs` 的 `Commands` enum 中添加变体
2. 在 `src/cli/` 下创建处理模块（或加到现有模块）
3. 在 `src/main.rs` 的 match 分支中添加路由
4. 在 `src/cli/<module>.rs` 中实现 `handle_*` 函数和 `Args` struct

示例 —— 添加 `zootree status` 命令：

```rust
// src/cli/mod.rs - Commands enum
Status(workspace::StatusArgs),

// src/cli/workspace.rs - Args + handler
#[derive(Args)]
pub struct StatusArgs { pub name: Option<String> }

pub fn handle_status(args: &StatusArgs) -> Result<()> { ... }

// src/main.rs - 路由
Commands::Status(args) => zootree::cli::workspace::handle_status(&args)?,
```

### Args struct 约定

- 使用 `clap::Args` derive
- 可选参数用 `Option<String>` + `#[arg(long)]`
- 位置参数直接用 `String` 类型（不加 `#[arg]`）
- 子命令用 `#[command(subcommand)]` + 独立 enum

## 测试规范

### 测试文件位置

`tests/` 目录下每个功能一个文件，命名 `*_test.rs`

### 测试模式

所有涉及 git、zellij、cmux、herdr 或 shell 的操作使用 `MockRunner`：

```rust
use zootree::runner::MockRunner;

#[test]
fn test_something() {
    let runner = MockRunner::new();
    runner.push_response(success_output()); // 预先填充响应
    let component = Component::new(&runner);

    component.do_something().unwrap();

    let calls = runner.take_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].program, "expected_program");
    assert_eq!(calls[0].args, vec!["expected", "args"]);
}
```

Daemon 测试都在进程内把 Daemon 启动在临时目录的 unix socket 上（临时配置目录，绝不触碰真实 `~/.config/zootree`），只通过 HTTP、事件流、发现文件与文件系统断言，外部命令用 `RunnerFactory` 注入的替身（可用闸门制造"忙碌"）：`tests/daemon_test.rs`（骨架、发现文件与权限、鉴权、版本协商、只读接口、存活判断与陈旧端点、空闲退出）、`tests/daemon_operations_test.rs`（done/cancel Operation、忙碌、环境快照）、`tests/daemon_mutations_test.rs`（其余修改端点）、`tests/daemon_cancel_test.rs`（显式取消与空闲保护）、`tests/daemon_events_test.rs`（事件序号、续传、resync）、`tests/daemon_watcher_test.rs`（外部变化检测，假检测器）。命令行客户端模式在 `tests/cli_client_test.rs`（真实二进制 + 进程内 Daemon/假 Daemon，临时 HOME）。Hook environment contract 与完整 invocation 矩阵放在 `tests/hook_test.rs`；各 lifecycle 测试只补其 producer 时序与既有 rollback/partial-success 边界。Terminal environment 的 activate/close contract 放在 `tests/terminal_environment_test.rs`；Workspace instruction index 的精确渲染、覆盖和 best-effort contract 放在 `tests/workspace_instruction_index_test.rs`；跨 Git/hook/terminal/config 的 repo transaction 放在 `tests/workspace_repository_test.rs`；顶级参数解析放在 `tests/add_repo_cli_test.rs`。Zellij/cmux/Herdr 的低层命令翻译测试放在对应 crate-private module 的 `#[cfg(test)]` 中，不为 integration tests 公开 adapter seam。Zellij KDL 与 cmux JSON renderer 分别继续由 `tests/layout_test.rs` 和 `tests/cmux_layout_test.rs` 覆盖。

### 配置测试

使用 `ConfigManager::with_base_dir(temp_dir)` 指向临时目录，避免污染真实配置。

## 关键依赖

| Crate | 用途 |
|-------|------|
| `clap` (4, derive) | CLI 参数解析 |
| `clap_complete` (4, unstable-dynamic) | Shell 补全脚本生成 + 动态补全引擎 |
| `dialoguer` (0.11) | 交互式 TUI (Input, Select, MultiSelect, Confirm) |
| `toml` (0.8) | 配置文件序列化 |
| `serde` (1, derive) | 序列化框架 |
| `kdl` (6) | KDL 布局文件解析 |
| `tracing` + `tracing-subscriber` + `tracing-appender` | 日志系统 |
| `shellexpand` (3) | 路径中的 `~` 展开 |
| `anyhow` (1) | 错误处理 |
| `rand` (0.8) | 名称随机生成 |
| `chrono` (0.4, serde) | 时间戳 |
| `sha2` (0.10) | cancel 确认用的未提交改动指纹 |
| `shlex` (1) | 把 `agent_cli` 字符串模板拆成 argv |
| `cargo-husky` (1, dev, `default-features = false`, `user-hooks`) | 安装 `.cargo-husky/hooks/` 下的 git hook 到 `.git/hooks/`，在 `cargo check --tests` 首次构建时生效 |
| `tokio` (1, rt-multi-thread/net/macros/time/signal/sync) | 仅承载 Daemon 传输；核心保持同步，阻塞工作用 `spawn_blocking` |
| `libc` (0.2) | 取消时对子进程组发 SIGKILL（`runner.rs`） |
| `axum` (0.8) | Daemon 的 HTTP 服务（unix socket） |
| `ratatui` (0.30) | TUI 框架，`src/tui_app/` 的渲染内核 |
| `crossterm` (0.29) | 终端后端：raw mode、事件读取、alternate screen |

## 代码约定

- **错误处理**: 统一使用 `anyhow::Result<T>`，用 `anyhow::bail!()` 返回错误
- **可测试性**: 外部命令调用通过 `CommandRunner` trait，不直接调用 `std::process::Command`
- **编辑器启动**: config/repo 编辑统一使用 `core::editor`，解析顺序为 `$VISUAL`、`$EDITOR`、`vi`；编辑器字符串用 `shlex` 拆分并通过 `run_interactive` 执行
- **日志**: 使用 `tracing::info!()` / `tracing::debug!()` 而非 `println!`
- **序列化**: 所有配置 struct 都 derive `Serialize + Deserialize + Debug + Clone + PartialEq`
- **rename_all**: workspace status 使用 `#[serde(rename_all = "snake_case")]`
- **workspace status 展示**: 用户可见 status 字符串统一使用 `WorkspaceStatus::as_str()`，不要从 `Debug` 派生后手动 lowercase
- **untagged enum**: `HookValue` 使用 `#[serde(untagged)]` 支持三种格式
- **Hook invocation**: lifecycle caller 只通过 `HookInvocation::for_workspace` / `for_repository` 构造上下文，并调用 `HookEngine::execute`；repo/global 优先级、cwd、环境映射和官方变量清理由 Hook module 统一负责
- **multiplexer 分组**: 所有终端复用器配置统一在 `MultiplexerConfig` 中（`src/config/global.rs`），字段用 `#[serde(default)]` 嵌入各配置 struct；默认 `kind = "zellij"`；Zellij 支持 `layouts/<name>.kdl`，cmux group-aware 模式当前只支持 `layout = "default"`，Herdr 首版仅配置显式 named `session`
- **multiplexer CLI 覆盖**: `create/start/reopen --multiplexer zellij|cmux|herdr` 只覆盖 kind 并持久化到 Workspace，不修改 global config。create 忽略 template/recently 的 multiplexer 配置，从当前 global 取详细设置；draft 保留显式选择，自动 start 沿用已保存值。start 从 Workspace 快照取详细设置，reopen 从当前 global 取。start/reopen 允许与 `--no-multiplexer` 并用；open 不提供覆盖参数。`MultiplexerKind` 的 `ValueEnum` 统一提供校验和补全。
- **multiplexer kind 展示**: 用户可见的 adapter 名称统一使用 `MultiplexerKind::as_str()`，不要在调用模块重复维护枚举到字符串的映射
- **cmux group state**: cmux mode maps one zootree workspace to one cmux workspace group. `workspace-group create --from <first-repo>` creates a default header/anchor; zootree then creates its own anchor workspace with the `zootree info` layout, uses `workspace-group set-anchor`, and closes the generated default anchor. Legacy `cmux_group` / `cmux_repo_workspaces` / `cmux_workspace` / `cmux_anchor_workspace` remain readable；成功 activate 后统一写入 `multiplexer_state` 的 `version = 1`、`adapter = "cmux"` 和 private payload，不再写 legacy shape。
- **terminal environment stored state**: workspace TOML 继续使用 `[multiplexer_state]`；配置层把它当作 opaque carrier。当前 envelope 使用 `version = 1`、`adapter` 与私有 `payload`，unknown version 也必须 round-trip；只有成功 `activate` 可以写出规范 envelope，不做后台批量迁移。
- **workspace repo transaction**: `add-repo` 只能修改 `in_progress` Workspace，Target branch 采用 explicit → repo default → current branch 严格解析且必须本地存在；同名 membership、Workspace branch、worktree path 或 adapter-native unit 都是 ownership conflict。终端环境不存在时保留 opaque state 并跳过终端变更。
- **Zellij terminal environment state**: Zellij 成功 activate 后在 private payload 中保存 session name；stored session 失效时按 `zootree-<workspace-name>` 恢复。default/custom KDL 和 agent CLI 解析都留在 Zellij adapter，且 AgentIntent 只在创建新 session 时生效。
- **Herdr terminal environment state**: Herdr 0.8.0+ 成功 activate 后在 private payload 保存 named session、workspace ID 和当时的 label；stored state session 优先于后来变更的 global/workspace config。有 stored state 时按 ID → stored label 精确唯一恢复，避免误收养后来由当前配置派生出的另一对象；无 stored state 时才使用当前派生 label。仅关闭 owned workspace，不管理共享 server/session。
- **shellexpand**: 所有用户输入的路径在使用前都要 `shellexpand::tilde()` 展开 `~`
- **config-backed names**: 用来派生配置文件路径的 repo/workspace/template 名称必须通过 `config::name::validate_config_name` 校验；只允许非空 ASCII 字母、数字、`-` 和 `_`

## 常见开发任务

### 给 RepoConfig 添加新字段

1. 在 `src/config/repo.rs` 的 struct 中添加字段（带 `#[serde(default)]` 如果不必须）
2. 在 `src/cli/repo.rs` 的 `RepoCommands::Add` 中添加对应的 CLI 参数
3. 在使用该配置的地方（如 `workspace.rs` handle_start）处理新字段

### 添加新的 Hook 事件

1. 在 `src/config/global.rs` 的 `HooksConfig` 中添加 `pub <hook_name>: Option<HookValue>`
2. 在 `src/core/hook.rs` 添加对应 `HookStage` variant 与稳定字符串值，并把新增官方环境变量同步加入清理清单
3. 在 lifecycle caller 用 `HookInvocation::for_workspace` 或 `for_repository` 构造精确的 Trigger operation 与持久化状态；repo invocation 同时传 repo/global 候选配置
4. 通过 `HookEngine::execute` 执行，并在 `tests/hook_test.rs` 与对应 lifecycle 测试补齐矩阵、cwd、环境和失败边界
5. 同步两个 README、`skills/zootree-usage/references/configuration.md` 与 ADR contract

### 给新命令添加动态补全

1. 确认候选数据来源（workspace/repo/template）；如需新增类别，在 `src/core/completers.rs` 中新增 `complete_<thing>_with(mgr, current)` 和 `complete_<thing>(current)`，遵循「失败返回 vec![]」原则；workspace 补全要用 `list_workspaces_with_status` 直接拿状态并生成 help 文案
2. 在对应 `Args` 字段加 `add = ArgValueCompleter::new(|c: &OsStr| complete_<thing>(c))`
3. 在 `tests/completions_test.rs` 添加：基本列表、前缀过滤、描述包含正确字段三个测试
4. 静态值（如固定枚举）改为 `clap::ValueEnum`，clap 自动补全

### 添加新的 TUI 视图

1. 在 `src/tui_app/` 下新建模块 `<name>.rs` 并在 `src/tui_app/mod.rs` 加 `pub mod <name>;`
2. 实现 `App` trait：`on_event` / `render` / `should_quit`，需要定时刷新则覆写 `tick_interval`
3. 入口调用 `tui_app::run_app(app)`；渲染测试用 `ratatui::backend::TestBackend` + `Terminal::draw`
4. 事件处理测试直接调 `<App>::on_event` 并断言状态变化，不必进真实终端

## Skill 自我迭代

**核心规则：每次对 zootree 代码做出结构性变更后，必须同步更新本 skill 文件。**

### 什么时候需要更新 skill

| 变更类型 | 需要更新的 skill 章节 |
|----------|----------------------|
| 新增/删除/重命名源文件或模块 | 项目架构 |
| 新增顶级命令或子命令 | 添加新命令 + 项目架构 |
| 新增/移除 crate 依赖 | 关键依赖 |
| 改变核心设计模式（如新增 trait、改变 ConfigManager 接口） | 核心设计模式 |
| 新增编码约定或改变现有约定 | 代码约定 |
| 新增常见开发任务模式 | 常见开发任务 |
| 改变测试模式或测试文件组织方式 | 测试规范 |

### 如何更新

1. **完成代码变更后**，回顾本次改动是否属于上表中的变更类型
2. **直接编辑本文件** (`skills/zootree-dev/SKILL.md`)，保持内容与代码同步
3. 更新时遵循以下原则：
   - 项目架构树只反映实际文件结构，用 `find src -type f` 验证
   - 代码示例必须来自真实代码，不要编造
   - 删除已不存在的内容，不要保留过时信息
   - 新增内容保持与现有风格一致（中文描述、代码示例、表格格式）

### 更新检查清单

完成代码修改后，执行以下检查：

```bash
# 验证架构树是否与实际文件一致
find src -type f -name "*.rs" | sort

# 验证模块声明
grep -r "^pub mod\|^mod" src/lib.rs src/cli/mod.rs src/core/mod.rs src/config/mod.rs

# 验证依赖列表
grep "^\[dependencies" Cargo.toml -A 100 | grep -v "^\[" | grep -v "^$" | grep -v "^#"

# 验证 Commands enum
grep -A 30 "enum Commands" src/cli/mod.rs
```

如果任何输出与本 skill 中的描述不一致，立即更新 skill。
