# RFM

[简体中文](README.md) | English

**RFM** (Remote File Manager) is a lightweight Windows remote file manager: connect to remote Linux over SSH/SFTP and browse, manage, and transfer files in a single-pane, Explorer-style window (remote file management first, file transfer second).

- **Lightweight**: native Windows app (Rust + GPUI + GPUI Kit) with no Electron / WebView / .NET runtime; a single ~25 MiB `RFM.exe`, no installer required
- **Low latency**: GPU-native rendering; control and transfer sessions are separated so browsing stays responsive during transfers
- **Reliable**: KeepAlive, automatic reconnect that restores the current directory, retry with resume (`.rfmpart`) for transfers

> Current version **0.1.0** (early development). The P0 connection loop, remote browsing, and remote file operations are complete; transfers, reconnect, and stability features are being implemented milestone by milestone.

## Preview

| Home | Remote view (design) |
|---|---|
| ![Home](docs/design/01-home.png) | ![Remote view](docs/design/02-remote-view.png) |

See [`docs/design/`](docs/design/) for all 17 design boards (connection dialog, host key prompts, conflict, delete confirmation, reconnecting, transfer panel, toasts, context menus, crash fallback page, etc.).

## Status

**Implemented (connections, remote browsing, and file operations)**

- Single-window tabs: a persistent title/tab bar; each tab owns an independent SSH/SFTP session, directory view and navigation state; `+` / `Ctrl+T` opens a new tab (when the current tab is connected, it reconnects to the same service and opens that user's home directory; otherwise it opens a Home tab), `Ctrl+W` closes, `Ctrl+Tab` cycles, `Ctrl+1…9` jumps directly, middle-click closes; up to 12 tabs; "New connection…" from a remote tab's connection pill opens in a new tab without replacing the current session; background tabs keep loading and report failures/disconnects, and a background host-key prompt appears when switching to that tab
- Home connection list: connect, edit, duplicate profile, delete; empty state; context menu
- New/edit connection dialog: inline validation, password / private key toggle, remember credentials, native key-file picker
- Authentication: password, and RSA / ECDSA / Ed25519 private keys (with optional passphrase)
- Credentials stored in Windows Credential Manager; profiles stored in `%APPDATA%\RemoteFileManager\profiles.json`
- Host key first-use confirmation (TOFU, no credentials sent before confirmation) and change warning (disconnect by default; updating requires a second confirmation)
- Home "Connect" rule: passphrase-less keys connect directly; passphrase required/wrong falls back to a prefilled dialog
- Remote browsing: directory list (name / size / modified / permissions / type, folders first, symlink targets), virtual scrolling, draggable remembered column widths; back/forward/up/refresh, breadcrumbs, Ctrl+L / Alt+D path jump (validated before switching)
- Global bottom status bar (reflecting the active tab; gray dot + "未连接" while disconnected) and an upward log console showing this session's raw event lines (`event=... key=value` for connection, host-key and file-operation events) with levels (ERROR/WARN/INFO/DEBUG); raw library logs go to `app.log` only, and `RFM_LOG=debug` enables debug detail; opens from the bottom and pushes the status bar up to merge it into the console header (clear and log toggle in one row); supports open/close, drag-to-resize height, clear and scrolling, and clearing never touches `app.log`
- Filter as you type, column-header sorting, hidden-files toggle, multi-select (click / Ctrl / Shift / Ctrl+A), selection count and size in the status bar; preferences stored in `settings.json`
- Context menus and keyboard shortcuts; new folder (auto-numbered when the default name is taken, then inline naming), inline rename, delete confirmation with per-item feedback
- Native dialog entry points: upload files / upload folder / choose download directory (last download folder remembered; the transfer engine lands in a later milestone)

**Planned**

- M3 Transfers: upload/download (recursive folders), drag-and-drop from Explorer, bottom transfer panel, live aggregate transfer speed in the status bar, conflict policy, cancel, retry, resume, reconnect recovery
- M4 Stability and UX: reconnect banner and recovery, connection status indicator, crash fallback page, startup recovery, preferences persistence, keyboard shortcuts
- M5 Acceptance and release

Full scope and acceptance criteria: [`docs/product.md`](docs/product.md) (Simplified Chinese).

## Quick start

Requirements: Windows 10 1903+ / Windows 11 x64; [Rust](https://rustup.rs/) (`rust-toolchain.toml` selects 1.100.1 with rustfmt/clippy); MSVC build tools and Windows SDK.

```bash
git clone https://github.com/Yuuine/RFM.git
cd RFM
cargo build --release --locked
./target/release/RFM.exe
```

The output is a single `target/release/RFM.exe` with no dependency on the Rust runtime or extra DLLs.

Development checks:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/check-exe.ps1 -Exe target/release/RFM.exe
```

Automation/test flags: `--data-dir <DIR>` (isolated profiles and logs), `--memory-credentials` (in-memory credentials instead of Windows Credential Manager), `--exit-after-ms <MS>`, `--version`, `--help`; see `scripts/e2e-m1b.ps1` for the end-to-end script.

## Documentation

The detailed documentation is written in Simplified Chinese.

| Document | Contents |
|---|---|
| [docs/product.md](docs/product.md) | Positioning, goals and metrics, P0/P1 scope, user stories and acceptance criteria, design defaults |
| [docs/ui-spec.md](docs/ui-spec.md) | Information architecture, layouts and states, interaction specs, shortcuts, storage layout, visual spec, design board index |
| [docs/design/](docs/design/) | Penpot high-fidelity design exports (16 PNGs, P0 UI baseline) |
| [docs/architecture.md](docs/architecture.md) | Stack and modules, dependencies and licenses, verified baselines, version locking, development and release conventions |
| [docs/design-notes.md](docs/design-notes.md) | Design notes: rationale for non-obvious decisions and rejected alternatives (Simplified Chinese) |

## License

Licensed under **MIT OR Apache-2.0**, at your option:

- [MIT License](LICENSE-MIT)
- [Apache License 2.0](LICENSE-APACHE)
