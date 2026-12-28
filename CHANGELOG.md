# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.3](https://github.com/Yuuine/RFM/compare/v0.1.2...v0.1.3) - 2026-12-28

### Added

- 设置 → 外观：新增界面字体、等宽字体选择，支持实时预览与重启后恢复
- 设置 → 常规：新增权限列显示/隐藏、权限格式 `rwx` / 数字切换、记住打开的标签页
- 远程文件右键新增固定到左侧「快捷访问」，支持取消固定与快捷导航
- 标签页恢复：恢复标签顺序、激活标签、设置分类、远程目录与前进/后退历史；未激活的远程标签保持待连接
- 开发版默认使用独立的 `RemoteFileManager-dev` 配置、日志与凭据，避免与安装版冲突

### Changed

- 文件夹使用传统黄色打开文件夹图标，分类文件夹保留对应图标；文件图标升级为 Material Icon Theme
- 文件列表类型列、多选间距与侧栏布局优化
- 快捷键按 Explorer 习惯统一，补齐复制远程路径、上传文件夹及导航 tooltip
- 字体大小支持 5 档（小 / 中 / 大 / 超大 / 最大）
- 更新说明页面布局、Markdown 渲染与空状态优化
- 统一内部 UI 组件库，设置卡片、滑块、徽章、弹窗样式

### Fixed

- 修复输入框在部分窗口高度下下划线被裁剪不显示的问题
- 空更新说明不再自动弹出
- 移除右键菜单中重复的「下载到『下载』文件夹」入口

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
