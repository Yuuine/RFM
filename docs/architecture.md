# RFM 架构说明

RFM（Remote File Manager）是精简的 Windows SSH/SFTP 客户端：单窗口多标签、单栏资源管理器风格、远程为主。优先级 **轻 > 低延迟 > 稳定**。

## 技术栈
- Rust 1.100.1（edition 2024）+ GPUI 0.3.0 + GPUI Kit 1.1.0（标题栏、组件与图标）
- `russh` + `russh-sftp`（tokio 单后台运行时）、`keyring`、`rfd`、`serde`/`serde_json`、`time`、`log`
- 依赖仅 MIT / Apache / BSD；Release 使用 `+crt-static`、strip、thin LTO

## 模块划分
- `src/main.rs`、`src/launch.rs`：入口、CLI、数据目录、自动化场景
- `src/app.rs`：`AppShell` 全局状态、多标签外壳、事件分发与根渲染
- `src/config/`、`src/credentials.rs`：配置与凭据存储
- `src/ssh/`：连接、认证、主机指纹、KeepAlive、自动重连、电源/唤醒探测、exec 命令流、复用现有连接的 PTY 控制台通道
- `src/console/`：`mod.rs` 处理隐藏入口 `--console-host`，`bridge.rs` 启动辅助进程并建立命名管道，`protocol.rs` 定义帧协议，`host.rs` 负责 Windows 控制台输入输出，`encoding.rs` 处理流式字符转换。路径栏命令识别、补全和标题处理归 `src/ui/console_command.rs`。
- `src/sftp/`：远程目录/文件操作与递归搜索（GNU find exec 优先、SFTP BFS 回退、节流快照与取消）
- `src/transfer/`：每标签传输队列、上传下载管道、断点续传、冲突/重试/速度
- `src/update/`、`src/logging.rs`、`src/crash_guard.rs`：应用更新、日志轮转、崩溃看守与错误页
- `src/ui/`：GPUI 视图（多标签、远程浏览、搜索、设置、传输/日志抽屉、弹层等）；`components/` 为共享控件层，`widgets.rs` 保留底层原语
- `src/assets.rs`、`src/icons/`、`src/ui/file_icons.rs`：内嵌图标与文件/文件夹图标映射（Tabler Icons、Bootstrap Icons、Material Icon Theme、Fluent Emoji，均 MIT）
- `playground/`：独立 Vue 3 + TypeScript + Vite 单页交互原型，复用主题与图标，仅用内存示例数据模拟，不参与客户端构建

## 线程与通信
- UI 线程负责渲染与状态折叠，不阻塞网络 I/O。
- 后台 `rfm-ssh` 线程（单 tokio 运行时）：每标签一个 `SshService`、`FsService`、`TransferService` worker。
- UI → 后台使用命令，后台 → UI 使用事件；UI 每 25 ms 轮询 drain，请求带 `request_id` 防竞态。
- 传输使用独立 SFTP 通道，断线重连后按 `.rfmpart` 续传。
- 递归搜索在后台扫描并节流回传排序后的 top-K 快照与累计进度；切换目录、刷新、清空查询或断连时取消。
- `SshService` 在终端打开请求入队前为所属标签计数，计数随请求移交给终端任务。发送失败、请求被丢弃或任务结束时自动释放。
- 每个已认证的 SSH 会话独立通知其所有终端退出。主动断开、替换连接或关闭标签时取消，意外断线及唤醒探测失败时尽可能在终端显示断线提示。重连会创建新会话，旧终端不会迁移。
- `ssh/console.rs` 在后台独立转发 PTY 输入和输出，任一方向等待写入时仍可响应会话结束。UI 只接收打开失败事件，终端字节流直接经命名管道送达辅助进程。

## 界面要点
- 顶栏：连接状态胶囊、与下方主内容区左对齐的面包屑/路径输入栏、右侧搜索框；路径过长左侧省略，点击展开被省略路径（沿用目录图标），输入框失焦恢复当前路径；输入 `cmd`/`powershell` 时路径栏下方显示补全候选栏（Tab/点击补全、Enter 执行候选、Esc 先收起再退出），回车复用当前标签连接、在当前远程目录打开系统默认终端（Windows Terminal / conhost）控制台窗口，不做内嵌终端；胶囊「新建连接」进入首页标签页。
- 工具栏与文件区：新建、上传/粘贴/下载/重命名/删除、显示隐藏文件、导航按钮组；文件与分类/特殊目录使用多色图标；快捷访问固定项复用文件区图标，支持拖动排序并持久化；选中项为蓝色底加 1 px 黑色细边框。
- 标签栏：未选中标签带浅色底与边框以区别于背景；标签页与快捷访问固定项均可拖动调整顺序（标签顺序随标签页持久化）。拖动按槽位中线越界交换、每帧最多一次，原项隐藏并仅在松手时保存，取消则恢复原序。
- 搜索：默认当前目录过滤，可选包含子文件夹；`Ctrl+F` 聚焦，`Esc` 清理；递归结果四列并支持双击定位高亮。
- 关闭确认包含正在打开的终端。关闭标签页（X / 中键 / Ctrl+W）只检查目标标签，关闭窗口（标题栏 X / Alt+F4）检查所有标签。断开连接还检查目标标签的未完成传输，安装更新同时检查全部标签的终端与未完成传输。弹窗默认聚焦「取消」，Esc 取消。绿色版更新只打开下载页。
- 底部：24 px 状态栏（递归扫描状态居中胶囊）；共享底部抽屉（传输/日志）使用统一分段开关，选中滑块带弹性滑动过渡，打开时独占滚轮与交互。
- 设置：独立标签页（常规 / 外观 / 数据与日志 / 关于与更新）；支持字体、权限列、窗口/标签持久化与更新检查。

## 数据与配置
- 配置目录 `%APPDATA%\RemoteFileManager\`：`profiles.json`、`settings.json`、`known_hosts`（原子写、损坏备份）；debug 使用 `-dev` 隔离目录；`--data-dir`/`RFM_DATA_DIR` 覆盖全部路径。
- 凭据存 Windows 凭据管理器（服务名 `RemoteFileManager`），测试/自动化可用内存实现。
- 日志 `%LOCALAPPDATA%\RemoteFileManager\logs\app.log`：轮转、panic 记录与看守错误页；远程 exec 命令记录在日志台「命令」模块。

## 发布与验证
- 版本唯一来源 `Cargo.toml`；release-plz 管理版本 PR/tag/draft Release；`scripts/package-release.ps1` 生成 `dist/RFM.exe` 与 `dist/RFM-Setup.exe`（Inno Setup）。
- 应用内更新读取 `latest.json`，下载校验大小/SHA-256；安装版静默更新，绿色版跳转 Releases。
- CLI：`--data-dir`、`--memory-credentials`、`--automation-scenario`、`--exit-after-ms`、`--version`、`--help`。
- 验证：`cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked`、`cargo build --release --locked`、`scripts/check-exe.ps1`、`scripts/e2e-modules.ps1`、`cargo audit --no-fetch`。
- 界面设计以 Penpot 设计稿为准，仓库不维护设计文档与导出图。
