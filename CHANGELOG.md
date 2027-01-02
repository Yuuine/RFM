# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.5](https://github.com/Yuuine/RFM/compare/v0.1.4...v0.1.5) - 2027-01-02

### 新增

- 在路径栏输入 `cmd` 或 `powershell` 后按回车，或点击「控制台」，即可复用当前标签页的 SSH 连接，在当前远程目录打开终端。仍有控制台运行时，断开连接、关闭标签页、退出或安装更新前会提示确认。
- 点击工具栏「详细信息」，可查看所选文件或文件夹的路径和修改时间。文件还会显示大小，开启「显示权限列」后可查看权限。拖动详情栏左缘可调整宽度，双击可恢复默认宽度。所有标签页共享宽度，重启后保留。
- 在「视图」中可切换紧凑、标准和宽松三档列表密度。
- 默认每天自动检查更新。发现新版本时可选择「明天提醒」，或打开详情查看更新说明、跳过该版本。按 `Ctrl+,` 打开设置，可在「关于与更新」中调整自动检查或手动检查。
- 仓库新增 `playground/` 交互原型，可在浏览器中使用示例数据体验文件管理操作，无需连接远程服务器。

### 变更

- 重新设计标签栏、导航、工具栏和文件列表，统一图标与选中样式。侧栏显示连接和传输状态，底栏可打开传输与日志面板。
- 减少窗口移动和缩放期间的重复计算，停止调整后再保存窗口位置与尺寸。
- 根据 RustSec 公告更新锁文件中的 `zbus`、`zgvariant` 及相关依赖。

### 修复

- 修复更新检查或下载意外中断后可能一直显示进行中的问题。
- 修复关闭弹窗或切换设置分区后键盘焦点可能丢失的问题。

### English

**Added**

- Enter `cmd` or `powershell` in the path bar and press Enter, or select Console to open a terminal in the current remote directory over the active SSH connection. RFM asks for confirmation before disconnecting, closing the tab, quitting, or installing an update while a console is running.
- Select Details on the toolbar to see the path and modification time of a file or folder. The pane also shows file sizes and, when the permissions column is enabled, permissions. Drag the left edge to resize the pane or double-click to reset its width. The width is shared across tabs and saved between sessions.
- Choose Compact, Standard, or Comfortable list density from the View menu.
- RFM checks for updates daily by default. Ask for a reminder tomorrow, or open the update details to read the release notes or skip that version. Press `Ctrl+,` to open Settings and go to About & Updates to manage automatic checks or check manually.
- Try file management in the browser with sample data using the new `playground/` project in the repository. No remote server is needed.

**Changed**

- Redesigned the tabs, navigation, toolbar, and file list with consistent icons and selection styles. The sidebar shows connection and transfer status. Open transfers and logs from the status bar.
- Reduced repeated work while moving or resizing the window. RFM saves the window position and size once the adjustment ends.
- Updated `zbus`, `zgvariant`, and related dependencies in the lockfile in response to RustSec advisories.

**Fixed**

- Interrupted update checks and downloads no longer leave the progress indicator running indefinitely.
- Fixed keyboard focus loss after dismissing dialogs or switching settings sections.

## [0.1.4](https://github.com/Yuuine/RFM/compare/v0.1.3...v0.1.4) - 2026-12-30

### 新增

- 支持从 Windows 剪贴板粘贴本地文件与文件夹上传（`Ctrl+V`、工具栏与右键菜单），上传前确认文件列表与目标远程目录
- 顶栏常驻搜索框：支持当前目录过滤与文件名命中高亮，并可开启「包含子文件夹」递归搜索
- 递归搜索优先使用远程 GNU `find` 服务端初筛并流式返回排序后的结果快照，失败时回退 SFTP 遍历；结果四列展示名称、位置、修改时间与大小，双击可定位并高亮对应项目
- 底部状态栏居中显示实时搜索进度胶囊（匹配数与已扫描数）
- 日志台新增「命令」模块，记录在远程服务器执行的命令
- 快捷访问支持拖动调整固定项顺序，并按配置独立保存
- 桌面、下载、文档、图片、视频、音乐等特殊目录使用独立图标
- 路径过长时左侧省略，并可通过「…」下拉查看与跳转被省略的路径

### 变更

- 调整顶栏与工具栏布局：连接状态胶囊移至路径栏左侧，路径栏与下方主内容区左对齐，导航按钮组移至「显示隐藏文件」右侧；路径输入框失焦后恢复当前路径
- 连接胶囊中的「新建连接」改为打开首页连接列表标签页，不再直接弹出连接对话框
- 快捷访问固定项复用文件区图标；省略路径下拉沿用目录图标并显示完整路径提示
- 文件与搜索结果选中行改为蓝色底加 1 px 黑色细边框；未选中标签页增加浅色底与边框以区别于背景
- 优化标签页与快捷访问拖动排序：越过槽位中线才交换、每帧最多一次、拖动期间仅更新内存顺序，松手后一次保存
- 设置页与传输/日志抽屉统一使用共享分段开关，选中滑块带弹性滑动过渡
- 状态栏项目数量改为只统计当前可见项（关闭「显示隐藏文件」时排除隐藏项），搜索命中统计的「共 N 项」同步调整
- 统一加载与扫描指示为旋转圆环样式

### 修复

- 修复路径较深时面包屑溢出顶栏的问题
- 修复日志抽屉打开后滚轮滚动仍穿透到底层文件列表的问题
- 修复标签页与快捷访问拖动重排卡顿、顺序错乱及松手后未正确保存的问题
- 修复选中行细边框右侧被覆盖式滚动条遮挡、未闭合的问题

### English

**Added**

- Paste local files and folders from the Windows clipboard to upload via `Ctrl+V`, the toolbar, or the context menu, with a confirmation dialog listing files and the target remote folder
- Persistent search box in the top bar with current-folder filtering, filename match highlighting, and an optional "Include subfolders" recursive mode
- Recursive search prefers server-side GNU `find` screening with streamed, sorted result snapshots and falls back to SFTP traversal; results show four columns (name, location, modified time, size) with double-click navigation and highlighting
- Centered live search progress pill in the bottom status bar (matched and scanned counts)
- New "Commands" module in the log console recording commands executed on remote servers
- Drag to reorder pinned items in Quick Access, persisted per profile
- Dedicated icons for special folders such as Desktop, Downloads, Documents, Pictures, Videos, and Music
- Omitted leading breadcrumb segments can be opened from the `…` dropdown to view and jump to truncated paths

**Changed**

- Reorganize the top bar and toolbar: move the connection pill to the left of the path bar, align the path bar with the main content area, move the navigation buttons beside the hidden-files toggle, and restore the current path when the path input loses focus
- "New Connection" in the connection pill now opens the Home connection list in a tab instead of opening the connection dialog directly
- Reuse file-area icons for pinned Quick Access items and directory icons with full-path tooltips in the breadcrumb overflow menu
- Selected file and search rows now use a blue fill with a 1 px black border; inactive tabs get a light background and border to stand out
- Improve tab and Quick Access drag reordering: swap only after crossing a slot midpoint, at most once per frame, keep order in memory during the drag, and persist once on release
- Use the shared segmented control with a spring-animated selection pill in Settings and the Transfer/Log drawer
- Count only visible items in the status bar (excluding hidden files when hidden files are off), and keep the search match total in sync
- Unify loading and scanning indicators with the ring spinner style

**Fixed**

- Fix breadcrumb overflow in the top bar on deep paths
- Fix mouse wheel scrolling in the open log drawer bleeding through to the file list underneath
- Fix lag, misordering, and missing persistence when drag-reordering tabs or Quick Access items
- Fix the selected-row border being obscured on the right by the overlay scrollbar

## [0.1.3](https://github.com/Yuuine/RFM/compare/v0.1.2...v0.1.3) - 2026-12-28

### 新增

- 设置 → 外观：新增界面字体、等宽字体选择，支持实时预览与重启后恢复
- 设置 → 常规：新增权限列显示/隐藏、权限格式 `rwx` / 数字切换、记住打开的标签页
- 远程文件右键新增固定到左侧「快捷访问」，支持取消固定与快捷导航
- 标签页恢复：恢复标签顺序、激活标签、设置分类、远程目录与前进/后退历史；未激活的远程标签保持待连接
- 开发版默认使用独立的 `RemoteFileManager-dev` 配置、日志与凭据，避免与安装版冲突

### 变更

- 文件夹使用传统黄色打开文件夹图标，分类文件夹保留对应图标；文件图标升级为 Material Icon Theme
- 文件列表类型列、多选间距与侧栏布局优化
- 快捷键按 Explorer 习惯统一，补齐复制远程路径、上传文件夹及导航 tooltip
- 字体大小支持 5 档（小 / 中 / 大 / 超大 / 最大）
- 更新说明页面布局、Markdown 渲染与空状态优化
- 统一内部 UI 组件库，设置卡片、滑块、徽章、弹窗样式

### 修复

- 修复输入框在部分窗口高度下下划线被裁剪不显示的问题
- 空更新说明不再自动弹出
- 移除右键菜单中重复的「下载到『下载』文件夹」入口

### English

**Added**

- Settings → Appearance: add UI and monospace font pickers with live preview and persistence across restarts
- Settings → General: add permission column visibility, rwx/numeric format switch, and remember open tabs
- Pin remote folders to sidebar Quick Access from the context menu, with unpin and quick navigation
- Restore tab order, active tab, settings section, remote directories, and back/forward history; inactive remote tabs stay disconnected until selected
- Isolate debug builds in RemoteFileManager-dev for config, logs, and credentials to avoid conflicts with the installed app

**Changed**

- Use the classic yellow open-folder icon for generic folders while keeping category folder icons; upgrade file icons to Material Icon Theme
- Improve file-list type labels, multi-select spacing, and sidebar layout
- Align shortcuts with Explorer conventions and add copy path/upload folder shortcuts plus navigation tooltips
- Add five UI font size levels (Small / Medium / Large / Extra Large / Largest)
- Refine the What's New page layout, Markdown rendering, and empty state
- Introduce a shared internal UI component library for cards, segmented controls, badges, and modals

**Fixed**

- Fix underscores being clipped in input fields at certain window heights
- Do not auto-open What's New when release notes are empty
- Remove the duplicate "Download to Downloads folder" context-menu item

## [0.1.2](https://github.com/Yuuine/RFM/compare/v0.1.1...v0.1.2) - 2026-12-28

### Added

- 新增新功能页面并完善关于与更新
- 新增应用内更新与发布清单

### Fixed

- *(ci)* 修正 release-plz 使用的 token secret
- 修复文件列表排序与 README 徽章链接

### Other

- 忽略 Linux-only zbus 审计公告
- 接入 release-plz 自动版本与发布流程
