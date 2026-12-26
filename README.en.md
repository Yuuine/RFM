# RFM

[简体中文](README.md) | English

**RFM** (Remote File Manager) is a lightweight Windows remote file manager: connect to remote Linux over SSH/SFTP and browse, manage, and transfer files in a single-pane, Explorer-style window (remote file management first, file transfer second).

- **Lightweight**: native Windows app (Rust + GPUI + GPUI Kit) with no Electron / WebView / .NET runtime; a single ~25 MiB `RFM.exe`, no installer required
- **Low latency**: GPU-native rendering; control and transfer sessions are separated so browsing stays responsive during transfers
- **Reliable**: KeepAlive, automatic reconnect that restores the current directory, retry with resume (`.rfmpart`) for transfers

> Current version **0.1.0** (early development). The P0 connection loop, remote browsing, remote file operations, transfers, and stability features are complete; the project is moving into acceptance and release preparation.

## Preview

| Home | Remote view (design) |
|---|---|
| ![Home](docs/design/01-home.png) | ![Remote view](docs/design/02-remote-view.png) |

See [`docs/design/`](docs/design/) for all 24 design boards (shared bottom drawer, connection dialog, host key prompts, conflict, delete confirmation, reconnecting, toasts, context menus, crash fallback page, toolbar icons and new menu, settings entry and settings categories, etc.).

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
- Global bottom status bar (single 24 px row: active tab connection/path/selection; collapsed, its right side shows the read-only transfer speed value with no text label, the aggregate summary and a fixed Log ∧ toggle; open, it merges into the drawer header with fixed-width slots for the current page action (Clear all or Filter log ▾), Errors/warnings only, the Transfer / Log sliding switch with a light-shadow thumb, copy-visible-logs, Log ∨, speed value and summary so controls never shift when pages or labels change) and a shared bottom drawer: the drawer content sits directly below the status bar with no separate tab strip, and both pages share one height and top-edge resize handle (default 280 px, range 140 px to window height − 232 px); height and active page persist in `settings.json` across restarts (the open state is not remembered; the drawer always starts collapsed); the Log page shows this session's raw event lines (connection, host-key, file operations, transfers: `event=... key=value`) with levels (ERROR/WARN/INFO/DEBUG), supports module filtering (All / Connection / Files / Transfer / App) combined with Errors/warnings only, and copies visible log lines; there is no search box or clear button, and filtering/copying never modifies the log buffer or `app.log`; raw library logs go to `app.log` only and `RFM_LOG=debug` enables debug detail
- Filter as you type, column-header sorting, hidden-files toggle, multi-select (click / Ctrl / Shift / Ctrl+A), selection count and size in the status bar; preferences stored in `settings.json`
- Toolbar: `⊕ 新建 ▾` dropdown (New folder `Ctrl+Shift+N` / New file) plus five 20 px dual-tone icon buttons (upload file, upload folder, download, rename, delete) with hover tooltips (`上传文件 (Ctrl+U)`, `删除 (Delete)`, …; none when disabled); delete hover uses the danger tone; everything is disabled while reconnecting
- Context menus and keyboard shortcuts; new folder and new file (auto-numbered when the default name is taken, then inline naming; new file creates a 0-byte file without truncating an existing one), inline rename, delete confirmation with per-item feedback
- Transfers: per-tab queues with serial file transfers within a tab (tabs run in parallel) over a dedicated SFTP channel on the same SSH connection so browsing is never blocked; upload files/folders (recursive, symlinks skipped), download to a folder or the system Downloads folder, drag-and-drop from Explorer anywhere in the window, live aggregate speed and ETA in the status bar; same-name conflict strategies (overwrite / skip / rename / cancel + apply to all), cancel within 500 ms, automatic retry twice for transient errors (1 s / 3 s), `.rfmpart` resume with source-change restart, waiting-for-reconnect state that resumes from the saved offset after reconnecting to the same profile; native dialog results bind to the originating tab and the download folder persists in `settings.json`

- Stability and recovery: automatic reconnect on unexpected disconnects (first attempt immediately, then backoff 0.5→1→2→5→10 s capped at 10 s; terminal failures such as auth/key/fingerprint stop reconnecting and return home), directory snapshot with disabled mask while reconnecting, reconnect banner (attempting/failed states with Retry now / Disconnect), status bar / tab / pill indicators with per-second countdown, sleep-wake power notification with a 3 s SFTP probe; confirmation before disconnecting with unfinished transfers (unfinished tasks become failed with `.rfmpart` kept); read-only startup preflight of corrupt config with a standalone 560×352 recovery window (560×416 for both files) offering Back up and rebuild / Quit; `app.log` rotation at 2 MiB keeping 3 files, panic hook writing the log and `crash.json` then exiting 101, hidden crash guard (`--crash-guard`) showing a full-window error page (type/time/log path; open log folder / copy error info / quit / restart); `settings.json` remembers window position/size/maximized state and the last-used profile (highlighted on Home, never auto-connected)
- Settings: a gear button at the right of the global title/tab bar (tooltip "设置") opens or focuses a Settings tab in the same tab strip as file tabs (gear icon + title + close ×, can coexist with and switch between other tabs) with a left category navigation (General / Appearance / Data & logs / About) and right content: General holds Show hidden files (synchronized with the toolbar checkbox) and Remember window position and size (when off, startup is centered at 1120×720) switches, Appearance shows a read-only light-theme note, Data & logs opens the config / log folders, and About shows the version and license; changes save immediately
- Automation scenarios: `reconnecting`, `reconnect-failed`, `startup-recovery`, `crash-error`, `new-menu`, `settings`

**Planned**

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
| [docs/design/](docs/design/) | Penpot high-fidelity design exports (24 PNGs, P0 UI baseline) |
| [docs/architecture.md](docs/architecture.md) | Stack and modules, dependencies and licenses, verified baselines, version locking, development and release conventions |
| [docs/design-notes.md](docs/design-notes.md) | Design notes: rationale for non-obvious decisions and rejected alternatives (Simplified Chinese) |

## License

Licensed under **MIT OR Apache-2.0**, at your option:

- [MIT License](LICENSE-MIT)
- [Apache License 2.0](LICENSE-APACHE)
