---
name: deploy
description: 发布 zootree 正式版、预演或跟踪发布、沿用本机安装方式升级正式版，或安装当前 checkout 的 mise 开发版。
---

# 部署 zootree

在 zootree 仓库根目录执行。按请求选择下面的流程。发布后升级本机时，先完成正式发布及验收，再升级本机。仅升级已发布版本时，直接走「升级本机正式版」。

## 本地开发版

运行 `mise run zootree:install-dev`，然后用 `mise x 'cargo:zootree@dev' -- zootree --version` 验证。报告实际版本和 `git rev-parse --short HEAD`，构建包含未提交改动时一并注明。该任务会把 mise 的 `dev` 链接指向当前 checkout 构建的二进制。

## 正式发布

1. 用 `git status --short --branch` 查看工作区和上游，用 `cargo release changes` 核对本次包含的提交。发布来源有歧义或存在未提交的改动时，先向用户说明。按请求或变更范围选用 `patch`、`minor`、`major` 或指定版本号。
2. 用 `cargo release <版本>` 预演，核对输出中的版本、tag 和推送目标。用户只要求预演时，到此报告结果。
3. 正式发布前核对待发布提交的 [CI 检查](../../.github/workflows/ci.yml) 结果。需要本地验证时运行 `cargo fmt --check`、`cargo clippy -- -D warnings` 和 `cargo test`。
4. 用户已要求发布该版本、预演通过后，执行 `cargo release <版本> --execute`。在非交互会话中可加 `--no-confirm`。仓库的 [release.toml](../../release.toml) 负责版本提交、打 tag 和推送。接着跟踪该 tag 的 [Release 工作流](../../.github/workflows/release.yml)。

## 跟踪发布

跟踪已有 tag 时直接从这里开始。用 `git rev-list -n 1 refs/tags/<tag>` 取发布提交。本地缺少 tag 时，用 `git ls-remote origin 'refs/tags/<tag>' 'refs/tags/<tag>^{}'` 查询，带注解的 tag 取 `^{}` 对应的提交。运行 `gh run list --workflow release.yml --event push --commit <SHA> --json databaseId,headBranch,status,url`，选择 `headBranch` 与 tag 全名相同的运行。刚推送的 tag 可能要稍等才会出现。

用 `gh run watch <run-id> --exit-status` 等待结束。正式版应确认 Homebrew 和 crates.io 的发布 job 均成功，再用 `gh release view <tag> --json url,assets` 核对发布页和产物。失败时用 `gh run view <run-id> --log-failed` 定位失败的 job，报告已发布的部分和剩余问题。若本地发版命令中断，先核对远端 tag 与已有运行，再决定从哪一步继续，以免重复发版。

## 升级本机正式版

1. 记录 `command -v zootree` 和 `zootree --version`。遇到 shim 或符号链接时，核对实际二进制及其管理器，例如用 `mise which zootree` 和 `mise ls cargo:zootree` 确认 mise 后端与生效配置。
2. 取刚验收的正式版 tag。仅升级时，用 `gh release view --json tagName,isDraft,isPrerelease` 确认最新正式版。等该版本能从现有安装来源取得后，沿用对应方式升级。

   | 安装来源 | 升级方式 |
   | --- | --- |
   | mise Cargo 后端 | `mise upgrade cargo:zootree`。用 `mise ls cargo:zootree` 确认版本约束允许目标版本。 |
   | Homebrew tap | `brew update` 后运行 `brew upgrade weineel/tap/zootree`。 |
   | Cargo / crates.io | `cargo install zootree --locked --version <版本>`，沿用原安装目录。 |
   | GitHub Release 安装脚本 | 从目标 tag 的发布页下载 `zootree-installer.sh`，沿用原安装目录和选项执行。 |

3. 重新运行 `command -v zootree` 和 `zootree --version`，确认当前 shell 解析到所用管理器安装的目标版本。有旧版本优先匹配时，检查 PATH、shim 和版本选择。报告升级前后版本、安装来源和生效路径。
