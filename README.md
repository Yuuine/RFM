# RFM

简体中文 | [English](README.en.md)

**RFM**（Remote File Manager）是一款轻量级 Windows 远程文件管理客户端：通过 SSH/SFTP 连接远程 Linux，以类似 Windows 资源管理器的单栏界面浏览、管理远程文件，并上传/下载本地文件（远程为主、传输为辅）。

- **轻**：原生 Windows 应用（Rust + GPUI + GPUI Kit），无 Electron / WebView / .NET 运行时；单个 `RFM.exe`，约 25 MiB，绿色免安装
- **低延迟**：GPU 原生渲染，控制会话与传输会话分离，传输时浏览不卡顿
- **稳定**：KeepAlive 保活、断线自动重连并恢复目录、传输失败自动重试与断点续传（`.rfmpart`）

> 当前版本 **0.1.0**（早期开发中）。P0 范围的连接闭环、远程浏览、远程文件操作、传输与稳定性功能已完成，正在进入验收与发布准备。

## 界面预览

| 首页 | 远程视图（设计稿） |
|---|---|
| ![首页](docs/design/01-home.png) | ![远程视图](docs/design/02-remote-view.png) |

更多界面（共享底部抽屉、连接对话框、主机指纹、冲突、删除确认、重连、Toast、右键菜单、异常兜底页、工具栏图标与新建菜单等 21 个画板）见 [`docs/design/`](docs/design/)。

## 功能状态

**已实现（连接、远程浏览与文件操作）**

- 单窗口多标签：顶部标题/标签栏始终可见，每个标签拥有独立的 SSH/SFTP 连接、目录视图与导航状态；支持「＋」/`Ctrl+T` 新建标签（当前标签已连接时延续同一服务并进入用户主目录，否则为首页标签）、`Ctrl+W` 关闭、`Ctrl+Tab` 循环切换、`Ctrl+1…9` 直达、鼠标中键关闭；最多 12 个标签；从远程标签连接胶囊「新建连接…」在新标签打开，不替换当前会话；后台标签继续加载并在失败/断开时提示，后台主机指纹提示切回时显示
- 首页连接列表：连接、编辑、复制配置、删除；空态引导；右键菜单
- 新建/编辑连接对话框：就地校验、密码 / 私钥切换、记住凭据、原生对话框选择私钥文件
- 认证：密码，以及 RSA / ECDSA / Ed25519 私钥（含口令）
- 凭据存入 Windows 凭据管理器；连接配置保存在 `%APPDATA%\RemoteFileManager\profiles.json`
- 主机指纹首次确认（TOFU，确认前不发送任何凭据）与变更警告（默认断开，更新需二次确认）
- 首页"连接"直连规则：无口令私钥直接尝试，需要口令或口令错误时回退预填对话框
- 远程浏览：目录列表（名称/大小/修改时间/权限/类型，文件夹优先，符号链接显示目标）、虚拟滚动、列宽拖拽并记忆；后退/前进/上一级/刷新、面包屑、Ctrl+L / Alt+D 路径跳转（先验证再切换）
- 全局底部状态栏（单行 24 px：当前激活标签的连接/路径/选中；收起时右侧显示只读速度数值（无「传输速度」文字标签）、聚合摘要与「日志 ∧」；展开时合并为抽屉标题栏，固定槽位显示当前页操作（「全部清除」或「筛选日志 ▾」）、「仅错误/警告」、带轻阴影滑块的「传输 / 日志」滑动开关、复制当前可见日志、「日志 ∨」、速度数值与聚合摘要，切换页面或文字变化不移动控件）与共享底部抽屉：抽屉内容直接位于状态栏下方（无独立页签条），两页共用同一高度与顶边拖拽（默认高 280 px，范围 140 px ~ 窗口高 - 232 px），高度与当前页签写入 `settings.json` 并在重启后恢复，开合状态不记忆、每次启动默认收起；日志页按等级（ERROR/WARN/INFO/DEBUG）展示本次运行的原始事件行（连接、指纹、文件操作、传输等，`event=... key=value`；第三方库原始日志只写 `app.log`，`RFM_LOG=debug` 可打开调试细节），支持按模块筛选（全部/连接/文件/传输/应用）与「仅错误/警告」组合过滤、复制可见日志；不提供搜索框与清空按钮，日志缓冲与 `app.log` 不受界面筛选/复制影响
- 过滤（输入即筛）、排序（点击列头切换方向）、隐藏文件开关、多选（单击 / Ctrl / Shift / Ctrl+A）与状态栏选中计数/大小，偏好写入 `settings.json`
- 工具栏：「⊕ 新建 ▾」下拉菜单（新建文件夹 `Ctrl+Shift+N` / 新建文件）+ 5 个 20 px 双色图标按钮（上传文件、上传文件夹、下载、重命名、删除），悬浮显示对应文字提示（如「上传文件 (Ctrl+U)」「删除 (Delete)」），禁用不提示；删除悬停为危险色；重连中整体禁用
- 右键菜单与快捷键；新建文件夹与新建文件（默认名占用时自动加序号并进入行内命名；新建文件创建 0 字节空文件且不截断既有文件）、行内重命名、删除确认与逐项反馈
- 传输：每标签独立队列且同一标签串行传输（跨标签并行），同一 SSH 连接上使用独立 SFTP 通道，不阻塞目录浏览；上传文件/文件夹（递归、跳过符号链接）、下载到目录或系统「下载」文件夹、资源管理器拖入任意区域上传、状态栏实时聚合速度与剩余时间；同名冲突（覆盖/跳过/重命名/取消 + 全部应用）、取消（≤500 ms）、瞬时错误自动重试 2 次（1 s / 3 s）、`.rfmpart` 断点续传与源文件变化重传、断线转「等待重连」并在同配置重连后按偏移续传；原生对话框选择/结果绑定发起标签，下载目录写入 `settings.json`

- 稳定性与恢复：意外断开自动重连（首次立即尝试，失败后退避 0.5→1→2→5→10 s 封顶 10 s；认证/指纹等终止类错误停止重连回首页）、重连期间保留目录快照与禁用遮罩、重连横幅（尝试/失败两态 +「立即重试」「断开」）、状态栏/标签/胶囊重连指示与每秒倒计时、休眠唤醒电源通知 + SFTP 3 s 探测；有未结束传输时断开前确认（确认后未完成任务转失败并保留 `.rfmpart`）；启动只读预检损坏配置，独立 560×352 恢复窗口（双文件 560×416）选择「备份并重建」或「退出程序」；`app.log` 2 MiB × 3 份轮转、panic 钩子写日志与 `crash.json` 后退出 101、隐藏看守进程（`--crash-guard`）显示全窗口错误页（错误类型/发生时间/日志路径，打开日志文件夹/复制错误信息/退出/重新启动）；`settings.json` 记忆窗口位置/尺寸/最大化与上次连接（首页仅高亮，不自动连接）
- 自动化场景：`reconnecting`、`reconnect-failed`、`startup-recovery`、`crash-error`、`new-menu`

**计划中**

- M5 验收与发布

完整范围与验收标准见 [`docs/product.md`](docs/product.md)。

## 快速开始

环境要求：Windows 10 1903+ / Windows 11 x64；[Rust](https://rustup.rs/)（`rust-toolchain.toml` 自动选择 1.100.1，含 rustfmt / clippy）；MSVC 生成工具与 Windows SDK。

```bash
git clone https://github.com/Yuuine/RFM.git
cd RFM
cargo build --release --locked
./target/release/RFM.exe
```

产物为单个 `target/release/RFM.exe`，不依赖 Rust 运行时或额外 DLL。

开发检查：

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-exe.ps1 -Exe target/release/RFM.exe
```

自动化/测试参数：`--data-dir <DIR>`（隔离配置与日志）、`--memory-credentials`（内存凭据替代系统凭据管理器）、`--exit-after-ms <MS>`、`--version`、`--help`；端到端脚本见 `scripts/e2e-m1b.ps1`。

## 文档

| 文档 | 内容 |
|---|---|
| [docs/product.md](docs/product.md) | 产品定位、目标与指标、P0/P1 范围、用户故事与验收标准、设计默认值 |
| [docs/ui-spec.md](docs/ui-spec.md) | 信息架构、界面布局与状态、交互规格、快捷键、存储布局、视觉规范、设计画板对照 |
| [docs/design/](docs/design/) | Penpot 高保真设计稿导出图（21 张 PNG，P0 界面基线） |
| [docs/architecture.md](docs/architecture.md) | 技术栈与模块结构、依赖与许可、已验证的性能基线、版本锁定、开发与发布约定 |
| [docs/design-notes.md](docs/design-notes.md) | 设计笔记：反直觉取舍的原因与放弃的替代方案 |

## 许可证

以 **MIT OR Apache-2.0** 双许可开源，可任选其一：

- [MIT License](LICENSE-MIT)
- [Apache License 2.0](LICENSE-APACHE)
