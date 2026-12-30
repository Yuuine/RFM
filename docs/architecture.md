# RFM 架构说明

RFM（Remote File Manager）是精简的 Windows SSH/SFTP 客户端：单窗口多标签、单栏资源管理器风格、远程为主。优先级 **轻 > 低延迟 > 稳定**。

## 技术栈
- Rust 1.100.1（edition 2024）+ GPUI 0.3.0 + GPUI Kit 1.1.0（客户端标题栏、组件与图标）
- `russh` 0.67.1 + `russh-sftp` 4.0.0（`ring` + `flate2`，RSA/ECDSA/Ed25519），`tokio` 单后台多线程运行时
- `keyring`（Windows 凭据管理器）、`serde`/`serde_json`、`rfd`（原生对话框）、`time`、`log`
- 依赖仅 MIT / Apache / BSD；Release 使用 `+crt-static`、strip、thin LTO、`codegen-units = 1`，单文件 `RFM.exe` 约 27.8 MiB

## 模块划分（单 crate）
- `src/main.rs`：入口、CLI 解析、窗口与看守进程启动
- `src/app.rs`：`AppShell` 全局状态、多标签外壳、事件分发与折叠、根渲染
- `src/config/`：`profiles.json` / `settings.json` 原子读写、路径解析、启动只读预检
- `src/credentials.rs`：Windows 凭据管理器与内存实现（自动化测试）
- `src/ssh/`：连接生命周期、认证、`known_hosts`、KeepAlive、自动重连、Windows 电源恢复探测、SFTP 唤醒探测与一次性 `exec` 命令流（`ExecStream` / `SshExecHandle`）
- `src/sftp/`：远程目录与文件操作（ListDir / CreateFolder / CreateFile / Rename / Delete）与递归搜索（`search.rs`：GNU `find -iname` 服务端过滤 exec 流式引擎 + SFTP BFS 回退；worker 内后台收集器统计全部匹配数与已扫描条目数并保留排序 top-K（最多 2000 条），按 ≤100 ms 节流发送快照；exec 不设深度/目录数，仅固定流安全上限与单条记录上限，SFTP 保留深度 12 / 目录 1000；`watch` 取消，不跟随符号链接、单目录失败跳过）
- `src/transfer/`：每标签传输队列、上传下载 pipeline、`.rfmpart` 续传、冲突/重试、速度聚合
- `src/update/`：应用内更新（`latest.json` 解析/版本比较、WinHTTP 下载、SHA-256 校验、Inno 安装版检测与 `runas` 启动安装器；绿色版跳转 Releases）
- `src/ui/`：GPUI 视图与交互（`tabs` 多标签/标题栏、`remote` 远程视图、`files` 浏览状态、`search` 搜索状态与匹配高亮、`home`、`connect_dialog`、`hostkey`、`clipboard` 剪贴板文件粘贴上传确认、`log_console` 状态栏与抽屉、`settings` 设置标签、`whats_new` 新功能标签页、`overlays` 菜单/确认、`recovery`/`crash` 恢复与错误页）；`src/ui/components/` 为内部组件层（`button`、`switch`、`modal`、`segmented`、`badge`、`icon_tile`、`card`、`spinner`；`spinner` 为统一进行态旋转圆环，Svg 定时变换由渲染器按共享动画时钟推进），统一复用控件样式；`ui/widgets.rs` 只保留 `layered_glyph` / `app_icon_logo` / checkbox / radio / dot 等底层原语并兼容 re-export 组件；颜色/尺寸走 `ui/palette.rs` token，新页面优先复用组件，不重复拼写控件样式。
- `src/logging.rs`、`src/crash_guard.rs`：日志、轮转、panic 钩子、看守进程 `--crash-guard`
- `src/assets.rs`、`src/icons/`、`src/ui/file_icons.rs`、`assets/app-icon.*`、`build.rs`：内嵌图标资源（工具栏 Tabler/Bootstrap 双色图标；远程文件与分类文件夹 Material Icon Theme 按颜色拆层还原多色；普通文件夹使用 Microsoft Fluent Emoji 传统黄色打开文件夹双层图标）
- `themes/rfm-light.json`：RFM Light 主题与设计 token

## 线程与通信
- **UI 线程**（GPUI 主线程）：渲染、输入、状态折叠；不阻塞网络 I/O，不直接调用 russh/tokio API。
- **后台 `rfm-ssh` 线程**（单 tokio 运行时）：每标签一个 `SshService` worker + 一个 `FsService` worker + 一个 `TransferService` worker；`sftp`/`transfer` 不新建线程或运行时。
- **命令/事件**：UI → 后台为非阻塞 `Command`，后台 → UI 为 `Event`；UI 每 25 ms 遍历所有标签 `try_recv_event` 并折叠状态。请求带 `request_id`，UI 丢弃过期结果；主机指纹/冲突等用户决策用同一 id 回复；后台标签事件不抢焦点。
- **传输通道**：每个标签的 `TransferService` 通过 `SshService::open_transfer_sftp` 在已认证连接上额外打开一条 SFTP 通道，包装为 `RawSftpSession`，与控制浏览的会话隔离；断线随连接关闭，重连后按 `.rfmpart` 续传。
- **搜索**：顶栏常驻 240 px 搜索框（placeholder「搜索当前目录」，右侧内嵌「包含子文件夹」切换按钮，不持久化）。默认仅在当前目录本地不区分大小写过滤并高亮文件名命中；开启「包含子文件夹」后输入变化先更新过滤文本，250 ms 防抖后以当前关键词发起 `FsCommand::StartSearch { request_id, root, show_hidden, query }`。后台扫描期间以 `FsEvent::SearchSnapshot { request_id, hits: Arc<[SearchHit]>, matched, scanned, truncated }` 回传排序后的 top-K 快照（最多 `SEARCH_SNAPSHOT_MAX_HITS=2000` 条）、累计匹配总数与已扫描条目数，最多每 100 ms 一次且仅在变化时发送（`hits` 未变复用同一 `Arc`），扫描结束前强制发送最终快照再发 `SearchFinished { request_id, matched, scanned, truncated }`（或 `SearchFailed`）；UI 只替换快照并裁剪选择，不保存全量索引、不逐批排序。递归引擎优先在活动连接上通过 SSH `exec` 运行只读 GNU `find`：命令以 `printf '\036';` 确认字节开头，查询词 trim 后转义 `\ * ? [ ]` 为字面 glob、包成 `*...*` 并经单引号 shell 转义传给 `-iname` 做服务端初筛（查询词作为单个参数下发），每个访问到的非隐藏条目输出一条 NUL 结尾记录：命中条目为 `-printf '%y\t%s\t%T@\t%m\t%P\0'`，未命中条目为两字节 `S\0` 进度标记（隐藏的 `-prune` 目录不输出）；命中记录解析后再用统一 Unicode 小写子串做最终确认，`S` 或未命中的完整记录计入 `scanned`；首次递归搜索用 `find --version` 探测 GNU findutils（每会话缓存于 `FsService`），exec 被拒绝/超时/非 GNU/确认前流异常时自动回退 SFTP BFS，确认后 exit 0/1 正常完成，其他退出/信号/中断/固定流安全上限置 `truncated`。SFTP 回退在 worker 内按同一谓词过滤（目录名不匹配仍下钻），仅保留深度 12 / 目录 1000 作为截断来源；两个引擎均由后台 `SearchCollector` 统计全部匹配 `matched` 并维护 top-K（相对目录分组、文件夹优先、Windows 自然名序）。已完成且无错误、快照即全部匹配时，新关键词扩展旧关键词（小写前缀）直接本地过滤快照，不重发请求；其他输入变化取消旧任务、清空快照并在防抖后重扫。切换目录、刷新、清空关键词、关闭范围或断连时取消扫描并清空状态；`Ctrl+F` 聚焦并全选，`Esc` 先清空关键词、空关键词再退回列表，`Enter` 无选中时选中首个结果；递归结果视图使用独立四列表头与行（名称、位置、修改时间、大小；位置列显示相对目录，根为「当前目录」），按相对目录分组排序；双击条目（文件或文件夹）进入「位置」列对应的父目录，并通过 `pending_select` 选中、滚动显示并高亮该条目（同目录刷新也会同时清除浏览器 `filter` 与搜索状态，退出递归视图）；重命名/新建在递归结果视图禁用；扫描状态只在底部状态栏居中显示为胶囊（`PRIMARY_SOFT` 底、`PRIMARY_BORDER` 边框、`PRIMARY` 半粗文字，扫描中带旋转指示，完成后显示搜索图标；错误用 WARNING 配色），文案为实时进度「匹配 N 个 （显示前 M 个） 已扫描 S 个项目」（仅 `matched > visible.len()` 时带显示上限），列表上方不再重复显示扫描进度条；无结果扫描占位仅保留 spinner 与关键词提示，空状态底部不重复计数，截断警告条保留在结果列表上方。
- **剪贴板上传**：`Ctrl+V`/工具栏/右键菜单读取 Windows 剪贴板 `CF_HDROP`（GPUI `ClipboardEntry::ExternalPaths`）中的本地文件与文件夹，经确认弹窗后复用 `TransferService::enqueue_uploads` 上传到当前或指定远程目录。
- **短阻塞任务**：私钥解密用 `spawn_blocking`；`rfd` 对话框在独立后台线程执行，结果经 channel 回到发起标签。

## 数据与配置
- 配置目录 `%APPDATA%\RemoteFileManager\`：`profiles.json`、`settings.json`、`known_hosts`；原子写、`version` 字段，损坏文件备份为 `.bak`/时间戳。启动只读预检，损坏文件经用户确认后才备份重建。debug 构建默认改用 `RemoteFileManager-dev`（配置、日志、keyring 服务、更新临时目录均隔离），release 构建保持 `RemoteFileManager`；`--data-dir` / `RFM_DATA_DIR` 覆盖全部路径。
- 凭据存入 Windows 凭据管理器，服务名 `RemoteFileManager`（密码与私钥口令）；`--memory-credentials` 使用内存实现。
- 日志 `%LOCALAPPDATA%\RemoteFileManager\logs\app.log`：2 MiB × 3 份轮转；panic 写入 `[ERROR] [panic]` 与 `crash.json` 后以退出码 101 退出，由 `--crash-guard <pid>` 看守进程显示错误页。
- `settings.json` 持久化：隐藏文件、排序、列宽、上次下载目录、底部抽屉高度与页签（开合不持久化）、窗口几何与 `remember_window_geometry`、`last_profile_id`、更新后显示新功能（`show_whats_new`）、字体族（`ui_font_family`/`mono_font_family`，未安装时静默回退默认）、远程快捷访问（`pinned_paths`）、打开的标签页与激活标签（`remember_tabs` 默认开，关闭时清空 `tabs`；远程标签含上次目录与导航历史，不保存凭据）、界面字体档位（`font_level`，5 档「小/中/大/超大/最大」，默认 2 档即「中」；`ui/font_scale.rs` 将文字与行高统一按比例缩放并同步主题基础字号）、远程列表权限列显示开关（`show_permission_column`）与权限格式（`permission_format`: `rwx`/`numeric`，数字显示四位八进制如 `0755`）。

## 日志
- 应用日志为原始事件行 `event=... key=value`；`AppLog::record` 同时写文件与 500 条内存缓冲（供界面日志页），`log` 仅写文件；错误只记 `kind/stage`，不记中文用户文案与凭据；`log` crate 桥接仅将 `russh`/`russh_sftp` 原始日志写入文件；`RFM_LOG=debug` 同时开启应用与第三方 DEBUG。
- 远程命令日志：`SshService` 在 `Command::OpenExec` 实际存在活动连接时记录 `INFO` module `exec`、`event=exec_command command=...`（`raw_event` 引号/反斜杠转义、单行；含 `find --version` 探测与递归搜索 `find`，未连接不记录），打开失败记录 `WARN` module `exec`、`event=exec_failed kind=...`；日志台「筛选日志」模块分类为 全部 / 连接(`connect`/`ssh`/`hostkey`) / 文件(`fs`) / 传输(`transfer`) / 命令(`exec`) / 应用(其余)。

## CLI
`--data-dir <DIR>`、`--memory-credentials`、`--automation-scenario <NAME>`、`--exit-after-ms <MS>`、`--version`、`--help`；内部看守模式 `--crash-guard <pid>`。

## 构建与验证
```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-exe.ps1 -Exe target/release/RFM.exe
cargo audit --no-fetch
```
- 发布产物为单个 `target/release/RFM.exe`；可执行文件使用 Windows GUI 子系统（不打开控制台窗口），`--version` / `--help` 等 CLI 输出在有父控制台或重定向时可用；`scripts/check-exe.ps1` 要求 PE subsystem 为 GUI、非系统 DLL 导入为 0、同目录 DLL 为 0。
- 发布打包：`scripts/package-release.ps1` 生成 `dist/RFM.exe`（绿色版）与 `dist/RFM-Setup.exe`（`installer/RFM.iss`，Inno Setup，仅 Windows x64）；文件名固定以便 README 使用 `/releases/latest/download/` 链接跟随最新版本；版本号唯一来源为 `Cargo.toml`，`RFM.iss` 必须由打包脚本传入 `AppVersion`。
- 版本发布：`release-plz.toml` 使用 `git_only = true`（不发布 crates.io，按 git tag 推导版本）与 `release_always = false`；推送到 `main` 后 `.github/workflows/release-plz.yml` 自动创建/更新 release PR（更新 `Cargo.toml`、`Cargo.lock`、`CHANGELOG.md`），合并该 PR 后由 release-plz 创建 `vX.Y.Z` tag 与 draft GitHub Release，同 workflow 的 Windows job 跑 fmt/clippy/模块测试/E2E/check-exe、打包并生成 `dist/latest.json`（版本、更新说明、两个产物的 size/SHA-256），上传 `RFM.exe`、`RFM-Setup.exe`、`latest.json` 后发布。token 优先 `RFM_RELEASE_PLZ_TOKEN`（PAT，兼容 `RELEASE_PLZ_TOKEN`），否则回退 `GITHUB_TOKEN`（需仓库允许 Actions 创建 PR）。
- 应用内更新：设置页「关于与更新」检查 `https://github.com/Yuuine/RFM/releases/latest/download/latest.json`；安装版下载 `RFM-Setup.exe` 到 `%TEMP%\RemoteFileManager\updates\<version>`、校验大小/SHA-256，用户确认（有未结束传输时二次确认）后通过 `ShellExecuteExW("runas")` 以 `/SILENT /CLOSEAPPLICATIONS /NORESTART` 启动安装器并退出，安装器完成后以原用户重启 RFM；绿色版仅打开 Releases 页面。安装前把 manifest 的更新说明缓存到 `settings.json` 的 `pending_whats_new`；新版本首次启动在 `show_whats_new` 开启且更新说明非空时打开「新功能」标签页一次（空说明或手动更新无缓存不自动打开；`last_shown_version` 记录已展示版本；也可在「关于与更新」点击「此版本新功能」手动打开，空说明显示紧凑空状态与完整日志入口）。
- 界面与图标设计以 Penpot 设计稿为准，仓库不维护设计文档与导出图。
