//! Remote workspace navigation row: history buttons, breadcrumb / path input,
//! pin star, console action and search box.
//!
//! The bar lives at the top of the right-hand workspace column (to the right of
//! the shared `palette::nav_width` rail). The connection pill belongs to the
//! left rail and is intentionally not part of this bar.

use gpui_kit::component::input::Input;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::AppShell;
use crate::ssh::ConnectionState;
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::overlays::menu::click_position;
use crate::ui::remote::console_command::CONSOLE_SUGGESTION_HINT;
use crate::ui::remote::files::{CrumbKind, breadcrumbs, layout_breadcrumbs};
use crate::ui::remote::search::SearchScope;
use crate::ui::shell::state::Screen;
use crate::ui::shell::titlebar::TAB_BAR_HEIGHT;
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::{
    DANGER, PRIMARY, PRIMARY_SOFT, REMOTE_TOP_BAR_HEIGHT, TEXT, TEXT_DISABLED, TEXT_SECONDARY,
    WHITE, nav_width,
};

/// Hit target of one history / refresh button.
const NAV_BUTTON_SIZE: f32 = 32.0;
/// Four buttons (back, forward, up, refresh) with no gap between them.
const NAV_GROUP_WIDTH: f32 = NAV_BUTTON_SIZE * 4.0;
/// Compact layout breakpoint shared with `palette::nav_width`.
const COMPACT_BREAKPOINT: f32 = 1080.0;
const TOP_BAR_PADDING_LEFT: f32 = 14.0;
const TOP_BAR_PADDING_RIGHT: f32 = 18.0;
const COMPACT_TOP_BAR_PADDING_LEFT: f32 = 10.0;
const COMPACT_TOP_BAR_PADDING_RIGHT: f32 = 12.0;
const TOP_BAR_GAP: f32 = 10.0;
const COMPACT_TOP_BAR_GAP: f32 = 7.0;
/// Search box width bounds (`clamp(210px, 24%, 250px)` in the playground).
const SEARCH_BOX_MIN_WIDTH: f32 = 210.0;
const SEARCH_BOX_MAX_WIDTH: f32 = 250.0;
const SEARCH_BOX_COMPACT_WIDTH: f32 = 210.0;
const SEARCH_BOX_RATIO: f32 = 0.24;
/// Search shortcut keycap shown between the input and the recursive toggle.
const SEARCH_KEYCAP_LABEL: &str = "Ctrl+F";
const SEARCH_KEYCAP_FONT_SIZE: f32 = 11.0;
const SEARCH_KEYCAP_LINE_HEIGHT: f32 = 17.0;
const SEARCH_KEYCAP_PADDING_X: f32 = 4.0;
const SEARCH_KEYCAP_RADIUS: f32 = 4.0;
const SEARCH_KEYCAP_BORDER_WIDTH: f32 = 1.0;
const SEARCH_KEYCAP_GAP_RIGHT: f32 = 6.0;
const SEARCH_KEYCAP_TEXT: u32 = 0x77859A;
const SEARCH_KEYCAP_BORDER_COLOR: u32 = 0xE4E8EF;
/// Search-box horizontal budget mirrored from the `Input` and scope button so
/// the keycap can yield when it would clip the placeholder at large fonts.
const SEARCH_SCOPE_SIZE: f32 = 24.0;
const SEARCH_SCOPE_MARGIN_RIGHT: f32 = 4.0;
const SEARCH_SCOPE_SLOT: f32 = SEARCH_SCOPE_SIZE + SEARCH_SCOPE_MARGIN_RIGHT;
const SEARCH_BOX_BORDER: f32 = 1.0;
const SEARCH_INPUT_TEXT_SIZE: f32 = 13.0;
const SEARCH_INPUT_PADDING_X: f32 = 10.0;
const SEARCH_INPUT_GAP: f32 = 6.0;

/// Horizontal chrome inside the search input: padding, the leading search
/// icon (`IconSlot::Menu`) and the prefix gap.
fn search_input_chrome() -> f32 {
    SEARCH_INPUT_PADDING_X * 2.0 + IconSlot::Menu.px() + SEARCH_INPUT_GAP
}
/// Mirrors the placeholder created for the remote filter input in `ui::shell::tabs`.
const SEARCH_INPUT_PLACEHOLDER: &str = "搜索当前目录";
/// Height shared by the path field, console action and search box.
const PATH_BAR_HEIGHT: f32 = 34.0;
const PATH_BAR_PADDING_X: f32 = 4.0;
const PATH_BAR_BORDER: f32 = 1.0;
const PATH_BAR_GAP: f32 = 2.0;
/// Horizontal chrome of the rounded path bar: pl 4 + pr 4 + borders 2.
const PATH_BAR_CHROME: f32 = PATH_BAR_PADDING_X * 2.0 + PATH_BAR_BORDER * 2.0;
const STAR_BUTTON_SIZE: f32 = 26.0;
const STAR_MARGIN_LEFT: f32 = 2.0;
/// Space reserved at the right of the path bar for the star: its width,
/// margin and the two 2 px gaps around the flexible blank area.
const STAR_SLOT: f32 = STAR_BUTTON_SIZE + STAR_MARGIN_LEFT + PATH_BAR_GAP * 2.0;
const STAR_ACTIVE_COLOR: u32 = 0xEB9B13;
const CONSOLE_LABEL: &str = "控制台";
const CONSOLE_BUTTON_GAP: f32 = 7.0;
const CONSOLE_BUTTON_PADDING_X: f32 = 12.0;
const CONSOLE_BUTTON_BORDER: f32 = 1.0;
const PATH_SUGGESTION_GAP: f32 = 4.0;
const PATH_SUGGESTION_MIN_WIDTH: f32 = 160.0;

// Colours and spacing mirrored from `playground/src/components/shell/NavBar.vue`.
const NAV_CONTROL_BORDER: u32 = 0xDCE2EB;
const NAV_CONTROL_TEXT: u32 = 0x334158;
const NAV_INK: u32 = 0x1C2430;
const NAV_CRUMB_TEXT: u32 = 0x485970;
const NAV_CRUMB_MUTED: u32 = 0x8D98AA;
const NAV_CRUMB_ICON: u32 = 0x77849A;
const NAV_ELLIPSIS_TEXT: u32 = 0x5D6C80;
const NAV_SEARCH_ICON: u32 = 0x67778E;
const NAV_HOVER_BG: u32 = 0xEAF2FB;
const NAV_ACTIVE_HOVER_BG: u32 = 0xDCEAFF;
const NAV_CONSOLE_HOVER_BG: u32 = 0xF1F6FF;
const NAV_CONSOLE_HOVER_BORDER: u32 = 0xAAC9FD;
const NAV_DISABLED_TEXT: u32 = 0xACB6C4;
const NAV_DISABLED_BORDER: u32 = 0xE2E7EF;
const NAV_DISABLED_BG: u32 = 0xF7F9FC;
const NAV_FOCUS_BORDER: u32 = 0x4082EE;
const NAV_SUGGESTION_BORDER: u32 = 0xDFE5ED;

/// Geometry of the right-column navigation row for a viewport width. All
/// horizontal values are window coordinates / pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct TopBarMetrics {
    padding_left: f32,
    padding_right: f32,
    gap: f32,
    search_width: f32,
    path_left: f32,
    path_outer_width: f32,
}

fn compact_layout(viewport_width: f32) -> bool {
    viewport_width <= COMPACT_BREAKPOINT
}

fn top_bar_padding(viewport_width: f32) -> (f32, f32) {
    if compact_layout(viewport_width) {
        (COMPACT_TOP_BAR_PADDING_LEFT, COMPACT_TOP_BAR_PADDING_RIGHT)
    } else {
        (TOP_BAR_PADDING_LEFT, TOP_BAR_PADDING_RIGHT)
    }
}

fn top_bar_gap(viewport_width: f32) -> f32 {
    if compact_layout(viewport_width) {
        COMPACT_TOP_BAR_GAP
    } else {
        TOP_BAR_GAP
    }
}

/// Width of the search box: 210 px in the compact layout, otherwise
/// `clamp(210px, 24% of the row content width, 250px)`.
fn search_box_width(viewport_width: f32) -> f32 {
    if compact_layout(viewport_width) {
        return SEARCH_BOX_COMPACT_WIDTH;
    }
    let (padding_left, padding_right) = top_bar_padding(viewport_width);
    let content_width =
        (viewport_width - nav_width(viewport_width) - padding_left - padding_right).max(0.0);
    (content_width * SEARCH_BOX_RATIO).clamp(SEARCH_BOX_MIN_WIDTH, SEARCH_BOX_MAX_WIDTH)
}

/// Outer width of the independent console button for a measured label width.
fn console_button_width(console_text_width: f32) -> f32 {
    IconSlot::Navigation.px()
        + CONSOLE_BUTTON_GAP
        + console_text_width.max(0.0)
        + CONSOLE_BUTTON_PADDING_X * 2.0
        + CONSOLE_BUTTON_BORDER * 2.0
}

/// Computes the navigation row geometry given the measured "控制台" label width.
fn top_bar_metrics(viewport_width: f32, console_text_width: f32) -> TopBarMetrics {
    let viewport_width = viewport_width.max(0.0);
    let sidebar_width = nav_width(viewport_width);
    let (padding_left, padding_right) = top_bar_padding(viewport_width);
    let gap = top_bar_gap(viewport_width);
    let search_width = search_box_width(viewport_width);
    let console_width = console_button_width(console_text_width);
    let path_left = sidebar_width + padding_left + NAV_GROUP_WIDTH + gap;
    let path_outer_width = (viewport_width
        - sidebar_width
        - padding_left
        - padding_right
        - NAV_GROUP_WIDTH
        - console_width
        - search_width
        - gap * 3.0)
        .max(0.0);
    TopBarMetrics {
        padding_left,
        padding_right,
        gap,
        search_width,
        path_left,
        path_outer_width,
    }
}

/// Breadcrumb layout width inside the path bar: the outer path width minus
/// path-bar chrome and the pinned-star slot at its right edge.
fn path_bar_content_width(viewport_width: f32, console_text_width: f32) -> f32 {
    (top_bar_metrics(viewport_width, console_text_width).path_outer_width
        - PATH_BAR_CHROME
        - STAR_SLOT)
        .max(0.0)
}

/// Window-space bounds of the console-command completion bar anchored below
/// the path field: `(x, y, width)`.
fn path_suggestion_bounds(viewport_width: f32, console_text_width: f32) -> (f32, f32, f32) {
    let metrics = top_bar_metrics(viewport_width, console_text_width);
    let width = metrics.path_outer_width.max(PATH_SUGGESTION_MIN_WIDTH);
    let x = metrics.path_left;
    let y = TAB_BAR_HEIGHT
        + (REMOTE_TOP_BAR_HEIGHT - PATH_BAR_HEIGHT) / 2.0
        + PATH_BAR_HEIGHT
        + PATH_SUGGESTION_GAP;
    (x, y, width)
}

fn measure_text_width(window: &Window, font: &Font, text: &str, size: Pixels) -> f32 {
    let run = TextRun {
        len: text.len(),
        font: font.clone(),
        ..Default::default()
    };
    f32::from(
        window
            .text_system()
            .layout_line(text, size, &[run], None)
            .width,
    )
}

/// Navigation bar button (32×32 hit area, 18 px icon).
pub(crate) enum NavAction {
    Back,
    Forward,
    Up,
    Refresh,
}

pub(crate) fn nav_button(
    view: Entity<AppShell>,
    id: &'static str,
    icon: UiIcon,
    enabled: bool,
    tooltip: &'static str,
    action: NavAction,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .size(px(NAV_BUTTON_SIZE))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(6.));
    if enabled {
        base.occlude()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(0xF1F4F8)))
            .active(|s| s.bg(rgb(0xE7EBF2)))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, window, cx| {
                view.update(cx, |this, cx| match action {
                    NavAction::Back => this.remote_back(window, cx),
                    NavAction::Forward => this.remote_forward(window, cx),
                    NavAction::Up => this.remote_up(window, cx),
                    NavAction::Refresh => this.remote_refresh(window, cx),
                });
            })
            .child(render_icon(icon, IconSlot::Navigation).text_color(rgb(TEXT)))
            .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
    } else {
        base.child(render_icon(icon, IconSlot::Navigation).text_color(rgb(TEXT_DISABLED)))
    }
}

/// The keycap is visible only while the search input is empty, no search is
/// active and the Ctrl+F shortcut is available; typed text and active searches
/// use the input's own clear button, clearing returns to the empty idle state,
/// and reconnect hides the keycap because Ctrl+F is blocked there.
fn search_keycap_visible(input_empty: bool, search_active: bool, reconnecting: bool) -> bool {
    input_empty && !search_active && !reconnecting
}

fn search_keycap_width(label_width: f32) -> f32 {
    label_width.max(0.0) + SEARCH_KEYCAP_PADDING_X * 2.0 + SEARCH_KEYCAP_BORDER_WIDTH * 2.0
}

/// Whether the keycap and the placeholder both fit inside the search box at
/// the measured font scale. If the placeholder would be clipped, the keycap
/// yields so the placeholder stays readable.
fn search_keycap_fits(search_width: f32, keycap_width: f32, placeholder_width: f32) -> bool {
    let input_outer = (search_width
        - SEARCH_SCOPE_SLOT
        - keycap_width
        - SEARCH_KEYCAP_GAP_RIGHT
        - SEARCH_BOX_BORDER * 2.0)
        .max(0.0);
    let text_width = (input_outer - search_input_chrome()).max(0.0);
    text_width >= placeholder_width.max(0.0)
}

/// `Ctrl+F` keycap hint inside the search box, between the input and the
/// recursive-scope button. Clicking it focuses the search input without
/// stealing focus from an already focused search box.
fn search_keycap(view: Entity<AppShell>) -> Stateful<Div> {
    h_flex()
        .id("remote-search-keycap")
        .flex_shrink_0()
        .mr(px(SEARCH_KEYCAP_GAP_RIGHT))
        .px(px(SEARCH_KEYCAP_PADDING_X))
        .items_center()
        .justify_center()
        .rounded(px(SEARCH_KEYCAP_RADIUS))
        .border_1()
        .border_color(rgb(SEARCH_KEYCAP_BORDER_COLOR))
        .bg(rgb(WHITE))
        .text_size(font_px(SEARCH_KEYCAP_FONT_SIZE))
        .line_height(font_px(SEARCH_KEYCAP_LINE_HEIGHT))
        .font_weight(FontWeight::NORMAL)
        .text_color(rgb(SEARCH_KEYCAP_TEXT))
        .whitespace_nowrap()
        .occlude()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, window, cx| {
            view.update(cx, |this, cx| this.focus_filter(window, cx));
        })
        .child(SEARCH_KEYCAP_LABEL)
}

/// "包含子文件夹" toggle embedded at the right edge of the search box.
fn search_scope_button(view: Entity<AppShell>, active: bool, enabled: bool) -> Stateful<Div> {
    let icon_color = if !enabled {
        TEXT_DISABLED
    } else if active {
        PRIMARY
    } else {
        NAV_SEARCH_ICON
    };
    let base = h_flex()
        .id("remote-search-scope")
        .flex_shrink_0()
        .size(px(SEARCH_SCOPE_SIZE))
        .mr(px(SEARCH_SCOPE_MARGIN_RIGHT))
        .items_center()
        .justify_center()
        .rounded(px(12.))
        .when(active, |el| el.bg(rgb(PRIMARY_SOFT)));
    if !enabled {
        return base.child(
            render_icon(UiIcon::SearchScope, IconSlot::Custom(15.)).text_color(rgb(icon_color)),
        );
    }
    base.occlude()
        .cursor_pointer()
        .hover(move |s| {
            if active {
                s.bg(rgb(NAV_ACTIVE_HOVER_BG))
            } else {
                s.bg(rgb(NAV_HOVER_BG))
            }
        })
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .on_click(move |_, _, cx| {
            view.update(cx, |this, cx| this.toggle_search_scope(cx));
        })
        .child(render_icon(UiIcon::SearchScope, IconSlot::Custom(15.)).text_color(rgb(icon_color)))
        .tooltip(|window, cx| Tooltip::new("包含子文件夹").build(window, cx))
}

impl AppShell {
    /// Whether the independent console button may open a console for the
    /// active tab (same predicate as `open_remote_console`).
    fn remote_console_ready(&self) -> bool {
        self.active.ui.reconnect.is_none()
            && self.active.ui.state == ConnectionState::Connected
            && matches!(&self.active.ui.screen, Screen::Remote(_))
    }

    /// Floating completion bar under the path input while a console command
    /// keyword (`cmd` / `powershell`) is being typed.
    pub(crate) fn render_path_suggestion_layer(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let command = self.current_path_suggestion(cx)?;
        let viewport_width = f32::from(window.viewport_size().width);
        let ui_font = font(cx.theme().font_family.clone());
        let console_text_width = measure_text_width(window, &ui_font, CONSOLE_LABEL, font_px(13.));
        let (x, y, width) = path_suggestion_bounds(viewport_width, console_text_width);
        let view = cx.entity();
        let row = h_flex()
            .id("path-suggestion-item")
            .h(px(34.))
            .w_full()
            .px(px(11.))
            .gap(px(14.))
            .items_center()
            .rounded(px(8.))
            .bg(rgb(PRIMARY_SOFT))
            .occlude()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, window, cx| {
                view.update(cx, |this, cx| {
                    this.accept_path_suggestion(command, window, cx);
                });
            })
            .child(
                render_icon(UiIcon::Terminal, IconSlot::Menu)
                    .flex_shrink_0()
                    .text_color(rgb(TEXT_SECONDARY)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(font_px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(TEXT))
                    .whitespace_nowrap()
                    .child(command),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .whitespace_nowrap()
                    .child(CONSOLE_SUGGESTION_HINT),
            );
        Some(
            v_flex()
                .id("path-suggestion-bar")
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(width))
                .p(px(5.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(NAV_SUGGESTION_BORDER))
                .rounded(px(10.))
                .shadow_md()
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .child(row)
                .into_any_element(),
        )
    }

    /// Right-column navigation row (56 px, white): history buttons, breadcrumb
    /// / path-input bar with pin star, console action and search box.
    pub(crate) fn render_remote_top_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut bar = h_flex()
            .id("remote-top-bar")
            .w_full()
            .h(px(REMOTE_TOP_BAR_HEIGHT))
            .flex_shrink_0()
            .items_center()
            .bg(rgb(WHITE));

        if matches!(&self.active.ui.screen, Screen::Remote(_)) {
            let view = cx.entity();
            let reconnecting = self.active.ui.reconnect.is_some();
            let viewport_width = f32::from(window.viewport_size().width);
            let ui_font = font(cx.theme().font_family.clone());
            let console_text_width =
                measure_text_width(window, &ui_font, CONSOLE_LABEL, font_px(13.));
            let metrics = top_bar_metrics(viewport_width, console_text_width);
            let crumb_width = path_bar_content_width(viewport_width, console_text_width);
            let search_width = search_box_width(viewport_width);
            bar = bar
                .pl(px(metrics.padding_left))
                .pr(px(metrics.padding_right))
                .gap(px(metrics.gap));

            let nav = h_flex()
                .items_center()
                .flex_shrink_0()
                .child(nav_button(
                    view.clone(),
                    "remote-nav-back",
                    UiIcon::Back,
                    !reconnecting && self.active.remote.can_back(),
                    "后退 (Alt+← / Backspace)",
                    NavAction::Back,
                ))
                .child(nav_button(
                    view.clone(),
                    "remote-nav-forward",
                    UiIcon::Forward,
                    !reconnecting && self.active.remote.can_forward(),
                    "前进 (Alt+→)",
                    NavAction::Forward,
                ))
                .child(nav_button(
                    view.clone(),
                    "remote-nav-up",
                    UiIcon::Up,
                    !reconnecting && self.active.remote.can_up(),
                    "上一级 (Alt+↑)",
                    NavAction::Up,
                ))
                .child(nav_button(
                    view.clone(),
                    "remote-nav-refresh",
                    UiIcon::Refresh,
                    !reconnecting,
                    "刷新 (F5)",
                    NavAction::Refresh,
                ));

            let path_bar: AnyElement = if self.active.remote_ui.path_editing {
                let error = self.active.remote_ui.path_error.is_some();
                let input = Input::new(&self.active.remote_ui.path_input)
                    .id("remote-path-input")
                    .w_full()
                    .rounded(px(7.))
                    .bg(rgb(WHITE))
                    .border_color(rgb(if error { DANGER } else { NAV_FOCUS_BORDER }))
                    .text_color(rgb(NAV_CONTROL_TEXT))
                    .text_size(font_px(13.))
                    // Avoid the 1.25rem default clipping YaHei UI underscores.
                    .line_height(font_px(20.))
                    .prefix(
                        render_icon(UiIcon::Home, IconSlot::Menu).text_color(rgb(NAV_CRUMB_ICON)),
                    );
                let input = Styled::h(input, px(PATH_BAR_HEIGHT));
                div()
                    .id("remote-path-wrap")
                    .flex_1()
                    .min_w_0()
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        let key = event.keystroke.key.as_str();
                        if key == "escape" {
                            if !this.dismiss_path_suggestions(cx) {
                                this.cancel_path_edit(window, cx);
                            }
                            cx.stop_propagation();
                        } else if key == "tab"
                            && !event.keystroke.modifiers.modified()
                            && let Some(command) = this.current_path_suggestion(cx)
                        {
                            this.accept_path_suggestion(command, window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(input)
                    .into_any_element()
            } else {
                let crumbs = breadcrumbs(&self.active.remote.path, &self.active.remote.home_dir);
                let layout = layout_breadcrumbs(&crumbs, crumb_width, |label| {
                    measure_text_width(window, &ui_font, label, font_px(13.))
                });
                let mut children: Vec<AnyElement> = Vec::new();
                let omitted = crumbs[..layout.start].to_vec();
                let show_ellipsis = layout.ellipsis && !omitted.is_empty();
                if show_ellipsis {
                    let view_menu = view.clone();
                    children.push(
                        h_flex()
                            .id("remote-crumb-ellipsis")
                            .h(px(26.))
                            .px(px(8.))
                            .items_center()
                            .justify_center()
                            .rounded(px(8.))
                            .occlude()
                            .when(!reconnecting, |el| {
                                el.cursor_pointer()
                                    .hover(|s| s.bg(rgb(NAV_HOVER_BG)))
                                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                                        window.prevent_default()
                                    })
                                    .on_click(move |event: &ClickEvent, window, cx| {
                                        let (x, _) = click_position(event);
                                        let items = omitted.clone();
                                        view_menu.update(cx, |this, cx| {
                                            this.open_breadcrumb_overflow_menu(
                                                items,
                                                x - px(12.),
                                                window,
                                                cx,
                                            );
                                        });
                                    })
                            })
                            .tooltip(move |window, cx| {
                                Tooltip::new("显示被省略的路径".to_string()).build(window, cx)
                            })
                            .child(
                                div()
                                    .text_size(font_px(13.))
                                    .text_color(rgb(NAV_ELLIPSIS_TEXT))
                                    .child("…"),
                            )
                            .into_any_element(),
                    );
                }
                let visible = &crumbs[layout.start..];
                let total = crumbs.len();
                for (offset, crumb) in visible.iter().enumerate() {
                    let index = layout.start + offset;
                    if offset > 0 || show_ellipsis {
                        children.push(
                            render_icon(UiIcon::ChevronRight, IconSlot::Custom(12.))
                                .text_color(rgb(NAV_CRUMB_MUTED))
                                .into_any_element(),
                        );
                    }
                    let crumb_view = view.clone();
                    let target = crumb.path.clone();
                    let icon = match crumb.kind {
                        CrumbKind::Home => Some(render_icon(UiIcon::Home, IconSlot::Menu)),
                        CrumbKind::Root => Some(render_icon(UiIcon::Root, IconSlot::Menu)),
                        CrumbKind::Segment => None,
                    };
                    let is_last = index + 1 == total;
                    let truncated = is_last && layout.last_truncated;
                    let mut seg = h_flex()
                        .id(format!("remote-crumb-{index}"))
                        .h(px(26.))
                        .px(px(8.))
                        .gap(px(5.))
                        .items_center()
                        .rounded(px(8.))
                        .occlude()
                        .when(!reconnecting, |el| {
                            el.cursor_pointer()
                                .hover(|s| s.bg(rgb(NAV_HOVER_BG)))
                                .on_mouse_down(MouseButton::Left, |_, window, _| {
                                    window.prevent_default()
                                })
                                .on_click(move |_, window, cx| {
                                    crumb_view.update(cx, |this, cx| {
                                        if is_last {
                                            this.begin_path_edit(window, cx);
                                        } else {
                                            let target = target.clone();
                                            this.remote_navigate_to(&target, window, cx);
                                        }
                                    });
                                })
                        })
                        .when_some(icon, |el, icon| {
                            el.child(icon.flex_shrink_0().text_color(rgb(if is_last {
                                NAV_INK
                            } else {
                                NAV_CRUMB_ICON
                            })))
                        });
                    if truncated && let Some(max_width) = layout.last_max_width {
                        seg = seg.max_w(px(max_width));
                    }
                    let mut label = div()
                        .min_w(px(0.))
                        .text_size(font_px(13.))
                        .line_height(font_px(18.))
                        .font_weight(if is_last {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(rgb(if is_last { NAV_INK } else { NAV_CRUMB_TEXT }))
                        .whitespace_nowrap();
                    if truncated && let Some(text_width) = layout.last_text_width {
                        label = label.max_w(px(text_width)).truncate();
                    }
                    let seg = seg.child(label.child(crumb.label.clone()));
                    let tip = if is_last {
                        format!("{}（编辑路径 Ctrl+L）", crumb.path)
                    } else {
                        crumb.path.clone()
                    };
                    let seg =
                        seg.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx));
                    children.push(seg.into_any_element());
                }
                // Blank space after the last crumb switches to the path input.
                let blank = |view: Entity<AppShell>| {
                    div()
                        .id("remote-crumb-blank")
                        .flex_1()
                        .h_full()
                        .min_w(px(0.))
                        .occlude()
                        .when(!reconnecting, |el| {
                            el.on_click(move |_, window, cx| {
                                view.update(cx, |this, cx| this.begin_path_edit(window, cx));
                            })
                        })
                };

                let pin_path = self.active.remote.path.clone();
                let pinned = self.is_pinned_remote_path(&pin_path);
                let connected = !reconnecting && self.active.ui.state == ConnectionState::Connected;
                let has_path = !pin_path.trim().is_empty() && pin_path.starts_with('/');
                let pin_enabled = connected && has_path;
                let pin_tooltip = if pinned {
                    "取消固定当前目录"
                } else {
                    "固定当前目录"
                };
                let pin_color = if !pin_enabled {
                    TEXT_DISABLED
                } else if pinned {
                    STAR_ACTIVE_COLOR
                } else {
                    NAV_CRUMB_ICON
                };
                let pin_view = view.clone();
                let pin_target = pin_path.clone();
                let mut star = h_flex()
                    .id("remote-path-pin")
                    .size(px(STAR_BUTTON_SIZE))
                    .ml(px(STAR_MARGIN_LEFT))
                    .flex_shrink_0()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.));
                if pin_enabled {
                    star = star
                        .occlude()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(NAV_HOVER_BG)))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(move |_, _, cx| {
                            let path = pin_target.clone();
                            pin_view.update(cx, |this, cx| {
                                this.toggle_pinned_remote_path(&path, cx);
                            });
                        })
                        .tooltip(move |window, cx| Tooltip::new(pin_tooltip).build(window, cx));
                }
                let star = star
                    .child(render_icon(UiIcon::Star, IconSlot::Menu).text_color(rgb(pin_color)));

                h_flex()
                    .id("remote-path-bar")
                    .flex_1()
                    .min_w_0()
                    .h(px(PATH_BAR_HEIGHT))
                    .pl(px(PATH_BAR_PADDING_X))
                    .pr(px(PATH_BAR_PADDING_X))
                    .gap(px(PATH_BAR_GAP))
                    .items_center()
                    .rounded(px(7.))
                    .bg(rgb(WHITE))
                    .border_1()
                    .border_color(rgb(NAV_CONTROL_BORDER))
                    .overflow_hidden()
                    .occlude()
                    .when(!reconnecting, |el| {
                        el.cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default()
                            })
                    })
                    .children(children)
                    .child(blank(view.clone()))
                    .child(star)
                    .into_any_element()
            };

            let console_enabled = self.remote_console_ready();
            let console_color = if console_enabled {
                NAV_CONTROL_TEXT
            } else {
                NAV_DISABLED_TEXT
            };
            let console_view = view.clone();
            let console_base = h_flex()
                .id("remote-console-button")
                .h(px(PATH_BAR_HEIGHT))
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .gap(px(CONSOLE_BUTTON_GAP))
                .px(px(CONSOLE_BUTTON_PADDING_X))
                .rounded(px(7.))
                .border_1()
                .text_color(rgb(console_color));
            let console_button = if console_enabled {
                console_base
                    .bg(rgb(WHITE))
                    .border_color(rgb(NAV_CONTROL_BORDER))
                    .occlude()
                    .cursor_pointer()
                    .hover(|s| {
                        s.bg(rgb(NAV_CONSOLE_HOVER_BG))
                            .border_color(rgb(NAV_CONSOLE_HOVER_BORDER))
                            .text_color(rgb(PRIMARY))
                    })
                    .active(|s| s.bg(rgb(NAV_ACTIVE_HOVER_BG)))
                    .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                    .on_click(move |_, window, cx| {
                        console_view.update(cx, |this, cx| this.open_remote_console(window, cx));
                    })
                    .tooltip(|window, cx| {
                        Tooltip::new("在当前目录打开远程控制台").build(window, cx)
                    })
            } else {
                console_base
                    .bg(rgb(NAV_DISABLED_BG))
                    .border_color(rgb(NAV_DISABLED_BORDER))
            }
            .child(render_icon(UiIcon::Terminal, IconSlot::Navigation))
            .child(
                div()
                    .text_size(font_px(13.))
                    .whitespace_nowrap()
                    .child(CONSOLE_LABEL),
            );

            let view_filter = view.clone();
            let recursive = self.active.search.scope == SearchScope::Recursive;
            let input_empty = self
                .active
                .remote_ui
                .filter_input
                .read(cx)
                .value()
                .is_empty();
            let search_active = !self.active.remote.filter.is_empty();
            let show_keycap = search_keycap_visible(input_empty, search_active, reconnecting)
                && search_keycap_fits(
                    search_width,
                    search_keycap_width(measure_text_width(
                        window,
                        &ui_font,
                        SEARCH_KEYCAP_LABEL,
                        font_px(SEARCH_KEYCAP_FONT_SIZE),
                    )),
                    measure_text_width(
                        window,
                        &ui_font,
                        SEARCH_INPUT_PLACEHOLDER,
                        font_px(SEARCH_INPUT_TEXT_SIZE),
                    ),
                );
            let mut filter = h_flex()
                .id("remote-filter-wrap")
                .flex_shrink_0()
                .w(px(search_width))
                .h(px(PATH_BAR_HEIGHT))
                .items_center()
                .rounded(px(7.))
                .bg(rgb(0xF8FAFD))
                .border_1()
                .border_color(rgb(NAV_CONTROL_BORDER))
                .overflow_hidden()
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        this.remote_escape(window, cx);
                        cx.stop_propagation();
                    }
                }))
                .child(div().flex_1().min_w_0().child({
                    let input = Input::new(&self.active.remote_ui.filter_input)
                        .id("remote-filter-input")
                        .appearance(false)
                        .bordered(false)
                        .w_full()
                        .text_color(rgb(NAV_INK))
                        .text_size(font_px(SEARCH_INPUT_TEXT_SIZE))
                        .line_height(font_px(20.))
                        .cleanable(true)
                        .prefix(
                            render_icon(UiIcon::Search, IconSlot::Menu)
                                .text_color(rgb(NAV_SEARCH_ICON)),
                        );
                    Styled::h(input, px(32.))
                }));
            if show_keycap {
                filter = filter.child(search_keycap(view.clone()));
            }
            filter = filter.child(search_scope_button(view_filter, recursive, !reconnecting));

            bar = bar
                .child(nav)
                .child(path_bar)
                .child(console_button)
                .child(filter);
        }
        bar
    }
}

#[cfg(test)]
mod tests {
    use super::{
        NAV_GROUP_WIDTH, PATH_BAR_CHROME, PATH_BAR_HEIGHT, PATH_SUGGESTION_GAP,
        PATH_SUGGESTION_MIN_WIDTH, SEARCH_INPUT_GAP, SEARCH_INPUT_PADDING_X,
        SEARCH_KEYCAP_FONT_SIZE, SEARCH_KEYCAP_LABEL, SEARCH_KEYCAP_LINE_HEIGHT, STAR_SLOT,
        console_button_width, path_bar_content_width, path_suggestion_bounds, search_box_width,
        search_input_chrome, search_keycap_fits, search_keycap_visible, search_keycap_width,
        top_bar_metrics,
    };
    use crate::ui::icons::IconSlot;
    use crate::ui::shell::titlebar::TAB_BAR_HEIGHT;
    use crate::ui::style::palette::{
        NAV_WIDTH, NAV_WIDTH_COMPACT, REMOTE_TOP_BAR_HEIGHT, nav_width,
    };

    fn approx(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 0.01,
            "expected {expected}, got {actual}"
        );
    }

    fn expected_search_width(viewport_width: f32) -> f32 {
        if viewport_width <= 1080.0 {
            210.0
        } else {
            let content = viewport_width - nav_width(viewport_width) - 14.0 - 18.0;
            (content * 0.24).clamp(210.0, 250.0)
        }
    }

    #[test]
    fn top_bar_budget_matches_workspace_metrics() {
        assert_eq!(REMOTE_TOP_BAR_HEIGHT, 56.0);
        assert_eq!(NAV_GROUP_WIDTH, 128.0);
        assert_eq!(PATH_BAR_HEIGHT, 34.0);
        assert_eq!(PATH_BAR_CHROME, 10.0);
        assert_eq!(STAR_SLOT, 32.0);
    }

    #[test]
    fn search_box_respects_compact_and_clamped_widths() {
        approx(search_box_width(1040.0), 210.0);
        approx(search_box_width(1080.0), 210.0);
        // The clamp keeps the 24% target at 210 until the row is wide enough.
        approx(search_box_width(1081.0), 210.0);
        approx(search_box_width(1120.0), 214.08);
        approx(search_box_width(1203.0), 234.0);
        approx(search_box_width(1392.0), 250.0);
        for width in [1040.0, 1080.0, 1081.0, 1120.0, 1203.0, 1392.0] {
            approx(search_box_width(width), expected_search_width(width));
        }
    }

    #[test]
    fn navigation_row_starts_in_the_right_column() {
        let console_text = 39.0;
        let metrics = top_bar_metrics(1120.0, console_text);
        assert_eq!(nav_width(1120.0), NAV_WIDTH);
        assert_eq!(metrics.padding_left, 14.0);
        assert_eq!(metrics.padding_right, 18.0);
        assert_eq!(metrics.gap, 10.0);
        // Sidebar + left padding + four buttons + gap before the path field.
        assert_eq!(metrics.path_left, 196.0 + 14.0 + 128.0 + 10.0);
        approx(metrics.search_width, 214.08);
        approx(metrics.path_outer_width, 429.92);

        // The fixed children and the three gaps exactly fill the right column.
        let console_width = console_button_width(console_text);
        let console_left = metrics.path_left + metrics.path_outer_width + metrics.gap;
        let search_left = console_left + console_width + metrics.gap;
        approx(search_left + metrics.search_width, 1120.0 - 18.0);
    }

    #[test]
    fn icon_width_budgets_follow_their_ui_icon_slots() {
        assert_eq!(IconSlot::Navigation.px(), 18.0);
        approx(
            console_button_width(39.0),
            IconSlot::Navigation.px() + 7.0 + 39.0 + 24.0 + 2.0,
        );
        assert_eq!(
            search_input_chrome(),
            SEARCH_INPUT_PADDING_X * 2.0 + IconSlot::Menu.px() + SEARCH_INPUT_GAP
        );
    }

    #[test]
    fn compact_navigation_row_uses_177_sidebar() {
        for width in [1040.0, 1080.0] {
            let metrics = top_bar_metrics(width, 39.0);
            assert_eq!(nav_width(width), NAV_WIDTH_COMPACT);
            assert_eq!(metrics.padding_left, 10.0);
            assert_eq!(metrics.padding_right, 12.0);
            assert_eq!(metrics.gap, 7.0);
            assert_eq!(metrics.path_left, 177.0 + 10.0 + 128.0 + 7.0);
            approx(metrics.search_width, 210.0);
            let expected_outer = width
                - 177.0
                - 10.0
                - 12.0
                - 7.0 * 3.0
                - 128.0
                - console_button_width(39.0)
                - 210.0;
            approx(metrics.path_outer_width, expected_outer);

            let console_left = metrics.path_left + metrics.path_outer_width + metrics.gap;
            let search_left = console_left + console_button_width(39.0) + metrics.gap;
            approx(search_left + metrics.search_width, width - 12.0);
        }
    }

    #[test]
    fn wide_navigation_row_is_capped_and_aligned_to_right_padding() {
        let metrics = top_bar_metrics(1392.0, 39.0);
        approx(metrics.search_width, 250.0);
        approx(metrics.path_outer_width, 666.0);
        let console_left = metrics.path_left + metrics.path_outer_width + metrics.gap;
        let search_left = console_left + console_button_width(39.0) + metrics.gap;
        approx(search_left + metrics.search_width, 1392.0 - 18.0);
    }

    #[test]
    fn breadcrumb_width_reserves_star_console_and_search() {
        for width in [1040.0, 1080.0, 1120.0, 1203.0, 1392.0] {
            let metrics = top_bar_metrics(width, 39.0);
            let crumb_width = path_bar_content_width(width, 39.0);
            approx(
                crumb_width,
                (metrics.path_outer_width - PATH_BAR_CHROME - STAR_SLOT).max(0.0),
            );
            assert!(
                crumb_width > 0.0,
                "path crumbs must keep usable width at {width} px"
            );
            assert!(
                crumb_width < metrics.path_outer_width,
                "path bar chrome and star must be excluded from breadcrumb layout"
            );
            approx(
                metrics.path_left + metrics.path_outer_width + metrics.gap,
                metrics.path_left + crumb_width + PATH_BAR_CHROME + STAR_SLOT + metrics.gap,
            );
        }
    }

    #[test]
    fn search_keycap_is_visible_only_when_empty_idle_and_connected() {
        assert!(search_keycap_visible(true, false, false));
        assert!(!search_keycap_visible(false, false, false));
        assert!(!search_keycap_visible(false, true, false));
        assert!(!search_keycap_visible(true, true, false));
        // Reconnect blocks Ctrl+F, so the keycap must not advertise it.
        assert!(!search_keycap_visible(true, false, true));
        assert!(!search_keycap_visible(false, false, true));
        // Clearing the input returns to the empty idle state while connected.
        assert!(search_keycap_visible(true, false, false));
    }

    #[test]
    fn search_keycap_label_and_height_fit_at_maximum_font_scale() {
        assert_eq!(SEARCH_KEYCAP_LABEL, "Ctrl+F");
        assert_eq!(SEARCH_KEYCAP_FONT_SIZE, 11.0);
        assert_eq!(SEARCH_KEYCAP_LINE_HEIGHT, 17.0);
        let max_scale =
            crate::ui::style::font_scale::scale_for_level(crate::config::MAX_FONT_LEVEL);
        let max_height = SEARCH_KEYCAP_LINE_HEIGHT * max_scale + 2.0;
        assert!(
            max_height <= PATH_BAR_HEIGHT,
            "keycap height {max_height} must fit the {PATH_BAR_HEIGHT}px search field"
        );
    }

    #[test]
    fn search_keycap_yields_when_placeholder_would_be_clipped() {
        let compact_width = search_box_width(1040.0);
        assert_eq!(compact_width, 210.0);
        // Default font metrics: keycap and the full placeholder both fit.
        assert!(search_keycap_fits(
            compact_width,
            search_keycap_width(31.0),
            78.0
        ));
        // Narrow box with scaled fonts: the placeholder needs more room than
        // remains beside the keycap, so the keycap yields to keep it readable.
        assert!(!search_keycap_fits(
            compact_width,
            search_keycap_width(38.0),
            95.0
        ));
        // Wider search boxes have room again.
        assert!(search_keycap_fits(250.0, search_keycap_width(38.0), 95.0));
    }

    #[test]
    fn suggestion_bar_follows_the_path_control() {
        let console_text = 39.0;
        for width in [1040.0, 1080.0, 1120.0, 1203.0, 1392.0] {
            let metrics = top_bar_metrics(width, console_text);
            let (x, y, suggestion_width) = path_suggestion_bounds(width, console_text);
            approx(x, metrics.path_left);
            approx(
                suggestion_width,
                metrics.path_outer_width.max(PATH_SUGGESTION_MIN_WIDTH),
            );
            approx(
                y,
                TAB_BAR_HEIGHT
                    + (REMOTE_TOP_BAR_HEIGHT - PATH_BAR_HEIGHT) / 2.0
                    + PATH_BAR_HEIGHT
                    + PATH_SUGGESTION_GAP,
            );
            assert!(y > TAB_BAR_HEIGHT, "suggestion sits below the title bar");
            assert!(
                y < TAB_BAR_HEIGHT + REMOTE_TOP_BAR_HEIGHT,
                "suggestion starts inside the navigation row, below the path field"
            );
            assert!(x + suggestion_width <= width);
        }
    }
}
