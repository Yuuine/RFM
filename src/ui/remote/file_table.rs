use gpui_kit::component::h_flex;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::AppShell;
use crate::config::{ColumnWidths, PermissionFormat};
use crate::sftp::{EntryKind, FsEntry, SearchHit};
use crate::ui::components::spinner;
use crate::ui::icons::{IconSlot, UiIcon, entry_icon, icon as render_icon};
use crate::ui::remote::files::{
    Column, MAX_COLUMN_WIDTH, MIN_COLUMN_WIDTH, format_entry_mode, format_entry_modified,
    format_entry_size,
};
use crate::ui::remote::search::{find_match_ranges, hit_dir_label, match_highlight_style};
use crate::ui::style::font_scale::{current_scale, font_px};
use crate::ui::style::palette::*;

use super::scroll::{ROW_INSET, list_viewport_width, row_right_inset};
use super::state::ColumnResizeOrigin;

/// Small drag payload for resizing a list header column.
#[derive(Clone)]
struct ColumnResizeDrag(Column);

impl Render for ColumnResizeDrag {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

/// File/search table header height (Playground `.head`: 34 px).
pub(super) const FILE_HEADER_HEIGHT: f32 = 34.0;
/// Selection surface border width (Playground `.data::before` inset ring).
pub(super) const ROW_SURFACE_BORDER: f32 = 1.0;
/// Selection surface corner radius (Playground `border-radius: 5px`).
const ROW_SELECTION_RADIUS: f32 = 5.0;
/// Horizontal cell padding shared by header labels and row cells.
const ROW_CELL_PADDING_X: f32 = 12.0;
/// Right padding of the right-aligned size column.
const ROW_SIZE_PADDING_RIGHT: f32 = 19.0;
/// Inline name editor horizontal padding (Playground `.name.editing`).
const INLINE_EDIT_PADDING_X: f32 = 8.0;
/// Narrow inline name editor horizontal padding (Playground container query).
const INLINE_EDIT_PADDING_X_COMPACT: f32 = 4.0;
/// Name width below which the inline editor switches to the compact padding
/// so the input keeps a usable width inside a narrow name column.
const INLINE_EDIT_COMPACT_BREAKPOINT: f32 = 80.0 + 2.0 * INLINE_EDIT_PADDING_X;
/// Inline editor height (Playground `.inline-input`).
const INLINE_INPUT_HEIGHT: f32 = 24.0;
/// Width of the header cell resize handle.
const RESIZE_HANDLE_WIDTH: f32 = 6.0;
/// Height of the resize handle indicator line.
const RESIZE_HANDLE_HEIGHT: f32 = 16.0;
/// Width of a header column separator.
const HEADER_SEPARATOR_HEIGHT: f32 = 13.0;
/// Smallest track width ever rendered, matching the cell `.max(24.)` floor.
const MIN_RENDERED_COLUMN_WIDTH: f32 = 24.0;
/// Minimum width the renderer keeps for a stored name column while other
/// tracks are oversized. A narrower saved name column is never shrunk below
/// its stored width.
const PROTECTED_NAME_MIN_WIDTH: f32 = 200.0;
/// Default column widths shared with `ColumnWidths::default()`.
const DEFAULT_NAME_WIDTH: f32 = 400.0;
const DEFAULT_SIZE_WIDTH: f32 = 92.0;
const DEFAULT_MODIFIED_WIDTH: f32 = 136.0;
const DEFAULT_PERMISSION_WIDTH: f32 = 108.0;
const DEFAULT_KIND_WIDTH: f32 = 88.0;
/// Upper bounds for the fixed search-result tracks so extreme saved widths
/// still leave room for the flexible name/location columns at 1040 px.
const SEARCH_MODIFIED_MAX_WIDTH: f32 = 320.0;
const SEARCH_SIZE_MAX_WIDTH: f32 = 200.0;
/// Minimum width kept for each flexible search column (name/location) when
/// the list narrows for an open details panel.
const SEARCH_FLEX_COLUMN_MIN_WIDTH: f32 = 120.0;
/// Tolerance for recognizing an untouched default column width.
const DEFAULT_WIDTH_EPSILON: f32 = 0.005;

/// Row/table colours ported from Playground `FileTable.vue`.
const HEADER_BG: u32 = 0xF8FAFD;
const HEADER_BORDER: u32 = 0xE8ECF2;
const HEADER_SEPARATOR: u32 = 0xE3E8EF;
const HEADER_TEXT: u32 = 0x637086;
const HEADER_ACTIVE_TEXT: u32 = 0x35455E;
const HEADER_HOVER_BG: u32 = 0xF1F4F8;
const HEADER_ACTIVE_BG: u32 = 0xE7EBF2;
const RESIZE_HANDLE_HOVER: u32 = 0xC7D2E2;
const ROW_HOVER_BG: u32 = 0xF4F6FA;
const ROW_SELECTED_BG: u32 = 0xDCEAFF;
const ROW_SELECTED_HOVER_BG: u32 = 0xD5E6FF;
const ROW_NAME_TEXT: u32 = 0x1B2639;
const ROW_SELECTED_NAME_TEXT: u32 = 0x144FBB;
const ROW_AUX_TEXT: u32 = 0x607087;
const ROW_SELECTED_TEXT: u32 = 0x39587F;
const ROW_SELECTED_SIZE_TEXT: u32 = 0x35567E;

/// Header content inset matching the selection-surface inset plus its 1 px
/// border (Playground `.head, .data { padding: 0 10px }`).
const ROW_CONTENT_INSET: f32 = ROW_INSET + ROW_SURFACE_BORDER;

/// Height of a row's selection surface: one pixel inset on top and bottom.
fn row_surface_height(row_height: f32) -> f32 {
    (row_height - 2.0 * ROW_SURFACE_BORDER).max(0.0)
}

/// Width available to the visible file-table column tracks at draw time.
pub(super) fn file_table_content_width(
    viewport_width: f32,
    scrollbar_visible: bool,
    details_width: f32,
) -> f32 {
    let list_width = list_viewport_width(viewport_width, details_width);
    let right_inset = row_right_inset(scrollbar_visible) + ROW_SURFACE_BORDER;
    (list_width - ROW_CONTENT_INSET - right_inset).max(0.0)
}

fn default_column_width(column: Column) -> f32 {
    match column {
        Column::Name => DEFAULT_NAME_WIDTH,
        Column::Size => DEFAULT_SIZE_WIDTH,
        Column::Modified => DEFAULT_MODIFIED_WIDTH,
        Column::Permission => DEFAULT_PERMISSION_WIDTH,
        Column::Kind => DEFAULT_KIND_WIDTH,
    }
}

/// Growth above the level-2 font scale (`scale - 1`), clamped to zero for
/// smaller levels and non-finite values.
fn font_growth(scale: f32) -> f32 {
    if scale.is_finite() {
        (scale - 1.0).max(0.0)
    } else {
        0.0
    }
}

/// Readable minimum track widths at larger font levels. The slopes are
/// chosen over the default widths so that at levels 4/5 (16/17 px base) the
/// worst supported UI fonts still fit `YYYY-MM-DD HH:MM`, the 10-character
/// `drwxr-xr-x` mode in the widest bundled mono preset, `1023.9 KB`, and
/// common type labels including `Rust 文件`, `YAML 配置` and `Python 文件`.
fn readable_column_min(column: Column, growth: f32) -> f32 {
    let (base, slope) = match column {
        Column::Name => (DEFAULT_NAME_WIDTH, 0.0),
        Column::Size => (DEFAULT_SIZE_WIDTH, 96.0),
        Column::Modified => (DEFAULT_MODIFIED_WIDTH, 128.0),
        Column::Permission => (DEFAULT_PERMISSION_WIDTH, 80.0),
        Column::Kind => (DEFAULT_KIND_WIDTH, 170.0),
    };
    (base + slope * growth).ceil()
}

fn is_default_column_width(column: Column, stored: f32) -> bool {
    (stored - default_column_width(column)).abs() <= DEFAULT_WIDTH_EPSILON
}

/// Preferred render width for a non-name column. Untouched default tracks
/// grow with larger font levels so their metadata stays readable; customized
/// widths are kept as saved (capped only by the absolute render floor).
fn preferred_column_width(column: Column, stored: f32, growth: f32) -> f32 {
    let stored = stored.max(MIN_RENDERED_COLUMN_WIDTH);
    if growth > 0.0 && is_default_column_width(column, stored) {
        stored.max(readable_column_min(column, growth))
    } else {
        stored
    }
}

/// Width a non-name column shrinks toward first: its readable width at the
/// current font level, capped by its own preferred width so a deliberately
/// narrow custom column is left untouched.
fn shrink_floor_width(column: Column, preferred: f32, growth: f32) -> f32 {
    let readable = if growth > 0.0 {
        readable_column_min(column, growth)
    } else {
        default_column_width(column)
    };
    preferred.min(readable)
}

fn rendered_column_width(widths: &ColumnWidths, column: Column) -> f32 {
    column.width(widths).max(MIN_RENDERED_COLUMN_WIDTH)
}

/// Rendered-floor widths for every file-table track, computed once per list
/// render so row builders do not repeat per-column clamping.
pub(super) fn rendered_column_widths(widths: &ColumnWidths) -> ColumnWidths {
    ColumnWidths {
        name: rendered_column_width(widths, Column::Name),
        size: rendered_column_width(widths, Column::Size),
        modified: rendered_column_width(widths, Column::Modified),
        permission: rendered_column_width(widths, Column::Permission),
        kind: rendered_column_width(widths, Column::Kind),
    }
}

fn shrink_columns_toward_floors(
    values: &mut [f32; 4],
    floors: [f32; 4],
    visible: [bool; 4],
    overflow: &mut f32,
) {
    let mut total_excess = 0.0;
    for ((value, floor), visible) in values.iter().zip(floors).zip(visible) {
        if visible {
            total_excess += (*value - floor).max(0.0);
        }
    }
    if total_excess <= 0.0 || *overflow <= 0.0 {
        return;
    }
    let cut = (*overflow).min(total_excess);
    let ratio = (total_excess - cut) / total_excess;
    for ((value, floor), visible) in values.iter_mut().zip(floors).zip(visible) {
        if !visible {
            continue;
        }
        let excess = (*value - floor).max(0.0);
        if excess > 0.0 {
            *value = floor + excess * ratio;
        }
    }
    *overflow -= cut;
}

/// Render-time fit for stored column widths. Stored values are never
/// modified: oversized columns are reduced at draw time to keep every visible
/// column readable and on screen.
pub(super) fn fitted_column_widths(
    widths: ColumnWidths,
    show_permission: bool,
    available_width: f32,
) -> ColumnWidths {
    fitted_column_widths_at_scale(widths, show_permission, available_width, current_scale())
}

fn fitted_column_widths_at_scale(
    widths: ColumnWidths,
    show_permission: bool,
    available_width: f32,
    scale: f32,
) -> ColumnWidths {
    let growth = font_growth(scale);
    let mut name = widths.name.max(MIN_RENDERED_COLUMN_WIDTH);
    let mut size = preferred_column_width(Column::Size, widths.size, growth);
    let mut modified = preferred_column_width(Column::Modified, widths.modified, growth);
    let mut permission = preferred_column_width(Column::Permission, widths.permission, growth);
    let mut kind = preferred_column_width(Column::Kind, widths.kind, growth);
    let hidden_permission = widths.permission;

    let available = if available_width.is_finite() {
        available_width.max(0.0)
    } else {
        f32::INFINITY
    };
    let visible_total =
        name + size + modified + kind + if show_permission { permission } else { 0.0 };
    let mut overflow = (visible_total - available).max(0.0);

    // Keep the name column protected while oversized columns absorb pressure.
    if overflow > 0.0 {
        let name_floor = name.min(PROTECTED_NAME_MIN_WIDTH);
        let cut = overflow.min((name - name_floor).max(0.0));
        name -= cut;
        overflow -= cut;
    }
    // Shrink oversized non-name columns toward their readable floors.
    if overflow > 0.0 {
        let mut values = [size, modified, permission, kind];
        let floors = [
            shrink_floor_width(Column::Size, size, growth),
            shrink_floor_width(Column::Modified, modified, growth),
            shrink_floor_width(Column::Permission, permission, growth),
            shrink_floor_width(Column::Kind, kind, growth),
        ];
        shrink_columns_toward_floors(
            &mut values,
            floors,
            [true, true, show_permission, true],
            &mut overflow,
        );
        [size, modified, permission, kind] = values;
    }
    // Extreme widths may still need to shrink below the readable floor.
    if overflow > 0.0 {
        let mut values = [size, modified, permission, kind];
        shrink_columns_toward_floors(
            &mut values,
            [MIN_RENDERED_COLUMN_WIDTH; 4],
            [true, true, show_permission, true],
            &mut overflow,
        );
        [size, modified, permission, kind] = values;
    }
    // Only when even the absolute floors cannot fit does the name column
    // leave its protected floor, stopping at `MIN_COLUMN_WIDTH`.
    if overflow > 0.0 {
        let absolute_floor = MIN_COLUMN_WIDTH.min(name);
        let cut = overflow.min((name - absolute_floor).max(0.0));
        name -= cut;
    }

    ColumnWidths {
        name,
        size,
        modified,
        permission: if show_permission {
            permission
        } else {
            hidden_permission
        },
        kind,
    }
}

/// Fixed tracks of the recursive-search table, shared by header and rows.
/// Large font levels raise the readable minimums; extreme custom widths are
/// capped and, when the list narrows for the details panel, fitted so the
/// name/location columns keep a readable reserve. Stored widths are untouched.
pub(super) fn search_column_widths(
    widths: ColumnWidths,
    scale: f32,
    available_width: f32,
) -> (f32, f32) {
    let growth = font_growth(scale);
    let mut modified = preferred_column_width(Column::Modified, widths.modified, growth)
        .clamp(MIN_RENDERED_COLUMN_WIDTH, SEARCH_MODIFIED_MAX_WIDTH);
    let mut size = preferred_column_width(Column::Size, widths.size, growth)
        .clamp(MIN_RENDERED_COLUMN_WIDTH, SEARCH_SIZE_MAX_WIDTH);
    if available_width.is_finite() {
        let max_fixed = (available_width.max(0.0) - 2.0 * SEARCH_FLEX_COLUMN_MIN_WIDTH)
            .max(2.0 * MIN_RENDERED_COLUMN_WIDTH);
        let fixed_total = modified + size;
        let excess = (fixed_total - max_fixed).max(0.0);
        let shrinkable =
            (modified - MIN_RENDERED_COLUMN_WIDTH) + (size - MIN_RENDERED_COLUMN_WIDTH);
        let cut = excess.min(shrinkable);
        if cut > 0.0 && shrinkable > 0.0 {
            let ratio = (shrinkable - cut) / shrinkable;
            modified = MIN_RENDERED_COLUMN_WIDTH + (modified - MIN_RENDERED_COLUMN_WIDTH) * ratio;
            size = MIN_RENDERED_COLUMN_WIDTH + (size - MIN_RENDERED_COLUMN_WIDTH) * ratio;
        }
    }
    (modified, size)
}

/// Padding and input width for the inline name editor, kept inside the name
/// cell so the caret never moves into clipped space.
/// Maps a drag delta to a stored column width. Moving back to the original
/// handle position restores the saved width, and a scaled default track never
/// lands exactly on its default value (which would snap back to the scaled
/// minimum); movement past the width limits is clamped.
fn dragged_column_stored_width(
    column: Column,
    start_width: f32,
    stored_start_width: f32,
    delta: f32,
    scale: f32,
) -> f32 {
    let target = (start_width + delta).clamp(MIN_COLUMN_WIDTH, MAX_COLUMN_WIDTH);
    if (target - start_width).abs() <= 0.01 {
        stored_start_width
    } else if column != Column::Name
        && font_growth(scale) > 0.0
        && (target - default_column_width(column)).abs() <= DEFAULT_WIDTH_EPSILON
    {
        let default = default_column_width(column);
        if delta < 0.0 {
            default - 2.0 * DEFAULT_WIDTH_EPSILON
        } else {
            default + 2.0 * DEFAULT_WIDTH_EPSILON
        }
    } else {
        target
    }
}

fn inline_editor_layout(name_width: f32) -> (f32, f32) {
    let width = name_width.max(0.0);
    let padding = if width < INLINE_EDIT_COMPACT_BREAKPOINT {
        INLINE_EDIT_PADDING_X_COMPACT
    } else {
        INLINE_EDIT_PADDING_X
    };
    (padding, (width - 2.0 * padding).max(0.0))
}

/// 1 px vertical separator at the left of a header cell (after the first).
fn header_separator() -> Div {
    div()
        .absolute()
        .left_0()
        .top_0()
        .h_full()
        .w(px(1.))
        .flex()
        .items_center()
        .child(
            div()
                .w(px(1.))
                .h(px(HEADER_SEPARATOR_HEIGHT))
                .bg(rgb(HEADER_SEPARATOR)),
        )
}

impl AppShell {
    pub(super) fn render_search_file_header(&self, window: &Window) -> Stateful<Div> {
        let widths = self.active.remote.column_widths;
        let scrollbar_visible = self.current_scrollbar_geometry().is_some();
        let viewport_width = f32::from(window.viewport_size().width);
        let details_width = self.remote_details_width(viewport_width);
        let available_width =
            file_table_content_width(viewport_width, scrollbar_visible, details_width);
        let (modified_width, size_width) =
            search_column_widths(widths, current_scale(), available_width);
        let visual = crate::theme::visual();
        let label_size = font_px(visual.meta_size);
        let label = |text: &'static str| {
            div()
                .min_w_0()
                .truncate()
                .text_size(label_size)
                .text_color(rgb(HEADER_TEXT))
                .whitespace_nowrap()
                .child(text)
        };
        let mut header = h_flex()
            .id("remote-search-header")
            .w_full()
            .h(px(FILE_HEADER_HEIGHT))
            .flex_shrink_0()
            .pl(px(ROW_CONTENT_INSET))
            .pr(px(row_right_inset(scrollbar_visible) + ROW_SURFACE_BORDER))
            .bg(rgb(HEADER_BG))
            .border_t_1()
            .border_b_1()
            .border_color(rgb(HEADER_BORDER))
            .items_center()
            .child(
                h_flex()
                    .id("search-col-name")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .pl(px(ROW_CELL_PADDING_X))
                    .pr(px(ROW_CELL_PADDING_X))
                    .child(label("名称")),
            )
            .child(
                h_flex()
                    .id("search-col-location")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .px(px(ROW_CELL_PADDING_X))
                    .child(header_separator())
                    .child(label("位置")),
            )
            .child(
                h_flex()
                    .id("search-col-modified")
                    .relative()
                    .w(px(modified_width))
                    .h_full()
                    .flex_shrink_0()
                    .items_center()
                    .px(px(ROW_CELL_PADDING_X))
                    .child(header_separator())
                    .child(label("修改时间")),
            )
            .child(
                h_flex()
                    .id("search-col-size")
                    .relative()
                    .w(px(size_width))
                    .h_full()
                    .flex_shrink_0()
                    .items_center()
                    .justify_end()
                    .pl(px(ROW_CELL_PADDING_X))
                    .pr(px(ROW_SIZE_PADDING_RIGHT))
                    .child(header_separator())
                    .child(label("大小")),
            );
        header = header.overflow_hidden();
        header
    }

    pub(super) fn render_file_header(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let view = cx.entity();
        let sort = self.active.remote.sort;
        let scrollbar_visible = self.current_scrollbar_geometry().is_some();
        let show_permission = self.settings.settings().show_permission_column;
        let visual = crate::theme::visual();
        let label_size = font_px(visual.meta_size);
        let viewport_width = f32::from(window.viewport_size().width);
        let details_width = self.remote_details_width(viewport_width);
        let available_width =
            file_table_content_width(viewport_width, scrollbar_visible, details_width);
        let scale = current_scale();
        let widths = fitted_column_widths_at_scale(
            self.active.remote.column_widths,
            show_permission,
            available_width,
            scale,
        );
        let mut header = h_flex()
            .id("remote-file-header")
            .w_full()
            .h(px(FILE_HEADER_HEIGHT))
            .flex_shrink_0()
            .pl(px(ROW_CONTENT_INSET))
            .pr(px(row_right_inset(scrollbar_visible) + ROW_SURFACE_BORDER))
            .bg(rgb(HEADER_BG))
            .border_t_1()
            .border_b_1()
            .border_color(rgb(HEADER_BORDER))
            .items_center()
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let Some(origin) = this.active.remote_ui.column_resize.take() {
                        let widths = this.active.remote.column_widths;
                        let _ = origin;
                        this.persist_column_widths(widths, cx);
                    }
                }),
            )
            .on_drag_move(cx.listener(
                move |this, event: &DragMoveEvent<ColumnResizeDrag>, _window, cx| {
                    let Some(origin) = this.active.remote_ui.column_resize else {
                        return;
                    };
                    if event.drag(cx).0 != origin.column {
                        return;
                    }
                    let delta = f32::from(event.event.position.x) - origin.start_x;
                    let target_stored = dragged_column_stored_width(
                        origin.column,
                        origin.start_width,
                        origin.stored_start_width,
                        delta,
                        scale,
                    );
                    let current = this.active.remote.column_widths;
                    let current_resolved = fitted_column_widths_at_scale(
                        current,
                        show_permission,
                        available_width,
                        scale,
                    );
                    let current_effective = rendered_column_width(&current_resolved, origin.column);
                    let mut candidate = current;
                    *origin.column.width_mut(&mut candidate) = target_stored;
                    let candidate_resolved = fitted_column_widths_at_scale(
                        candidate,
                        show_permission,
                        available_width,
                        scale,
                    );
                    let candidate_effective =
                        rendered_column_width(&candidate_resolved, origin.column);
                    // Ignore movement past a fitted boundary so the stored
                    // value does not run ahead of the visible handle.
                    if (candidate_effective - current_effective).abs() > 0.01 {
                        this.active
                            .remote
                            .set_column_width(origin.column, target_stored);
                        cx.notify();
                    }
                },
            ));
        let columns = Column::ALL
            .into_iter()
            .filter(|column| *column != Column::Permission || show_permission);
        for (index, column) in columns.enumerate() {
            let width = rendered_column_width(&widths, column);
            let sort_col = column.sort_column();
            let active = sort_col == sort.column;
            let align_right = column == Column::Size;
            let cell_group: SharedString = format!("file-head-hover-{index}").into();
            let mut cell = h_flex()
                .id(format!("file-col-{index}"))
                .group(cell_group.clone())
                .relative()
                .w(px(width))
                .h_full()
                .flex_shrink_0()
                .items_center()
                .gap(px(5.))
                .pl(px(ROW_CELL_PADDING_X))
                .pr(px(if align_right {
                    ROW_SIZE_PADDING_RIGHT
                } else {
                    ROW_CELL_PADDING_X
                }));
            if column != Column::Name {
                cell = cell.child(header_separator());
            }
            if align_right {
                cell = cell.justify_end();
            }
            if let Some(sort_col) = sort_col {
                let view_sort = view.clone();
                cell = cell
                    .occlude()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HEADER_HOVER_BG)))
                    .active(|s| s.bg(rgb(HEADER_ACTIVE_BG)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, window, cx| {
                        view_sort.update(cx, |this, cx| this.toggle_sort(sort_col, window, cx));
                    });
            }
            let color = if active {
                HEADER_ACTIVE_TEXT
            } else {
                HEADER_TEXT
            };
            let weight = if active {
                FontWeight::SEMIBOLD
            } else {
                FontWeight::NORMAL
            };
            cell = cell.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(label_size)
                    .font_weight(weight)
                    .text_color(rgb(color))
                    .whitespace_nowrap()
                    .child(column.label()),
            );
            if active {
                cell = cell.child(
                    render_icon(
                        if sort.ascending {
                            UiIcon::Up
                        } else {
                            UiIcon::Down
                        },
                        IconSlot::Inline,
                    )
                    .flex_shrink_0()
                    .text_color(rgb(HEADER_ACTIVE_TEXT)),
                );
            }
            // Resize handle on the right edge of each column.
            let resize_col = column;
            let sort_click_guard = sort_col.is_some();
            let handle = div()
                .id(format!("file-col-resize-{index}"))
                .absolute()
                .right(px(0.))
                .top_0()
                .h_full()
                .w(px(RESIZE_HANDLE_WIDTH))
                .flex()
                .items_center()
                .justify_end()
                .pr(px(1.))
                .occlude()
                .cursor_col_resize()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _window, _cx| {
                        let _ = sort_click_guard;
                        let start_width = rendered_column_width(&widths, resize_col);
                        let stored_start_width =
                            resize_col.width(&this.active.remote.column_widths);
                        this.active.remote_ui.column_resize = Some(ColumnResizeOrigin {
                            column: resize_col,
                            start_x: f32::from(event.position.x),
                            start_width,
                            stored_start_width,
                        });
                    }),
                )
                .on_drag(ColumnResizeDrag(resize_col), |drag, _, _, cx| {
                    cx.stop_propagation();
                    cx.new(|_| drag.clone())
                })
                .on_mouse_up_out(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.finish_column_resize(cx)),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| this.finish_column_resize(cx)),
                )
                .child(
                    div()
                        .w(px(1.))
                        .h(px(RESIZE_HANDLE_HEIGHT))
                        .bg(rgba(0xC7D2E200))
                        .group_hover(cell_group, |s| s.bg(rgb(RESIZE_HANDLE_HOVER))),
                );
            cell = cell.child(handle);
            header = header.child(cell);
        }
        header.overflow_hidden()
    }
}

pub(super) struct InlineRowEdit {
    pub(super) input: Entity<InputState>,
    pub(super) pending: bool,
    pub(super) error: bool,
}

/// Row-invariant layout metrics shared by every visible file/search row in a
/// list render. Computed once per list instead of once per row.
#[derive(Clone, Copy)]
pub(super) struct RowMetrics {
    icon_size: f32,
    icon_gap: f32,
    body_size: Pixels,
    meta_size: Pixels,
    inline_body_size: Pixels,
}

impl RowMetrics {
    pub(super) fn current() -> Self {
        let visual = crate::theme::visual();
        Self {
            icon_size: visual.file_icon_size,
            icon_gap: visual.file_gap,
            body_size: font_px(visual.body_size),
            meta_size: font_px(visual.meta_size),
            inline_body_size: font_px(visual.body_size - 0.5),
        }
    }
}

fn display_name_shared(entry: &FsEntry) -> SharedString {
    match (&entry.kind, &entry.symlink_target) {
        (EntryKind::Symlink, Some(target)) if !target.is_empty() => {
            format!("{} → {}", entry.name, target).into()
        }
        _ => entry.name.as_str().into(),
    }
}

fn highlighted_shared(text: SharedString, query: &str) -> StyledText {
    if query.trim().is_empty() {
        return StyledText::new(text);
    }
    let ranges = find_match_ranges(text.as_str(), query);
    if ranges.is_empty() {
        return StyledText::new(text);
    }
    let style = match_highlight_style();
    StyledText::new(text).with_highlights(ranges.into_iter().map(move |range| (range, style)))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_file_row(
    view: &Entity<AppShell>,
    index: usize,
    entry: &FsEntry,
    selected: bool,
    deleting: bool,
    editing: Option<InlineRowEdit>,
    row_height: f32,
    widths: ColumnWidths,
    show_permission: bool,
    permission_format: PermissionFormat,
    mono: &SharedString,
    offset: i64,
    query: &str,
    scrollbar_visible: bool,
    metrics: RowMetrics,
) -> AnyElement {
    let RowMetrics {
        icon_size,
        icon_gap,
        body_size,
        meta_size,
        inline_body_size,
    } = metrics;
    let view_down = view.clone();
    let view_click = view.clone();
    let view_right = view.clone();
    let mut row = h_flex()
        .id(("file-row", index))
        .w_full()
        .h(px(row_height))
        .pl(px(ROW_INSET))
        .pr(px(row_right_inset(scrollbar_visible)))
        .items_center();
    let mut inner = h_flex()
        .id(("file-row-inner", index))
        .w_full()
        .h(px(row_surface_height(row_height)))
        .items_center()
        .rounded(px(ROW_SELECTION_RADIUS))
        .border_1()
        .border_color(if selected {
            rgb(SELECTED_ROW_BORDER)
        } else {
            rgba(0x00000000)
        })
        .bg(rgb(if selected { ROW_SELECTED_BG } else { WHITE }))
        .when(selected, |el| {
            el.hover(|s| s.bg(rgb(ROW_SELECTED_HOVER_BG)))
        })
        .when(!selected, |el| el.hover(|s| s.bg(rgb(ROW_HOVER_BG))))
        .block_mouse_except_scroll()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            view_down.update(cx, |this, cx| {
                window.focus(&this.root_focus, cx);
            });
        })
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            view_right.update(cx, |this, cx| {
                this.on_file_row_right_click(index, event.position.x, event.position.y, window, cx)
            });
        })
        .on_click(move |event, window, cx| {
            let modifiers = event.modifiers();
            let double = matches!(event, ClickEvent::Mouse(mouse) if mouse.down.click_count == 2);
            view_click.update(cx, |this, cx| {
                this.on_file_row_click(
                    index,
                    modifiers.control,
                    modifiers.shift,
                    double,
                    window,
                    cx,
                );
            });
        });

    // ---- name column ------------------------------------------------------
    let name_width = widths.name;
    let mut name_cell = h_flex()
        .id(("file-name", index))
        .w(px(name_width))
        .h_full()
        .flex_shrink_0()
        .items_center()
        .gap(px(icon_gap))
        .min_w_0()
        .overflow_hidden();
    if let Some(edit) = editing {
        let (inline_padding_x, inline_input_width) = inline_editor_layout(name_width);
        name_cell = name_cell.pl(px(inline_padding_x)).pr(px(inline_padding_x));
        let view_esc = view.clone();
        let input = Input::new(&edit.input)
            .id("remote-inline-input")
            .w(px(inline_input_width))
            .rounded(px(6.))
            .bg(rgb(WHITE))
            .border_color(rgb(if edit.error { DANGER } else { PRIMARY }))
            .text_color(rgb(ROW_NAME_TEXT))
            .text_size(inline_body_size)
            .line_height(px(22.))
            .disabled(edit.pending);
        let input = Styled::h(input, px(INLINE_INPUT_HEIGHT));
        name_cell = name_cell.child(
            div()
                // Keep clicks inside the editor from reaching the row's
                // focus-root handler (which would blur and cancel it).
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        view_esc.update(cx, |this, cx| this.cancel_inline_edit(window, cx));
                        cx.stop_propagation();
                    }
                })
                .child(input),
        );
    } else {
        name_cell = name_cell
            .pl(px(ROW_CELL_PADDING_X))
            .pr(px(ROW_CELL_PADDING_X));
        let icon_el = entry_icon(entry.kind, &entry.name, icon_size).into_any_element();
        let display = display_name_shared(entry);
        let name_tooltip = display.clone();
        name_cell = name_cell.child(icon_el).child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(body_size)
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(rgb(if deleting {
                    TEXT_DISABLED
                } else if selected {
                    ROW_SELECTED_NAME_TEXT
                } else {
                    ROW_NAME_TEXT
                }))
                .whitespace_nowrap()
                .truncate()
                .child(highlighted_shared(display, query)),
        );
        if deleting {
            name_cell = name_cell.child(spinner(("spinner-deleting", index), 12., rgb(PRIMARY)));
        }
        name_cell = name_cell
            .tooltip(move |window, cx| Tooltip::new(name_tooltip.clone()).build(window, cx));
    }
    inner = inner.child(name_cell);

    let size_text: SharedString = format_entry_size(entry).into();
    let modified_text: SharedString = format_entry_modified(entry, offset).into();
    let kind_text = crate::ui::icons::entry_type_label(entry.kind, &entry.name);

    // ---- size -------------------------------------------------------------
    let size_width = widths.size;
    let size_tooltip = size_text.clone();
    inner = inner.child(
        h_flex()
            .id(("file-size", index))
            .w(px(size_width))
            .h_full()
            .flex_shrink_0()
            .min_w_0()
            .items_center()
            .justify_end()
            .overflow_hidden()
            .pl(px(ROW_CELL_PADDING_X))
            .pr(px(ROW_SIZE_PADDING_RIGHT))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(meta_size)
                    .text_color(rgb(if selected {
                        ROW_SELECTED_SIZE_TEXT
                    } else {
                        ROW_AUX_TEXT
                    }))
                    .whitespace_nowrap()
                    .child(size_text),
            )
            .tooltip(move |window, cx| Tooltip::new(size_tooltip.clone()).build(window, cx)),
    );
    // ---- modified ---------------------------------------------------------
    let modified_width = widths.modified;
    let modified_tooltip = modified_text.clone();
    inner = inner.child(
        h_flex()
            .id(("file-modified", index))
            .w(px(modified_width))
            .h_full()
            .flex_shrink_0()
            .min_w_0()
            .items_center()
            .overflow_hidden()
            .px(px(ROW_CELL_PADDING_X))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(meta_size)
                    .text_color(rgb(if selected {
                        ROW_SELECTED_TEXT
                    } else {
                        ROW_AUX_TEXT
                    }))
                    .whitespace_nowrap()
                    .child(modified_text),
            )
            .tooltip(move |window, cx| Tooltip::new(modified_tooltip.clone()).build(window, cx)),
    );
    // ---- permissions ------------------------------------------------------
    if show_permission {
        let permission_text: SharedString = format_entry_mode(entry, permission_format).into();
        let permission_width = widths.permission;
        let permission_tooltip = permission_text.clone();
        inner = inner.child(
            h_flex()
                .id(("file-permission", index))
                .w(px(permission_width))
                .h_full()
                .flex_shrink_0()
                .min_w_0()
                .items_center()
                .overflow_hidden()
                .px(px(ROW_CELL_PADDING_X))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(mono.clone())
                        .text_size(meta_size)
                        .text_color(rgb(if selected {
                            ROW_SELECTED_TEXT
                        } else {
                            ROW_AUX_TEXT
                        }))
                        .whitespace_nowrap()
                        .child(permission_text),
                )
                .tooltip(move |window, cx| {
                    Tooltip::new(permission_tooltip.clone()).build(window, cx)
                }),
        );
    }
    // ---- type -------------------------------------------------------------
    let kind_width = widths.kind;
    inner = inner.child(
        h_flex()
            .id(("file-kind", index))
            .w(px(kind_width))
            .h_full()
            .flex_shrink_0()
            .min_w_0()
            .items_center()
            .overflow_hidden()
            .px(px(ROW_CELL_PADDING_X))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(meta_size)
                    .text_color(rgb(if selected {
                        ROW_SELECTED_TEXT
                    } else {
                        ROW_AUX_TEXT
                    }))
                    .whitespace_nowrap()
                    .child(kind_text),
            )
            .tooltip(move |window, cx| Tooltip::new(kind_text).build(window, cx)),
    );

    row = row.child(inner);
    row.into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn build_search_row(
    view: &Entity<AppShell>,
    index: usize,
    hit: &SearchHit,
    selected: bool,
    deleting: bool,
    row_height: f32,
    fixed_widths: (f32, f32),
    offset: i64,
    query: &str,
    scrollbar_visible: bool,
    metrics: RowMetrics,
) -> AnyElement {
    let RowMetrics {
        icon_size,
        icon_gap,
        body_size,
        meta_size,
        ..
    } = metrics;
    let (modified_width, size_width) = fixed_widths;
    let entry = &hit.entry;
    let relative_dir = &hit.relative_dir;
    let view_down = view.clone();
    let view_click = view.clone();
    let view_right = view.clone();
    let mut row = h_flex()
        .id(("search-row", index))
        .w_full()
        .h(px(row_height))
        .pl(px(ROW_INSET))
        .pr(px(row_right_inset(scrollbar_visible)))
        .items_center();
    let mut inner = h_flex()
        .id(("search-row-inner", index))
        .w_full()
        .h(px(row_surface_height(row_height)))
        .items_center()
        .rounded(px(ROW_SELECTION_RADIUS))
        .border_1()
        .border_color(if selected {
            rgb(SELECTED_ROW_BORDER)
        } else {
            rgba(0x00000000)
        })
        .bg(rgb(if selected { ROW_SELECTED_BG } else { WHITE }))
        .when(selected, |el| {
            el.hover(|s| s.bg(rgb(ROW_SELECTED_HOVER_BG)))
        })
        .when(!selected, |el| el.hover(|s| s.bg(rgb(ROW_HOVER_BG))))
        .block_mouse_except_scroll()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            view_down.update(cx, |this, cx| {
                window.focus(&this.root_focus, cx);
            });
        })
        .on_mouse_down(MouseButton::Right, move |event, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
            view_right.update(cx, |this, cx| {
                this.on_search_row_right_click(
                    index,
                    event.position.x,
                    event.position.y,
                    window,
                    cx,
                )
            });
        })
        .on_click(move |event, window, cx| {
            let modifiers = event.modifiers();
            let double = matches!(event, ClickEvent::Mouse(mouse) if mouse.down.click_count == 2);
            view_click.update(cx, |this, cx| {
                this.on_search_row_click(
                    index,
                    modifiers.control,
                    modifiers.shift,
                    double,
                    window,
                    cx,
                );
            });
        });

    // ---- name -------------------------------------------------------------
    let icon_el = entry_icon(entry.kind, &entry.name, icon_size).into_any_element();
    let display = display_name_shared(entry);
    let dir_label = hit_dir_label(relative_dir);
    let location_tooltip: SharedString = entry.path.as_str().into();
    let name_tooltip = location_tooltip.clone();
    let modified_text: SharedString = format_entry_modified(entry, offset).into();
    let modified_tooltip = modified_text.clone();
    let size_text: SharedString = format_entry_size(entry).into();
    let size_tooltip = size_text.clone();
    let mut name_cell = h_flex()
        .id(("search-name", index))
        .flex_1()
        .min_w_0()
        .h_full()
        .items_center()
        .gap(px(icon_gap))
        .overflow_hidden()
        .pl(px(ROW_CELL_PADDING_X))
        .pr(px(ROW_CELL_PADDING_X))
        .tooltip(move |window, cx| Tooltip::new(name_tooltip.clone()).build(window, cx))
        .child(icon_el)
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(body_size)
                .font_weight(if selected {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(rgb(if deleting {
                    TEXT_DISABLED
                } else if selected {
                    ROW_SELECTED_NAME_TEXT
                } else {
                    ROW_NAME_TEXT
                }))
                .whitespace_nowrap()
                .truncate()
                .child(highlighted_shared(display, query)),
        );
    if deleting {
        name_cell = name_cell.child(spinner(
            ("spinner-deleting-search", index),
            12.,
            rgb(PRIMARY),
        ));
    }
    inner = inner.child(name_cell);

    // ---- location ---------------------------------------------------------
    inner = inner.child(
        h_flex()
            .id(("search-location", index))
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .overflow_hidden()
            .px(px(ROW_CELL_PADDING_X))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(meta_size)
                    .text_color(rgb(if selected {
                        ROW_SELECTED_TEXT
                    } else {
                        ROW_AUX_TEXT
                    }))
                    .whitespace_nowrap()
                    .child(dir_label),
            )
            .tooltip(move |window, cx| Tooltip::new(location_tooltip.clone()).build(window, cx)),
    );
    // ---- modified ---------------------------------------------------------
    inner = inner.child(
        h_flex()
            .id(("search-modified", index))
            .w(px(modified_width))
            .h_full()
            .flex_shrink_0()
            .min_w_0()
            .items_center()
            .overflow_hidden()
            .px(px(ROW_CELL_PADDING_X))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(meta_size)
                    .text_color(rgb(if selected {
                        ROW_SELECTED_TEXT
                    } else {
                        ROW_AUX_TEXT
                    }))
                    .whitespace_nowrap()
                    .child(modified_text),
            )
            .tooltip(move |window, cx| Tooltip::new(modified_tooltip.clone()).build(window, cx)),
    );
    // ---- size -------------------------------------------------------------
    inner = inner.child(
        h_flex()
            .id(("search-size", index))
            .w(px(size_width))
            .h_full()
            .flex_shrink_0()
            .min_w_0()
            .items_center()
            .justify_end()
            .overflow_hidden()
            .pl(px(ROW_CELL_PADDING_X))
            .pr(px(ROW_SIZE_PADDING_RIGHT))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(meta_size)
                    .text_color(rgb(if selected {
                        ROW_SELECTED_SIZE_TEXT
                    } else {
                        ROW_AUX_TEXT
                    }))
                    .whitespace_nowrap()
                    .child(size_text),
            )
            .tooltip(move |window, cx| Tooltip::new(size_tooltip.clone()).build(window, cx)),
    );

    row = row.child(inner);
    row.into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{
        DEFAULT_KIND_WIDTH, DEFAULT_MODIFIED_WIDTH, DEFAULT_NAME_WIDTH, DEFAULT_PERMISSION_WIDTH,
        DEFAULT_SIZE_WIDTH, FILE_HEADER_HEIGHT, INLINE_EDIT_PADDING_X,
        INLINE_EDIT_PADDING_X_COMPACT, MIN_RENDERED_COLUMN_WIDTH, PROTECTED_NAME_MIN_WIDTH,
        ROW_AUX_TEXT, ROW_CELL_PADDING_X, ROW_HOVER_BG, ROW_NAME_TEXT, ROW_SELECTED_BG,
        ROW_SELECTED_HOVER_BG, ROW_SELECTED_NAME_TEXT, ROW_SELECTED_SIZE_TEXT, ROW_SELECTED_TEXT,
        ROW_SELECTION_RADIUS, ROW_SIZE_PADDING_RIGHT, ROW_SURFACE_BORDER, RowMetrics,
        SEARCH_FLEX_COLUMN_MIN_WIDTH, SEARCH_MODIFIED_MAX_WIDTH, SEARCH_SIZE_MAX_WIDTH,
        display_name_shared, dragged_column_stored_width, file_table_content_width,
        fitted_column_widths, fitted_column_widths_at_scale, inline_editor_layout,
        rendered_column_width, rendered_column_widths, row_surface_height, search_column_widths,
    };
    use crate::config::{
        ColumnWidths, DEFAULT_DETAILS_WIDTH, ListDensity, MAX_DETAILS_WIDTH, MIN_DETAILS_WIDTH,
    };
    use crate::sftp::{EntryKind, FsEntry};
    use crate::theme::visual;
    use crate::ui::remote::files::{Column, MAX_COLUMN_WIDTH, MIN_COLUMN_WIDTH, display_name};
    use crate::ui::style::palette::SELECTED_ROW_BORDER;
    use gpui_kit::ElementId;

    const STANDARD_ROWS: [f32; 3] = [30.0, 35.0, 42.0];

    fn total_width(widths: &ColumnWidths, show_permission: bool) -> f32 {
        widths.name
            + widths.size
            + widths.modified
            + widths.kind
            + if show_permission {
                widths.permission
            } else {
                0.0
            }
    }

    #[test]
    fn default_columns_fit_at_1040_after_web_padding() {
        let stored = ColumnWidths::default();
        let total = stored.name + stored.size + stored.modified + stored.permission + stored.kind;
        assert_eq!(total, 824.0);
        assert_eq!(DEFAULT_DETAILS_WIDTH, 242.0);
        assert_eq!(file_table_content_width(1040.0, false, 0.0), 843.0);
        assert_eq!(file_table_content_width(1040.0, true, 0.0), 832.0);
        assert_eq!(
            file_table_content_width(1040.0, false, DEFAULT_DETAILS_WIDTH),
            601.0
        );
        assert_eq!(
            file_table_content_width(1040.0, true, DEFAULT_DETAILS_WIDTH),
            590.0
        );
        assert_eq!(
            file_table_content_width(1120.0, true, DEFAULT_DETAILS_WIDTH),
            651.0
        );
        assert_eq!(fitted_column_widths(stored, true, 843.0), stored);
        assert_eq!(fitted_column_widths(stored, true, 832.0), stored);
    }

    #[test]
    fn custom_details_width_and_narrow_window_clamp_file_table_content() {
        assert_eq!(MIN_DETAILS_WIDTH, 220.0);
        assert_eq!(MAX_DETAILS_WIDTH, 480.0);
        assert_eq!(file_table_content_width(1040.0, false, 320.0), 523.0);
        assert_eq!(file_table_content_width(1040.0, true, 320.0), 512.0);
        assert_eq!(
            file_table_content_width(1040.0, false, MAX_DETAILS_WIDTH),
            363.0
        );
        assert_eq!(
            file_table_content_width(1040.0, true, MAX_DETAILS_WIDTH),
            352.0
        );
        assert_eq!(
            file_table_content_width(1120.0, false, MIN_DETAILS_WIDTH),
            684.0
        );
        assert_eq!(
            file_table_content_width(1120.0, true, MIN_DETAILS_WIDTH),
            673.0
        );
        assert_eq!(
            file_table_content_width(800.0, false, DEFAULT_DETAILS_WIDTH),
            361.0
        );
        assert_eq!(
            file_table_content_width(720.0, true, DEFAULT_DETAILS_WIDTH),
            270.0
        );
        assert_eq!(
            file_table_content_width(600.0, true, MAX_DETAILS_WIDTH),
            0.0
        );
        assert_eq!(
            file_table_content_width(300.0, false, DEFAULT_DETAILS_WIDTH),
            0.0
        );
    }

    #[test]
    fn narrow_window_columns_fit_custom_details_width_without_editing_stored_values() {
        let stored = ColumnWidths::default();
        for (scrollbar, expected_available) in [(false, 363.0), (true, 352.0)] {
            let available = file_table_content_width(1040.0, scrollbar, MAX_DETAILS_WIDTH);
            assert_eq!(available, expected_available);
            let fitted = fitted_column_widths_at_scale(stored, true, available, 1.0);
            assert_eq!(fitted.name, PROTECTED_NAME_MIN_WIDTH);
            assert!((total_width(&fitted, true) - available).abs() < 0.01);
            assert_eq!(stored, ColumnWidths::default());
        }
        let narrow = file_table_content_width(720.0, true, DEFAULT_DETAILS_WIDTH);
        assert_eq!(narrow, 270.0);
        let fitted = fitted_column_widths_at_scale(stored, true, narrow, 1.0);
        assert!((total_width(&fitted, true) - narrow).abs() < 0.01);
        assert!(fitted.name >= MIN_COLUMN_WIDTH);
        assert_eq!(stored, ColumnWidths::default());
    }

    #[test]
    fn details_panel_at_1040_and_large_fonts_keeps_name_readable_and_fits() {
        let stored = ColumnWidths::default();
        let no_scrollbar = file_table_content_width(1040.0, false, DEFAULT_DETAILS_WIDTH);
        let with_scrollbar = file_table_content_width(1040.0, true, DEFAULT_DETAILS_WIDTH);
        assert_eq!(no_scrollbar, 601.0);
        assert_eq!(with_scrollbar, 590.0);
        for scale in [1.0, 16.0 / 14.0, 17.0 / 14.0] {
            for available in [no_scrollbar, with_scrollbar] {
                let fitted = fitted_column_widths_at_scale(stored, true, available, scale);
                assert!(
                    fitted.name >= PROTECTED_NAME_MIN_WIDTH,
                    "name {} too narrow at scale {scale} / available {available}",
                    fitted.name
                );
                assert!((total_width(&fitted, true) - available).abs() < 0.01);
                assert!(fitted.size >= MIN_RENDERED_COLUMN_WIDTH);
            }
        }
        let huge = ColumnWidths {
            name: 400.0,
            size: 500.0,
            modified: 300.0,
            permission: 200.0,
            kind: 100.0,
        };
        let fitted = fitted_column_widths_at_scale(huge, true, with_scrollbar, 1.0);
        assert_eq!(fitted.name, PROTECTED_NAME_MIN_WIDTH);
        assert!((total_width(&fitted, true) - with_scrollbar).abs() < 0.01);
        assert_eq!(stored, ColumnWidths::default());
        assert_eq!(huge.size, 500.0);
        assert_eq!(huge.modified, 300.0);
        // A zero-delta drag at a fitted edge keeps the user's stored width.
        assert_eq!(
            dragged_column_stored_width(Column::Name, fitted.name, huge.name, 0.0, 1.0),
            huge.name
        );
    }

    #[test]
    fn overflowing_columns_shrink_name_only() {
        let stored = ColumnWidths::default();
        let fitted = fitted_column_widths(stored, true, 800.0);
        assert_eq!(fitted.name, 376.0);
        assert_eq!(fitted.size, stored.size);
        assert_eq!(fitted.modified, stored.modified);
        assert_eq!(fitted.permission, stored.permission);
        assert_eq!(fitted.kind, stored.kind);
        assert_eq!(stored.name, 400.0);

        let narrow = file_table_content_width(900.0, true, 0.0);
        assert_eq!(narrow, 692.0);
        let fitted = fitted_column_widths(stored, true, narrow);
        assert_eq!(fitted.name, 268.0);
        assert_eq!(
            fitted.name + fitted.size + fitted.modified + fitted.permission + fitted.kind,
            narrow
        );
    }

    #[test]
    fn hidden_permission_or_wide_viewport_keeps_name() {
        let stored = ColumnWidths::default();
        let without_permission = fitted_column_widths(stored, false, 800.0);
        assert_eq!(without_permission, stored);
        let wide = fitted_column_widths(stored, true, file_table_content_width(1120.0, false, 0.0));
        assert_eq!(wide, stored);
    }

    #[test]
    fn default_width_constants_match_stored_defaults() {
        let stored = ColumnWidths::default();
        assert_eq!(
            (
                stored.name,
                stored.size,
                stored.modified,
                stored.permission,
                stored.kind
            ),
            (
                DEFAULT_NAME_WIDTH,
                DEFAULT_SIZE_WIDTH,
                DEFAULT_MODIFIED_WIDTH,
                DEFAULT_PERMISSION_WIDTH,
                DEFAULT_KIND_WIDTH
            )
        );
    }

    #[test]
    fn default_columns_stay_readable_at_1040_for_font_levels_four_and_five() {
        let stored = ColumnWidths::default();
        let level4 = fitted_column_widths_at_scale(stored, true, 832.0, 16.0 / 14.0);
        assert_eq!(
            level4,
            ColumnWidths {
                name: 338.0,
                size: 106.0,
                modified: 155.0,
                permission: 120.0,
                kind: 113.0,
            }
        );
        let level5 = fitted_column_widths_at_scale(stored, true, 832.0, 17.0 / 14.0);
        assert_eq!(
            level5,
            ColumnWidths {
                name: 304.0,
                size: 113.0,
                modified: 164.0,
                permission: 126.0,
                kind: 125.0,
            }
        );
        for (fitted, no_scrollbar_available, expected_name) in
            [(level4, 843.0, 349.0), (level5, 843.0, 315.0)]
        {
            assert!((total_width(&fitted, true) - 832.0).abs() < 0.01);
            assert!(fitted.name >= PROTECTED_NAME_MIN_WIDTH);
            assert!(fitted.size > stored.size);
            assert!(fitted.modified > stored.modified);
            assert!(fitted.permission > stored.permission);
            assert!(fitted.kind > stored.kind);
            let scale = if fitted == level4 {
                16.0 / 14.0
            } else {
                17.0 / 14.0
            };
            let wide = fitted_column_widths_at_scale(stored, true, no_scrollbar_available, scale);
            assert_eq!(wide.name, expected_name);
            assert!((total_width(&wide, true) - no_scrollbar_available).abs() < 0.01);
        }
        assert_eq!(stored, ColumnWidths::default());

        for (fitted, scale) in [(level4, 16.0 / 14.0), (level5, 17.0 / 14.0)] {
            let hidden = fitted_column_widths_at_scale(stored, false, 832.0, scale);
            assert_eq!(hidden.name, stored.name);
            assert_eq!(hidden.size, fitted.size);
            assert_eq!(hidden.modified, fitted.modified);
            assert_eq!(hidden.kind, fitted.kind);
            assert_eq!(hidden.permission, stored.permission);
            assert!(total_width(&hidden, false) <= 832.0);
        }
    }

    #[test]
    fn protected_name_and_extreme_custom_columns_shrink_without_clipping() {
        let stored = ColumnWidths {
            name: 400.0,
            size: 500.0,
            modified: 300.0,
            permission: 200.0,
            kind: 100.0,
        };
        let fitted = fitted_column_widths_at_scale(stored, true, 832.0, 1.0);
        assert_eq!(fitted.name, PROTECTED_NAME_MIN_WIDTH);
        assert!((total_width(&fitted, true) - 832.0).abs() < 0.01);
        assert!(fitted.size >= DEFAULT_SIZE_WIDTH && fitted.size < stored.size);
        assert!(fitted.modified >= DEFAULT_MODIFIED_WIDTH && fitted.modified < stored.modified);
        assert!(
            fitted.permission >= DEFAULT_PERMISSION_WIDTH && fitted.permission < stored.permission
        );
        assert!(fitted.kind >= DEFAULT_KIND_WIDTH && fitted.kind < stored.kind);
        assert_eq!(stored.name, 400.0);
        assert_eq!(stored.size, 500.0);
        assert_eq!(stored.modified, 300.0);
        assert_eq!(stored.permission, 200.0);
        assert_eq!(stored.kind, 100.0);

        let narrow_name = ColumnWidths {
            name: 100.0,
            size: 500.0,
            modified: 300.0,
            permission: 200.0,
            kind: 100.0,
        };
        let fitted = fitted_column_widths_at_scale(narrow_name, true, 805.0, 1.0);
        assert_eq!(fitted.name, narrow_name.name);
        assert!((total_width(&fitted, true) - 805.0).abs() < 0.01);
        assert!(fitted.size >= DEFAULT_SIZE_WIDTH && fitted.size < narrow_name.size);
        assert!(
            fitted.modified >= DEFAULT_MODIFIED_WIDTH && fitted.modified < narrow_name.modified
        );
        assert!(
            fitted.permission >= DEFAULT_PERMISSION_WIDTH
                && fitted.permission < narrow_name.permission
        );
        assert!(fitted.kind >= DEFAULT_KIND_WIDTH && fitted.kind < narrow_name.kind);
    }

    #[test]
    fn custom_widths_are_respected_when_they_fit_or_permission_is_hidden() {
        let custom = ColumnWidths {
            name: 300.0,
            size: 120.0,
            modified: 200.0,
            permission: 100.0,
            kind: 95.0,
        };
        assert_eq!(
            fitted_column_widths_at_scale(custom, true, 832.0, 1.0),
            custom
        );
        let narrow = ColumnWidths {
            modified: 100.0,
            ..ColumnWidths::default()
        };
        assert_eq!(
            fitted_column_widths_at_scale(narrow, true, 832.0, 1.0),
            narrow
        );
        // Custom widths stay custom at large font levels; only untouched
        // default tracks grow to their readable minimum.
        let fitted_narrow = fitted_column_widths_at_scale(narrow, true, 832.0, 17.0 / 14.0);
        assert_eq!(fitted_narrow.modified, narrow.modified);
        assert_eq!(fitted_narrow.size, 113.0);
        assert_eq!(fitted_narrow.permission, 126.0);
        assert_eq!(fitted_narrow.kind, 125.0);
        assert_eq!(
            fitted_column_widths_at_scale(narrow, true, 832.0, 17.0 / 14.0).name,
            368.0
        );
        let custom_wide = ColumnWidths {
            name: 100.0,
            modified: 250.0,
            ..ColumnWidths::default()
        };
        let fitted_wide = fitted_column_widths_at_scale(custom_wide, true, 832.0, 17.0 / 14.0);
        assert_eq!(fitted_wide.name, 100.0);
        assert_eq!(fitted_wide.modified, 250.0);
        assert_eq!(fitted_wide.size, 113.0);
        assert_eq!(fitted_wide.permission, 126.0);
        assert_eq!(fitted_wide.kind, 125.0);
        let hidden_permission = ColumnWidths {
            permission: 1200.0,
            ..ColumnWidths::default()
        };
        assert_eq!(
            fitted_column_widths_at_scale(hidden_permission, false, 832.0, 1.0),
            hidden_permission
        );
    }

    #[test]
    fn drag_target_preserves_width_and_avoids_default_snap_boundaries() {
        assert_eq!(
            dragged_column_stored_width(Column::Modified, 136.0, 136.0, 10.0, 1.0),
            146.0
        );
        assert_eq!(
            dragged_column_stored_width(Column::Modified, 136.0, 136.0, 0.0, 1.0),
            136.0
        );
        assert_eq!(
            dragged_column_stored_width(Column::Modified, 136.0, 136.0, 5000.0, 1.0),
            MAX_COLUMN_WIDTH
        );
        assert_eq!(
            dragged_column_stored_width(Column::Modified, 136.0, 136.0, -5000.0, 1.0),
            MIN_COLUMN_WIDTH
        );
        let crossing =
            dragged_column_stored_width(Column::Modified, 164.0, 136.0, -28.0, 17.0 / 14.0);
        assert!(crossing < 136.0);
        assert!(crossing >= 136.0 - 0.02);
        assert_eq!(
            dragged_column_stored_width(Column::Modified, 164.0, 136.0, 0.0, 17.0 / 14.0),
            136.0
        );
        assert_eq!(
            dragged_column_stored_width(Column::Name, 376.0, 400.0, 0.0, 1.0),
            400.0
        );
        assert_eq!(
            dragged_column_stored_width(Column::Modified, 100.0, 100.0, 5.0, 17.0 / 14.0),
            105.0
        );
    }

    #[test]
    fn name_shrink_stops_at_minimum_column_width() {
        let stored = ColumnWidths::default();
        let fitted = fitted_column_widths_at_scale(stored, true, 140.0, 1.0);
        assert_eq!(fitted.name, MIN_COLUMN_WIDTH);
        assert_eq!(fitted.size, MIN_RENDERED_COLUMN_WIDTH);
        assert_eq!(fitted.modified, MIN_RENDERED_COLUMN_WIDTH);
        assert_eq!(fitted.permission, MIN_RENDERED_COLUMN_WIDTH);
        assert_eq!(fitted.kind, MIN_RENDERED_COLUMN_WIDTH);
    }

    #[test]
    fn search_columns_follow_font_scale_and_cap_extreme_widths() {
        let stored = ColumnWidths::default();
        assert_eq!(search_column_widths(stored, 1.0, 832.0), (136.0, 92.0));
        assert_eq!(
            search_column_widths(stored, 16.0 / 14.0, 832.0),
            (155.0, 106.0)
        );
        assert_eq!(
            search_column_widths(stored, 17.0 / 14.0, 832.0),
            (164.0, 113.0)
        );
        let custom = ColumnWidths {
            modified: 200.0,
            size: 120.0,
            ..stored
        };
        assert_eq!(search_column_widths(custom, 1.0, 832.0), (200.0, 120.0));
        let huge = ColumnWidths {
            modified: 1200.0,
            size: 1200.0,
            ..stored
        };
        let (modified, size) = search_column_widths(huge, 1.0, 832.0);
        assert_eq!(modified, SEARCH_MODIFIED_MAX_WIDTH);
        assert_eq!(size, SEARCH_SIZE_MAX_WIDTH);
        assert!(832.0 - modified - size >= 300.0);
        assert_eq!(huge.modified, 1200.0);
        assert_eq!(huge.size, 1200.0);
    }

    #[test]
    fn search_columns_fit_narrow_details_width_and_keep_flexible_columns_readable() {
        let stored = ColumnWidths::default();
        // 1040 px window with the default details width reserves 590 px for the list tracks.
        let narrow = file_table_content_width(1040.0, true, DEFAULT_DETAILS_WIDTH);
        assert_eq!(narrow, 590.0);
        for (scale, expected_modified, expected_size) in [
            (1.0, 136.0, 92.0),
            (16.0 / 14.0, 155.0, 106.0),
            (17.0 / 14.0, 164.0, 113.0),
        ] {
            let (modified, size) = search_column_widths(stored, scale, narrow);
            assert_eq!((modified, size), (expected_modified, expected_size));
            assert!(
                narrow - modified - size >= 2.0 * SEARCH_FLEX_COLUMN_MIN_WIDTH,
                "flexible search columns too narrow at scale {scale}"
            );
        }
        let huge = ColumnWidths {
            modified: 1200.0,
            size: 1200.0,
            ..stored
        };
        let (modified, size) = search_column_widths(huge, 1.0, narrow);
        let remaining = narrow - modified - size;
        assert!(modified < SEARCH_MODIFIED_MAX_WIDTH);
        assert!(size < SEARCH_SIZE_MAX_WIDTH);
        assert!((remaining - 2.0 * SEARCH_FLEX_COLUMN_MIN_WIDTH).abs() < 0.01);
        assert!(modified >= MIN_RENDERED_COLUMN_WIDTH);
        assert!(size >= MIN_RENDERED_COLUMN_WIDTH);
        assert_eq!(huge.modified, 1200.0);
        assert_eq!(huge.size, 1200.0);
    }

    #[test]
    fn search_columns_fit_max_details_width_and_keep_flexible_columns_readable() {
        let stored = ColumnWidths::default();
        let narrow = file_table_content_width(1040.0, true, MAX_DETAILS_WIDTH);
        assert_eq!(narrow, 352.0);
        for scale in [1.0, 16.0 / 14.0, 17.0 / 14.0] {
            let (modified, size) = search_column_widths(stored, scale, narrow);
            assert!(modified >= MIN_RENDERED_COLUMN_WIDTH);
            assert!(size >= MIN_RENDERED_COLUMN_WIDTH);
            assert!(
                narrow - modified - size >= 2.0 * SEARCH_FLEX_COLUMN_MIN_WIDTH - 0.01,
                "flexible search columns too narrow at scale {scale}"
            );
        }
    }

    #[test]
    fn narrow_name_inline_editor_keeps_caret_inside_column() {
        for width in [MIN_COLUMN_WIDTH, 64.0, 80.0, 95.0, 96.0, 120.0, 400.0] {
            let (padding, input_width) = inline_editor_layout(width);
            assert!(padding >= INLINE_EDIT_PADDING_X_COMPACT);
            assert!(padding <= INLINE_EDIT_PADDING_X);
            assert!(input_width > 0.0);
            assert!(input_width + 2.0 * padding <= width + 0.001);
        }
        assert_eq!(
            inline_editor_layout(MIN_COLUMN_WIDTH),
            (INLINE_EDIT_PADDING_X_COMPACT, MIN_COLUMN_WIDTH - 8.0)
        );
        assert_eq!(
            inline_editor_layout(400.0),
            (INLINE_EDIT_PADDING_X, 400.0 - 2.0 * INLINE_EDIT_PADDING_X)
        );
    }

    #[test]
    fn header_and_rows_share_the_rendered_width_floor() {
        let widths = ColumnWidths {
            name: 0.0,
            size: 10.0,
            modified: 24.0,
            permission: -5.0,
            kind: 30.0,
        };
        assert_eq!(
            rendered_column_width(&widths, Column::Name),
            MIN_RENDERED_COLUMN_WIDTH
        );
        assert_eq!(
            rendered_column_width(&widths, Column::Size),
            MIN_RENDERED_COLUMN_WIDTH
        );
        assert_eq!(rendered_column_width(&widths, Column::Modified), 24.0);
        assert_eq!(
            rendered_column_width(&widths, Column::Permission),
            MIN_RENDERED_COLUMN_WIDTH
        );
        assert_eq!(rendered_column_width(&widths, Column::Kind), 30.0);
    }

    #[test]
    fn rendered_column_widths_apply_each_track_floor_once() {
        let stored = ColumnWidths {
            name: 0.0,
            size: 10.0,
            modified: 24.0,
            permission: -5.0,
            kind: 30.0,
        };
        let rendered = rendered_column_widths(&stored);
        assert_eq!(
            rendered,
            ColumnWidths {
                name: MIN_RENDERED_COLUMN_WIDTH,
                size: MIN_RENDERED_COLUMN_WIDTH,
                modified: 24.0,
                permission: MIN_RENDERED_COLUMN_WIDTH,
                kind: 30.0,
            }
        );
        for (column, width) in [
            (Column::Name, rendered.name),
            (Column::Size, rendered.size),
            (Column::Modified, rendered.modified),
            (Column::Permission, rendered.permission),
            (Column::Kind, rendered.kind),
        ] {
            assert_eq!(width, rendered_column_width(&stored, column));
        }
    }

    #[test]
    fn shared_display_names_match_display_name_for_files_and_symlinks() {
        let plain = FsEntry {
            name: "report.txt".to_string(),
            path: "/root/report.txt".to_string(),
            kind: EntryKind::File,
            size: Some(12),
            modified: None,
            mode: None,
            symlink_target: None,
            symlink_resolved: None,
            symlink_is_dir: false,
        };
        assert_eq!(display_name_shared(&plain).as_str(), "report.txt");
        assert_eq!(
            display_name_shared(&plain).as_str(),
            display_name(&plain).as_str()
        );

        let mut linked = plain.clone();
        linked.kind = EntryKind::Symlink;
        linked.symlink_target = Some("target.txt".to_string());
        assert_eq!(
            display_name_shared(&linked).as_str(),
            "report.txt → target.txt"
        );
        assert_eq!(
            display_name_shared(&linked).as_str(),
            display_name(&linked).as_str()
        );

        linked.symlink_target = Some(String::new());
        assert_eq!(
            display_name_shared(&linked).as_str(),
            display_name(&linked).as_str()
        );
        linked.symlink_target = None;
        assert_eq!(
            display_name_shared(&linked).as_str(),
            display_name(&linked).as_str()
        );
    }

    #[test]
    fn tuple_row_ids_keep_named_integer_text() {
        assert_eq!(
            ElementId::from(("file-row", 7usize)).to_string(),
            "file-row-7"
        );
        assert_eq!(
            ElementId::from(("search-size", 12usize)).to_string(),
            "search-size-12"
        );
        assert_eq!(
            ElementId::from(("spinner-deleting-search", 3usize)).to_string(),
            "spinner-deleting-search-3"
        );
    }

    #[test]
    fn web_table_spec_tokens_and_density_heights_match() {
        let tokens = visual();
        let metrics = RowMetrics::current();
        assert_eq!(metrics.icon_size, tokens.file_icon_size);
        assert_eq!(metrics.icon_gap, tokens.file_gap);
        assert_eq!(tokens.file_icon_size, 20.0);
        assert_eq!(tokens.file_gap, 10.0);
        assert_eq!(tokens.body_size, 14.0);
        assert_eq!(tokens.meta_size, 13.0);

        assert_eq!(FILE_HEADER_HEIGHT, 34.0);
        assert_eq!(ROW_SURFACE_BORDER, 1.0);
        assert_eq!(ROW_SELECTION_RADIUS, 5.0);
        assert_eq!(ROW_CELL_PADDING_X, 12.0);
        assert_eq!(ROW_SIZE_PADDING_RIGHT, 19.0);
        assert_eq!(ROW_HOVER_BG, 0xF4F6FA);
        assert_eq!(ROW_SELECTED_BG, 0xDCEAFF);
        assert_eq!(ROW_SELECTED_HOVER_BG, 0xD5E6FF);
        assert_eq!(ROW_NAME_TEXT, 0x1B2639);
        assert_eq!(ROW_SELECTED_NAME_TEXT, 0x144FBB);
        assert_eq!(ROW_AUX_TEXT, 0x607087);
        assert_eq!(ROW_SELECTED_TEXT, 0x39587F);
        assert_eq!(ROW_SELECTED_SIZE_TEXT, 0x35567E);
        assert_eq!(SELECTED_ROW_BORDER, 0x8BB8F4);

        let densities = [
            ListDensity::Compact,
            ListDensity::Standard,
            ListDensity::Comfortable,
        ];
        for (density, (expected_row, expected_surface)) in densities
            .into_iter()
            .zip(STANDARD_ROWS.into_iter().zip([28.0, 33.0, 40.0]))
        {
            let row_height = density.row_height();
            assert_eq!(row_height, expected_row);
            assert_eq!(row_surface_height(row_height), expected_surface);
        }
    }
}
