# Daemon 协议参考

本文是 zootree Daemon（ADR-0006）线上协议的可查参考，面向 Consumer（命令行、Paseo 插件、将来的 Web 页）作者。事实来源是 `src/daemon/`；与代码不一致时以代码为准。用户视角的用法见 README 的 “Daemon” 一节，Web 扩展点见 `docs/daemon-extension-points.md`。

## 1. 传输、端点与文件

HTTP/1.1 + JSON，事件流用 SSE，监听权限为 0600 的 unix socket。所有文件都在配置目录下的 `daemon/` 里（默认 `~/.config/zootree/daemon/`），目录权限 0700（已存在且权限更宽时会被收紧）。

| 文件 | 权限 | 内容 |
|---|---|---|
| `<端点名>.sock` | 0600 | unix socket；路径不得超过 100 字节，否则 Daemon 拒绝启动 |
| `<端点名>.json` | 0600 | 发现文件（原子写：先写临时文件再 rename） |
| `<端点名>.lock` | - | 单实例 flock；持有者退出（无论如何退出）内核即释放 |
| `<端点名>.log` | - | `zootree daemon start` 拉起的进程的 stdout/stderr（追加） |

**Windows**：std 没有 unix socket，Daemon 改为监听 `127.0.0.1` 的临时端口，`<端点名>.sock` 是普通文件，内容为 `ip:port`（路径长度限制不适用，也没有权限位，靠用户目录的 ACL）。同一台机器上的其他进程能连上该端口，但每个请求仍必须带发现文件里的令牌。其余协议不变。

端点名按大版本区分，不同大版本的 Daemon 共存：`0.x` 版本取 `v0.<minor>`（0.1.4 为 `v0.1`），1.0 之后取 `v<major>`。

发现文件字段：

```json
{
  "pid": 12345,
  "endpoint": "/Users/me/.config/zootree/daemon/v0.1.sock",
  "token": "<64 位十六进制>",
  "started_at": "2026-11-05T08:00:00+00:00",
  "protocol_version": 1
}
```

存活判断是三态，客户端必须遵守：连接成功才算在监听；只有 “连接被拒绝” 或 “端点不存在” 才算确认已死；超时、权限错误等一律是 “无法判断”，按可能在运行处理，绝不据此删除端点。Daemon 只清理自己创建的东西：退出时只有发现文件里的令牌仍是自己的才删除 socket 与发现文件；启动时只接管确认已死的陈旧 socket，对非 socket 文件或无法判断的端点拒绝启动。

## 2. 鉴权与令牌

每次 Daemon 启动生成新的随机令牌（32 字节随机数的十六进制，64 字符），写入 0600 的发现文件。每个请求（包括 `/status`、未知路径、事件流）都必须带 `Authorization: Bearer <令牌>`，精确匹配；否则 401 `unauthorized`。鉴权先于路由和版本协商。Daemon 重启后令牌失效，客户端要重新读发现文件。

## 3. 版本、最低兼容版本与能力串

`GET /status` 返回：

```json
{
  "version": "0.1.4",
  "protocol_version": 1,
  "min_compatible_protocol_version": 1,
  "capabilities": ["status", "read_api", "operations", "events", "branch_switch_confirmation", "scoped_cancel_confirmation", "archived_workspace_cleanup", "worktree_cleanup_recovery", "workspace_query"],
  "pid": 12345,
  "started_at": "2026-11-05T08:00:00+00:00"
}
```

- `protocol_version`：Daemon 的协议版本，当前为 1。只在删除方法、改变字段语义或改变鉴权方式时提升。
- `min_compatible_protocol_version`：Daemon 仍然服务的最老客户端协议版本，当前为 1。
- 客户端必须在每个请求里带请求头 `X-Zootree-Protocol-Version: <整数>`（`/status` 除外）。不带返回 426 `protocol_version_required`（客户端需升级，消息里写明该头）；不是非负整数返回 400 `bad_request`；小于最低兼容版本返回 426 `client_too_old`（客户端需升级）；大于 Daemon 的版本返回 426 `client_too_new`（需要升级并重启 Daemon）。`/status` 豁免此检查，使客户端总能读到版本信息来解释不兼容。
- 客户端用 `/status` 判断是否可用：要求 `min_compatible_protocol_version ≤ 自身协议版本 ≤ protocol_version`。命令行客户端在区间不重叠时给出 stderr 提示并本地执行；缺少必需能力时静默本地执行。
- 客户端提交修改请求后的重试规则：请求体完整写出之前失败（连不上、写失败）可以改为本地执行；请求体写完之后任何失败（读响应超时、连接被切断、响应无法解析）都不得重发或回退本地，因为 Daemon 可能已接受该 Operation，应报错并提示用 `GET /operations`（命令行 `zootree operations`）核对。
- 响应对未知字段宽容：客户端必须忽略不认识的字段；新增字段、新增错误码、新增能力都不需要提升协议版本。
- 版本信息只在 `/status` 与发现文件里，普通响应没有信封级的版本字段。

能力串决定客户端能用什么；新增行为用新的能力串门控：

| 能力串 | 含义 |
|---|---|
| `status` | `/status`、`/shutdown` |
| `read_api` | 只读接口 `GET /workspaces`、`/workspaces/{name}`、`/repos`、`/agents` |
| `operations` | 所有修改请求、`GET /operations/{id}`、`POST /operations/{id}/cancel` |
| `events` | `GET /events` |
| `branch_switch_confirmation` | `done` 和 `merge` 在切换注册仓库当前分支前要求确认 |
| `scoped_cancel_confirmation` | `cancel` 可按仓库和改动快照确认清理 |
| `archived_workspace_cleanup` | 分阶段清理 done/canceled 的残余 worktree，保留归档配置，并支持按创建时间核对 cleanup/DELETE 的任务身份 |
| `worktree_cleanup_recovery` | 完成和取消的清理阶段可恢复，支持关联进程提示与旧故障的路径证据 |
| `workspace_query` | `GET /workspace-query` 的仓库/文本过滤、创建时间排序与游标分页；原完整列表不变 |

命令行客户端模式要求 `read_api`、`operations`、`events` 三者齐全。`web` 为预留名，在 Web 传输真正存在前不得声明（见 `docs/daemon-extension-points.md`）。

`done` 和 `merge` 还要求 `branch_switch_confirmation`。连接到缺少这项能力的旧 Daemon 时，命令行在本进程执行这两个命令。

带新筛选或分页选项的 `list` 还要求 `workspace_query`，缺少时使用同一查询服务在本进程执行。Consumer 必须先检查能力，不能向旧 `/workspaces` 加参数后仅凭 HTTP 200 判断查询已生效；旧接口忽略未知参数。

## 4. 错误信封与错误码

所有错误响应为 `{"error": {"code": "<码>", "message": "<文本>"}}`。客户端只按 `code` 分支，不按 `message`。错误码只增不改名、不复用；移除要提升协议版本。

| 码 | HTTP | 出现位置与含义 |
|---|---|---|
| `bad_request` | 400 | 请求格式错误：路径里的名字非法、未知的 `status` 过滤值、查询参数/游标无效或游标筛选条件不匹配、请求体不是合法 JSON 或含未知字段、缺必填字段、`Last-Event-ID` 或协议版本头不是非负整数、Workspace `cleanup`/`DELETE` 的目标不是 done/canceled |
| `unauthorized` | 401 | 令牌缺失或错误 |
| `not_found` | 404 | 路径不存在，或 Workspace / repo / Operation 不存在（Operation 记录已被淘汰也是 404） |
| `busy` | 409 | 目标上已有运行中的 Operation；错误对象多一个 `operation_id` 指向它。不排队 |
| `internal_error` | 500 | Daemon 内部失败 |
| `client_too_old` | 426 | 客户端协议版本低于最低兼容版本 |
| `client_too_new` | 426 | 客户端协议版本高于 Daemon 的 |
| `protocol_version_required` | 426 | 请求缺少 `X-Zootree-Protocol-Version` 头（`/status` 除外的所有端点，含 `/events` 与 `/shutdown`）；鉴权先于此检查 |
| `confirmation_required` | - | 仅出现在失败 Operation 的 `error` 里：`cancel`/`cleanup` 遇到未获准丢弃的未提交改动，错误对象带 `repos`，精确确认模式另带 `changes`。`cleanup` 只接受原样传回的 `confirmed_changes`；`cancel` 保留旧版 `confirmed_uncommitted`/`force` 兼容；Daemon 从不提示 |
| `branch_switch_confirmation_required` | - | `done` 或 `merge` 的预检发现需要切换分支。失败 Operation 的 `error.switches` 列出所有待切换项 |
| `cleanup_processes` | - | 已找到关联进程，`processes` 带 `pid` 和 `command` |
| `cleanup_pending` | - | 清理尚未完成，`cleanup_operation` 标明 `done` 或 `cancel`，`cleanup_id` 标识清理记录 |
| `operation_failed` | - | 仅出现在失败 Operation 的 `error` 里：操作已执行但失败，`message` 是完整错误链 |

失败 Operation 的 `error.code` 还可能是 `busy`（命令行进程持有该 Workspace 的文件锁，此时没有 `operation_id`）和 `internal_error`（worker panic，Operation 被记为失败，Workspace 不会卡在忙碌）。

## 5. 端点一览

所有请求体都是可选 JSON：空体等于全部默认值，未知字段返回 400。所有修改请求都返回 202 与一个 Operation 视图（见第 6 节）。校验顺序：鉴权 → 版本 → 请求体与路径参数（400/404）→ 忙碌判定（409）。

| 方法与路径 | 能力 | 说明 |
|---|---|---|
| `GET /status` | status | 见第 3 节 |
| `POST /shutdown` | status | 优雅停止，返回 `{"stopping": true}` |
| `GET /workspaces[?status=a&status=b,c]` | read_api | Workspace 摘要数组，与 `list --json` 相同。`status` 取 `pending`、`in_progress`、`done`、`canceled`，可重复或逗号分隔；缺省为 pending + in_progress；未知取值 400，未知查询参数忽略 |
| `GET /workspace-query` | workspace_query | 显式展示查询，返回 `{items, total, next_cursor, has_more}`，参数见下文 |
| `GET /workspaces/{name}` | read_api | 与 `info <name> --json` 相同 |
| `GET /repos` | read_api | 与 `repo list --json` 相同 |
| `GET /agents` | read_api | agent 目录 `{default, aliases[]}`，与 `config agents --json` 相同 |
| `GET /operations/{id}` | operations | Operation 视图 |
| `POST /operations/{id}/cancel` | operations | 见第 7 节，无请求体 |
| `GET /events` | events | SSE，见第 8 节 |
| `POST /workspaces` | operations | create |
| `POST /workspaces/{name}/start` | operations | start |
| `POST /workspaces/{name}/reopen` | operations | reopen |
| `POST /workspaces/{name}/add-repo` | operations | add-repo |
| `POST /workspaces/{name}/done` | operations | done |
| `POST /workspaces/{name}/merge` | operations | 只合并所选仓库，保留 worktree 和 Workspace 状态，跳过生命周期 hook |
| `POST /workspaces/{name}/cancel` | operations | cancel（取消 Workspace，不是取消 Operation） |
| `POST /workspaces/{name}/cleanup` | archived_workspace_cleanup | 清理 done/canceled 的残余 worktree，保留状态及配置 |
| `DELETE /workspaces/{name}` | operations | 删除一个已归档（done/canceled）的 Workspace，等价于 prune 一项 |
| `POST /repos` | operations | 登记 repo |
| `DELETE /repos/{name}` | operations | 移除 repo 登记 |

路径里的 Workspace / repo 名只能含 ASCII 字母、数字、`-`、`_`，否则 400；Workspace 不存在 404。

### Workspace 展示查询

`GET /workspace-query` 接受 URL 编码的参数；未知参数返回400，保留原 `/workspaces` 的宽容行为。

| 参数 | 语义 |
|---|---|
| `status` | 可重复或逗号分隔；取值与 `/workspaces` 相同，缺省 pending + in_progress |
| `repo` | 可重复或逗号分隔；关联任一所选仓库即可匹配，匹配 Workspace 当前记录的仓库名，包括已取消登记的历史关联 |
| `keyword` | 去除首尾空白后，不区分大小写包含匹配 title、name 或 description；与仓库条件同时满足；空字符串不限制 |
| `unassigned` | `true`/`false`，缺省 false；true 时未选任何仓库的 Workspace 与所选 repo 取并集；未选 repo 且 false 时不限制仓库 |
| `limit` | 正整数，每次缺省30；接受可表示的任意正 usize，实际返回量受匹配数限制，支持用前 N 条刷新已加载窗口 |
| `cursor` | 上一页原样返回的不透明字符串；缺省从头读取；非法游标或筛选条件变化返回400 |

查询先筛选，再按创建时间实际绝对时间倒序、同时间按 name 升序排序，无效创建时间排在所有有效时间之后并按 name 升序，最后进行 keyset 分页。`items` 的每项沿用旧 Workspace 摘要结构，不新增 description；`total` 为当前过滤后的完整匹配数，在应用 cursor 之前计算。还有后续结果时 `has_more: true` 且 `next_cursor` 为字符串，否则为 false/null。

游标绑定规范化后的 status/repo 集合、关键词和 unassigned，不绑定 limit；等价的集合顺序、关键词大小写与首尾空白可互换，每页数量可改变。游标不是冻结快照：新插入的头部任务不会使后续页重复已加载项，已移除的边界项也不妨碍继续读取，但状态或配置变更仍可能改变匹配集合。刷新已加载前 N 条时重新从头查询 limit=N；更换条件时丢弃旧游标。

CLI 仅筛选、不传 `--limit`/`--cursor` 时仍输出完整摘要数组；显式分页的 JSON 才输出上述对象。原 `GET /workspaces`、旧 `list` 默认顺序与 JSON、SSE 全量 snapshot、变化扫描及生命周期完整读取不变。当前仍解析所选状态目录的全部配置，分页不构成减少磁盘扫描成本的承诺。

### 修改请求的请求体与结果

所有修改请求体都接受可选的 `env`（见第 9 节）。`run_agent`：缺省、`null` 或 `false` 不运行 agent，`true` 用默认 agent，字符串为命令或别名。

| 端点 | 请求体字段 | Operation `result` |
|---|---|---|
| `POST /workspaces` | `title`（必填）；`repos[]`（名字或 `{name, target_branch}`）与 `template` 二选一必填；`name`（缺省时 Daemon 生成）、`description`、`branch`、`multiplexer`、`start`、`run_agent` | `{workspace, status, title, branch, repos[], started, attach, agent_cli}` |
| `POST /workspaces/{name}/start` | `multiplexer`、`no_multiplexer`、`run_agent` | `{workspace, dry_run, attach, agent_cli}` |
| `POST /workspaces/{name}/reopen` | `multiplexer`、`from[]`（`current` 或 `REPO:BRANCH`）、`overwrite[]`、`run_agent`、`skip_hooks`、`no_multiplexer`、`dry_run` | 同 start |
| `POST /workspaces/{name}/add-repo` | `repo`（必填）、`target_branch` | `{repo, workspace, target_branch, workspace_branch, worktree_path, terminal}`，`terminal` 为 `updated` 或 `absent` |
| `POST /workspaces/{name}/done` | `no_merge`、`no_clean`、`push`、`strategy`（`squash`/`rebase`/`merge`）、`force`、`skip_hooks`、`dry_run`、`repos[]`（只合并这些 repo）、`skip_repos[]`（跳过所列 repo，与 `repos` 互斥）、`yes`、`confirmed_switches[]`、`confirmed_processes[]`、`cleanup_recovery` | `{workspace, dry_run}` |
| `POST /workspaces/{name}/merge` | `push`、`strategy`、`force`、`dry_run`、`repos[]`、`skip_repos[]`、`yes`、`confirmed_switches[]` | `{workspace, dry_run}` |
| `POST /workspaces/{name}/cancel` | `no_clean`、`force`、`skip_hooks`、`confirmed_uncommitted`、`confirmed_changes[]`、`confirmed_processes[]`、`cleanup_recovery` | `{workspace, dry_run}` |
| `POST /workspaces/{name}/cleanup` | `confirmed_changes[]`（缺省为空）、`expected_created_at` | `{workspace, dry_run: false}` |
| `DELETE /workspaces/{name}` | `expected_created_at`、`env` | `{pruned: [name]}` |
| `POST /repos` | `path`（必填）、`name`（缺省取路径的目录名）、`default_target_branch` | `{name, path}` |
| `DELETE /repos/{name}` | 仅 `env` | `{name}` |

补充规则：

- `done` 和 `merge` 默认使用 `yes: false` 和空的 `confirmed_switches`。收到 `branch_switch_confirmation_required` 时，Consumer 应向用户展示 `switches`。每项包含仓库名 `repo`、注册仓库当前分支 `current`、将切换到的目标分支 `target` 以及将合入该目标的 `workspace_branch`。用户同意后，在新请求的 `confirmed_switches` 中传回获准的项。Daemon 再次预检并核对每项，出现新的切换时再次要求确认。`yes: true` 一次授权该命令的所有分支切换，其他预检仍照常执行。`dry_run: true` 会输出计划，无需确认。
- 支持 `scoped_cancel_confirmation` 时，Consumer 首次清理应发送 `confirmed_changes: []`。未提交改动会返回 `confirmation_required` 和 `changes: [{repo, fingerprint}]`。用户确认后原样传回 `confirmed_changes`。Daemon 持有 Workspace 锁重新检查，新增或变化的改动会再次要求确认。保留 worktree 时无需确认丢弃。省略 `confirmed_changes` 时仍支持旧版 Consumer 的 `confirmed_uncommitted`。
- 支持 `worktree_cleanup_recovery` 时，Consumer 发送 `confirmed_processes: []` 启用清理前的进程确认。收到 `cleanup_processes` 后展示进程并将用户同意的列表原样传回。续做清理时向原操作发送 `cleanup_recovery: { expected_created_at, expected_plan_id }`，前者来自工作区，后者来自 `cleanup_id`。对旧版本故障，Consumer 附上原失败删除命令中的 `legacy_path`，以及随后失败的 Git 状态检查所报告的 `legacy_gitdir`。服务会重新核对登记、目录和任务身份。备份路径通过 Operation 的 `Backup: <path>` 输出返回。
- `cleanup` 仅接受 done/canceled，清理前校验全部路径与 Git worktree 登记，执行 repo/global `pre_remove` hook（`ZOOTREE_OPERATION=cleanup`，状态保持 done/canceled），再复查全部未提交改动指纹。拒绝 symlink 或 Source checkout 覆盖；通过 `git worktree remove` 注销 worktree，保留 Source checkout 与 Workspace branch。清理成功保留归档配置，可安全重试；失败也不删除配置，已成功的清理步骤不会回滚。它只支持精确的 `confirmed_changes`，不接受无范围的 force/confirmed_uncommitted。
- `cleanup` 和 Workspace `DELETE` 的 `expected_created_at` 可选；Consumer 应传入读取时的 `created_at`，服务在持有 Workspace 锁时校验，避免同名任务复用误清理。底层 `DELETE`/prune 服务拒绝仍有 repo 路径的归档任务，必须先完成 `cleanup`，不直接递归删除残余 worktree。外部关联可在 `cleanup` 成功后收尾，成功后再 `DELETE`；外部收尾失败时保留任务供重试。
- CLI `prune` 对仍有 repo 路径的所选归档任务先执行 `cleanup`（`confirmed_changes: []`），成功后再 `DELETE`；有未提交改动时安全报错，提示先提交或保存，不询问或默认丢弃。目录已清理的任务直接删除。无 Daemon 或 Daemon 缺少 `archived_workspace_cleanup` 时使用相同本地服务，不启动 Daemon；各任务逐项清理并删除，失败保留当前任务。
- repo 移除只删除登记，保留 Source checkout。若 pending/in_progress 引用该 repo，或 done/canceled 仍保留该 repo 的 worktree 路径，则 Operation 失败并列出阻塞的 Workspace 名；已清理归档任务不阻止移除，但后续 Reopen 需要先重新登记 repo。
- `attach` 是 `{program, args[]}` 或 `null`。Daemon 绝不执行前台 attach；start / reopen（以及带 `start` 的 create）把需要的 attach 交给 Consumer，由它在自己的终端执行。`agent_cli` 是 Workspace 上保存的 agent 命令。
- `create` 缺 `title`、缺 `repos`/`template`、`repos` 为空数组且无 `template`、`name` 非法，都在登记 Operation 前返回 400，不会进入向导。`start: true` 时在同一个 Operation 里 create 后 start；start 失败则 Operation 失败，Workspace 保持 pending。
- `create` 自动名称在解析 repos/template 和实际 branch 后分配，统一检查 Workspace 配置、目录、各仓库精确本地分支及 pending/in_progress 分支预留。自动分配失败（包括 Git 查询错误）在登记 Operation 前返回 400；显式名称的冲突在 Operation 内返回 `operation_failed`。自动预分配持有跨进程 allocation 文件锁直到 worker 再次校验并保存 pending 配置，Operation 的忙碌键始终与最终 Workspace 名一致；提交被拒或失败时释放预留。`start` 再次检查所有仓库后才创建 worktree，冲突错误包含仓库、分支、worktree 使用情况和 `zootree edit <name>` 恢复提示。
- `reopen` 没有人可询问：缺少需要回答的选项（如 `from`）时 Operation 以 `operation_failed` 失败，错误信息指明缺哪个选项，且发生在任何修改之前。
- `DELETE /workspaces/{name}` 只能删 done 或 canceled 的 Workspace，其他状态 400。
- 忙碌键：Workspace 类 Operation 用 Workspace 名；repo 登记与移除用 `repo:<名>`（Operation 的 `workspace` 字段就是这个键）。同一键上同时只允许一个运行中的 Operation，不同键可并行；Workspace 名称/分支分配与启动预检的短临界区通过 allocation 文件锁串行化。`create` 未给 `name` 时先分配并预留名字再登记，使忙碌键确定。

## 6. Operation 视图

```json
{
  "id": "op-0123456789abcdef",
  "kind": "done",
  "workspace": "fair-fox",
  "status": "running",
  "output": ["..."],
  "result": null,
  "error": null,
  "cancel_requested": false,
  "canceled": null,
  "started_at": "2026-11-05T08:00:00+00:00",
  "finished_at": null
}
```

- `kind`：`done`、`merge`、`cancel`、`start`、`reopen`、`add-repo`、`create`、`cleanup`、`prune`（`DELETE /workspaces/{name}`）、`repo-add`、`repo-remove`。
- `status`：`running`、`succeeded`、`failed`、`canceled`。
- `output`：服务层事件累计的文本行（进度、子进程输出等，步骤开始/结束以 `==> 名`、`<== 名 ok|failed` 记录，警告带 `warning: ` 前缀）。`done`/`cancel` 的收尾摘要是最后一行。
- `result`：仅 `succeeded` 时非空，结构见第 5 节。
- `error`：仅 `failed` 时非空，`{code, message}`。`confirmation_required` 另带 `repos`，`branch_switch_confirmation_required` 另带 `switches`。
- `canceled`：仅 `canceled` 时非空，见第 7 节。
- `cancel_requested`：收到过取消请求即为 true，不论最终结果。
- Operation 记录只存内存：保留最近 100 条已结束记录、至多 24 小时；运行中的从不淘汰。Daemon 重启后全部丢失。
- 客户端断开连接从不影响 Operation。

## 7. 取消 Operation

`POST /operations/{id}/cancel`（无请求体）：

- 运行中：202，`{"id", "outcome": "cancel_requested", "status": "running", "operation": <视图>}`。
- 已结束（含已取消）：200，`{"id", "outcome": "already_finished", "status": <终态>, "operation": <视图>}`，幂等。
- 未知 id：404 `not_found`。

取消是尽力而为：正在运行的子进程命令被杀掉（`RealRunner` 给子进程独立进程组并整组 SIGKILL），服务函数经自己的回滚展开（如 start 删除已创建的 worktree），取消令牌只消费一次，之后的回滚命令不会再被打断。命令被打断且工作返回错误时 Operation 以 `canceled` 结束，`canceled` 字段为：

```json
{
  "stopped_at": "merge",
  "interrupted_command": "git merge ...",
  "cleanup": "none",
  "notes": ["..."],
  "detail": "<完整错误链>"
}
```

`stopped_at` 是最后报告的步骤名或 `null`；`cleanup` 为 `rolled_back`（start 的回滚已完成）、`rollback_failed` 或 `none`（该操作没有回滚，已完成的步骤保持生效）；`merge` 被杀时 `notes` 会提示目标仓库可能留有半完成的合并。取消到达时没有命令可打断，或工作先完成了，Operation 保持真实结果（`succeeded` / `failed`），`cancel_requested` 仍为 true。

适用范围：所有类型的 Operation（`done`、`merge`、`cancel`、`start`、`reopen`、`add-repo`、`create`、`prune`、`repo-add`、`repo-remove`）共用同一条提交路径，子进程命令都接入取消令牌。但只有 `start`（以及带 start 的 `create`）有回滚；其余类型被打断时 `cleanup` 为 `none`，已完成的步骤保持生效。没有子进程命令可打断的工作（例如纯配置读写）不会被中断，按真实结果结束。

## 8. 事件流（`GET /events`）

SSE（`Content-Type: text/event-stream`），每 15 秒一条保活注释。一条全局流，不按 Workspace 过滤。每个事件的 `id:` 是单调递增的序号（从 1 起），data 里另有 `seq` 与 `at`（RFC 3339 时间）。

### 事件类型

| 事件名 | data 字段 | 说明 |
|---|---|---|
| `workspace.changed` | `workspace`（完整摘要，同 `GET /workspaces` 的一项） | 创建、修改、变更状态；摘要是完整的，重复应用无害 |
| `workspace.removed` | `name` | Workspace 不再存在 |
| `operation.started` | `operation_id`, `kind`, `workspace`, `started_at` | |
| `operation.progress` | `operation_id`, `workspace`, `phase`, `message`, `ok`（仅 `step_finished`） | `phase`：`step`、`step_started`、`step_finished`、`warning` |
| `operation.log` | `operation_id`, `workspace`, `message` | 子进程的一行输出 |
| `operation.finished` | `operation_id`, `kind`, `workspace`, `status`, `result`, `error`, `finished_at` | `status` 为 `succeeded`、`failed`、`canceled`；`canceled` 时 `result` 携带第 7 节的取消说明 |
| `repo.changed` | `name`, `action` | `action`：`added`、`removed`、`updated` |

Daemon 自己的 Operation 结束时，先发 `workspace.changed`（或 `workspace.removed` / `repo.changed`），再发 `operation.finished`，不依赖扫描。外部改动（手工编辑配置、命令行直接执行）由变化检测发现：有订阅者时每 2 秒轮询 Workspace 状态目录与 `repos/` 里 `*.toml` 的修改时间、大小、inode，无订阅者不扫描；该 Workspace 有运行中的 Operation、或发现的内容与 Daemon 自己刚发布的相同时不重复报告；改到一半解析失败的文件下一轮再看。外部改动只报告摘要里有的字段，只改 description 等摘要外字段且恰好紧随 Daemon 自己的事件时可能不再报告。

### 控制帧（不占序号，无 `id:`，除 `ready`）

| 帧 | data | 含义 |
|---|---|---|
| `snapshot` | `{seq, workspaces[], operations[]}` | 权威状态：全部四种状态的 Workspace 摘要，以及运行中的 Operation 视图。`seq` 是订阅位置 |
| `resync` | `{reason, seq}` | 请求的位置无法由缓冲满足，丢弃本地状态，采用随后的 `snapshot`（或重新拉 `/workspaces`）。`reason`：`unknown_position`（`Last-Event-ID` 大于当前序号，通常是 Daemon 重启过）、`gap_too_large`（位置已被淘汰）、`lagged`（订阅者读得太慢，事件被淘汰） |
| `replay` | `{from, to, count}` | 续传标记：接下来 `count` 帧是缓冲里 `from` 之后的历史事件，不是实时的 |
| `ready` | `{seq, replay}`，`id` 为当前序号 | 此前都是历史/快照，此后是实时事件 |

### 订阅与续传

订阅顺序为 “先监听、再建基线与快照、最后就绪”：先在锁内固定位置，再让外部变化检测同步记下基线（已有基线则跳过），再读快照，再发 `ready`，之后推送位置之后的事件。快照与固定位置之间发生的变化会作为事件再出现一次；基线在快照之前建立，所以快照之后的外部改动要么已在快照里，要么被下一轮扫描报告，不存在既不在快照里也没有事件的窗口。

- 全新订阅（无 `Last-Event-ID`）：`snapshot` → `ready{replay:false}` → 实时事件。
- 带 `Last-Event-ID: n` 重连且 `n` 仍在缓冲内：`replay` → 序号大于 `n` 的缓冲事件 → `ready{replay:true}` → 实时事件，没有 `snapshot`。`n` 等于当前序号时 `count` 为 0。
- `n` 大于当前序号，或小于已淘汰的最高序号：`resync{reason}` → `snapshot` → `ready{replay:false}`。
- 慢订阅者：发 `resync{reason:"lagged"}` 后服务端关闭这条流；客户端重连即得到新的快照。
- `Last-Event-ID` 不是非负整数：400 `bad_request`。
- 缓冲保留最近 1000 条且不超过 10 分钟的事件。序号只在 Daemon 一次运行内有意义。
- 打开的事件流算一个连接，阻止空闲退出；Daemon 关闭时所有流被结束。

## 9. 环境快照（`env`）

修改请求的 `env` 是调用方环境的白名单快照，服务层启动的子进程用它代替 Daemon 自身的环境。白名单只有七个变量，其余名字静默丢弃：

`PATH`、`SSH_AUTH_SOCK`、`SSH_AGENT_PID`、`ZELLIJ`、`ZELLIJ_SESSION_NAME`、`HERDR_ENV`、`HERDR_SOCKET_PATH`

- 省略 `env`：使用 Daemon 自己环境里的这七个变量（不会得到空 PATH）。
- 给了 `env`（哪怕是 `{}`）：白名单变量按请求覆盖。快照里有的变量用快照的值；快照里没有的 `SSH_AUTH_SOCK`、`SSH_AGENT_PID`、`ZELLIJ`、`ZELLIJ_SESSION_NAME`、`HERDR_ENV`、`HERDR_SOCKET_PATH` 在子进程里被移除（绝不退回 Daemon 自己的值）；缺失的 `PATH` 例外，保持继承 Daemon 的 `PATH`（ADR-0005），否则子进程找不到 `git`。命令行客户端总是发送自己环境的白名单快照。
- 白名单之外的变量（`HOME` 等）不受请求影响，始终沿用 Daemon 进程的环境。
- 终端环境判断（是否已在 zellij / herdr 会话内）也由快照里的变量决定。

## 10. 生命周期与空闲退出

- 启动：`zootree daemon start` 拉起隐藏的前台入口 `zootree daemon run` 为脱离终端的独立进程组，最多等 10 秒就绪；已在运行或状态无法判断时拒绝启动。普通命令（`list`、`start` 等）绝不会启动 Daemon；长期运行的 Consumer（如 Paseo 插件）可以自己调用 `daemon start`。
- 单实例：同一端点名只允许一个 Daemon（flock）；第二个启动失败。
- 空闲退出：没有任何打开的请求（含事件流）也没有运行中的 Operation 的时间达到 10 分钟（默认，`DaemonOptions::idle_timeout`，目前没有命令行开关）即退出。有请求或 Operation 时计时重置。
- 停止：`zootree daemon stop` 发送 `POST /shutdown` 并等待最多 10 秒；SIGTERM / SIGINT 同样触发优雅退出。退出时结束所有事件流，并清理自己发布的 socket 与发现文件。
