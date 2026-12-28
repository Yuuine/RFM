# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.3](https://github.com/Yuuine/RFM/compare/v0.1.2...v0.1.3) - 2026-12-28

### 新增 / Added

- 设置 → 外观：新增界面字体、等宽字体选择，支持实时预览与重启后恢复
  - Settings → Appearance: add UI and monospace font pickers with live preview and persistence across restarts
- 设置 → 常规：新增权限列显示/隐藏、权限格式 `rwx` / 数字切换、记住打开的标签页
  - Settings → General: add permission column visibility, rwx/numeric format switch, and remember open tabs
- 远程文件右键新增固定到左侧「快捷访问」，支持取消固定与快捷导航
  - Pin remote folders to sidebar Quick Access from the context menu, with unpin and quick navigation
- 标签页恢复：恢复标签顺序、激活标签、设置分类、远程目录与前进/后退历史；未激活的远程标签保持待连接
  - Restore tab order, active tab, settings section, remote directories, and back/forward history; inactive remote tabs stay disconnected until selected
- 开发版默认使用独立的 `RemoteFileManager-dev` 配置、日志与凭据，避免与安装版冲突
  - Isolate debug builds in RemoteFileManager-dev for config, logs, and credentials to avoid conflicts with the installed app

### 变更 / Changed

- 文件夹使用传统黄色打开文件夹图标，分类文件夹保留对应图标；文件图标升级为 Material Icon Theme
  - Use the classic yellow open-folder icon for generic folders while keeping category folder icons; upgrade file icons to Material Icon Theme
- 文件列表类型列、多选间距与侧栏布局优化
  - Improve file-list type labels, multi-select spacing, and sidebar layout
- 快捷键按 Explorer 习惯统一，补齐复制远程路径、上传文件夹及导航 tooltip
  - Align shortcuts with Explorer conventions and add copy path/upload folder shortcuts plus navigation tooltips
- 字体大小支持 5 档（小 / 中 / 大 / 超大 / 最大）
  - Add five UI font size levels (Small / Medium / Large / Extra Large / Largest)
- 更新说明页面布局、Markdown 渲染与空状态优化
  - Refine the What's New page layout, Markdown rendering, and empty state
- 统一内部 UI 组件库，设置卡片、滑块、徽章、弹窗样式
  - Introduce a shared internal UI component library for cards, segmented controls, badges, and modals

### 修复 / Fixed

- 修复输入框在部分窗口高度下下划线被裁剪不显示的问题
  - Fix underscores being clipped in input fields at certain window heights
- 空更新说明不再自动弹出
  - Do not auto-open What's New when release notes are empty
- 移除右键菜单中重复的「下载到『下载』文件夹」入口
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
