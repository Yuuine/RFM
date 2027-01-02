//! Toolbar dropdown model: row construction, keyboard navigation and the
//! shared menu/trigger geometry used by the toolbar and overlay layers.

use super::REMOTE_TOOLBAR_HEIGHT;
use crate::app::{AppShell, MenuAction, MenuKind};
use crate::config::ListDensity;
use crate::ui::icons::IconSlot;
use crate::ui::shell::titlebar::TAB_BAR_HEIGHT;
use crate::ui::style::palette::{REMOTE_TOP_BAR_HEIGHT, nav_width};

/// Breakpoint below which the workspace uses the compact navigation width
/// and toolbar padding.
pub(super) const COMPACT_BREAKPOINT: f32 = 1080.0;
/// Height of a toolbar button; dropdown anchors follow its bottom edge.
pub(super) const TOOLBAR_BUTTON_HEIGHT: f32 = 32.0;
/// Bottom padding of the toolbar (playground `.toolbar` padding-bottom).
pub(super) const TOOLBAR_BOTTOM_PADDING: f32 = 3.0;
const TOOLBAR_LEFT_PADDING: f32 = 18.0;
const TOOLBAR_COMPACT_LEFT_PADDING: f32 = 15.0;
const MENU_GAP: f32 = 4.0;
const PATH_FIELD_HEIGHT: f32 = 34.0;
/// Baseline width of the compact toolbar dropdowns (menus with shortcuts
/// widen when scaled text needs more room).
pub(crate) const TOOLBAR_MENU_WIDTH: f32 = 216.0;
/// Base font size of toolbar dropdown item labels (scaled via `font_px`).
pub(crate) const TOOLBAR_MENU_LABEL_SIZE: f32 = 13.0;
/// Base font size of toolbar dropdown shortcuts and section headings.
pub(crate) const TOOLBAR_MENU_META_SIZE: f32 = 12.0;
/// Space between label text and shortcut text in a natural-width row: flex
/// gap (8) plus the shortcut's left margin (10).
const TOOLBAR_MENU_SHORTCUT_GAP: f32 = 18.0;
/// Height of the `新建 ▾` dropdown (two 32 px rows, 4 px padding, border).
pub(crate) const TOOLBAR_NEW_MENU_HEIGHT: f32 = 74.0;
/// Height of one row in a compact toolbar dropdown.
pub(crate) const TOOLBAR_MENU_ITEM_HEIGHT: f32 = 32.0;
/// Height of a section heading inside a toolbar dropdown.
pub(crate) const TOOLBAR_MENU_SECTION_HEIGHT: f32 = 27.0;
const TOOLBAR_MENU_SEPARATOR_HEIGHT: f32 = 9.0;
const TOOLBAR_MENU_PADDING_Y: f32 = 8.0;
const MENU_BORDER_HEIGHT: f32 = 2.0;

/// Fixed horizontal chrome before the label of a shortcut row: menu border
/// (2), row margins (8), row padding (16), the leading icon
/// (`IconSlot::Menu`) and the first flex gap (8).
fn toolbar_menu_row_chrome() -> f32 {
    MENU_BORDER_HEIGHT + 8.0 + 16.0 + IconSlot::Menu.px() + 8.0
}

/// Horizontal padding of the toolbar (15 px on the compact layout).
pub(super) fn toolbar_left_padding(viewport_width: f32) -> f32 {
    if viewport_width <= COMPACT_BREAKPOINT {
        TOOLBAR_COMPACT_LEFT_PADDING
    } else {
        TOOLBAR_LEFT_PADDING
    }
}

/// Horizontal anchor for the toolbar's left-most dropdown (`新建`).
fn toolbar_menu_left(viewport_width: f32) -> f32 {
    nav_width(viewport_width) + toolbar_left_padding(viewport_width)
}

/// Vertical anchor for dropdowns attached to the 52 px remote toolbar:
/// title bar + navigation bar + centered 32 px button (above the 3 px bottom
/// padding) + 4 px gap.
fn toolbar_menu_top() -> f32 {
    TAB_BAR_HEIGHT
        + REMOTE_TOP_BAR_HEIGHT
        + (REMOTE_TOOLBAR_HEIGHT - TOOLBAR_BOTTOM_PADDING - TOOLBAR_BUTTON_HEIGHT) / 2.0
        + TOOLBAR_BUTTON_HEIGHT
        + MENU_GAP
}

/// Vertical anchor for the breadcrumb overflow dropdown attached to the
/// 34 px path field centered in the 56 px navigation bar.
pub(crate) fn breadcrumb_menu_top() -> f32 {
    TAB_BAR_HEIGHT
        + (REMOTE_TOP_BAR_HEIGHT - PATH_FIELD_HEIGHT) / 2.0
        + PATH_FIELD_HEIGHT
        + MENU_GAP
}

/// Anchor for a dropdown attached to a measured trigger box: the trigger's
/// left edge and its bottom edge plus [`MENU_GAP`], so a reconnect banner that
/// shifts the toolbar down also moves its menus.
pub(super) fn trigger_menu_anchor(left: f32, bottom: f32) -> (f32, f32) {
    (left, bottom + MENU_GAP)
}

/// Resolves a toolbar dropdown anchor from stored menu coordinates: a
/// measured trigger position wins, while zero/missing coordinates (for
/// example `新建`, which opens without a click anchor) use the layout-derived
/// fallback.
pub(crate) fn toolbar_menu_anchor(viewport_width: f32, x: f32, y: f32) -> (f32, f32) {
    if x > 0.0 && y > 0.0 {
        (x, y)
    } else {
        (toolbar_menu_left(viewport_width), toolbar_menu_top())
    }
}

/// Height of a compact toolbar dropdown rendering `rows`.
pub(crate) fn toolbar_menu_height(rows: &[ToolbarMenuRow]) -> f32 {
    MENU_BORDER_HEIGHT
        + TOOLBAR_MENU_PADDING_Y
        + rows
            .iter()
            .map(|row| match row {
                ToolbarMenuRow::Item { .. } => TOOLBAR_MENU_ITEM_HEIGHT,
                ToolbarMenuRow::Section(_) => TOOLBAR_MENU_SECTION_HEIGHT,
                ToolbarMenuRow::Separator => TOOLBAR_MENU_SEPARATOR_HEIGHT,
            })
            .sum::<f32>()
}

/// Width of a toolbar dropdown rendering `rows`: the 216 px baseline stays
/// fixed for check-mark-only menus, while a menu whose rows carry trailing
/// shortcuts grows once the scaled label plus shortcut no longer fit.
/// `measure(text, base_size)` returns the rendered text width in pixels at
/// the current font scale for a base font size.
pub(crate) fn toolbar_menu_width(
    rows: &[ToolbarMenuRow],
    measure: impl Fn(&str, f32) -> f32,
) -> f32 {
    let widest_shortcut_row = rows
        .iter()
        .filter_map(|row| match *row {
            ToolbarMenuRow::Item {
                label,
                shortcut: Some(shortcut),
                ..
            } => Some(
                toolbar_menu_row_chrome()
                    + TOOLBAR_MENU_SHORTCUT_GAP
                    + measure(label, TOOLBAR_MENU_LABEL_SIZE)
                    + measure(shortcut, TOOLBAR_MENU_META_SIZE),
            ),
            _ => None,
        })
        .fold(0.0, f32::max);
    widest_shortcut_row.ceil().max(TOOLBAR_MENU_WIDTH)
}

/// One row of a toolbar dropdown, shared by rendering and keyboard handling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolbarMenuRow {
    Item {
        key: &'static str,
        label: &'static str,
        shortcut: Option<&'static str>,
        action: MenuAction,
        enabled: bool,
        checked: bool,
    },
    Section(&'static str),
    Separator,
}

impl ToolbarMenuRow {
    /// Whether this row can be activated or highlighted.
    fn is_enabled(&self) -> bool {
        matches!(self, Self::Item { enabled: true, .. })
    }

    /// Whether this row represents the currently active option.
    fn is_checked(&self) -> bool {
        matches!(self, Self::Item { checked: true, .. })
    }

    /// Action dispatched by an enabled item row.
    fn action(&self) -> Option<MenuAction> {
        match self {
            Self::Item {
                action,
                enabled: true,
                ..
            } => Some(*action),
            _ => None,
        }
    }
}

/// Rows of the toolbar upload dropdown; all entries are disabled while a
/// native file dialog is open or the session is reconnecting.
fn toolbar_upload_rows(uploading: bool, reconnecting: bool) -> Vec<ToolbarMenuRow> {
    let enabled = !uploading && !reconnecting;
    vec![
        ToolbarMenuRow::Item {
            key: "upload-file",
            label: "上传文件",
            shortcut: Some("Ctrl+U"),
            action: MenuAction::UploadFile,
            enabled,
            checked: false,
        },
        ToolbarMenuRow::Item {
            key: "upload-folder",
            label: "上传文件夹",
            shortcut: Some("Ctrl+Shift+U"),
            action: MenuAction::UploadFolder,
            enabled,
            checked: false,
        },
        ToolbarMenuRow::Separator,
        ToolbarMenuRow::Item {
            key: "upload-paste",
            label: "粘贴上传",
            shortcut: Some("Ctrl+V"),
            action: MenuAction::PasteFromClipboard,
            enabled,
            checked: false,
        },
    ]
}

/// Rows of the toolbar view dropdown: row density plus the implemented
/// display toggles (no info panel entries).
fn toolbar_view_rows(
    show_hidden: bool,
    show_permission: bool,
    density: ListDensity,
) -> Vec<ToolbarMenuRow> {
    vec![
        ToolbarMenuRow::Section("列表密度"),
        ToolbarMenuRow::Item {
            key: "view-density-compact",
            label: "紧凑",
            shortcut: None,
            action: MenuAction::SetListDensity(ListDensity::Compact),
            enabled: true,
            checked: density == ListDensity::Compact,
        },
        ToolbarMenuRow::Item {
            key: "view-density-standard",
            label: "标准",
            shortcut: None,
            action: MenuAction::SetListDensity(ListDensity::Standard),
            enabled: true,
            checked: density == ListDensity::Standard,
        },
        ToolbarMenuRow::Item {
            key: "view-density-comfortable",
            label: "宽松",
            shortcut: None,
            action: MenuAction::SetListDensity(ListDensity::Comfortable),
            enabled: true,
            checked: density == ListDensity::Comfortable,
        },
        ToolbarMenuRow::Separator,
        ToolbarMenuRow::Item {
            key: "view-hidden",
            label: "显示隐藏文件",
            shortcut: None,
            action: MenuAction::ToggleShowHidden,
            enabled: true,
            checked: show_hidden,
        },
        ToolbarMenuRow::Item {
            key: "view-permission",
            label: "显示权限列",
            shortcut: None,
            action: MenuAction::TogglePermissionColumn,
            enabled: true,
            checked: show_permission,
        },
    ]
}

/// Initial keyboard highlight for a dropdown: the enabled checked row when
/// one exists (the active density in the View menu), otherwise the first
/// enabled row (Upload, where nothing is checked). Skips leading headings.
pub(super) fn first_toolbar_menu_highlight(rows: &[ToolbarMenuRow]) -> usize {
    rows.iter()
        .position(|row| row.is_enabled() && row.is_checked())
        .or_else(|| rows.iter().position(ToolbarMenuRow::is_enabled))
        .unwrap_or(0)
}

/// Moves the keyboard highlight across enabled rows, skipping section
/// headings, separators and disabled entries, wrapping at both ends.
/// Returns `None` when no row can be selected.
fn step_toolbar_menu_highlight(
    rows: &[ToolbarMenuRow],
    current: usize,
    forward: bool,
) -> Option<usize> {
    let enabled: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.is_enabled())
        .map(|(index, _)| index)
        .collect();
    if enabled.is_empty() {
        return None;
    }
    if forward {
        enabled
            .iter()
            .copied()
            .find(|&index| index > current)
            .or_else(|| enabled.first().copied())
    } else {
        enabled
            .iter()
            .rev()
            .copied()
            .find(|&index| index < current)
            .or_else(|| enabled.last().copied())
    }
}

/// Action of the currently highlighted row, if it is an enabled item.
fn highlighted_toolbar_action(rows: &[ToolbarMenuRow], highlight: usize) -> Option<MenuAction> {
    rows.get(highlight).and_then(ToolbarMenuRow::action)
}

/// Effective highlight after the pointer moves onto `hovered`: enabled rows
/// take over the highlight so the single rendered background and Enter agree
/// with the row under the pointer; headings, separators and disabled rows
/// leave the current highlight untouched.
pub(super) fn hover_toolbar_menu_highlight(
    rows: &[ToolbarMenuRow],
    current: usize,
    hovered: usize,
) -> usize {
    if rows.get(hovered).is_some_and(ToolbarMenuRow::is_enabled) {
        hovered
    } else {
        current
    }
}

/// Result of resolving a navigation key on an open toolbar dropdown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolbarMenuKeyOutcome {
    MoveTo(usize),
    Activate(MenuAction),
}

/// Resolves an unmodified Up/Down/Enter key against the visible rows.
pub(super) fn toolbar_menu_key(
    rows: &[ToolbarMenuRow],
    highlight: usize,
    key: &str,
) -> Option<ToolbarMenuKeyOutcome> {
    match key {
        "down" => {
            step_toolbar_menu_highlight(rows, highlight, true).map(ToolbarMenuKeyOutcome::MoveTo)
        }
        "up" => {
            step_toolbar_menu_highlight(rows, highlight, false).map(ToolbarMenuKeyOutcome::MoveTo)
        }
        "enter" => highlighted_toolbar_action(rows, highlight).map(ToolbarMenuKeyOutcome::Activate),
        _ => None,
    }
}

impl AppShell {
    /// Visible rows of a toolbar dropdown, shared by rendering and keyboard
    /// navigation.
    pub(crate) fn toolbar_menu_rows(&self, kind: &MenuKind) -> Vec<ToolbarMenuRow> {
        match kind {
            MenuKind::ToolbarUpload => toolbar_upload_rows(
                self.active.remote_ui.file_dialog_pending,
                self.active.ui.reconnect.is_some(),
            ),
            MenuKind::ToolbarView => toolbar_view_rows(
                self.active.remote.show_hidden,
                self.settings.settings().show_permission_column,
                self.settings.settings().list_density,
            ),
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MENU_GAP, TOOLBAR_MENU_LABEL_SIZE, TOOLBAR_MENU_META_SIZE, TOOLBAR_MENU_WIDTH,
        TOOLBAR_NEW_MENU_HEIGHT, ToolbarMenuKeyOutcome, ToolbarMenuRow, breadcrumb_menu_top,
        first_toolbar_menu_highlight, highlighted_toolbar_action, hover_toolbar_menu_highlight,
        step_toolbar_menu_highlight, toolbar_menu_anchor, toolbar_menu_height, toolbar_menu_key,
        toolbar_menu_left, toolbar_menu_row_chrome, toolbar_menu_top, toolbar_menu_width,
        toolbar_upload_rows, toolbar_view_rows, trigger_menu_anchor,
    };
    use crate::app::MenuAction;
    use crate::config::ListDensity;
    use crate::ui::icons::IconSlot;

    /// Fake rendered-text widths proportional to the font scale: CJK glyphs
    /// are 1 em wide and ASCII characters are 0.5 em (close to the real
    /// Segoe UI shortcut width).
    fn measured_at(scale: f32) -> impl Fn(&str, f32) -> f32 {
        move |text: &str, base_size: f32| {
            text.chars()
                .map(|ch| if ch.is_ascii() { 0.5 } else { 1.0 })
                .sum::<f32>()
                * base_size
                * scale
        }
    }

    type RowFields = (
        &'static str,
        &'static str,
        Option<&'static str>,
        MenuAction,
        bool,
        bool,
    );

    fn item(row: &ToolbarMenuRow) -> Option<RowFields> {
        match *row {
            ToolbarMenuRow::Item {
                key,
                label,
                shortcut,
                action,
                enabled,
                checked,
            } => Some((key, label, shortcut, action, enabled, checked)),
            ToolbarMenuRow::Section(_) | ToolbarMenuRow::Separator => None,
        }
    }

    fn checked_densities(rows: &[ToolbarMenuRow]) -> Vec<ListDensity> {
        rows.iter()
            .filter_map(|row| match *row {
                ToolbarMenuRow::Item {
                    action: MenuAction::SetListDensity(density),
                    enabled: true,
                    checked: true,
                    ..
                } => Some(density),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn toolbar_and_breadcrumb_menus_follow_the_workspace_chrome() {
        assert_eq!(toolbar_menu_top(), 42.0 + 56.0 + 8.5 + 32.0 + 4.0);
        assert_eq!(breadcrumb_menu_top(), 42.0 + 11.0 + 34.0 + 4.0);
        assert_eq!(toolbar_menu_left(1120.0), 196.0 + 18.0);
        assert_eq!(toolbar_menu_left(1081.0), 196.0 + 18.0);
        assert_eq!(toolbar_menu_left(1080.0), 177.0 + 15.0);
        assert_eq!(toolbar_menu_left(1040.0), 177.0 + 15.0);
    }

    #[test]
    fn compact_toolbar_menu_heights_match_their_rows() {
        assert_eq!(TOOLBAR_NEW_MENU_HEIGHT, 74.0);
        assert_eq!(
            toolbar_menu_height(&toolbar_view_rows(true, false, ListDensity::Standard)),
            206.0
        );
        assert_eq!(
            toolbar_menu_height(&toolbar_upload_rows(false, false)),
            115.0
        );
        assert!(toolbar_menu_top() > breadcrumb_menu_top());
    }

    #[test]
    fn upload_menu_width_stays_216_at_font_level_two_and_grows_when_needed() {
        let upload = toolbar_upload_rows(false, false);
        let scales = [13.0 / 14.0, 1.0, 15.0 / 14.0, 16.0 / 14.0, 17.0 / 14.0];
        let widths: Vec<f32> = scales
            .iter()
            .map(|&scale| toolbar_menu_width(&upload, measured_at(scale)))
            .collect();
        assert_eq!(widths[0], TOOLBAR_MENU_WIDTH);
        assert_eq!(widths[1], TOOLBAR_MENU_WIDTH);
        assert!(widths.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(widths[3] > widths[2]);
        assert!(widths[4] > widths[3]);
    }

    #[test]
    fn view_menu_width_remains_216_at_every_font_scale() {
        let view = toolbar_view_rows(true, false, ListDensity::Standard);
        for scale in [13.0 / 14.0, 1.0, 15.0 / 14.0, 16.0 / 14.0, 17.0 / 14.0] {
            assert_eq!(
                toolbar_menu_width(&view, measured_at(scale)),
                TOOLBAR_MENU_WIDTH
            );
        }
        assert_eq!(
            toolbar_menu_width(&[], measured_at(1.0)),
            TOOLBAR_MENU_WIDTH
        );
    }

    #[test]
    fn toolbar_menu_row_chrome_binds_the_menu_icon_slot() {
        assert_eq!(IconSlot::Menu.px(), 16.0);
        assert_eq!(toolbar_menu_row_chrome(), 50.0);
        assert_eq!(
            toolbar_menu_row_chrome(),
            2.0 + 8.0 + 16.0 + IconSlot::Menu.px() + 8.0
        );
    }

    #[test]
    fn max_font_upload_menu_keeps_at_least_16px_before_shortcut() {
        let upload = toolbar_upload_rows(false, false);
        let measure = measured_at(17.0 / 14.0);
        let width = toolbar_menu_width(&upload, &measure);
        let label = measure("上传文件夹", TOOLBAR_MENU_LABEL_SIZE);
        let shortcut = measure("Ctrl+Shift+U", TOOLBAR_MENU_META_SIZE);
        let gap = width - toolbar_menu_row_chrome() - label - shortcut;
        assert!(gap >= 16.0, "max-font shortcut gap is {gap}px");
        let baseline_gap = TOOLBAR_MENU_WIDTH - toolbar_menu_row_chrome() - label - shortcut;
        assert!(
            baseline_gap < 16.0,
            "the fixed 216 px baseline reproduces the cramped gap ({baseline_gap}px)"
        );
    }

    #[test]
    fn toolbar_menu_anchor_prefers_measured_trigger_below_reconnect_banner() {
        let fallback = (toolbar_menu_left(1120.0), toolbar_menu_top());
        assert_eq!(toolbar_menu_anchor(1120.0, 0.0, 0.0), fallback);
        assert_eq!(toolbar_menu_anchor(1120.0, 300.0, 0.0), fallback);

        let banner_shift = 40.0;
        let trigger_bottom = toolbar_menu_top() + banner_shift - MENU_GAP;
        assert_eq!(
            trigger_menu_anchor(300.0, trigger_bottom),
            (300.0, toolbar_menu_top() + banner_shift)
        );
        assert_eq!(
            toolbar_menu_anchor(1120.0, 300.0, trigger_bottom + MENU_GAP),
            (300.0, toolbar_menu_top() + banner_shift)
        );
        assert!(toolbar_menu_top() + banner_shift > toolbar_menu_top());
    }

    #[test]
    fn upload_menu_lists_file_folder_and_paste_with_shortcuts() {
        let rows = toolbar_upload_rows(false, false);
        assert_eq!(rows.len(), 4);
        assert_eq!(
            item(&rows[0]),
            Some((
                "upload-file",
                "上传文件",
                Some("Ctrl+U"),
                MenuAction::UploadFile,
                true,
                false,
            ))
        );
        assert_eq!(
            item(&rows[1]),
            Some((
                "upload-folder",
                "上传文件夹",
                Some("Ctrl+Shift+U"),
                MenuAction::UploadFolder,
                true,
                false,
            ))
        );
        assert_eq!(rows[2], ToolbarMenuRow::Separator);
        assert_eq!(
            item(&rows[3]),
            Some((
                "upload-paste",
                "粘贴上传",
                Some("Ctrl+V"),
                MenuAction::PasteFromClipboard,
                true,
                false,
            ))
        );

        for rows in [
            toolbar_upload_rows(true, false),
            toolbar_upload_rows(false, true),
        ] {
            let items: Vec<RowFields> = rows.iter().filter_map(item).collect();
            assert_eq!(items.len(), 3);
            assert!(items.iter().all(|(_, _, _, _, enabled, _)| !enabled));
            assert!(rows.iter().all(|row| match row {
                ToolbarMenuRow::Item { .. } => row.action().is_none(),
                ToolbarMenuRow::Section(_) | ToolbarMenuRow::Separator => true,
            }));
        }
    }

    #[test]
    fn view_menu_offers_density_choices_and_display_toggles() {
        let rows = toolbar_view_rows(true, false, ListDensity::Standard);
        assert_eq!(rows.len(), 7);
        assert_eq!(rows[0], ToolbarMenuRow::Section("列表密度"));
        assert_eq!(
            item(&rows[1]),
            Some((
                "view-density-compact",
                "紧凑",
                None,
                MenuAction::SetListDensity(ListDensity::Compact),
                true,
                false,
            ))
        );
        assert_eq!(
            item(&rows[2]),
            Some((
                "view-density-standard",
                "标准",
                None,
                MenuAction::SetListDensity(ListDensity::Standard),
                true,
                true,
            ))
        );
        assert_eq!(
            item(&rows[3]),
            Some((
                "view-density-comfortable",
                "宽松",
                None,
                MenuAction::SetListDensity(ListDensity::Comfortable),
                true,
                false,
            ))
        );
        assert_eq!(rows[4], ToolbarMenuRow::Separator);
        assert_eq!(
            item(&rows[5]),
            Some((
                "view-hidden",
                "显示隐藏文件",
                None,
                MenuAction::ToggleShowHidden,
                true,
                true,
            ))
        );
        assert_eq!(
            item(&rows[6]),
            Some((
                "view-permission",
                "显示权限列",
                None,
                MenuAction::TogglePermissionColumn,
                true,
                false,
            ))
        );

        let compact = toolbar_view_rows(false, true, ListDensity::Compact);
        assert_eq!(item(&compact[1]).map(|fields| fields.5), Some(true));
        assert_eq!(item(&compact[2]).map(|fields| fields.5), Some(false));
        assert_eq!(item(&compact[3]).map(|fields| fields.5), Some(false));
        assert_eq!(item(&compact[5]).map(|fields| fields.5), Some(false));
        assert_eq!(item(&compact[6]).map(|fields| fields.5), Some(true));

        let comfortable = toolbar_view_rows(true, false, ListDensity::Comfortable);
        assert_eq!(item(&comfortable[1]).map(|fields| fields.5), Some(false));
        assert_eq!(item(&comfortable[2]).map(|fields| fields.5), Some(false));
        assert_eq!(item(&comfortable[3]).map(|fields| fields.5), Some(true));
    }

    #[test]
    fn initial_highlight_follows_the_checked_view_density_and_upload_fallback() {
        assert_eq!(
            first_toolbar_menu_highlight(&toolbar_upload_rows(false, false)),
            0
        );
        assert_eq!(
            first_toolbar_menu_highlight(&toolbar_upload_rows(true, false)),
            0
        );
        for (density, expected) in [
            (ListDensity::Compact, 1),
            (ListDensity::Standard, 2),
            (ListDensity::Comfortable, 3),
        ] {
            let view = toolbar_view_rows(true, true, density);
            assert_eq!(first_toolbar_menu_highlight(&view), expected);
        }
    }

    #[test]
    fn view_menu_density_transitions_and_reopen_use_the_actual_selection() {
        let tiers = [
            (ListDensity::Compact, 1usize),
            (ListDensity::Standard, 2),
            (ListDensity::Comfortable, 3),
        ];
        for &(start, start_index) in &tiers {
            for &(target, target_index) in &tiers {
                // Reopening after a tab switch rebuilds rows from the shared
                // density setting, with only that density checked.
                let rows = toolbar_view_rows(true, true, start);
                assert_eq!(checked_densities(&rows), vec![start]);
                let mut highlight = first_toolbar_menu_highlight(&rows);
                assert_eq!(highlight, start_index);

                let key = if target_index > start_index {
                    "down"
                } else {
                    "up"
                };
                for _ in 0..start_index.abs_diff(target_index) {
                    match toolbar_menu_key(&rows, highlight, key) {
                        Some(ToolbarMenuKeyOutcome::MoveTo(next)) => highlight = next,
                        other => panic!("expected MoveTo, got {other:?}"),
                    }
                }
                assert_eq!(highlight, target_index);
                // Moving the keyboard highlight never changes checked state.
                assert_eq!(checked_densities(&rows), vec![start]);
                assert_eq!(
                    toolbar_menu_key(&rows, highlight, "enter"),
                    Some(ToolbarMenuKeyOutcome::Activate(MenuAction::SetListDensity(
                        target
                    )))
                );

                // Applying closes the menu; the next open reflects the new
                // density as both the sole checked and initial highlighted row.
                let reopened = toolbar_view_rows(true, true, target);
                assert_eq!(checked_densities(&reopened), vec![target]);
                assert_eq!(first_toolbar_menu_highlight(&reopened), target_index);
            }
        }
    }

    #[test]
    fn pointer_hover_syncs_highlight_for_view_and_upload_menus() {
        let rows = toolbar_view_rows(true, true, ListDensity::Standard);
        let initial = first_toolbar_menu_highlight(&rows);
        assert_eq!(initial, 2);

        // Moving onto the Compact row moves the single actual highlight there;
        // Enter follows it instead of the old checked-density index.
        let hovered = hover_toolbar_menu_highlight(&rows, initial, 1);
        assert_eq!(hovered, 1);
        assert_eq!(
            toolbar_menu_key(&rows, hovered, "enter"),
            Some(ToolbarMenuKeyOutcome::Activate(MenuAction::SetListDensity(
                ListDensity::Compact
            )))
        );
        assert_eq!(checked_densities(&rows), vec![ListDensity::Standard]);

        // Keyboard navigation continues from the hover-synced index.
        let after_down = match toolbar_menu_key(&rows, hovered, "down") {
            Some(ToolbarMenuKeyOutcome::MoveTo(next)) => next,
            other => panic!("expected MoveTo, got {other:?}"),
        };
        assert_eq!(after_down, 2);
        assert_eq!(
            toolbar_menu_key(&rows, after_down, "enter"),
            Some(ToolbarMenuKeyOutcome::Activate(MenuAction::SetListDensity(
                ListDensity::Standard
            )))
        );
        assert_eq!(
            toolbar_menu_key(&rows, after_down, "up"),
            Some(ToolbarMenuKeyOutcome::MoveTo(1))
        );

        // Headings, separators, out-of-range indices and disabled rows keep the
        // current highlight (and never change checked state).
        assert_eq!(hover_toolbar_menu_highlight(&rows, after_down, 0), 2);
        assert_eq!(hover_toolbar_menu_highlight(&rows, after_down, 4), 2);
        assert_eq!(hover_toolbar_menu_highlight(&rows, after_down, 99), 2);
        let disabled = toolbar_upload_rows(true, false);
        assert_eq!(hover_toolbar_menu_highlight(&disabled, 0, 2), 0);
        assert_eq!(hover_toolbar_menu_highlight(&disabled, 0, 3), 0);

        // Shared Upload menu: hovering enabled rows syncs the highlight and
        // Enter activates that row; the separator leaves it untouched.
        let upload = toolbar_upload_rows(false, false);
        assert_eq!(hover_toolbar_menu_highlight(&upload, 0, 2), 0);
        assert_eq!(hover_toolbar_menu_highlight(&upload, 0, 3), 3);
        assert_eq!(
            toolbar_menu_key(&upload, 3, "enter"),
            Some(ToolbarMenuKeyOutcome::Activate(
                MenuAction::PasteFromClipboard
            ))
        );
        let hovered_file = hover_toolbar_menu_highlight(&upload, 3, 0);
        assert_eq!(hovered_file, 0);
        assert_eq!(
            toolbar_menu_key(&upload, hovered_file, "enter"),
            Some(ToolbarMenuKeyOutcome::Activate(MenuAction::UploadFile))
        );
    }

    #[test]
    fn view_display_toggles_and_upload_menu_do_not_steal_the_initial_highlight() {
        for (hidden, permission) in [(false, false), (true, false), (false, true), (true, true)] {
            for (density, expected) in [
                (ListDensity::Compact, 1),
                (ListDensity::Standard, 2),
                (ListDensity::Comfortable, 3),
            ] {
                let rows = toolbar_view_rows(hidden, permission, density);
                assert_eq!(first_toolbar_menu_highlight(&rows), expected);
                assert_eq!(checked_densities(&rows), vec![density]);
                assert_eq!(item(&rows[5]).map(|fields| fields.5), Some(hidden));
                assert_eq!(item(&rows[6]).map(|fields| fields.5), Some(permission));
            }
        }

        let upload = toolbar_upload_rows(false, false);
        assert_eq!(first_toolbar_menu_highlight(&upload), 0);
        assert!(upload.iter().all(|row| !row.is_checked()));
        assert_eq!(
            first_toolbar_menu_highlight(&toolbar_upload_rows(true, false)),
            0
        );
        assert_eq!(
            first_toolbar_menu_highlight(&toolbar_upload_rows(false, true)),
            0
        );
    }

    #[test]
    fn view_menu_escape_and_navigation_leave_density_unchanged() {
        let rows = toolbar_view_rows(false, false, ListDensity::Standard);
        let highlight = first_toolbar_menu_highlight(&rows);
        assert_eq!(highlight, 2);
        assert_eq!(toolbar_menu_key(&rows, highlight, "escape"), None);
        assert_eq!(toolbar_menu_key(&rows, highlight, "left"), None);
        assert_eq!(
            toolbar_menu_key(&rows, highlight, "down"),
            Some(ToolbarMenuKeyOutcome::MoveTo(3))
        );
        assert_eq!(checked_densities(&rows), vec![ListDensity::Standard]);
        assert_eq!(item(&rows[highlight]).map(|fields| fields.5), Some(true));
        assert_eq!(item(&rows[3]).map(|fields| fields.5), Some(false));
    }

    #[test]
    fn highlight_step_skips_separators_and_disabled_rows() {
        let rows = toolbar_upload_rows(false, false);
        assert_eq!(step_toolbar_menu_highlight(&rows, 0, true), Some(1));
        assert_eq!(step_toolbar_menu_highlight(&rows, 1, true), Some(3));
        assert_eq!(step_toolbar_menu_highlight(&rows, 3, true), Some(0));
        assert_eq!(step_toolbar_menu_highlight(&rows, 0, false), Some(3));
        assert_eq!(step_toolbar_menu_highlight(&rows, 3, false), Some(1));
        assert_eq!(step_toolbar_menu_highlight(&rows, 2, true), Some(3));
        assert_eq!(step_toolbar_menu_highlight(&rows, 2, false), Some(1));
        assert_eq!(step_toolbar_menu_highlight(&rows, 9, true), Some(0));
        assert_eq!(step_toolbar_menu_highlight(&rows, 9, false), Some(3));

        let disabled = toolbar_upload_rows(true, false);
        assert_eq!(step_toolbar_menu_highlight(&disabled, 0, true), None);
        assert_eq!(step_toolbar_menu_highlight(&disabled, 0, false), None);
        assert_eq!(highlighted_toolbar_action(&disabled, 0), None);

        let view = toolbar_view_rows(true, false, ListDensity::Standard);
        assert_eq!(step_toolbar_menu_highlight(&view, 0, true), Some(1));
        assert_eq!(step_toolbar_menu_highlight(&view, 3, true), Some(5));
        assert_eq!(step_toolbar_menu_highlight(&view, 6, true), Some(1));
        assert_eq!(step_toolbar_menu_highlight(&view, 1, false), Some(6));
        assert_eq!(step_toolbar_menu_highlight(&view, 5, false), Some(3));
    }

    #[test]
    fn toolbar_menu_keys_move_and_activate_the_highlighted_action() {
        let rows = toolbar_upload_rows(false, false);
        assert_eq!(
            toolbar_menu_key(&rows, 0, "down"),
            Some(ToolbarMenuKeyOutcome::MoveTo(1))
        );
        assert_eq!(
            toolbar_menu_key(&rows, 1, "down"),
            Some(ToolbarMenuKeyOutcome::MoveTo(3))
        );
        assert_eq!(
            toolbar_menu_key(&rows, 0, "up"),
            Some(ToolbarMenuKeyOutcome::MoveTo(3))
        );
        assert_eq!(
            toolbar_menu_key(&rows, 0, "enter"),
            Some(ToolbarMenuKeyOutcome::Activate(MenuAction::UploadFile))
        );
        assert_eq!(
            toolbar_menu_key(&rows, 3, "enter"),
            Some(ToolbarMenuKeyOutcome::Activate(
                MenuAction::PasteFromClipboard
            ))
        );
        assert_eq!(toolbar_menu_key(&rows, 2, "enter"), None);
        assert_eq!(toolbar_menu_key(&rows, 0, "escape"), None);
        assert_eq!(
            highlighted_toolbar_action(&rows, 1),
            Some(MenuAction::UploadFolder)
        );

        let view = toolbar_view_rows(false, true, ListDensity::Standard);
        let first = first_toolbar_menu_highlight(&view);
        assert_eq!(first, 2);
        assert_eq!(
            toolbar_menu_key(&view, first, "enter"),
            Some(ToolbarMenuKeyOutcome::Activate(MenuAction::SetListDensity(
                ListDensity::Standard
            )))
        );
        assert_eq!(
            toolbar_menu_key(&view, first, "down"),
            Some(ToolbarMenuKeyOutcome::MoveTo(3))
        );
        assert_eq!(
            toolbar_menu_key(&view, first, "up"),
            Some(ToolbarMenuKeyOutcome::MoveTo(1))
        );
        assert_eq!(
            toolbar_menu_key(&view, 1, "enter"),
            Some(ToolbarMenuKeyOutcome::Activate(MenuAction::SetListDensity(
                ListDensity::Compact
            )))
        );
        assert_eq!(
            toolbar_menu_key(&view, 2, "enter"),
            Some(ToolbarMenuKeyOutcome::Activate(MenuAction::SetListDensity(
                ListDensity::Standard
            )))
        );
        assert_eq!(
            toolbar_menu_key(&view, 3, "enter"),
            Some(ToolbarMenuKeyOutcome::Activate(MenuAction::SetListDensity(
                ListDensity::Comfortable
            )))
        );
        assert_eq!(
            toolbar_menu_key(&view, 5, "enter"),
            Some(ToolbarMenuKeyOutcome::Activate(
                MenuAction::ToggleShowHidden
            ))
        );
        assert_eq!(
            toolbar_menu_key(&view, 6, "enter"),
            Some(ToolbarMenuKeyOutcome::Activate(
                MenuAction::TogglePermissionColumn
            ))
        );
        assert_eq!(toolbar_menu_key(&view, 0, "enter"), None);
        assert_eq!(toolbar_menu_key(&view, 4, "enter"), None);
        assert_eq!(
            toolbar_menu_key(&view, 0, "down"),
            Some(ToolbarMenuKeyOutcome::MoveTo(1))
        );
        assert_eq!(
            toolbar_menu_key(&view, 3, "down"),
            Some(ToolbarMenuKeyOutcome::MoveTo(5))
        );
        assert_eq!(
            toolbar_menu_key(&view, 6, "down"),
            Some(ToolbarMenuKeyOutcome::MoveTo(1))
        );
        assert_eq!(
            toolbar_menu_key(&view, 1, "up"),
            Some(ToolbarMenuKeyOutcome::MoveTo(6))
        );
    }
}
