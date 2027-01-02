//! Clipboard paste: uploads local files/folders copied in Windows Explorer
//! (or any app writing `CF_HDROP`) into the current remote directory.
//!
//! GPUI's Windows clipboard reads `CF_HDROP` as `ClipboardEntry::ExternalPaths`,
//! so no extra Windows API dependency is needed. Reading happens only when the
//! user presses `Ctrl+V`, clicks the toolbar paste button or picks a context
//! menu entry; the result is shown in a confirmation modal before anything is
//! queued into the transfer service.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppShell;
use crate::config::DrawerPage;
use crate::logging::{LogLevel, raw_event};
use crate::ui::components::{BtnKind, btn, icon_btn, modal_card, modal_layer};
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::shell::notifications::ToastKind;
use crate::ui::shell::state::Screen;
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::*;

/// One clipboard entry shown in the paste confirmation (a local file or folder).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PasteItem {
    /// Local path to upload.
    pub(crate) path: PathBuf,
    /// Whether the path is a directory (`false` = regular file).
    pub(crate) is_dir: bool,
}

/// Pending confirmation for uploading clipboard files/folders.
#[derive(Clone, Debug)]
pub(crate) struct PasteConfirm {
    /// Local entries to upload (clipboard order, duplicates removed).
    pub(crate) items: Vec<PasteItem>,
    /// Remote directory that receives the upload.
    pub(crate) remote_dir: String,
}

/// Ordered, de-duplicated local paths from a clipboard item. Only file entries
/// (`ExternalPaths`, backed by `CF_HDROP` on Windows) are used; text and image
/// entries are ignored. Empty paths are skipped.
pub(crate) fn clipboard_file_paths(item: &ClipboardItem) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut paths = Vec::new();
    for entry in item.entries() {
        if let ClipboardEntry::ExternalPaths(external) = entry {
            for path in external.paths() {
                if path.as_os_str().is_empty() {
                    continue;
                }
                // Windows paths are case-insensitive: dedupe on a lowercased key.
                let key = path.to_string_lossy().to_lowercase();
                if seen.insert(key) {
                    paths.push(path.clone());
                }
            }
        }
    }
    paths
}

impl AppShell {
    /// Reads local files/folders from the clipboard and opens the confirmation
    /// modal for `target_dir` (defaults to the active remote directory).
    pub(crate) fn paste_from_clipboard(
        &mut self,
        target_dir: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.active.ui.screen, Screen::Remote(_)) {
            return;
        }
        if self.active.remote_ui.file_dialog_pending {
            return;
        }
        if self.active.ui.reconnect.is_some() {
            self.toasts.push(
                ToastKind::Warning,
                "当前未连接，无法上传".to_string(),
                Instant::now(),
            );
            cx.notify();
            return;
        }
        let Some(item) = cx.read_from_clipboard() else {
            self.toasts.push(
                ToastKind::Warning,
                "剪贴板为空或无法读取".to_string(),
                Instant::now(),
            );
            cx.notify();
            return;
        };
        let mut items = Vec::new();
        for path in clipboard_file_paths(&item) {
            if let Ok(meta) = std::fs::metadata(&path) {
                items.push(PasteItem {
                    path,
                    is_dir: meta.is_dir(),
                });
            }
        }
        if items.is_empty() {
            self.toasts.push(
                ToastKind::Info,
                "剪贴板中没有可粘贴的文件或文件夹".to_string(),
                Instant::now(),
            );
            cx.notify();
            return;
        }
        let remote_dir = match target_dir {
            Some(dir) => crate::sftp::normalize_remote(&dir),
            None => self.active.remote.path.clone(),
        };
        self.active.menu = None;
        self.active.paste_confirm = Some(PasteConfirm { items, remote_dir });
        self.active.paste_focus_pending = true;
        window.focus(&self.root_focus, cx);
        cx.notify();
    }

    /// Dismisses the paste confirmation without transferring anything.
    pub(crate) fn cancel_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.paste_confirm.take().is_some() {
            self.active.paste_focus_pending = false;
            window.focus(&self.root_focus, cx);
            cx.notify();
        }
    }

    /// Confirms the paste confirmation: queues all entries into the transfer
    /// service and opens the transfer drawer.
    pub(crate) fn confirm_paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirm) = self.active.paste_confirm.take() else {
            return;
        };
        self.active.paste_focus_pending = false;
        window.focus(&self.root_focus, cx);
        let count = confirm.items.len();
        let paths: Vec<PathBuf> = confirm.items.into_iter().map(|item| item.path).collect();
        let remote_dir = confirm.remote_dir;
        if paths.is_empty() {
            return;
        }
        self.active.transfer.enqueue_uploads(paths, remote_dir);
        let _ = self.log.record(
            LogLevel::Info,
            "transfer",
            &raw_event("transfer_paste", &[("items", &count.to_string())]),
        );
        self.open_drawer(DrawerPage::Transfer, window, cx);
        cx.notify();
    }

    /// Renders the paste confirmation modal when one is pending.
    pub(crate) fn render_paste_confirm(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.active.paste_confirm.is_none() {
            self.active.paste_focus_pending = false;
            return None;
        }
        if self.active.paste_focus_pending {
            self.active.paste_focus_pending = false;
            // The cancel button owns focus so Enter / Esc never upload by accident.
            let handle = self.active.delete_cancel_focus.clone();
            window.on_next_frame(move |window, cx| window.focus(&handle, cx));
        }
        let confirm = self.active.paste_confirm.as_ref()?.clone();
        let count = confirm.items.len();
        let view = cx.entity();
        let view_close = view.clone();
        let mono = cx.theme().mono_font_family.clone();

        let header = h_flex()
            .items_center()
            .justify_between()
            .pt(px(20.))
            .px(px(24.))
            .h(px(44.))
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        render_icon(UiIcon::Paste, IconSlot::Navigation).text_color(rgb(PRIMARY)),
                    )
                    .child(
                        div()
                            .text_size(font_px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child("粘贴到远程文件夹"),
                    ),
            )
            .child(
                icon_btn(
                    "paste-close",
                    UiIcon::Close,
                    24.,
                    IconSlot::Custom(12.),
                    TEXT_SECONDARY,
                    0xF0F0F0,
                )
                .on_click(move |_, window, cx| {
                    view_close.update(cx, |this, cx| this.cancel_paste(window, cx));
                }),
            );

        let visible_count = count.min(5);
        let mut list_rows: Vec<AnyElement> = Vec::new();
        for item in confirm.items.iter().take(visible_count) {
            let name = item
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| item.path.display().to_string());
            let (icon, color) = if item.is_dir {
                (UiIcon::Folder, 0xE5A11C)
            } else {
                (UiIcon::File, 0x7A7A7A)
            };
            let mut row = h_flex()
                .h(px(24.))
                .gap(px(6.))
                .items_center()
                .child(render_icon(icon, IconSlot::Custom(15.)).text_color(rgb(color)))
                .child(
                    div()
                        .text_size(font_px(13.))
                        .text_color(rgb(TEXT))
                        .whitespace_nowrap()
                        .child(name),
                );
            if item.is_dir {
                row = row.child(
                    div()
                        .text_size(font_px(12.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .whitespace_nowrap()
                        .child(" (文件夹)"),
                );
            }
            list_rows.push(row.into_any_element());
        }
        if count > visible_count {
            list_rows.push(
                div()
                    .h(px(24.))
                    .flex()
                    .items_center()
                    .pl(px(21.))
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(format!("… 等 {} 项", count - visible_count))
                    .into_any_element(),
            );
        }

        let body = v_flex()
            .w_full()
            .px(px(24.))
            .child(
                div()
                    .mt(px(20.))
                    .text_size(font_px(14.))
                    .line_height(font_px(22.))
                    .text_color(rgb(TEXT))
                    .child(format!("将以下 {count} 个项目上传到：")),
            )
            .child(
                h_flex()
                    .mt(px(10.))
                    .w_full()
                    .px(px(12.))
                    .py(px(8.))
                    .gap(px(8.))
                    .items_center()
                    .rounded(px(8.))
                    .bg(rgb(SECONDARY_BG))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(font_px(12.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .child("目标目录"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(mono.clone())
                            .text_size(font_px(12.5))
                            .text_color(rgb(TEXT))
                            .whitespace_nowrap()
                            .truncate()
                            .child(confirm.remote_dir.clone()),
                    ),
            )
            .child(
                v_flex()
                    .mt(px(10.))
                    .w_full()
                    .px(px(12.))
                    .py(px(8.))
                    .gap(px(2.))
                    .rounded(px(8.))
                    .bg(rgb(SECONDARY_BG))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .children(list_rows),
            )
            .child(
                div()
                    .mt(px(12.))
                    .text_size(font_px(12.))
                    .line_height(font_px(18.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child("确认后开始上传；同名文件将按冲突对话框处理。"),
            )
            .child(div().w_full().h(px(1.)).mt(px(24.)).bg(rgb(DIVIDER)));

        let view_cancel = view.clone();
        let cancel = btn("paste-cancel", "取消", BtnKind::Secondary, 36., 28.)
            .w(px(84.))
            .track_focus(&self.active.delete_cancel_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    this.cancel_paste(window, cx);
                }
            }))
            .on_click(move |_, window, cx| {
                view_cancel.update(cx, |this, cx| this.cancel_paste(window, cx));
            });
        let view_confirm = view.clone();
        let confirm_button = btn("paste-confirm", "上传", BtnKind::Primary, 36., 28.)
            .w(px(84.))
            .on_click(move |_, window, cx| {
                view_confirm.update(cx, |this, cx| this.confirm_paste(window, cx));
            });

        let footer = h_flex()
            .items_center()
            .justify_end()
            .w_full()
            .px(px(24.))
            .mt(px(20.))
            .pb(px(24.))
            .gap(px(8.))
            .child(cancel)
            .child(confirm_button);

        let card = modal_card(560.).child(header).child(body).child(footer);

        Some(
            modal_layer("paste-modal", true)
                .child(card)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::clipboard_file_paths;
    use gpui_kit::{ClipboardEntry, ClipboardItem, ExternalPaths};

    fn external(paths: &[&str]) -> ClipboardEntry {
        ClipboardEntry::ExternalPaths(ExternalPaths(
            paths.iter().map(std::path::PathBuf::from).collect(),
        ))
    }

    #[test]
    fn clipboard_paths_use_external_paths_only_and_keep_order() {
        let item = ClipboardItem {
            entries: vec![
                ClipboardEntry::from("just text".to_string()),
                external(&[r"C:\Users\user\a.txt", r"C:\Users\user\folder"]),
            ],
        };
        assert_eq!(
            clipboard_file_paths(&item),
            vec![
                std::path::PathBuf::from(r"C:\Users\user\a.txt"),
                std::path::PathBuf::from(r"C:\Users\user\folder"),
            ]
        );
    }

    #[test]
    fn clipboard_paths_ignore_text_and_empty_entries() {
        let text_only = ClipboardItem {
            entries: vec![ClipboardEntry::from("hello".to_string())],
        };
        assert!(clipboard_file_paths(&text_only).is_empty());

        let empty_external = ClipboardItem {
            entries: vec![external(&[])],
        };
        assert!(clipboard_file_paths(&empty_external).is_empty());
    }

    #[test]
    fn clipboard_paths_dedupe_and_skip_empty_paths() {
        let item = ClipboardItem {
            entries: vec![
                external(&[r"C:\Users\user\a.txt", r"c:\users\user\A.TXT", ""]),
                external(&[r"C:\Users\user\b.txt"]),
            ],
        };
        assert_eq!(
            clipboard_file_paths(&item),
            vec![
                std::path::PathBuf::from(r"C:\Users\user\a.txt"),
                std::path::PathBuf::from(r"C:\Users\user\b.txt"),
            ]
        );
    }
}
