//! Remote selection, row activation, locate and context-menu requests for
//! directory rows and recursive-search hits.

use gpui_kit::*;

use crate::app::{AppShell, MenuKind, OpenMenu};
use crate::sftp::{FsEntry, parent_remote};
use crate::ui::remote::files::Breadcrumb;
use crate::ui::remote::search_control::cancel_slot_search;
use crate::ui::remote::shortcuts::details_change_allowed;
use crate::ui::shell::state::Screen;

/// Action a visible file-list row performs when clicked or opened with Enter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowActivation {
    Select,
    EnterDirectory,
    OpenDetails,
}

fn row_activation(double_click: bool, ctrl: bool, shift: bool, enterable: bool) -> RowActivation {
    if !double_click || ctrl || shift {
        RowActivation::Select
    } else if enterable {
        RowActivation::EnterDirectory
    } else {
        RowActivation::OpenDetails
    }
}

/// Target visible index for ArrowUp/ArrowDown, matching Web `moveSelection`:
/// start from the last selected visible row; with no selection Down starts at
/// the first row and Up at the last; movement clamps without wrapping.
fn move_selection_target(
    count: usize,
    mut selected: impl FnMut(usize) -> bool,
    down: bool,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let current = (0..count).rev().find(|&index| selected(index));
    Some(match current {
        None if down => 0,
        None => count - 1,
        Some(index) if down => (index + 1).min(count - 1),
        Some(index) => index.saturating_sub(1),
    })
}

impl AppShell {
    pub(crate) fn on_file_row_click(
        &mut self,
        index: usize,
        ctrl: bool,
        shift: bool,
        double_click: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        if let Some(edit) = self.active.remote.inline_edit.as_ref() {
            if edit.pending {
                return;
            }
            // Clicking another row while inline-editing ends the editor and
            // lets the click select/open the row as usual.
            self.cancel_inline_edit(window, cx);
        }
        self.focus_root(window, cx);
        let activation =
            self.active.remote.row_at(index).map(|entry| {
                row_activation(double_click, ctrl, shift, entry.enter_path().is_some())
            });
        match activation {
            Some(RowActivation::EnterDirectory) => {
                let target = self
                    .active
                    .remote
                    .row_at(index)
                    .and_then(|entry| entry.enter_path().map(str::to_string));
                if let Some(target) = target {
                    self.remote_navigate_to(&target, window, cx);
                }
                return;
            }
            Some(RowActivation::OpenDetails) => {
                self.open_row_details(index, window, cx);
                return;
            }
            _ => {}
        }
        self.active.remote.click_row(index, ctrl, shift);
        cx.notify();
    }

    /// Selects the clicked row and opens the details panel for it.
    fn open_row_details(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.active.remote.select_only_index(index);
        self.set_remote_details_open(true, window, cx);
        cx.notify();
    }

    /// Opens the current selection with Enter: directories navigate, single
    /// files open details, and recursive-search hits keep the locate behavior.
    pub(super) fn open_remote_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.recursive_search_active() {
            if let Some(hit) = self
                .active
                .search
                .selected_hits(&self.active.remote.selection)
                .into_iter()
                .next()
            {
                self.open_search_entry(&hit.entry, window, cx);
            }
            return;
        }
        let Some(entry) = self.active.remote.selected_single() else {
            return;
        };
        match row_activation(true, false, false, entry.enter_path().is_some()) {
            RowActivation::EnterDirectory => {
                if let Some(target) = entry.enter_path() {
                    let target = target.to_string();
                    self.remote_navigate_to(&target, window, cx);
                }
            }
            RowActivation::OpenDetails => {
                if let Some(index) = self.active.remote.visible_index_of(&entry.path) {
                    self.open_row_details(index, window, cx);
                } else {
                    self.set_remote_details_open(true, window, cx);
                }
            }
            RowActivation::Select => {}
        }
    }

    /// Moves the single selection through the visible rows (file list or
    /// recursive-search results) without wrapping, then scrolls it into view.
    pub(super) fn move_remote_selection(
        &mut self,
        down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target =
            if self.recursive_search_active() {
                let count = self.active.search.visible.len();
                let target = move_selection_target(
                    count,
                    |index| {
                        self.active.search.visible.get(index).is_some_and(|hit| {
                            self.active.remote.selection.contains(&hit.entry.path)
                        })
                    },
                    down,
                );
                if let Some(index) = target {
                    let (search, remote) = (&mut self.active.search, &mut self.active.remote);
                    search.select_only(index, &mut remote.selection, &mut remote.anchor);
                }
                target
            } else {
                let count = self.active.remote.visible.len();
                let target =
                    move_selection_target(
                        count,
                        |index| {
                            self.active.remote.visible.get(index).is_some_and(|entry| {
                                self.active.remote.selection.contains(&entry.path)
                            })
                        },
                        down,
                    );
                if let Some(index) = target {
                    self.active.remote.select_only_index(index);
                }
                target
            };
        if let Some(index) = target {
            self.active
                .remote_ui
                .scroll
                .scroll_to_item(index, ScrollStrategy::Nearest);
            self.focus_root(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn on_file_row_right_click(
        &mut self,
        index: usize,
        x: Pixels,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        if let Some(edit) = self.active.remote.inline_edit.as_ref() {
            if edit.pending {
                return;
            }
            self.cancel_inline_edit(window, cx);
        }
        let is_selected = self
            .active
            .remote
            .row_at(index)
            .is_some_and(|entry| self.active.remote.selection.contains(&entry.path));
        if !is_selected {
            self.active.remote.select_only_index(index);
        }
        self.focus_root(window, cx);
        self.open_file_menu(index, x, y, window, cx);
    }

    /// Entries the file actions (download / copy path / delete) apply to:
    /// selected recursive-search hits while the search results view is shown,
    /// otherwise the selected current-directory rows.
    pub(super) fn selected_action_entries(&self) -> Vec<FsEntry> {
        if self.recursive_search_active() {
            self.active
                .search
                .selected_hits(&self.active.remote.selection)
                .into_iter()
                .map(|hit| hit.entry)
                .collect()
        } else {
            self.active.remote.selected_entries()
        }
    }

    pub(crate) fn open_file_menu(
        &mut self,
        index: usize,
        x: Pixels,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        let Some(path) = self
            .active
            .remote
            .row_at(index)
            .map(|entry| entry.path.clone())
        else {
            return;
        };
        self.open_file_menu_path(path, x, y, window, cx);
    }

    /// Opens the file-row context menu for an explicit absolute `path`.
    pub(crate) fn open_file_menu_path(
        &mut self,
        path: String,
        x: Pixels,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        self.focus_root(window, cx);
        self.log_console.filter_menu_open = false;
        self.active.menu = Some(OpenMenu {
            kind: MenuKind::FileRow { path },
            x,
            y,
            highlight: 0,
        });
        cx.notify();
    }

    /// Left click / double-click on a recursive-search result row.
    pub(crate) fn on_search_row_click(
        &mut self,
        index: usize,
        ctrl: bool,
        shift: bool,
        double_click: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        if let Some(edit) = self.active.remote.inline_edit.as_ref() {
            if edit.pending {
                return;
            }
            self.cancel_inline_edit(window, cx);
        }
        self.focus_root(window, cx);
        if double_click
            && !ctrl
            && !shift
            && let Some(hit) = self.active.search.visible.get(index).cloned()
        {
            self.open_search_entry(&hit.entry, window, cx);
            return;
        }
        let (search, remote) = (&mut self.active.search, &mut self.active.remote);
        search.click_row(
            index,
            ctrl,
            shift,
            &mut remote.selection,
            &mut remote.anchor,
        );
        cx.notify();
    }

    /// Right click on a recursive-search result row.
    pub(crate) fn on_search_row_right_click(
        &mut self,
        index: usize,
        x: Pixels,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        if let Some(edit) = self.active.remote.inline_edit.as_ref() {
            if edit.pending {
                return;
            }
            self.cancel_inline_edit(window, cx);
        }
        let Some(path) = self
            .active
            .search
            .visible
            .get(index)
            .map(|hit| hit.entry.path.clone())
        else {
            return;
        };
        if !self.active.remote.selection.contains(&path) {
            let (search, remote) = (&mut self.active.search, &mut self.active.remote);
            search.select_only(index, &mut remote.selection, &mut remote.anchor);
        }
        self.open_file_menu_path(path, x, y, window, cx);
    }

    /// Opens a recursive-search hit: enters its containing directory (the
    /// location shown in the 位置 column) and selects/reveals the hit once
    /// the listing arrives, highlighting files and folders alike.
    fn open_search_entry(&mut self, entry: &FsEntry, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.ui.reconnect.is_some() || self.inline_edit_pending() {
            return;
        }
        let Some(parent) = parent_remote(&entry.path) else {
            return;
        };
        let select = entry.path.clone();
        cancel_slot_search(&mut self.active);
        self.remote_navigate_to(&parent, window, cx);
        self.active.remote.pending_select = Some(select);
    }

    pub(crate) fn open_blank_menu(
        &mut self,
        x: Pixels,
        y: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        self.focus_root(window, cx);
        self.log_console.filter_menu_open = false;
        self.active.menu = Some(OpenMenu {
            kind: MenuKind::Blank,
            x,
            y,
            highlight: 0,
        });
        cx.notify();
    }

    /// Opens the breadcrumb overflow dropdown below the path bar.
    pub(crate) fn open_breadcrumb_overflow_menu(
        &mut self,
        items: Vec<Breadcrumb>,
        x: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active.ui.reconnect.is_some() || items.is_empty() {
            return;
        }
        window.focus(&self.root_focus, cx);
        self.log_console.filter_menu_open = false;
        self.active.menu = Some(OpenMenu {
            kind: MenuKind::BreadcrumbOverflow { items },
            x,
            y: px(0.),
            highlight: 0,
        });
        cx.notify();
    }

    pub(crate) fn clear_remote_selection(&mut self, cx: &mut Context<Self>) {
        if self.active.remote.selected_count() > 0 {
            self.active.remote.clear_selection();
            cx.notify();
        }
    }

    /// Opens or closes the active tab's details panel. Toggling details never
    /// discards an uncommitted inline edit and never steals focus from a text
    /// input that is currently being edited.
    pub(crate) fn set_remote_details_open(
        &mut self,
        open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !open {
            self.active.remote_ui.cancel_details_resize();
        }
        if !matches!(self.active.ui.screen, Screen::Remote(_))
            || !details_change_allowed(open, self.active.ui.reconnect.is_some())
        {
            return;
        }
        if self.active.remote_ui.details_open == open {
            return;
        }
        self.active.remote_ui.details_open = open;
        self.active.remote_ui.details_resize = None;
        self.active.remote_ui.column_resize = None;
        let editing = self.active.remote.inline_edit.is_some()
            || self.active.remote_ui.path_editing
            || self.input_focused(window, cx);
        if !editing {
            window.focus(&self.root_focus, cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{RowActivation, move_selection_target, row_activation};

    #[test]
    fn selection_move_matches_web_move_selection_without_wrapping() {
        let target =
            |flags: &[bool], down| move_selection_target(flags.len(), |index| flags[index], down);
        assert_eq!(target(&[], true), None);
        assert_eq!(target(&[], false), None);
        // Empty selection: Down starts at the first row, Up at the last.
        assert_eq!(target(&[false, false, false], true), Some(0));
        assert_eq!(target(&[false, false, false], false), Some(2));
        // Single selection moves one row and clamps at the boundaries.
        assert_eq!(target(&[true, false, false], true), Some(1));
        assert_eq!(target(&[true, false, false], false), Some(0));
        assert_eq!(target(&[false, true, false], true), Some(2));
        assert_eq!(target(&[false, true, false], false), Some(0));
        assert_eq!(target(&[false, false, true], true), Some(2));
        assert_eq!(target(&[false, false, true], false), Some(1));
        // With multiple selected rows, the last selected visible row is the
        // anchor (Web `moveSelection` loop), including a selected tail row.
        assert_eq!(target(&[true, true, false], false), Some(0));
        assert_eq!(target(&[true, false, true], true), Some(2));
        assert_eq!(target(&[true, false, true], false), Some(1));
    }

    #[test]
    fn row_activation_enters_directories_opens_files_and_ignores_modifiers() {
        assert_eq!(
            row_activation(true, false, false, true),
            RowActivation::EnterDirectory
        );
        assert_eq!(
            row_activation(true, false, false, false),
            RowActivation::OpenDetails
        );
        assert_eq!(
            row_activation(false, false, false, false),
            RowActivation::Select
        );
        assert_eq!(
            row_activation(true, true, false, true),
            RowActivation::Select
        );
        assert_eq!(
            row_activation(true, false, true, true),
            RowActivation::Select
        );
        assert_eq!(
            row_activation(true, true, false, false),
            RowActivation::Select
        );
        assert_eq!(
            row_activation(true, false, true, false),
            RowActivation::Select
        );
    }
}
