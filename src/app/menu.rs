//! Context-menu state and menu action handling for [`AppShell`].

use gpui_kit::*;

use super::AppShell;
use crate::config::{ListDensity, ProfileId};
use crate::ui::connection::dialog::DialogMode;
use crate::ui::remote::RemoteToolbarAction;
use crate::ui::remote::files::Breadcrumb;

/// What a context menu belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MenuKind {
    /// A connection card on the home list.
    Profile(ProfileId),
    /// The remote view connection pill.
    Pill,
    /// A file row in the remote list (`path` = the right-clicked entry).
    FileRow { path: String },
    /// Empty area of the remote list.
    Blank,
    /// Dropdown opened by the remote toolbar's `新建 ▾` button.
    ToolbarNew,
    /// Dropdown opened by the remote toolbar's `上传 ▾` button.
    ToolbarUpload,
    /// Dropdown opened by the remote toolbar's `视图 ▾` button.
    ToolbarView,
    /// Omitted leading breadcrumbs opened by the remote path bar's `…`.
    BreadcrumbOverflow { items: Vec<Breadcrumb> },
}

/// Open context menu (window-space anchor, clamped when rendered).
#[derive(Clone, Debug)]
pub(crate) struct OpenMenu {
    pub(crate) kind: MenuKind,
    pub(crate) x: Pixels,
    pub(crate) y: Pixels,
    /// Keyboard-highlighted row for toolbar dropdowns that support arrow
    /// navigation ([`MenuKind::ToolbarNew`], [`MenuKind::ToolbarUpload`],
    /// [`MenuKind::ToolbarView`]).
    pub(crate) highlight: usize,
}

/// Actions offered by the context menus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MenuAction {
    /// Profile: connect.
    Connect,
    /// Profile: edit in the dialog.
    Edit,
    /// Profile: duplicate (no credentials copied).
    Duplicate,
    /// Profile: ask for confirmation, then delete (+ credentials).
    Delete,
    /// Pill: open the Home page connection list.
    NewConnection,
    /// Pill: disconnect the active session.
    Disconnect,
    /// Remote file row: open the native download-directory picker.
    DownloadTo,
    /// Remote folder row / blank area: pin or unpin the folder to the
    /// sidebar 快捷访问 section.
    TogglePinFolder,
    /// Remote file row: copy the selected remote path(s).
    CopyRemotePath,
    /// Remote file row: inline rename.
    RenameFile,
    /// Remote file row: delete with confirmation.
    DeleteFiles,
    /// Remote list blank area: upload files.
    UploadFile,
    /// Remote list blank area: upload a folder.
    UploadFolder,
    /// Remote list blank area: paste files/folders from the Windows clipboard.
    PasteFromClipboard,
    /// Remote folder row: paste clipboard files into the right-clicked folder.
    PasteToFolder,
    /// Remote list blank area / toolbar `新建 ▾`: create a new folder.
    NewFolder,
    /// Toolbar `新建 ▾` / blank area: create a new empty file.
    NewFile,
    /// Remote list blank area: refresh the directory.
    RefreshRemote,
    /// Toolbar `视图 ▾`: toggle the display of hidden files.
    ToggleShowHidden,
    /// Toolbar `视图 ▾`: toggle the 权限 column.
    TogglePermissionColumn,
    /// Toolbar `视图 ▾`: switch the remote list row density.
    SetListDensity(ListDensity),
    /// Breadcrumb overflow: navigate to the omitted crumb at `index`.
    NavigateBreadcrumb(usize),
}

impl AppShell {
    pub(crate) fn open_profile_menu(
        &mut self,
        profile_id: ProfileId,
        x: Pixels,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.store.get(&profile_id).is_none() {
            return;
        }
        // A context menu has no text input; give Esc a focus owner so the
        // root key handler receives the keystroke.
        window.focus(&self.root_focus, cx);
        self.log_console.filter_menu_open = false;
        self.active.menu = Some(OpenMenu {
            kind: MenuKind::Profile(profile_id),
            x,
            y,
            highlight: 0,
        });
        cx.notify();
    }

    pub(crate) fn open_pill_menu(
        &mut self,
        x: Pixels,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.root_focus, cx);
        self.log_console.filter_menu_open = false;
        self.active.menu = Some(OpenMenu {
            kind: MenuKind::Pill,
            x,
            y,
            highlight: 0,
        });
        cx.notify();
    }

    pub(crate) fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.active.menu.take().is_some() {
            cx.notify();
        }
    }

    /// Runs the chosen context-menu action (the menu is closed first).
    pub(crate) fn on_menu_action(
        &mut self,
        action: MenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.active.menu.take() else {
            return;
        };
        match (action, menu.kind) {
            (MenuAction::Connect, MenuKind::Profile(id)) => {
                self.connect_profile(id, window, cx);
            }
            (MenuAction::Edit, MenuKind::Profile(id)) => {
                self.open_connect_dialog(DialogMode::Edit, Some(id), window, cx);
            }
            (MenuAction::Duplicate, MenuKind::Profile(id)) => {
                self.duplicate_profile(&id, cx);
            }
            (MenuAction::Delete, MenuKind::Profile(id)) => {
                self.request_delete(&id, cx);
            }
            (MenuAction::NewConnection, MenuKind::Pill) => {
                // Open the home connection list in its own tab so the current
                // session is never replaced; the dialog opens from there.
                self.open_home_tab(window, cx);
            }
            (MenuAction::Disconnect, MenuKind::Pill) => {
                self.disconnect(cx);
            }
            (MenuAction::DownloadTo, MenuKind::FileRow { .. }) => {
                self.pick_download_dir(window, cx);
            }
            (MenuAction::TogglePinFolder, MenuKind::FileRow { path }) => {
                self.toggle_pinned_remote_path(&path, cx);
            }
            (MenuAction::TogglePinFolder, MenuKind::Blank) => {
                let path = self.active.remote.path.clone();
                self.toggle_pinned_remote_path(&path, cx);
            }
            (MenuAction::CopyRemotePath, MenuKind::FileRow { path }) => {
                self.copy_remote_path(Some(&path), cx);
            }
            (MenuAction::RenameFile, MenuKind::FileRow { .. }) => {
                self.begin_rename_selected(window, cx);
            }
            (MenuAction::DeleteFiles, MenuKind::FileRow { .. }) => {
                self.request_delete_selected(window, cx);
            }
            (MenuAction::UploadFile, MenuKind::Blank | MenuKind::ToolbarUpload) => {
                self.on_remote_toolbar(RemoteToolbarAction::UploadFile, window, cx);
            }
            (MenuAction::UploadFolder, MenuKind::Blank | MenuKind::ToolbarUpload) => {
                self.on_remote_toolbar(RemoteToolbarAction::UploadFolder, window, cx);
            }
            (MenuAction::PasteFromClipboard, MenuKind::Blank | MenuKind::ToolbarUpload) => {
                self.paste_from_clipboard(None, window, cx);
            }
            (MenuAction::PasteToFolder, MenuKind::FileRow { path }) => {
                self.paste_from_clipboard(Some(path), window, cx);
            }
            (MenuAction::NewFolder, MenuKind::Blank | MenuKind::ToolbarNew) => {
                self.start_new_folder(window, cx);
            }
            (MenuAction::NewFile, MenuKind::Blank | MenuKind::ToolbarNew) => {
                self.start_new_file(window, cx);
            }
            (MenuAction::RefreshRemote, MenuKind::Blank) => {
                self.remote_refresh(window, cx);
            }
            (MenuAction::ToggleShowHidden, MenuKind::ToolbarView) => {
                self.toggle_show_hidden(window, cx);
            }
            (MenuAction::TogglePermissionColumn, MenuKind::ToolbarView) => {
                self.toggle_show_permission_column(cx);
            }
            (MenuAction::SetListDensity(density), MenuKind::ToolbarView) => {
                self.set_list_density(density, cx);
            }
            (MenuAction::NavigateBreadcrumb(index), MenuKind::BreadcrumbOverflow { items }) => {
                if let Some(target) = items.get(index).map(|crumb| crumb.path.clone()) {
                    self.remote_navigate_to(&target, window, cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }
}
