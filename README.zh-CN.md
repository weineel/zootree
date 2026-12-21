# zootree

多仓库协作开发工作空间管理工具。基于 Git Worktree，为每个 workspace 管理一个终端环境；底层可使用 cmux（推荐）、Zellij（兼容默认值）或 Herdr，并可选集成 LazyGit。

[English](README.md)

## 功能特性

- **多仓库管理** - 同时在多个仓库的同一分支上工作
- **工作空间** - 创建、管理和清理工作空间
- **终端环境** - 幂等激活并安全关闭布局好的 cmux、Zellij 或 Herdr 环境
- **Hook 机制** - 自定义钩子支持 (simple/file/inline)
- **文件复制** - 自动复制配置文件到 worktree
- **模板系统** - 保存和复用工作空间配置

## 安装

CI/CD release 流程由 `cargo-dist` 生成，会发布 GitHub Release 产物、更新
Homebrew tap，并发布 crate 到 crates.io。

### 推荐：通过 shell installer 安装预编译二进制

```sh
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/weineel/zootree/releases/latest/download/zootree-installer.sh | sh
```

### 通过 Homebrew 安装预编译二进制

```sh
brew install weineel/tap/zootree
```

### 通过 crates.io 安装

```bash
cargo install zootree --locked
```

### 从本地 checkout 安装

```bash
cargo install --path .
```

### 使用 mise 切换到本地开发版本

如果正式版本由 mise 管理，可以保留正式版本，同时把当前 checkout 注册为独立的
`cargo:zootree@dev` 版本：

```bash
mise run zootree:install-dev
```

该任务会把 debug 二进制构建到 `target/mise-dev`，并链接到 mise，不会覆盖正式版本。
在当前 shell 中切换到开发版本：

```bash
mise shell 'cargo:zootree@dev'
```

也可以只让单条命令使用开发版本，不改变当前 shell：

```bash
mise x 'cargo:zootree@dev' -- zootree list
```

恢复使用 mise 配置所选择的版本：

```bash
mise shell --unset cargo:zootree
```

### 安装 skill

```bash
npx skills install weineel/zootree
```

在本仓库中，可用 `$deploy dev` 安装本地开发版，用 `$deploy patch` 发布补丁版本。需要发布后升级本机时，在请求中一并说明，skill 会沿用现有安装方式。[Deploy 技能](skills/deploy/SKILL.md)

## Shell 补全

zootree 支持 5 种 shell 的补全：bash、zsh、fish、PowerShell、elvish，
覆盖子命令、flag 名以及动态值（workspace 名、repo 名、template 名）。

### 安装

在 shell 的 rc 文件里加一行。脚本会在每次 shell 启动时重新生成，
始终与已安装的 `zootree` 版本同步 —— 升级后无需手动刷新。

| Shell | 加到哪 | 加什么 |
|-------|-------|--------|
| bash  | `~/.bashrc` | `eval "$(zootree completions bash)"` |
| zsh   | `~/.zshrc`（`compinit` 之后）| `eval "$(zootree completions zsh)"` |
| fish  | `~/.config/fish/config.fish` | `zootree completions fish \| source` |
| PowerShell | `$PROFILE` | `zootree completions powershell \| Out-String \| Invoke-Expression` |
| elvish | `~/.config/elvish/rc.elv` | `eval (zootree completions elvish \| slurp)` |

重启 shell 或 source rc 文件即可生效。

### 补全范围

- 所有子命令和 flag
- `zootree start <TAB>` — pending 状态的 workspace
- `zootree open <TAB>` / `zootree done <TAB>` — in-progress 状态的 workspace
- `zootree add-repo <TAB>` — in-progress 状态的 workspace；`--repo <TAB>` 补全已注册 repo
- `zootree cancel <TAB>` — pending 或 in-progress 状态的 workspace
- `zootree reopen <TAB>` — done 或 canceled 状态的 workspace
- `zootree edit <TAB>` — 任意状态的 workspace
- `zootree repo edit <TAB>` / `zootree repo remove|delete <TAB>` — 已注册的 repo
- `zootree template save --from <TAB>` — 任意 workspace
- `zootree create --template <TAB>` — 已保存的 template
- `zootree create --repos <TAB>` — 已注册的 repo（逗号分隔列表）
- `zootree list --status <TAB>` — workspace 状态值（pending、in-progress、done、canceled）
- `zootree done --strategy <TAB>` — 合并策略值（squash、rebase、merge）

zsh 与 fish 还会在候选项旁显示简短描述（workspace 标题 + 状态、
repo 路径、或 template 涵盖的 repo 列表）。

### 故障排查

补全无响应时，可直接验证动态拦截器：

```bash
COMPLETE=zsh _CLAP_COMPLETE_INDEX=2 _CLAP_IFS=$'\n' zootree -- zootree cancel ''
```

应当每行输出一个候选项。若为空，确认是否有匹配状态的 workspace（`zootree list`）。
如果该命令能输出候选，但按 Tab 仍无响应，请在当前 shell 中执行
`source ~/.zshrc`（或在 `compinit` 后重新执行
`eval "$(zootree completions zsh)"`）。

## 快速开始

### 1. 初始化配置目录

```bash
mkdir -p ~/.config/zootree
```

### 2. 添加仓库

```bash
# 交互式添加
zootree repo add

# 命令行添加 (自动从路径提取名称)
zootree repo add ~/projects/myrepo

# 指定仓库名称
zootree repo add ~/projects/myrepo --name myrepo --default-target-branch develop
```

如果推导出的仓库名或 `--name` 指定的仓库名已经存在，`repo add` 不会覆盖原配置，
而是使用下一个可用后缀注册新仓库，例如 `myrepo-2`、`myrepo-3`。

### 3. 创建工作空间

```bash
# 交互式创建
zootree create

# 命令行创建
zootree create --title "新功能开发" --repos frontend:feature/abc,backend:feature/abc
```

自动名称会避开已有 Workspace 配置、已有工作区目录、所有所选仓库中的本地 Workspace branch，以及共享这些仓库的 pending/in_progress Workspace 预留的分支。显式 `--name` 和 `--branch` 保持原值，冲突时明确拒绝。CLI、向导与 Daemon 共享这些检查，名称分配到配置保存之间通过跨进程锁串行化。

### 4. 启动工作空间

```bash
zootree start
# 或指定名称
zootree start my-workspace
```

`start` 会在创建任何 worktree 前检查全部仓库。若创建后外部 Git 操作占用了分支，错误会指出仓库、分支及 worktree 使用情况，Workspace 保持 pending。核对已有资源后，可用 `zootree edit <name>` 调整为未占用分支。状态提交前失败时，只回滚本次创建的 worktree 和分支，保留预先存在的分支；修复失败原因后可重试 `start`。清理失败会明确报错，需要先检查残留资源。

### 5. 完成工作空间

```bash
# 合并分支并清理
zootree done

# 仅合并不清理
zootree done --no-clean

# 合并并推送
zootree done --push

# 只合并部分 repo（其余 repo 不合并，但仍会清理）
zootree done --repo api
zootree done --skip-repo docs

# 先合并，稍后再完成（不清理、不记录进度）
zootree merge --repo api
```

清理中断时，workspace 仍处于 in progress。用 `zootree done NAME --continue-cleanup` 或 `zootree cancel NAME --continue-cleanup` 继续。任务目录归属明确且 Git worktree 登记已消失时，Zootree 将残留移到工作区旁的备份目录，输出路径并保留文件，直到用户手动移除。已经成功的合并和推送无需再次执行。旧版清理失败时，可以分别用 `--legacy-cleanup-path` 和 `--legacy-git-dir` 提供失败的删除路径与状态检查中的 Git 登记路径。

`done` 会先校验所有 repo（worktree 存在、无未提交改动、目标分支与源 checkout 可用），一次性汇总所有问题，之后才开始改动。校验通过后先合并所有选中的 repo，全部成功才统一清理 worktree。合并失败时所有 worktree 都会保留，半合并的源 checkout 会被回滚；再次运行 `done` 会跳过已合并的 repo。如果 Workspace 因缺失的 worktree 被卡住，用 `--skip-repo <repo>`；`--force` 不会放行缺失的 worktree。

如果选中的注册仓库当前检出的分支与合入目标不同，`done` 和 `merge` 会列出所有需要切换的仓库，在运行 hook 或切换分支前统一确认一次，直接回车会取消。仓库都已在目标分支上时直接合并。用 `zootree merge my-workspace --dry-run` 可预览切换清单，脚本可用 `zootree merge my-workspace --yes` 接受切换。

## 命令参考

### 仓库管理

```bash
zootree repo add <path>              # 添加仓库
zootree repo list                    # 列出仓库
zootree repo edit <name>             # 使用 $VISUAL/$EDITOR 编辑仓库配置
zootree repo remove|delete <name>    # 移除仓库
```

### 配置

```bash
zootree config path                  # 输出全局配置文件路径
zootree config show                  # 原样输出全局配置文件
zootree config edit                  # 创建/编辑并校验全局配置
zootree config agents                # 列出已配置的 agent 候选和默认值
zootree config agents --json         # 以 JSON 输出同一份 catalog
```

### 工作空间

```bash
zootree create [options]             # 创建工作空间
  --multiplexer zellij|cmux|herdr     # 选择并保存 workspace 的终端类型
  --title <title>                    # 标题
  --name <name>                      # 工作空间名称
  --repos <repos>                    # 仓库列表 (repo:branch 格式)
  --branch <branch>                  # 分支名
  --template <name>                  # 使用模板

zootree start [name]                 # 启动工作空间
  --multiplexer zellij|cmux|herdr     # 选择并保存 workspace 的终端类型
  --no-multiplexer                   # 不启动已配置的终端复用器
  --run-agent [alias|command]        # 启动 coding agent（详见「配置 → Agent CLI」）

zootree list                         # 以紧凑卡片形式列出工作空间
  --status pending|in-progress|done|canceled
  --repo <name[,name]>               # 匹配任一关联仓库（可重复）
  --query <text>                    # 不区分大小写搜索标题、短名称和描述
  --unassigned                      # 同时包含未选仓库项；单独使用时仅匹配未选仓库项
  --limit <count>                   # 显式分页，每页正整数条
  --cursor <cursor>                 # 继续相同查询，未指定每页数量时默认30条
  --oneline                          # 使用旧版单行输出，便于 fzf/脚本处理
  --json                             # 机器可读 JSON（另有 `info <name> --json`、`repo list --json`）

zootree open [name]                  # 打开已有工作空间

zootree reopen [name]                # 将已归档 workspace 恢复为 in-progress
  --multiplexer zellij|cmux|herdr     # 选择并保存 workspace 的终端类型
  --from current                     # 从各 repo 的当前 revision 重建缺失的任务分支
  --from <repo>:<branch>             # 指定某个 repo 的恢复基线（可重复）
  --overwrite <repo>                 # 覆盖已占用的规范 worktree 路径（可重复）
  --dry-run                          # 仅输出完整恢复计划，不做修改
  --skip-hooks                       # 跳过 post_create 与 post_start hook
  --no-multiplexer                   # 恢复后不激活终端环境
  --run-agent [alias|command]        # 新建终端环境时启动 agent

zootree edit [name] [--path]         # 用 $VISUAL/$EDITOR 编辑 workspace 配置，或打印其路径（需指定 name）
                                     # 保存后校验 TOML 与 name，不回滚；修改在下次 open/reopen 时生效

zootree add-repo [workspace]         # 给 in-progress workspace 增加一个已注册 repo
  --repo <repo[:target-branch]>      # 指定 repo 和可选目标分支

zootree done [name]                  # 完成工作空间
  --no-merge                         # 不合并
  --no-clean                         # 不清理
  --push                             # 推送
  --repo <repo>                      # 只合并该 repo（可重复），其余 repo 仍会被清理
  --skip-repo <repo>                 # 不合并该 repo（可重复，与 --repo 互斥）
  --force                            # 强制执行（不会放行缺失的 worktree）

zootree merge [name]                 # 像 `done` 一样合并（校验相同），但不清理、不完成
  --repo <repo> / --skip-repo <repo> # 选择 repo，规则同 `done`
  --push                             # 推送目标分支
  --strategy <squash|rebase|merge>

zootree cancel [name]                # 取消 active 工作空间（pending 或 in-progress）
  --no-clean                         # 不清理
  --force                            # 强制执行
```

仓库与关键词条件同时满足；`--unassigned` 与选中的仓库取并集。关键词去除首尾空白后
按包含匹配，查询结果按创建时间的绝对时间倒序、同时间按短名称升序，无效时间置后。
未使用这些新查询选项时，原有列表顺序不变。仅筛选时，`--json` 仍返回完整摘要数组；
显式使用 `--limit` 或 `--cursor` 后改为 `{items, total, next_cursor, has_more}`。
下一页原样携带不透明 cursor 和同一组筛选条件；`total` 是游标之前的全部当前匹配数。
可改变每页数量，改变筛选条件则游标无效。仅在 Daemon 声明 `workspace_query` 时通过
它查询，否则在本地使用相同服务。分页仍会扫描匹配状态目录并读取配置，只减少响应量，
不减少配置读取成本。

### 模板

```bash
zootree template list                # 列出模板
zootree template save <name> --from <workspace>
                                    # 将 workspace 保存为模板
```

### 工具

```bash
zootree prune                        # 清理并删除归档 Workspace
zootree logs                         # 查看日志
zootree operations cancel <id>       # 让运行中的 daemon 停止某个 Operation
```

清理 worktree 时，交互式取消会确认当前未提交改动。改动若发生变化，会再次确认。使用 `--no-clean` 可保留 worktree 和其中的改动。

`prune` 先通过共享清理服务清理残余 worktree，再逐项删除归档记录，无需 Daemon。Daemon 支持 `archived_workspace_cleanup` 时通过 cleanup 和 DELETE Operation 执行，否则在本地执行。`--all` 不询问丢弃未提交改动，遇到改动会保留任务和文件，提示先提交或保存后重试。Source checkout 与 Workspace branch 始终保留。Consumer 可独立通过 `POST /workspaces/{name}/cleanup` 按精确指纹确认清理，保留记录直至外部关联收尾成功，再 `DELETE /workspaces/{name}`；两者均可传 `expected_created_at` 防止同名任务复用。直接 DELETE 仍拒绝残余 worktree。移除 repo 登记时，有 pending/in_progress 任务引用或历史任务仍保留对应 worktree 路径会拒绝；已清理归档任务不阻止移除。

## Daemon（可选）

`zootree daemon` 是可选的本机后台进程，让多个使用方（命令行、Paseo 插件、将来的 Web 页）共享同一份 Workspace、Operation 与变化事件视图。没有它 zootree 的行为完全一样：它永远不是必需的，命令行始终是一等入口。

```bash
zootree daemon start                 # 在后台启动 daemon
zootree daemon status                # 查看是否运行（pid、版本、协议、端点）
zootree daemon stop                  # 停止 daemon
zootree operations cancel <id>       # 让 daemon 停止某个运行中的 Operation（尽力而为）
```

- **谁来启动**：你自己用 `zootree daemon start`，或 Paseo 插件这类长期运行的使用方。普通命令（`list`、`start`、`done` 等）绝不会启动它。已有实例在运行、或无法判断是否在运行时，`daemon start` 会拒绝再启动一个。
- **空闲退出**：没有打开的请求、没有打开的事件流、也没有运行中的 Operation 达 10 分钟，daemon 自动退出；有 Operation 运行时不会退出。
- **与命令行共存**：所有修改状态的路径都会取 Workspace 级文件锁并原子写入，所以对同一个 Workspace 既用本进程命令又经 daemon 操作是安全的，手工编辑 Workspace 文件依然受支持。命令行进程持有某个 Workspace 的锁时，daemon 对它的 Operation 会以 `busy` 失败；该 Workspace 已有运行中的 Operation 时，再来的请求同样被 `busy` 拒绝（不排队）。
- **文件位置**：`~/.config/zootree/daemon/`（权限 0700）下有 unix socket `<端点名>.sock`、发现文件 `<端点名>.json`（pid、socket 路径、令牌、启动时间、协议版本；权限 0600）、锁文件和 `<端点名>.log`。端点名跟随版本线：0.1.x 为 `v0.1`，1.0 起为 `v<大版本>`，不同大版本的 daemon 可以共存。

### 经由 daemon 执行的命令

如果已有兼容的 daemon 在运行，`list`、`info --json`、`start`、`done`、`cancel`、`reopen`、`add-repo`、`create`、`prune` 与 `repo add|list|remove` 会经由它执行：命令带上经白名单过滤的环境快照提交请求，实时打印 Operation 的进度，输出与不经过 daemon 时一致。`edit`、`config *`、`repo edit`、不带 `--json` 的 `info`（及 `--watch`）、`open`、`logs`、`template *`、`completions`、交互选择器与向导、终端 attach 始终在你的终端里本地执行。需要你回答的场景（例如 `cancel` 遇到未提交改动）会先在本地询问，再发送确认后的请求。

**回退规则**：只有发现文件存在、端点在接受连接、且它的协议区间与能力和当前 `zootree` 相符时才使用 daemon。否则（没有 daemon、没在监听、状态无法证明、缺少能力）命令静默地照旧在本地执行；协议版本不兼容时会先在 stderr 给出一行提示。回退只发生在请求完整发出之前（连不上、写失败）。请求一旦完整发出，任何失败（没有应答、连接被切断、应答无法解析）都会报错并提示用 `zootree operations` 查看，命令绝不会再在本地重跑，因为 daemon 可能已经接受了它；接受之后只会等待结果或报错。

环境快照按请求覆盖白名单变量（`PATH`、`SSH_AUTH_SOCK`、`SSH_AGENT_PID`、`ZELLIJ`、`ZELLIJ_SESSION_NAME`、`HERDR_ENV`、`HERDR_SOCKET_PATH`），其余（`HOME` 等）沿用 daemon 自己的环境。快照里缺失的白名单变量会在子进程里被移除，`PATH` 例外，保持继承。

**Ctrl-C 与取消**：Ctrl-C 只会停止等待（退出码 130，并打印 Operation id），Operation 继续在 daemon 里运行；用 `zootree operations cancel <id>` 停止它：正在运行的命令会被杀掉，Operation 经自身回滚展开，但取消是尽力而为的。所有类型的 Operation（`start`、`reopen`、`add-repo`、`create`、`prune`、`repo add|remove`、`done`、`cancel`）都能被打断；只有 `start` 有回滚，其余类型保留已完成的步骤。`operations cancel` 需要有运行中的兼容 daemon。

HTTP 接口、错误码、事件流与兼容规则见面向集成方的 [docs/daemon-protocol.md](docs/daemon-protocol.md)。

## 配置文件

zootree 从 `~/.config/zootree/` 读取配置。速查表：

| 文件 / 字段 | 作用 |
|---|---|
| `config.toml` | 全局默认值：workspace 根目录、分支前缀、文件复制、hooks、agent CLI |
| `repos/<name>.toml` | 单仓库覆盖：path、目标分支、复制文件、hooks、lazygit 配置 |
| `layouts/<name>.kdl` | 自定义 Zellij KDL 布局，供 `[multiplexer.zellij].layout` 引用 |
| `[multiplexer.cmux].layout` | cmux layout 选择器；group-aware cmux 当前只支持 `default` |
| `[multiplexer.herdr].session` | 显式指定 Herdr named session；默认值为 `default` |
| `[hooks]` 小节 | workspace/repo 生命周期事件触发的 shell 命令 |
| `agent_cli` / `agent_cli_alias` | `zootree start --run-agent` 启动的 coding agent 命令模板 |

使用 `zootree config path` 输出 `config.toml` 的绝对路径，使用 `zootree config show` 原样查看文件内容，不做解析或格式化。文件不存在时，`show` 会返回错误并提示使用 `config edit`；`config edit` 会按需创建空文件，依次尝试 `$VISUAL`、`$EDITOR`、`vi`，编辑结束后校验 TOML，但不会回滚无效内容。这三个恢复命令在配置损坏时仍可使用；`config agents` 仍要求配置可被正常解析。

### 全局配置 (~/.config/zootree/config.toml)

```toml
workspace_root = "~/zootree-workspaces"
branch_prefix = "zootree"
copy_files = [".env"]
agent_cli = "claude --dangerously-skip-permissions -- $prompt"

[multiplexer]
kind = "cmux"

[multiplexer.zellij]
layout = "default"

[multiplexer.cmux]
layout = "default"

[multiplexer.herdr]
session = "default"

[hooks]
post_create = "echo created"
post_start = "echo started"
pre_done = "echo done"
pre_cancel = "echo canceled"
pre_remove = "echo removed"

[log]
max_files = 5
```

cmux 是新配置推荐的终端复用器；如果省略 `[multiplexer].kind`，zootree 保持兼容默认值 `zellij`。

`create` 与 `reopen` 默认使用当前全局 `[multiplexer]` 配置；创建时忽略模板（包括 `recently`）中的终端配置。`create/start/reopen --multiplexer zellij|cmux|herdr` 只覆盖类型，并将选择保存到 workspace，不修改全局配置。`start` 以 workspace 已保存的配置为基础，因此会保留当时的布局和 Herdr session；`create/reopen` 从当前全局配置取这些详细设置。`open` 沿用已保存的选择。`start/reopen` 可以同时指定 `--multiplexer` 和 `--no-multiplexer`，保存选择但暂不启动终端；之后用 `open` 激活。创建向导和 `create --start/--run-agent` 均保留显式选择。

为保持配置兼容，`[multiplexer]` 配置键和持久化的 `[multiplexer_state]` 字段名保持不变。zootree 将持久化状态视为不透明的运行时定位与恢复提示，而不是终端环境的唯一身份；用户不应修改其内部字段。

`start` 与 `open` 都会幂等激活已配置的终端环境。如果 `start` 已创建 worktree 后激活失败，workspace 会保持 `in_progress`；修复终端问题后可运行 `zootree open <name>` 重试。`--no-multiplexer` 只跳过当次 `start/reopen` 的终端激活。`done` 与 `cancel` 会先归档 workspace，再 best-effort 清理终端环境，因此清理 warning 不会回滚最终状态。

`reopen` 将 `done` 或 `canceled` workspace 恢复为 `in_progress`。命令会先规划所有 repo：优先复用本地任务分支，其次在不执行 fetch 的前提下使用 remote-tracking 任务分支；两者都不存在时，交互模式让用户选择从 repo 当前 revision 或指定分支重建任务分支。脚本必须通过 `--from current` 和/或可重复的 `--from <repo>:<branch>` 明确选择。匹配的现有 worktree 可以复用；覆盖任何已占用路径都需要交互确认或显式 `--overwrite <repo>`。新建和覆盖的 worktree 会重新复制文件并执行 `post_create`；所有 repo 成功后，zootree 记录 `reopened`、迁移到 `in_progress`、执行 `post_start` 并激活终端环境。reopen 后的 workspace 使用当前 `~/.config/zootree/config.toml` 中的全局 `[multiplexer]` 配置（类型可由 `--multiplexer` 覆盖），并丢弃 archived terminal state；只有覆盖 worktree 前关闭旧环境时才使用 archived terminal 数据。可用 `--dry-run` 查看完整只读计划。

`add-repo` 每次只向 `in_progress` workspace 增加一个已经注册的 repo。Target branch 依次取自 `--repo name:branch`、repo 默认分支、repo 当前分支；本地分支不存在时直接报错。worktree 创建、合并后的 `copy_files`、`post_create`、已有终端单元、membership 和 `repo_added` 事件属于同一个事务。失败时只清理由本次尝试创建的终端单元、worktree 和 Workspace branch。它不会创建缺失的终端环境，不会启动或移动 agent，不会更新 `recently` template，也不会执行全局 `post_start`。

`start`、`reopen` 或 `add-repo` 提交 Workspace 状态或 membership 后，zootree 会重写 workspace 根目录的 `AGENTS.md` 和 `CLAUDE.md`。`AGENTS.md` 始终要求 agent 在仓库提交后，将 Workspace branch rebase 到对应 Target branch，解决冲突直到 rebase 成功，并在报告完成前重跑受影响的检查。文件列出每个仓库记录的目标分支，包括没有仓库级 `AGENTS.md` 的仓库；未记录目标时先确认，不猜测分支。它还按 Workspace repository 顺序要求 agent 读取每个实际存在的 `<repo>/AGENTS.md`，`CLAUDE.md` 则用 `@<repo>/CLAUDE.md` 导入每个实际存在的 `<repo>/CLAUDE.md`；只检测各 worktree 根目录中的精确文件。两个根文件始终直接覆盖且不带生成标记，两个文件开头始终带有边界规则：只能修改 workspace 目录下的文件，要修改外部文件必须先停下来询问用户。没有匹配源文件时，`AGENTS.md` 仍保留提交流程和目标分支清单，`CLAUDE.md` 仅含边界规则。每个文件独立原子替换并采用 best-effort：失败只记录 warning，不会让 Workspace 操作失败。`open` 等其他命令不会重新同步这些文件。

### 仓库配置 (~/.config/zootree/repos/<name>.toml)

```toml
path = "~/projects/myrepo"
default_target_branch = "develop"
copy_files = [".env.local", ".vscode/settings.json"]

[hooks]
post_create = "npm install"

[lazygit]
config = "~/projects/myrepo/.lazygit.yml"
```

### Hook 格式

```toml
# 简单命令
post_create = "echo hello"

# 文件脚本
pre_remove = { file = "~/.config/zootree/hooks/cleanup.sh" }

# 内联脚本
pre_done = { inline = "echo checking $ZOOTREE_WORKSPACE_DIR" }
```

所有 Hook 都会收到：

- `ZOOTREE_HOOK` - Hook 阶段（`post_create`、`post_start`、`pre_done`、`pre_cancel` 或 `pre_remove`）
- `ZOOTREE_OPERATION` - 触发操作（`start`、`reopen`、`add-repo`、`done`、`cancel` 或 `cleanup`）
- `ZOOTREE_HOOK_SCOPE` - 执行范围（`workspace` 或 `repo`）
- `ZOOTREE_HOOK_CONFIG_SCOPE` - 实际选中的配置范围（`global` 或 `repo`）
- `ZOOTREE_WORKSPACE`、`ZOOTREE_WORKSPACE_TITLE`、`ZOOTREE_WORKSPACE_DESCRIPTION` - Workspace 身份与用户描述
- `ZOOTREE_WORKSPACE_STATUS` - Hook 开始时已经持久化的状态
- `ZOOTREE_WORKSPACE_DIR` - 展开后的 Workspace 根目录
- `ZOOTREE_BRANCH` - Workspace branch
- `ZOOTREE_VERSION` - 当前运行的 zootree 版本

repo 级 Hook 还会收到 `ZOOTREE_REPO`、`ZOOTREE_REPO_SOURCE_DIR`、`ZOOTREE_WORKTREE_PATH`，以及可用时的 `ZOOTREE_TARGET_BRANCH`。repo 级 Hook 的 cwd 是对应 Workspace repository checkout；workspace 级 Hook 的 cwd 是 Workspace 根目录。zootree 会先移除父进程继承的全部官方 `ZOOTREE_*` Hook 变量，再注入本次 invocation 的真实值，因此缺失的 repo-only 变量不会携带陈旧上下文。

repo 级 Hook 优先使用 repo 配置，未配置时回退到全局配置。全局 `post_start` 会在 `start` 与 `reopen` 中执行，但增加 repo 时不会执行。

### Zellij 布局模板 (~/.config/zootree/layouts/<name>.kdl)

```kdl
layout {
  tab {
    pane { name "frontend" }
    pane { name "backend" }
  }
}
```

可用变量：
- `@REPO_NAME@` - 仓库名
- `@WORKTREE_PATH@` - worktree 路径
- `@BRANCH@` - 分支名
- `@WORKSPACE_NAME@` - 工作空间名
- `@WORKSPACE_DIR@` - 工作空间目录

增量执行 `add-repo` 时，所选 Zellij layout 必须包含且只包含一个有效的 `// @repeat-per-repo` marker，后面紧跟 repo `tab` block。zootree 只渲染该 block 并追加新 tab；marker 缺失或重复会在创建 worktree 前报错。

### cmux group 布局

当 `[multiplexer] kind = "cmux"` 时，zootree 会为每个 zootree workspace 创建一个 cmux workspace group。

- group name 使用 zootree workspace title。
- group anchor 左侧运行 `zootree info <workspace> --watch`。
- group anchor 右侧只有一个 terminal：使用 `--run-agent` 时始终在 Workspace 根目录运行 agent，不受 repo 数量影响；不加 `--run-agent` 时是普通 shell。
- group 内每个 repo 一个 workspace。
- `add-repo` 只会在已有 group 末尾追加并聚焦一个 repo workspace，不会重建或 attach；group 不存在时跳过终端变更。
- 每个 repo workspace 使用 50/50 分栏：左侧是一个普通 shell，右侧上下各是一个普通 shell，工作目录均为对应 repo 的 worktree。cmux 默认 repo 布局不启动 lazygit。

Group-aware cmux 当前只支持 `layout = "default"`。非 default cmux layout 会返回明确错误，直到后续支持 group-aware 多模板配置。

### Herdr workspace 布局

当 `[multiplexer] kind = "herdr"` 时，zootree 要求 Herdr 0.8.0+，并在显式配置的 named session 中把一个 zootree workspace 映射为一个 Herdr workspace。

- zootree 创建一个 `overview` tab 和每个 repo 对应的 tab。overview 使用 50/50 分栏，左侧运行 `zootree info <workspace> --watch`；每个 repo tab 左侧是 primary shell，右侧上下各一个 shell。
- 使用 `--run-agent` 时，始终在 overview 右侧 pane 启动一个 agent，工作目录为 Workspace 根目录，不受 repo 数量影响。各 repo tab 保留对应 worktree 中的普通 shell。
- `add-repo` 只会在已有 Herdr workspace 中追加并聚焦一个 repo tab，不会 attach client；workspace 不存在时跳过终端变更。
- zootree 只拥有并关闭该 Herdr workspace；不会启动或停止 Herdr server/named session，也不会让 Herdr 管理 Git worktree。
- `start` 与 `open` 通过持久化 workspace ID 和精确 label 恢复。已有环境中用户调整过的 tab/pane 只会被聚焦，不会被修复或重建。
- 从 Herdr 外部激活时会 attach 到配置的 named session；从 Herdr 内部调用时绝不嵌套 client，若调用者位于其他 session，则返回明确的 `herdr session attach <session>` 指引。
- 首个版本只提供内置 topology，不提供 Herdr layout 配置。

### Agent CLI

`agent_cli` 是在终端环境 pane 中启动 coding agent 的命令模板。模板会用 shell 风格拆分 token，并把 `$prompt` 替换为 workspace 的 `title`（若 `description` 非空则用换行连接）。`$prompt` 也可以嵌在 token 内部，例如 `--prompt=$prompt`。

对于 zellij，渲染后的命令在以下位置执行：

- **1 个 repo** -> repo tab 右下 pane
- **>=2 个 repo** -> overview tab 最后一个 pane

对于 cmux，渲染后的命令始终在 group anchor 右侧 terminal 执行，工作目录为 Workspace 根目录。

对于 Herdr，渲染后的命令始终在 overview tab 的 primary（右侧）pane 执行，工作目录为 Workspace 根目录。

cmux、Herdr 的新位置规则仅在新建终端环境时生效。已有环境继续复用，不移动或重启其中的 agent。Zellij 保留既有的 repo 数量分流规则和模板指定的工作目录。

Herdr 识别出 agent 进程后，zootree 会设置长度受限的 live name `zt-<workspace-name>`。识别或重命名失败只产生 warning，不会丢弃已创建的环境。

不加 `--run-agent` 时，这些占位 pane 会回退为普通 shell。

#### 别名

`agent_cli` 既可以是字面量命令模板，也可以是 `agent_cli_alias` 中已注册的别名：

```toml
agent_cli = "claude"   # 引用 alias "claude"

[agent_cli_alias]
claude = "claude --dangerously-skip-permissions -- $prompt"
claude-safe = "claude -- $prompt"
gemini = "gemini chat -- $prompt"
codex = "codex --skip-confirm -- $prompt"
```

别名解析为一层：`agent_cli_alias` 中找不到 key 时，原字符串作字面量命令使用，**不会**报错或警告。

使用 `zootree config agents` 查看已配置的默认值和全部 alias。`--json`
以结构化形式输出同一份 catalog，供脚本和 agent 工具消费；默认值命中 alias
时，该 alias 排在首位并包含解析后的命令模板。

#### 使用 `--run-agent`

```bash
zootree start ws                                        # 不启动 agent
zootree start ws --run-agent                            # 用 agent_cli 默认值（这里是 "claude"）
zootree start ws --run-agent claude-safe                # 切换到 alias claude-safe
zootree start ws --run-agent="codex --skip -- $prompt"  # 直接传字面量
```

- `--run-agent` 建议放在 workspace 名之后。`zootree start --run-agent ws` 会把 `ws` 当作 alias 值吃掉，positional 名留空进入交互式选择器。
- shell 补全（`--run-agent <TAB>`）会列出所有 alias 名，与当前 `agent_cli` 值匹配的那条排在首位，并在描述里以 `(default)` 标记。

## 选项

```bash
-v, --verbose    # 详细输出
-q, --quiet      # 静默输出
    --yes        # 同意 done/merge 切换分支，以及 cancel 遇到未提交改动时继续
-h, --help       # 帮助
-V, --version    # 版本
```

## 依赖

- Git
- cmux（推荐）、Zellij 或 Herdr 0.8.0+
- LazyGit (可选)

## 发布

发布由本地 `cargo-release` 命令触发。本地命令会更新 `Cargo.toml`
版本号、创建 release commit、创建 `vX.Y.Z` tag，并把 commit 和 tag 推送到
远端。tag 推上去之后，会触发由 `cargo-dist` 生成的 GitHub Actions release
pipeline。

发布 patch 版本时执行：

```bash
cargo release patch --execute
```

如果要发布 minor 或 major 版本，使用同样流程：

```bash
cargo release minor --execute
cargo release major --execute
```
