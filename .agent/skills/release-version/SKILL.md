---
name: release-version
description: 通用版本发布流程：从集成分支创建功能集成 PR 合并到主分支，由 release-plz 生成独立版本 PR，审核并完善 CHANGELOG 更新说明，合并后自动创建 tag 与 GitHub Release，核验发布产物并同步主分支回集成分支。当用户提出发布新版本、发版、release、打 tag 或处理版本号/更新说明时使用。
---

# 版本发布流程

适用于使用 **release-plz + GitHub PR/Release** 的仓库。下文用占位符表示仓库自定义项，执行前先按当前仓库实际情况替换：

- `<integration-branch>`：日常集成分支（如 `dev`）
- `<main-branch>`：稳定发布分支（如 `main`）
- `<owner>/<repo>`：GitHub 仓库
- `<version>`：本次发布版本号（不带 `v`）
- `<tag>`：发布 tag（通常为 `v<version>`）

## 铁律
- 每一步的 `commit`、`push`、合并 PR、发布都必须经用户明确确认后再执行；不要擅自操作。
- 合并前先关闭正在运行的目标应用实例（只关闭开发目录下的进程，不要结束用户已安装的正式版本）。
- 发布说明、日志、命令中不写真实内网 IP、用户名、密码、密钥或令牌。
- 集成 PR 只合并功能和文档，不得提前修改 `Cargo.toml` 的版本号或正式版 `CHANGELOG.md`；版本号和正式 changelog 由 release-plz 生成的版本 PR 修改。
- 不要把集成 PR 命名为 `release: v<version>`，也不要人工创建/模拟 release-plz 版本 PR。
- 版本号唯一来源是 `Cargo.toml`；不要在打包/安装脚本中硬编码版本号。
- tag 与 GitHub Release 由 release-plz 创建，不要手动打 tag 或手动创建 Release。

## 流程总览
```
集成分支开发/集成
  → 创建功能集成 PR：<integration-branch> → <main-branch>
     不改版本号/正式 changelog；标题描述功能或修复
  → 合并功能集成 PR 到 <main-branch>
  → release-plz 自动创建版本 PR：chore: release v<version>
     head：release-plz-<timestamp> → base：<main-branch>
  → 审核版本号并完善 CHANGELOG.md 更新说明
  → 合并版本 PR
  → 自动创建 v<version> tag + draft Release + 构建/校验/上传/发布
  → 核验 Release、发布产物与更新清单
  → 将 <main-branch> 合并回 <integration-branch>
```
功能集成 PR 和 release-plz 版本 PR 是两个独立 PR。功能集成 PR 不带版本变更；`chore: release v<version>` 由 release-plz 生成，负责版本号、`CHANGELOG.md` 与锁文件。不要把这两个职责合并到一个人工创建的 PR 中。

## 前置检查
```bash
git status --short --branch
git fetch origin
git log --oneline origin/<main-branch>..<integration-branch>
```
- 确认当前位于 `<integration-branch>` 且工作区干净（版本发布不夹带草稿或本地临时文件）。
- 运行项目约定的本地门禁（格式检查、静态检查、单元测试、构建、可执行文件/产物检查；按仓库实际脚本与命令执行）。
- 记录 `Cargo.toml` 当前版本作为对照，不要在集成分支上预先填写目标版本；目标版本以 release-plz 生成的版本 PR 为准。

## 第 1 步：推送集成分支并创建功能集成 PR
1. 推送集成分支：
```bash
git push origin <integration-branch>
```
2. 创建 PR（必须先经用户确认 base/head/标题/正文）：
   - base：`<main-branch>`；head：`<integration-branch>`
   - 标题描述本次功能或修复；不要使用 `release: v<version>`。
   - 正文说明本次代码变更；不要把它写成版本 PR 的正式 changelog。
3. 等待 CI（格式、静态检查、单元测试、构建、端到端/产物检查）通过，并确认 PR 可合并（无冲突）。
4. 若 PR 显示冲突（常见于主分支上次发布提交修改了版本文件、`CHANGELOG.md` 或文档）：
```bash
git fetch origin
git switch <integration-branch>
git merge origin/<main-branch>
# 解决冲突：保留主分支的版本号、CHANGELOG/release-plz 配置与集成分支的代码/文档
# 重新运行本地门禁
git add -A
git commit --no-edit
git push origin <integration-branch>
```
   推送后重新检查 PR 的合并状态与 CI。

## 第 2 步：合并功能集成 PR，等待 release-plz 生成版本 PR
1. 用户确认后合并第 1 步的功能集成 PR。
2. 查看自动生成的版本 PR：
```bash
gh pr list --state open --json number,title,headRefName,baseRefName,mergeable,url
```
预期出现：
- 标题 `chore: release v<version>`
- head 分支 `release-plz-<timestamp>`，base `<main-branch>`
- 修改文件应为版本文件（如 `Cargo.toml`）、锁文件（如 `Cargo.lock`）与 `CHANGELOG.md`
3. 若没有生成或工作流失败：
```bash
gh run list --workflow release-plz.yml --limit 5
```
停止后先检查 `Release-plz` 工作流日志与 token，不要手动 bump 版本或打 tag：
- 仓库配置的 release-plz PAT/github token secret（按仓库实际 secret 名称，如 `*_RELEASE_PLZ_TOKEN`，否则回退 `GITHUB_TOKEN`）
- 使用 `GITHUB_TOKEN` 时需仓库允许 Actions 创建 PR，且版本 PR 可能不会触发 CI
- 检查 `release-plz.toml` 配置（如 `git_only`、`release_always`、`git_release_draft` 等）
- 检查 `Cargo.toml` 版本是否被集成 PR 提前改动；若版本高于最新 tag 且没有 release-plz PR，停止发布，不要手动打 tag。通过经过审核的修正 PR 恢复 release-plz 的预期输入后，再重跑并确认版本 PR 已生成。

## 第 3 步：审核并完善版本 PR（重点：更新说明）
1. 检查版本号与变更文件：
```bash
gh pr view <版本PR号> --json number,title,state,mergeable,files,body,url
gh pr diff <版本PR号>
```
2. 确认版本文件中的版本为 `<version>`、锁文件已同步、`CHANGELOG.md` 的 `## [<version>]` 小节存在。
3. 更新说明链路（若项目有应用内更新/发布清单）：
```
CHANGELOG.md 的 ## [<version>] 小节
  → 发布脚本/更新清单（如 latest.json 的 notes 字段）
  → 应用内更新提示 / 新功能页面
```
- release-plz 默认按提交信息自动生成 `CHANGELOG.md`。如果只是规范的提交标题，自动生成即可；如需面向用户的完整说明，在**版本 PR 分支**上修改 `CHANGELOG.md`（不要在集成分支上改，因为版本 PR 基于主分支）：
```bash
git fetch origin release-plz-<timestamp>
git switch -c release-plz-<timestamp> origin/release-plz-<timestamp>
# 编辑 CHANGELOG.md 的 ## [<version>] 小节
git add CHANGELOG.md
git commit -m "docs: 完善 v<version> 中英双语更新说明"
git push origin release-plz-<timestamp>
git switch <integration-branch>
```
   可选：同步更新版本 PR 正文，便于审阅：
```bash
gh pr edit <版本PR号> --body-file <临时文件>
```
4. 更新说明格式（中文全在上面，英文单独一段放在下面）：
```markdown
## [<version>](<compare-url>) - YYYY-MM-DD

### 新增

- 面向用户描述的新增功能

### 变更

- 面向用户描述的改进

### 修复

- 面向用户描述的修复

### English

**Added**

- User-facing description

**Changed**

- User-facing description

**Fixed**

- User-facing description
```
- 每条说明面向用户写（不要逐条照搬提交标题），中文在上、英文在下。
- **不要留空更新说明**：空说明时依赖更新说明的页面/提示可能不会展示。
- 推送修改后 CI 会重新触发；等待版本 PR CI 通过后再合并。
- 版本 PR 合并前不要再向 `<main-branch>` 推送其它提交，否则 release-plz 可能重新生成版本 PR 并覆盖手改的 CHANGELOG。

## 第 4 步：合并 release-plz 版本 PR，自动发布
用户确认后合并版本 PR。向 `<main-branch>` 的 push 触发发布工作流（如 `.github/workflows/release-plz.yml`）：
1. `release` job：`release-plz release` 创建 `<tag>` 与 draft GitHub Release（正文来自 `CHANGELOG.md`）。
2. `package` job（仅在确实创建了 release 时运行）：
   - 校验 tag 与版本文件一致
   - 运行项目的格式、静态检查、单元测试
   - 构建发布产物与安装包
   - 运行端到端测试/产物检查
   - 生成更新清单（如适用，包含版本号、更新说明、产物大小与哈希）
   - 上传产物与清单到 GitHub Release
   - 将 Release 从 draft 发布为最新版本

## 第 5 步：核验发布
```bash
gh release list --limit 3
gh release view <tag> --json tagName,isDraft,isLatest,assets,body,url
gh run list --workflow release-plz.yml --limit 5
```
核验项：
- [ ] `<tag>` 为 Latest，不再是 draft
- [ ] Release 包含全部预期产物与更新清单（如有），大小非 0
- [ ] 更新清单中的版本号、tag、发布时间、更新说明（中文在上英文在下）、产物大小/哈希正确
- [ ] Release 正文与 CHANGELOG 对应小节一致
- [ ] 更新说明非空且格式可读
如失败：查看失败 job 日志定位；不要手动打 tag 或篡改已发布资产，先修复问题再按需重跑工作流。

## 第 6 步：发布后收尾
1. 把发布提交同步回集成分支，避免下次功能集成 PR 冲突与版本号不一致：
```bash
git fetch origin
git switch <integration-branch>
git merge origin/<main-branch>
# 如冲突，保留主分支的版本号/CHANGELOG 与集成分支最新代码/文档
# 重新运行本地门禁
git push origin <integration-branch>
```
2. README/下载页若使用 `/releases/latest/download/` 动态链接，无需手动改版本号。
3. 如有应用内更新，安装版验证检查更新、下载校验、安装后展示更新说明；便携版按项目约定跳转 Releases 页面。

## 本地 dry-run（可选，不发版）
- 按项目提供的手动打包脚本生成发布产物与更新清单到被 `.gitignore` 忽略的发布目录。
- 不要提交发布产物。

## 快速检查清单
- [ ] 集成分支本地门禁通过并推送
- [ ] 功能集成 PR（集成分支 → 主分支）没有预先 bump 版本/正式 changelog，CI 通过、无冲突、已确认合并
- [ ] 出现 `chore: release v<version>` 版本 PR
- [ ] 版本号正确；`CHANGELOG.md` 为中文在上、英文在下的用户向说明
- [ ] 版本 PR CI 通过并确认合并
- [ ] Release、发布产物与更新清单核验通过
- [ ] 已把主分支同步回集成分支
