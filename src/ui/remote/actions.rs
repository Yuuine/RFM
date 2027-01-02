//! Remote toolbar and file actions: uploads, downloads, delete confirmation,
//! copy path, hidden/sort toggles and column-width persistence.

use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::app::AppShell;
use crate::config::{ColumnWidths, DrawerPage, SortColumn};
use crate::sftp::FsCommand;
use crate::ui::remote::search_control::restart_slot_search;
use crate::ui::remote::state::RemoteDeleteConfirm;
use crate::ui::shell::notifications::ToastKind;
use crate::ui::shell::state::Screen;

/// Which toolbar button was clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RemoteToolbarAction {
    UploadFile,
    UploadFolder,
    Paste,
    Download,
    Rename,
    Delete,
}

impl AppShell {
    pub(crate) fn toggle_show_hidden(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.remote.inline_edit.is_some() {
            self.cancel_inline_edit(window, cx);
        }
        // `settings.json` is the single source of truth; apply the change to
        // every open tab so the toolbar checkbox and the settings dialog stay
        // in sync across tabs.
        let show = !self.settings.settings().show_hidden;
        self.active.remote.set_show_hidden(show);
        restart_slot_search(&mut self.active);
        for entry in &mut self.tabs {
            if let Some(slot) = entry.slot.as_mut() {
                slot.remote.set_show_hidden(show);
                restart_slot_search(slot);
            }
        }
        if let Err(error) = self.settings.update(|settings| settings.show_hidden = show) {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    pub(crate) fn toggle_sort(
        &mut self,
        column: SortColumn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.recursive_search_active() {
            return;
        }
        if self.active.remote.inline_edit.is_some() {
            self.cancel_inline_edit(window, cx);
        }
        let sort = self.active.remote.toggle_sort(column);
        if let Err(error) = self.settings.update(|settings| settings.sort = sort) {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    pub(super) fn finish_column_resize(&mut self, cx: &mut Context<Self>) {
        let Some(origin) = self.active.remote_ui.column_resize.take() else {
            return;
        };
        let current = origin.column.width(&self.active.remote.column_widths);
        if (current - origin.stored_start_width).abs() > 0.01 {
            let widths = self.active.remote.column_widths;
            self.persist_column_widths(widths, cx);
        }
    }

    pub(crate) fn persist_column_widths(&mut self, widths: ColumnWidths, cx: &mut Context<Self>) {
        if let Err(error) = self
            .settings
            .update(|settings| settings.column_widths = widths)
        {
            self.toasts.push(
                ToastKind::Warning,
                format!("无法保存设置：{}", error.user_message()),
                Instant::now(),
            );
        }
        cx.notify();
    }

    pub(crate) fn on_remote_toolbar(
        &mut self,
        action: RemoteToolbarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        if let Some(edit) = self.active.remote.inline_edit.as_ref() {
            // While a rename request is in flight, ignore other toolbar
            // actions. Clicking elsewhere on the toolbar ends an idle inline
            // editor (except Rename itself, which keeps the current edit).
            if edit.pending || matches!(action, RemoteToolbarAction::Rename) {
                return;
            }
            self.cancel_inline_edit(window, cx);
        }
        match action {
            RemoteToolbarAction::UploadFile => self.pick_upload_files(window, cx),
            RemoteToolbarAction::UploadFolder => self.pick_upload_folder(window, cx),
            RemoteToolbarAction::Paste => self.paste_from_clipboard(None, window, cx),
            RemoteToolbarAction::Download => self.pick_download_dir(window, cx),
            RemoteToolbarAction::Rename => self.begin_rename_selected(window, cx),
            RemoteToolbarAction::Delete => self.request_delete_selected(window, cx),
        }
    }

    /// Runs a blocking rfd dialog on a background thread and polls its result
    /// on the UI thread (rfd must never be called synchronously in a GPUI
    /// callback). While the dialog is open the toolbar buttons are disabled.
    fn run_native_dialog<T, F, Done>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        work: F,
        done: Done,
    ) where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
        Done: FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
    {
        if self.active.remote_ui.file_dialog_pending {
            return;
        }
        let origin = self.active_tab;
        let (tx, rx) = mpsc::channel::<T>();
        let spawned = std::thread::Builder::new()
            .name("rfm-rfd".into())
            .spawn(move || {
                let result = work();
                let _ = tx.send(result);
            });
        if let Err(error) = spawned {
            self.toasts.push(
                ToastKind::Error,
                format!("无法打开文件选择对话框：{error}"),
                Instant::now(),
            );
            cx.notify();
            return;
        }
        self.active.remote_ui.file_dialog_pending = true;
        cx.notify();
        let view = cx.entity();
        let mut done = Some(done);
        cx.spawn_in(window, async move |_this, cx| {
            loop {
                match rx.try_recv() {
                    Ok(value) => {
                        let _ = cx.update(|window, cx| {
                            view.update(cx, |this, cx| {
                                if this.active_tab == origin {
                                    this.active.remote_ui.file_dialog_pending = false;
                                    if let Some(done) = done.take() {
                                        done(this, value, window, cx);
                                    }
                                } else {
                                    for entry in &mut this.tabs {
                                        if entry.id == origin
                                            && let Some(slot) = entry.slot.as_mut()
                                        {
                                            slot.remote_ui.file_dialog_pending = false;
                                        }
                                    }
                                }
                                cx.notify();
                            });
                        });
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => {
                        cx.background_executor()
                            .timer(Duration::from_millis(10))
                            .await;
                    }
                    Err(mpsc::TryRecvError::Disconnected) => {
                        let _ = cx.update(|_window, cx| {
                            view.update(cx, |this, cx| {
                                if this.active_tab == origin {
                                    this.active.remote_ui.file_dialog_pending = false;
                                } else {
                                    for entry in &mut this.tabs {
                                        if entry.id == origin
                                            && let Some(slot) = entry.slot.as_mut()
                                        {
                                            slot.remote_ui.file_dialog_pending = false;
                                        }
                                    }
                                }
                                cx.notify();
                            });
                        });
                        break;
                    }
                }
            }
        })
        .detach();
    }

    fn pick_upload_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.remote_ui.file_dialog_pending {
            return;
        }
        let remote_dir = match &self.active.ui.screen {
            Screen::Remote(_) => self.active.remote.path.clone(),
            Screen::Home | Screen::RemotePending(_) | Screen::Settings | Screen::WhatsNew => return,
        };
        let dialog = rfd::FileDialog::new()
            .set_title("选择要上传的文件")
            .set_parent(&*window);
        self.run_native_dialog(
            window,
            cx,
            move || dialog.pick_files(),
            move |this, picked, window, cx| {
                if let Some(paths) = picked
                    && !paths.is_empty()
                    && matches!(this.active.ui.screen, Screen::Remote(_))
                {
                    this.active
                        .transfer
                        .enqueue_uploads(paths, remote_dir.clone());
                    this.open_drawer(DrawerPage::Transfer, window, cx);
                }
            },
        );
    }

    fn pick_upload_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.remote_ui.file_dialog_pending {
            return;
        }
        let remote_dir = match &self.active.ui.screen {
            Screen::Remote(_) => self.active.remote.path.clone(),
            Screen::Home | Screen::RemotePending(_) | Screen::Settings | Screen::WhatsNew => return,
        };
        let dialog = rfd::FileDialog::new()
            .set_title("选择要上传的文件夹")
            .set_parent(&*window);
        self.run_native_dialog(
            window,
            cx,
            move || dialog.pick_folder(),
            move |this, picked, window, cx| {
                if let Some(path) = picked
                    && matches!(this.active.ui.screen, Screen::Remote(_))
                {
                    this.active
                        .transfer
                        .enqueue_uploads(vec![path], remote_dir.clone());
                    this.open_drawer(DrawerPage::Transfer, window, cx);
                }
            },
        );
    }

    pub(crate) fn pick_download_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.remote_ui.file_dialog_pending || self.active.remote.selected_count() == 0 {
            return;
        }
        let paths: Vec<String> = self
            .selected_action_entries()
            .into_iter()
            .map(|entry| entry.path)
            .collect();
        if paths.is_empty() {
            return;
        }
        let mut dialog = rfd::FileDialog::new()
            .set_title("选择下载目录")
            .set_parent(&*window);
        if let Some(last) = self.settings.settings().last_download_dir.as_ref() {
            let path = PathBuf::from(last);
            if path.is_dir() {
                dialog = dialog.set_directory(path);
            }
        }
        self.run_native_dialog(
            window,
            cx,
            move || dialog.pick_folder(),
            move |this, picked, window, cx| {
                if let Some(dir) = picked {
                    let dir_text = dir.display().to_string();
                    if let Err(error) = this
                        .settings
                        .update(|settings| settings.last_download_dir = Some(dir_text.clone()))
                    {
                        this.toasts.push(
                            ToastKind::Warning,
                            format!("无法保存设置：{}", error.user_message()),
                            Instant::now(),
                        );
                    }
                    if matches!(this.active.ui.screen, Screen::Remote(_)) {
                        this.active.transfer.enqueue_downloads(paths.clone(), dir);
                        this.open_drawer(DrawerPage::Transfer, window, cx);
                    }
                }
            },
        );
    }

    pub(crate) fn copy_remote_path(&mut self, fallback_path: Option<&str>, cx: &mut Context<Self>) {
        let mut paths: Vec<String> = self
            .selected_action_entries()
            .into_iter()
            .map(|entry| entry.path)
            .collect();
        if paths.is_empty()
            && let Some(path) = fallback_path
        {
            paths.push(path.to_string());
        }
        if paths.is_empty() {
            return;
        }
        let text = paths.join("\n");
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.toasts.push(
            ToastKind::Success,
            "已复制远程路径".to_string(),
            Instant::now(),
        );
        cx.notify();
    }

    pub(crate) fn request_delete_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.remote_delete.is_some() || self.active.remote.inline_edit.is_some() {
            return;
        }
        let entries = self.selected_action_entries();
        if entries.is_empty() {
            return;
        }
        self.focus_root(window, cx);
        self.active.remote_delete = Some(RemoteDeleteConfirm { entries });
        self.active.delete_focus_pending = true;
        cx.notify();
    }

    pub(crate) fn cancel_remote_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.remote_delete.take().is_some() {
            self.active.delete_focus_pending = false;
            self.focus_root(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn confirm_remote_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(confirm) = self.active.remote_delete.take() else {
            return;
        };
        self.active.delete_focus_pending = false;
        self.focus_root(window, cx);
        let paths: Vec<String> = confirm
            .entries
            .iter()
            .map(|entry| entry.path.clone())
            .collect();
        if paths.is_empty() {
            return;
        }
        self.active.remote.deleting = paths.iter().cloned().collect();
        self.active.remote.delete_paths = paths.clone();
        self.active.remote.delete_failures.clear();
        self.active.remote.deleted_count = 0;
        let request_id = self.active.remote.next_id();
        if !self.active.fs.send(FsCommand::Delete { request_id, paths }) {
            self.active.remote.deleting.clear();
            self.active.remote.delete_paths.clear();
            self.toasts.push(
                ToastKind::Error,
                "删除失败：文件服务不可用".to_string(),
                Instant::now(),
            );
            cx.notify();
            return;
        }
        self.active.remote.pending_delete = Some(request_id);
        cx.notify();
    }
}
