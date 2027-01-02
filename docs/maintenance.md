# RFM 维护指南

本指南介绍如何在 Windows 上验证改动、更新文档和检查发布包。代码入口、线程模型与配置文件位置见[架构说明](architecture.md)。

## 开发环境

- 客户端需要 Windows x64、MSVC x64 构建工具和 Windows SDK。使用 rustup 安装的 Rust 时，仓库中的 [rust-toolchain.toml](../rust-toolchain.toml) 指定工具链版本和组件。
- 下列命令在仓库根目录的 PowerShell 中运行。首次执行依赖审计前，运行 `cargo install cargo-audit --locked` 安装工具。
- 仅修改 [Playground](../playground/README.md) 时，只需 Node.js 与 npm。生成 Windows 安装包还需要 Inno Setup 6。

## 验证客户端

[持续集成工作流](../.github/workflows/ci.yml)在拉取请求和推送到 `main` 时运行。以下命令覆盖相同的主要检查。

```powershell
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
.\scripts\test-modules.ps1
cargo build --release --locked
.\scripts\e2e-modules.ps1 -Exe target\release\RFM.exe
.\scripts\check-exe.ps1 -Exe target\release\RFM.exe
cargo audit
```

- **单元测试**　可用 `cargo test --locked` 快速检查。完整的 `test-modules.ps1` 还会核对测试归属和图标使用规则。用 `-List` 查看模块，或用 `-Module ui` 单独检查界面模块。
- **端到端测试**　`e2e-modules.ps1` 会启动可见的客户端窗口。它使用临时数据目录、内存凭据和模拟场景，检查退出码与日志。构建客户端后，可以加上 `-List` 查看测试范围。
- **可执行文件检查**　`check-exe.ps1` 核对 GUI 子系统、非系统 DLL 导入以及可执行文件同目录下的 DLL。
- **依赖审计**　`cargo audit` 会更新本地公告数据库。离线复查可使用 `cargo audit --no-fetch`，结果仅反映已缓存的公告。

修改原型后，在 `playground/` 目录运行 `npm ci`、`npm test` 和 `npm run build`。构建包含 TypeScript 类型检查。

## 隔离测试与截图

验证界面时可以使用内置的 `remote-fixtures` 场景。它提供示例目录、符号链接、详情栏与传输任务。下面的命令打开原生窗口，8 秒后自动退出。

```powershell
$dataDir = Join-Path $env:TEMP ("rfm-preview-" + [guid]::NewGuid())
.\target\release\RFM.exe --data-dir $dataDir --memory-credentials --automation-scenario remote-fixtures --exit-after-ms 8000
```

`--data-dir` 隔离配置、主机指纹和日志。凭据存储由 `--memory-credentials` 单独控制，更新包仍使用系统临时目录。其他场景见 [src/launch.rs](../src/launch.rs)。

临时截图可放在 Git 已忽略的 `docs/screenshots/`。更新[主界面图](../assets/screenshots/main-window.png)时，只截取应用窗口，检查主机名、账号、路径、指纹与日志，确保画面仅包含示例数据。同步核对中英文图注和替代文本。

## 同步文档

| 改动 | 核对内容 |
| --- | --- |
| 产品能力、界面或下载方式 | 同步[中文首页](../README.md)和[英文首页](../README.en.md)的功能概览、截图与下载链接。首页面向产品介绍，省略操作教程和快捷键表。 |
| 代码结构、线程、数据存储或更新流程 | 更新[架构说明](architecture.md)中的职责和运行时行为。 |
| 原型交互与共享资源 | 核对 [Playground 说明](../playground/README.md)中的模拟范围与资源路径。 |
| 图标来源、映射或许可 | 同步[图标说明](../src/icons/README.md)，运行 `.\scripts\check-icon-constraints.ps1`。 |
| 构建脚本与工作流 | 对照脚本参数和工作流更新本指南，标明会打开窗口或写入文件的操作。 |

提交前检查相对链接、标题锚点和图片路径，确认中英文首页链接到相同的下载文件。用 `git diff --check` 检查工作区的空白问题，暂存后用 `git diff --cached --check` 再检查一次。

## 发布包与更新清单

项目版本来自 [Cargo.toml](../Cargo.toml)。[发布工作流](../.github/workflows/release-plz.yml)使用 release-plz 管理版本 PR、标签与草稿。版本 PR 中需要核对版本号和[中英文更新说明](../CHANGELOG.md)。合并后，工作流在 Windows 上构建并检查发布包，上传以下三个文件后公开发布。

| 文件 | 用途 |
| --- | --- |
| `RFM.exe` | 绿色版，供直接下载 |
| `RFM-Setup.exe` | Windows 安装包，也是安装版应用内更新使用的文件 |
| `latest.json` | 客户端读取的更新清单，包含版本、更新说明、下载地址、文件大小与 SHA-256 |

本地验证打包和清单时，确认 Inno Setup 6 的 `ISCC.exe` 可用，或通过 `INNO_SETUP_ISCC` 指定路径。以下命令会写入 `dist/`，不会上传文件或创建发布。

```powershell
.\scripts\package-release.ps1
$metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
$version = ($metadata.packages | Where-Object name -EQ 'rfm').version
.\scripts\make-update-manifest.ps1 -Version $version -Tag "v$version"
```

核对 `latest.json` 中两个文件的大小与摘要是否匹配本地制品，并检查更新说明是否对应本次版本。若调整文件名，需同步安装器、打包与清单脚本、发布工作流、客户端更新逻辑和两份 README 的下载链接。
