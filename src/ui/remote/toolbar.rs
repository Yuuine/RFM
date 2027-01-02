//! Remote workspace action toolbar (52 px): 新建 primary button, upload
//! dropdown, paste/download/rename/copy/delete actions, the hidden/view
//! toggles and the right-most details sidebar toggle.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::REMOTE_TOOLBAR_HEIGHT;
use super::actions::RemoteToolbarAction;
use super::toolbar_menu::{
    COMPACT_BREAKPOINT, TOOLBAR_BOTTOM_PADDING, TOOLBAR_BUTTON_HEIGHT, ToolbarMenuKeyOutcome,
    first_toolbar_menu_highlight, hover_toolbar_menu_highlight, toolbar_left_padding,
    toolbar_menu_key, trigger_menu_anchor,
};
use crate::app::{AppShell, MenuKind, OpenMenu};
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::style::font_scale::font_px;
use crate::ui::style::palette::{
    self, BORDER, DANGER, DANGER_BG, PRIMARY, PRIMARY_ACTIVE, PRIMARY_HOVER, PRIMARY_SOFT,
    SECONDARY_BG, WHITE,
};

const BUTTON_RADIUS: f32 = 6.0;
const TEXT_SIZE: f32 = 13.0;
/// Toolbar label colour (playground `.toolbar`).
const TOOLBAR_TEXT: u32 = 0x2F3E55;
/// Hovered label colour (playground `.sbtn:hover`).
const TOOLBAR_TEXT_HOVER: u32 = 0x1B2639;
const TOOLBAR_HOVER: u32 = SECONDARY_BG;
const TOOLBAR_ACTIVE: u32 = 0xE7EBF2;
const PRIMARY_GAP: f32 = 6.0;
const PRIMARY_PADDING: f32 = 12.0;
const PRIMARY_MARGIN_RIGHT: f32 = 5.0;
const TEXT_PADDING: f32 = 9.0;
const TEXT_GAP: f32 = 7.0;
const COMPACT_TEXT_PADDING: f32 = 8.0;
const COMPACT_ICON_BUTTON_WIDTH: f32 = 31.0;
const TOOLBAR_GAP: f32 = 3.0;
const TOOLBAR_HOVER_GROUP: &str = "toolbar-text-hover";
const RIGHT_PADDING: f32 = 16.0;
const COMPACT_RIGHT_PADDING: f32 = 12.0;

/// Primary button shadow from the web toolbar (`0 1px 2px #2454aa24`).
fn primary_shadow() -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(1.), rgba(0x2454AA24).into()).blur_radius(px(2.))]
}

#[derive(Clone, Copy)]
enum ToolbarPress {
    Action(RemoteToolbarAction),
    CopyPath,
    ToggleHidden,
    ToggleDetails,
}

/// Window-space bounds of a dropdown trigger, kept up to date at prepaint so
/// the menu opens directly below the button.
type TriggerBounds = Rc<Cell<Option<Bounds<Pixels>>>>;

fn tracked_dropdown(bounds: TriggerBounds, button: Stateful<Div>) -> Div {
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .on_children_prepainted(move |children, _, _| {
            if let Some(first) = children.first() {
                bounds.set(Some(*first));
            }
        })
        .child(button)
}

/// Measured window-space anchor below a dropdown trigger, or `None` before
/// its first prepaint.
fn trigger_anchor(bounds: &TriggerBounds) -> Option<(Pixels, Pixels)> {
    bounds.get().map(|bounds| {
        let (x, y) = trigger_menu_anchor(
            f32::from(bounds.origin.x),
            f32::from(bounds.bottom_left().y),
        );
        (px(x), px(y))
    })
}

fn toolbar_divider() -> Div {
    div()
        .w(px(1.))
        .h(px(18.))
        .mx(px(6.))
        .flex_shrink_0()
        .bg(rgb(BORDER))
}

/// 32 px toolbar button with icon + label (+ optional dropdown chevron).
#[allow(clippy::too_many_arguments)]
fn toolbar_text_button(
    id: &'static str,
    label: &'static str,
    icon: UiIcon,
    chevron: bool,
    enabled: bool,
    active: bool,
    primary: bool,
    compact: bool,
) -> Stateful<Div> {
    let (fg, icon_fg, hover_bg, pressed_bg) = if !enabled {
        (
            palette::TOOLBAR_DISABLED,
            palette::TOOLBAR_DISABLED,
            TOOLBAR_HOVER,
            TOOLBAR_ACTIVE,
        )
    } else if primary {
        (WHITE, WHITE, PRIMARY_HOVER, PRIMARY_ACTIVE)
    } else if active {
        (PRIMARY, PRIMARY, PRIMARY_SOFT, PRIMARY_SOFT)
    } else {
        (
            TOOLBAR_TEXT,
            palette::TOOLBAR_ICON,
            TOOLBAR_HOVER,
            TOOLBAR_ACTIVE,
        )
    };
    let horizontal_padding = if compact {
        COMPACT_TEXT_PADDING
    } else if primary {
        PRIMARY_PADDING
    } else {
        TEXT_PADDING
    };
    let hover_text = enabled && !primary && !active;
    let mut button = h_flex()
        .id(id)
        .h(px(TOOLBAR_BUTTON_HEIGHT))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(if primary { PRIMARY_GAP } else { TEXT_GAP }))
        .px(px(horizontal_padding))
        .when(primary, |el| el.mr(px(PRIMARY_MARGIN_RIGHT)))
        .rounded(px(BUTTON_RADIUS))
        .when(hover_text, |el| el.group(TOOLBAR_HOVER_GROUP))
        .child(render_icon(icon, IconSlot::Toolbar).text_color(rgb(icon_fg)))
        .child(
            div()
                .text_size(font_px(TEXT_SIZE))
                .when(primary, |el| el.font_weight(FontWeight::MEDIUM))
                .text_color(rgb(fg))
                .when(hover_text, |el| {
                    el.group_hover(TOOLBAR_HOVER_GROUP, |s| {
                        s.text_color(rgb(TOOLBAR_TEXT_HOVER))
                    })
                })
                .whitespace_nowrap()
                .child(label),
        );
    if chevron {
        button = button
            .child(render_icon(UiIcon::ChevronDown, IconSlot::Indicator).text_color(rgb(icon_fg)));
    }
    if !enabled {
        return button;
    }
    if primary {
        button
            .bg(rgb(if active { PRIMARY_ACTIVE } else { PRIMARY }))
            .shadow(primary_shadow())
            .when(!active, |el| el.hover(move |s| s.bg(rgb(hover_bg))))
            .active(move |s| s.bg(rgb(pressed_bg)))
    } else {
        let hover_bg = if active { PRIMARY_SOFT } else { hover_bg };
        button
            .when(active, |el| el.bg(rgb(PRIMARY_SOFT)))
            .hover(move |s| s.bg(rgb(hover_bg)))
            .active(move |s| s.bg(rgb(pressed_bg)))
    }
}

/// 32 px icon-only toolbar button (31 px wide on the compact layout). Delete
/// keeps the native danger hover.
fn toolbar_icon_button(
    id: &'static str,
    icon: UiIcon,
    enabled: bool,
    active: bool,
    danger_hover: bool,
    compact: bool,
) -> Stateful<Div> {
    let icon_color = if !enabled {
        palette::TOOLBAR_DISABLED
    } else if active {
        PRIMARY
    } else {
        palette::TOOLBAR_ICON
    };
    let width = if compact {
        COMPACT_ICON_BUTTON_WIDTH
    } else {
        TOOLBAR_BUTTON_HEIGHT
    };
    let base = h_flex()
        .id(id)
        .w(px(width))
        .h(px(TOOLBAR_BUTTON_HEIGHT))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(BUTTON_RADIUS))
        .when(enabled && active, |el| el.bg(rgb(PRIMARY_SOFT)));
    if !enabled {
        return base.child(render_icon(icon, IconSlot::Toolbar).text_color(rgb(icon_color)));
    }
    if danger_hover {
        let group = "toolbar-delete-hover";
        return base
            .group(group)
            .hover(|s| s.bg(rgb(DANGER_BG)))
            .active(|s| s.bg(rgb(DANGER_BG)))
            .child(
                div()
                    .relative()
                    .size(px(IconSlot::Toolbar.px()))
                    .child(
                        div()
                            .child(
                                render_icon(icon, IconSlot::Toolbar)
                                    .text_color(rgb(palette::TOOLBAR_ICON)),
                            )
                            .group_hover(group, |s| s.invisible()),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .invisible()
                            .group_hover(group, |s| s.visible())
                            .child(render_icon(icon, IconSlot::Toolbar).text_color(rgb(DANGER))),
                    ),
            );
    }
    base.hover(move |s| s.bg(rgb(if active { PRIMARY_SOFT } else { TOOLBAR_HOVER })))
        .active(|s| s.bg(rgb(TOOLBAR_ACTIVE)))
        .child(render_icon(icon, IconSlot::Toolbar).text_color(rgb(icon_color)))
}

fn pressable(
    button: Stateful<Div>,
    view: &Entity<AppShell>,
    tooltip: &'static str,
    press: ToolbarPress,
) -> Stateful<Div> {
    let view = view.clone();
    button
        .occlude()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, window, cx| {
            view.update(cx, |this, cx| match press {
                ToolbarPress::Action(action) => this.on_remote_toolbar(action, window, cx),
                ToolbarPress::CopyPath => this.copy_path_from_toolbar(window, cx),
                ToolbarPress::ToggleHidden => this.toggle_show_hidden(window, cx),
                ToolbarPress::ToggleDetails => this.toggle_remote_details(window, cx),
            });
        })
        .tooltip(move |window, cx| Tooltip::new(tooltip).build(window, cx))
}

impl AppShell {
    pub(super) fn render_remote_toolbar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let view = cx.entity();
        let viewport_width = f32::from(window.viewport_size().width);
        let compact = viewport_width <= COMPACT_BREAKPOINT;
        let left_padding = toolbar_left_padding(viewport_width);
        let right_padding = if compact {
            COMPACT_RIGHT_PADDING
        } else {
            RIGHT_PADDING
        };
        let selected = self.active.remote.selected_count();
        let uploading = self.active.remote_ui.file_dialog_pending;
        let reconnecting = self.active.ui.reconnect.is_some();
        let creating = self.active.remote.pending_new_folder.is_some()
            || self.active.remote.pending_new_file.is_some();
        let searching = self.recursive_search_active();
        let new_enabled = !reconnecting && !creating && !searching;
        let upload_enabled = !uploading && !reconnecting;
        let new_open = self
            .active
            .menu
            .as_ref()
            .is_some_and(|menu| menu.kind == MenuKind::ToolbarNew);
        let upload_open = self
            .active
            .menu
            .as_ref()
            .is_some_and(|menu| menu.kind == MenuKind::ToolbarUpload);
        let view_open = self
            .active
            .menu
            .as_ref()
            .is_some_and(|menu| menu.kind == MenuKind::ToolbarView);
        let show_hidden = self.active.remote.show_hidden;
        let details_open = self.active.remote_ui.details_open;

        let new_button = toolbar_text_button(
            "toolbar-new-menu",
            "新建",
            UiIcon::Plus,
            true,
            new_enabled,
            new_open,
            true,
            compact,
        );
        let new_button = if new_enabled {
            let view_new = view.clone();
            new_button
                .occlude()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(move |_, window, cx| {
                    view_new.update(cx, |this, cx| this.toggle_new_menu(window, cx));
                })
        } else {
            new_button
        };

        let upload_bounds: TriggerBounds = Rc::new(Cell::new(None));
        let upload_button = toolbar_text_button(
            "toolbar-upload-menu",
            "上传",
            UiIcon::Upload,
            true,
            upload_enabled,
            upload_open,
            false,
            compact,
        );
        let upload_button = if upload_enabled {
            let view_upload = view.clone();
            let bounds = upload_bounds.clone();
            upload_button
                .occlude()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(move |_, window, cx| {
                    let anchor = trigger_anchor(&bounds);
                    view_upload.update(cx, |this, cx| {
                        this.toggle_toolbar_popup(MenuKind::ToolbarUpload, anchor, window, cx);
                    });
                })
        } else {
            upload_button
        };
        let upload_button = tracked_dropdown(upload_bounds, upload_button);

        let paste_button = toolbar_text_button(
            "toolbar-paste",
            "粘贴",
            UiIcon::Paste,
            false,
            upload_enabled,
            false,
            false,
            compact,
        );
        let paste_button = if upload_enabled {
            pressable(
                paste_button,
                &view,
                "粘贴 (Ctrl+V)",
                ToolbarPress::Action(RemoteToolbarAction::Paste),
            )
        } else {
            paste_button
        };

        let download_enabled = selected >= 1 && !reconnecting;
        let download_button = toolbar_text_button(
            "toolbar-download",
            "下载",
            UiIcon::Download,
            false,
            download_enabled,
            false,
            false,
            compact,
        );
        let download_button = if download_enabled {
            pressable(
                download_button,
                &view,
                "下载 (Ctrl+D)",
                ToolbarPress::Action(RemoteToolbarAction::Download),
            )
        } else {
            download_button
        };

        let rename_enabled = selected == 1 && !reconnecting && !searching;
        let rename_button = toolbar_text_button(
            "toolbar-rename",
            "重命名",
            UiIcon::Rename,
            false,
            rename_enabled,
            false,
            false,
            compact,
        );
        let rename_button = if rename_enabled {
            pressable(
                rename_button,
                &view,
                "重命名 (F2)",
                ToolbarPress::Action(RemoteToolbarAction::Rename),
            )
        } else {
            rename_button
        };

        let copy_enabled = selected >= 1 && !reconnecting;
        let copy_button = toolbar_icon_button(
            "toolbar-copy-path",
            UiIcon::Copy,
            copy_enabled,
            false,
            false,
            compact,
        );
        let copy_button = if copy_enabled {
            pressable(
                copy_button,
                &view,
                "复制路径 (Ctrl+Shift+C)",
                ToolbarPress::CopyPath,
            )
        } else {
            copy_button
        };

        let delete_enabled = selected >= 1 && !reconnecting;
        let delete_button = toolbar_icon_button(
            "toolbar-delete",
            UiIcon::Delete,
            delete_enabled,
            false,
            true,
            compact,
        );
        let delete_button = if delete_enabled {
            pressable(
                delete_button,
                &view,
                "删除 (Delete)",
                ToolbarPress::Action(RemoteToolbarAction::Delete),
            )
        } else {
            delete_button
        };

        let hidden_button = pressable(
            toolbar_icon_button(
                "remote-show-hidden",
                UiIcon::Eye,
                true,
                show_hidden,
                false,
                compact,
            ),
            &view,
            "显示隐藏文件",
            ToolbarPress::ToggleHidden,
        );

        let view_bounds: TriggerBounds = Rc::new(Cell::new(None));
        let view_button = toolbar_text_button(
            "toolbar-view-menu",
            "视图",
            UiIcon::List,
            true,
            true,
            view_open,
            false,
            compact,
        );
        let view_button = {
            let view_toggle = view.clone();
            let bounds = view_bounds.clone();
            view_button
                .occlude()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .on_click(move |_, window, cx| {
                    let anchor = trigger_anchor(&bounds);
                    view_toggle.update(cx, |this, cx| {
                        this.toggle_toolbar_popup(MenuKind::ToolbarView, anchor, window, cx);
                    });
                })
        };
        let view_button = tracked_dropdown(view_bounds, view_button);

        let details_button = pressable(
            toolbar_icon_button(
                "toolbar-details",
                UiIcon::Details,
                true,
                details_open,
                false,
                compact,
            ),
            &view,
            "详细信息",
            ToolbarPress::ToggleDetails,
        );

        h_flex()
            .id("remote-toolbar")
            .h(px(REMOTE_TOOLBAR_HEIGHT))
            .flex_shrink_0()
            .w_full()
            .pl(px(left_padding))
            .pr(px(right_padding))
            .pb(px(TOOLBAR_BOTTOM_PADDING))
            .gap(px(if compact { 0.0 } else { TOOLBAR_GAP }))
            .items_center()
            .child(new_button)
            .child(upload_button)
            .child(paste_button)
            .child(download_button)
            .child(toolbar_divider())
            .child(rename_button)
            .child(copy_button)
            .child(delete_button)
            .child(div().flex_1().min_w(px(0.)))
            .child(hidden_button)
            .child(view_button)
            .child(toolbar_divider())
            .child(details_button)
    }

    /// Toggles the details sidebar while reconnect or popup/modal layers own
    /// the workspace; uncommitted inline edits keep focus via the setter.
    fn toggle_remote_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.details_toggle_locked() {
            return;
        }
        let open = !self.active.remote_ui.details_open;
        self.set_remote_details_open(open, window, cx);
    }

    /// Syncs the keyboard highlight with an enabled toolbar row under a moving
    /// pointer. Driven by mouse-move events (not hover redraw callbacks), so a
    /// stationary pointer never pulls the highlight back from keyboard
    /// navigation, while the next real mouse move takes over again.
    pub(crate) fn hover_toolbar_menu_row(
        &mut self,
        kind: &MenuKind,
        hovered: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(current) = self
            .active
            .menu
            .as_ref()
            .filter(|menu| &menu.kind == kind)
            .map(|menu| menu.highlight)
        else {
            return;
        };
        let rows = self.toolbar_menu_rows(kind);
        let next = hover_toolbar_menu_highlight(&rows, current, hovered);
        if next == current {
            return;
        }
        if let Some(menu) = self.active.menu.as_mut() {
            menu.highlight = next;
        }
        cx.notify();
    }

    /// Opens or closes the upload/view toolbar dropdown. Disabled when the
    /// menu is already open, or when upload actions are blocked.
    fn toggle_toolbar_popup(
        &mut self,
        kind: MenuKind,
        anchor: Option<(Pixels, Pixels)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .active
            .menu
            .as_ref()
            .is_some_and(|menu| menu.kind == kind)
        {
            self.active.menu = None;
            cx.notify();
            return;
        }
        if kind == MenuKind::ToolbarUpload
            && (self.active.ui.reconnect.is_some() || self.active.remote_ui.file_dialog_pending)
        {
            return;
        }
        if let Some(edit) = self.active.remote.inline_edit.as_ref() {
            if edit.pending {
                return;
            }
            self.cancel_inline_edit(window, cx);
        }
        window.focus(&self.root_focus, cx);
        self.log_console.filter_menu_open = false;
        let rows = self.toolbar_menu_rows(&kind);
        let highlight = first_toolbar_menu_highlight(&rows);
        let (x, y) = anchor.unwrap_or((px(0.), px(0.)));
        self.active.menu = Some(OpenMenu {
            kind,
            x,
            y,
            highlight,
        });
        cx.notify();
    }

    /// Copies the selected remote paths like the old toolbar action: an
    /// in-flight inline rename blocks it, an idle editor is dismissed first.
    fn copy_path_from_toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active.ui.reconnect.is_some() {
            return;
        }
        if let Some(edit) = self.active.remote.inline_edit.as_ref() {
            if edit.pending {
                return;
            }
            self.cancel_inline_edit(window, cx);
        }
        self.copy_remote_path(None, cx);
    }

    /// Arrow/Enter navigation for the upload/view dropdowns. Returns `true`
    /// when the key was consumed.
    pub(crate) fn handle_toolbar_menu_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = self.active.menu.as_ref() else {
            return false;
        };
        if !matches!(menu.kind, MenuKind::ToolbarUpload | MenuKind::ToolbarView) {
            return false;
        }
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.shift || modifiers.platform {
            return false;
        }
        let key = event.keystroke.key.as_str();
        if !matches!(key, "down" | "up" | "enter") {
            return false;
        }
        let kind = menu.kind.clone();
        let highlight = menu.highlight;
        let rows = self.toolbar_menu_rows(&kind);
        match toolbar_menu_key(&rows, highlight, key) {
            Some(ToolbarMenuKeyOutcome::MoveTo(next)) => {
                if let Some(menu) = self.active.menu.as_mut() {
                    menu.highlight = next;
                }
                cx.notify();
            }
            Some(ToolbarMenuKeyOutcome::Activate(action)) => {
                self.on_menu_action(action, window, cx);
            }
            None => {}
        }
        true
    }
}
