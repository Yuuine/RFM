<h1 align="center">Remote File Manager</h1>

---

<p align="center">
  <img src="assets/app-icon.svg" width="160" height="160" alt="RFM application icon">
</p>

<p align="center">
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-2ea44f?style=flat-square" alt="License"></a>
  <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-1.100.1-dea584?style=flat-square&amp;logo=rust&amp;logoColor=white" alt="Rust"></a>
  <img src="https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078d4?style=flat-square&amp;logo=windows11&amp;logoColor=white" alt="Platform">
  <a href="https://github.com/Yuuine/RFM/releases/latest"><img src="https://img.shields.io/github/v/release/Yuuine/RFM?style=flat-square&amp;label=version" alt="Version"></a>
</p>

<p align="center">
  RFM is a lightweight SSH/SFTP client for Windows. Browse, manage and transfer files on Linux servers in a familiar File Explorer interface.
</p>

<p align="center"><a href="README.md">简体中文</a> | English</p>

<p align="center"><a href="#download">Download</a> · <a href="#features">Features</a> · <a href="CHANGELOG.md">Changelog</a></p>

---

## Screenshot

<p align="center">
  <img src="assets/screenshots/main-window.png" width="900" alt="RFM showing a remote directory, transfer progress and file details">
</p>

<p align="center">Native Windows client · Sample data</p>

## Features

- **Multiple connections** — Keep servers in separate tabs and pin frequently used folders to the sidebar.
- **File search** — Filter the current folder or search its subfolders. Results show each file’s location so you can distinguish files with the same name.
- **Transfers** — Upload and download files or entire folders. Track progress in the queue, retry failed transfers and resume interrupted transfers after reconnecting.
- **Remote shell** — Open a terminal in the current remote directory over the tab’s existing SSH connection.
- **Update notifications** — RFM checks for updates automatically. You can download an update, ask for a reminder tomorrow or skip that version.

The [interactive playground](playground/README.md) lets you try file management and transfers locally with sample data. No SSH server is required.

---

## Download

<table align="center">
  <thead>
    <tr>
      <th align="center">Latest version</th>
      <th align="center">Portable (exe)</th>
      <th align="center">Installer (Inno Setup)</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td align="center"><a href="https://github.com/Yuuine/RFM/releases/latest"><img src="https://img.shields.io/github/v/release/Yuuine/RFM?style=flat-square&amp;label=latest" alt="Latest version"></a></td>
      <td align="center"><a href="https://github.com/Yuuine/RFM/releases/latest/download/RFM.exe"><img src="https://img.shields.io/badge/Download-RFM.exe-2ea44f?style=flat-square" alt="Download RFM.exe"></a></td>
      <td align="center"><a href="https://github.com/Yuuine/RFM/releases/latest/download/RFM-Setup.exe"><img src="https://img.shields.io/badge/Download-RFM--Setup.exe-0078d4?style=flat-square" alt="Download RFM-Setup.exe"></a></td>
    </tr>
  </tbody>
</table>

RFM runs on x64 PCs with Windows 10 (version 1903 or later) or Windows 11.

- **Portable** runs as a single executable. Replace it manually to update.
- **Installer** adds a Start menu shortcut and supports in-app updates.

The features above describe the current source tree. See the [latest release notes](https://github.com/Yuuine/RFM/releases/latest) for what’s in the download.

## Project documentation

[Architecture](docs/architecture.md) · [Maintenance guide](docs/maintenance.md) · [Icon guide](src/icons/README.md)

---

## Acknowledgements

| Name | Contribution |
|---|---|
| [OpenIDEA](https://github.com/l0ng-ai/openidea) | AI-assisted development and IDE code diagnostics |
| [DeepSeek](https://www.deepseek.com/) | AI-assisted coding support |

## License

Licensed under **MIT OR Apache-2.0**, at your option:

- [MIT License](LICENSE-MIT)
- [Apache License 2.0](LICENSE-APACHE)

## Disclaimer & Notes

> Please read the following before using this software. By using RFM you acknowledge and agree to these terms.

- **Authorized use**: RFM is intended only for managing remote hosts and files you are authorized to access. Do not use it for unauthorized access or operations; you are responsible for any legal consequences of your use.
- **Operational risk**: Remote delete, overwrite, rename, and create operations may be irreversible; transfers may fail or be interrupted due to network, server, or software issues. Back up important data and test in a non-production environment first.
- **Credentials and host keys**: Passwords and key passphrases are stored in Windows Credential Manager (in-memory credentials may be used in automated tests). On first connection you must confirm the host key; a changed host key is rejected by default. Verify fingerprints yourself and keep your passwords, private keys, and system account secure.
- **No warranty**: This software is provided "AS IS", without warranty of any kind, express or implied, including but not limited to merchantability, fitness for a particular purpose, and non-infringement. The authors are not liable for any direct, indirect, incidental, or consequential loss (including data loss, service interruption, or information disclosure) arising from the use of or inability to use this software.
- **Third-party environments**: RFM connects to SSH/SFTP servers you specify; server availability, data integrity, and network conditions are the responsibility of you and the corresponding service provider.

RFM is licensed under MIT OR Apache-2.0; the license does not replace these risk notices or provide any usage warranty.
