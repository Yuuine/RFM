<h1 align="center">Remote File Manager</h1>

---

<p align="center">
  <img src="assets/app-icon.svg" width="160" height="160" alt="RFM 应用图标">
</p>

<p align="center">
  <a href="#许可证"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-2ea44f?style=flat-square" alt="License"></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-1.100.1-dea584?style=flat-square&amp;logo=rust&amp;logoColor=white" alt="Rust"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078d4?style=flat-square&amp;logo=windows11&amp;logoColor=white" alt="Platform">
  <a href="https://github.com/Yuuine/RFM/releases/latest"><img src="https://img.shields.io/github/v/release/Yuuine/RFM?style=flat-square&amp;label=version" alt="Version"></a>
</p>

<p align="center">
  RFM 是一款轻量的 Windows SSH/SFTP 客户端。你可以像使用文件资源管理器一样浏览、管理和传输 Linux 服务器上的文件。
</p>

<p align="center">简体中文 | <a href="README.en.md">English</a></p>

<p align="center"><a href="#下载">下载</a> · <a href="#主要功能">主要功能</a> · <a href="CHANGELOG.md">更新日志</a></p>

---

## 应用截图

<p align="center">
  <img src="assets/screenshots/main-window.png" width="900" alt="RFM 主界面，展示远程目录、传输进度和文件详情">
</p>

<p align="center">Windows 原生客户端 · 示例数据</p>

## 主要功能

- **多标签连接**　在同一窗口切换多台服务器，将常用目录固定到侧栏。
- **文件搜索**　可以筛选当前目录，也可以搜索所有子目录。搜索结果会列出文件所在位置，方便区分同名文件。
- **文件传输**　支持批量上传和下载文件与文件夹。队列中可查看进度、重试失败任务，断线重连后可续传。
- **远程控制台**　在当前远程目录打开终端，复用已有的 SSH 连接。
- **更新提醒**　自动检查新版本。你可以立即下载、选择明天提醒，或跳过该版本。

[交互原型](playground/README.md)使用本地示例数据，无需连接服务器即可体验文件管理和传输流程。

---

## 下载

<table align="center">
  <thead>
    <tr>
      <th align="center">最新版本</th>
      <th align="center">绿色版（便携 exe）</th>
      <th align="center">安装版（Inno Setup）</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td align="center"><a href="https://github.com/Yuuine/RFM/releases/latest"><img src="https://img.shields.io/github/v/release/Yuuine/RFM?style=flat-square&amp;label=latest" alt="最新版本"></a></td>
      <td align="center"><a href="https://github.com/Yuuine/RFM/releases/latest/download/RFM.exe"><img src="https://img.shields.io/badge/Download-RFM.exe-2ea44f?style=flat-square" alt="下载 RFM.exe"></a></td>
      <td align="center"><a href="https://github.com/Yuuine/RFM/releases/latest/download/RFM-Setup.exe"><img src="https://img.shields.io/badge/Download-RFM--Setup.exe-0078d4?style=flat-square" alt="下载 RFM-Setup.exe"></a></td>
    </tr>
  </tbody>
</table>

支持 Windows 10（1903 及以上版本）和 Windows 11，均为 x64 架构。

- **绿色版**　单个可执行文件，免安装，更新时手动替换。
- **安装版**　提供开始菜单快捷方式，支持在应用内下载并安装更新。

本页介绍当前源码中的功能。已发布版本的功能见[最新发布说明](https://github.com/Yuuine/RFM/releases/latest)。

## 项目文档

[架构说明](docs/architecture.md) · [维护指南](docs/maintenance.md) · [图标规范](src/icons/README.md)

---

## 致谢

| 名称 | 说明 |
|---|---|
| [OpenIDEA](https://github.com/l0ng-ai/openidea) | 提供 AI 辅助开发与 IDE 代码诊断支持 |
| [DeepSeek](https://www.deepseek.com/) | 提供 AI 辅助编码支持 |

## 许可证

以 **MIT OR Apache-2.0** 双许可开源，可任选其一：

- [MIT License](LICENSE-MIT)
- [Apache License 2.0](LICENSE-APACHE)

## 免责声明与注意事项

> 使用本软件前请仔细阅读以下内容，开始使用即视为你已理解并同意。

- **合法使用**：RFM 仅用于管理你拥有合法访问权限的远程主机与文件。请勿用于任何未经授权的访问或操作；因使用本软件产生的法律责任由使用者自行承担。
- **操作风险**：远程删除、覆盖、重命名、新建等操作可能不可撤销；文件传输可能因网络、服务器或软件原因失败或中断。请自行备份重要数据，并在正式环境使用前先在测试环境验证。
- **凭据与主机指纹**：密码和私钥口令保存在本机 Windows 凭据管理器（自动化测试时可使用内存凭据）；首次连接需要确认主机指纹，指纹变更默认拒绝连接，请自行核对指纹。请妥善保管密码、私钥和系统账户安全。
- **无担保**：本软件按“现状”提供，不附带任何明示或暗示的担保，包括但不限于适销性、特定用途适用性和不侵权担保。作者不对因使用或无法使用本软件造成的任何直接、间接、附带或后果性损失（包括数据丢失、业务中断、信息泄露等）承担责任。
- **第三方环境**：本软件需要连接你指定的 SSH/SFTP 服务器，服务器的可用性、数据完整性及网络环境由你与相应服务提供方负责。

本项目代码以 MIT OR Apache-2.0 许可证开源；该许可证不替代上述风险提示，也不构成任何使用担保。
