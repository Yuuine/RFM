//! Overlays: toasts (11-toasts.png), context menus (13-context-menus.png)
//! and the delete-connection confirmation.
//!
//! Toasts stack bottom-right above the status bar (24 px from the right and
//! from the bottom on home, 40 px on the remote view to clear the 28 px
//! status bar). Success / info auto-dismiss in 3.5 s, warnings and errors
//! after 6 s; only errors carry a close button (the queue and expiry live in
//! [`crate::ui::state::ToastQueue`], drained by the poll timer).
//!
//! The context menu is used by the home cards ("…" and right-click) and by
//! the remote connection pill. It is clamped to the window and closes on an
//! outside click or Esc.

use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::*;

use crate::app::{AppShell, MenuAction, MenuKind};
use crate::assets::ExtraIcon;
use crate::ui::palette::*;
use crate::ui::state::{Screen, ToastKind};
use crate::ui::widgets::*;

impl AppShell {
    /// Bottom-right toast stack. Returns an empty element when there is
    /// nothing to show.
    pub(crate) fn render_toast_layer(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.toasts.is_empty() {
            return div().into_any_element();
        }
        let view = cx.entity();
        let remote = matches!(self.ui.screen, Screen::Remote(_));
        let bottom = if remote {
            STATUS_BAR_HEIGHT + 12.0
        } else {
            24.0
        };
        let toasts = self.toasts.items().iter().map(|toast| {
            let (icon, color) = match toast.kind {
                ToastKind::Success => (IconName::CircleCheck, SUCCESS),
                ToastKind::Info => (IconName::Info, PRIMARY),
                ToastKind::Warning => (IconName::TriangleAlert, WARNING),
                ToastKind::Error => (IconName::CircleX, DANGER),
            };
            let mut row = h_flex()
                .id(format!("toast-{}", toast.id))
                .min_h(px(56.))
                .py(px(10.))
                .px(px(16.))
                .gap(px(10.))
                .items_center()
                .rounded(px(6.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(DIVIDER))
                .shadow_md()
                .occlude()
                .child(
                    Icon::new(icon)
                        .size(px(18.))
                        .flex_shrink_0()
                        .text_color(rgb(color)),
                )
                .child(
                    div()
                        .max_w(px(420.))
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .text_color(rgb(TEXT))
                        .child(toast.message.clone()),
                );
            if toast.closable {
                let view_close = view.clone();
                let id = toast.id;
                row = row.child(
                    icon_btn(
                        format!("toast-close-{id}"),
                        Icon::new(ExtraIcon::X),
                        20.,
                        12.,
                        TEXT_SECONDARY,
                        0xF0F0F0,
                    )
                    .on_click(move |_, _window, cx| {
                        view_close.update(cx, |this, cx| this.dismiss_toast(id, cx));
                    }),
                );
            }
            row.into_any_element()
        });
        div()
            .absolute()
            .right(px(24.))
            .bottom(px(bottom))
            .flex()
            .flex_col()
            .items_end()
            .gap(px(8.))
            .children(toasts)
            .into_any_element()
    }

    /// Context menu layer: a transparent full-window backdrop that closes the
    /// menu on an outside click plus the clamped menu card.
    pub(crate) fn render_menu_layer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let viewport = window.viewport_size();
        let view = cx.entity();

        let is_pill = matches!(menu.kind, MenuKind::Pill);
        let width = 200.0_f32;
        // 6 px padding top/bottom, 32 px per item, 9 px per separator.
        let height = if is_pill { 85.0_f32 } else { 149.0_f32 };
        let x = f32::from(menu.x).clamp(8.0, (f32::from(viewport.width) - width - 8.0).max(8.0));
        let y = f32::from(menu.y).clamp(8.0, (f32::from(viewport.height) - height - 8.0).max(8.0));

        let view_left = view.clone();
        let view_right = view.clone();
        let backdrop = div()
            .id("menu-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_mouse_down(MouseButton::Left, move |_, _window, cx| {
                view_left.update(cx, |this, cx| this.close_menu(cx));
            })
            .on_mouse_down(MouseButton::Right, move |_, _window, cx| {
                view_right.update(cx, |this, cx| this.close_menu(cx));
            });

        let mut children: Vec<AnyElement> = Vec::new();
        if is_pill {
            children.push(
                menu_item(
                    &view,
                    "new-connection",
                    MenuAction::NewConnection,
                    "新建连接…",
                    Icon::new(IconName::Plus),
                    false,
                )
                .into_any_element(),
            );
            children.push(menu_separator().into_any_element());
            children.push(
                menu_item(
                    &view,
                    "disconnect",
                    MenuAction::Disconnect,
                    "断开连接",
                    Icon::new(ExtraIcon::LogOut),
                    false,
                )
                .into_any_element(),
            );
        } else {
            children.push(
                menu_item(
                    &view,
                    "connect",
                    MenuAction::Connect,
                    "连接",
                    Icon::new(ExtraIcon::Plug),
                    false,
                )
                .into_any_element(),
            );
            children.push(
                menu_item(
                    &view,
                    "edit",
                    MenuAction::Edit,
                    "编辑连接",
                    Icon::new(ExtraIcon::Pencil),
                    false,
                )
                .into_any_element(),
            );
            children.push(
                menu_item(
                    &view,
                    "duplicate",
                    MenuAction::Duplicate,
                    "复制配置",
                    Icon::new(IconName::Copy),
                    false,
                )
                .into_any_element(),
            );
            children.push(menu_separator().into_any_element());
            children.push(
                menu_item(
                    &view,
                    "delete",
                    MenuAction::Delete,
                    "删除连接",
                    Icon::new(ExtraIcon::Trash),
                    true,
                )
                .into_any_element(),
            );
        }

        let menu_box = v_flex()
            .id("context-menu")
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(width))
            .py(px(6.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .rounded(px(8.))
            .shadow_md()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .children(children);

        Some(
            div()
                .id("menu-layer")
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(backdrop)
                .child(menu_box)
                .into_any_element(),
        )
    }

    /// Delete-connection confirmation modal (US-106 AC2): removing a profile
    /// also deletes its saved password / passphrase from the credential store.
    pub(crate) fn render_delete_confirm(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.delete_confirm.is_none() {
            self.delete_focus_pending = false;
            return None;
        }
        if self.delete_focus_pending {
            self.delete_focus_pending = false;
            let handle = self.delete_cancel_focus.clone();
            window.on_next_frame(move |window, cx| window.focus(&handle, cx));
        }
        let confirm = self.delete_confirm.as_ref()?;
        let view = cx.entity();
        let name = confirm.display_name.clone();

        let view_close = view.clone();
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
                        Icon::new(ExtraIcon::Trash)
                            .size(px(18.))
                            .text_color(rgb(DANGER)),
                    )
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .child("删除连接"),
                    ),
            )
            .child(
                icon_btn(
                    "delete-close",
                    Icon::new(ExtraIcon::X),
                    24.,
                    12.,
                    TEXT_SECONDARY,
                    0xF0F0F0,
                )
                .on_click(move |_, _window, cx| {
                    view_close.update(cx, |this, cx| this.cancel_delete(cx));
                }),
            );

        let body = v_flex()
            .w_full()
            .px(px(24.))
            .child(
                div()
                    .mt(px(20.))
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .text_color(rgb(TEXT))
                    .child(format!("确定要删除连接“{name}”吗？")),
            )
            .child(
                h_flex()
                    .items_center()
                    .mt(px(12.))
                    .px(px(12.))
                    .py(px(9.))
                    .gap(px(8.))
                    .rounded(px(4.))
                    .bg(rgb(WARNING_BG))
                    .border_1()
                    .border_color(rgb(0xF1D08A))
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .size(px(16.))
                            .flex_shrink_0()
                            .text_color(rgb(WARNING)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .text_color(rgb(TEXT))
                            .child(
                                "已保存的密码或口令也会从 Windows 凭据管理器中清除，此操作不可恢复。",
                            ),
                    ),
            )
            .child(div().w_full().h(px(1.)).mt(px(24.)).bg(rgb(DIVIDER)));

        let view_cancel = view.clone();
        let cancel = btn("delete-cancel", "取消", BtnKind::Secondary, 36., 28.)
            .w(px(84.))
            .track_focus(&self.delete_cancel_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    this.cancel_delete(cx);
                }
            }))
            .on_click(move |_, _window, cx| {
                view_cancel.update(cx, |this, cx| this.cancel_delete(cx));
            });
        let view_delete = view.clone();
        let delete = btn("delete-confirm", "删除", BtnKind::Danger, 36., 28.)
            .w(px(84.))
            .on_click(move |_, _window, cx| {
                view_delete.update(cx, |this, cx| this.confirm_delete(cx));
            });

        let footer = h_flex()
            .items_center()
            .justify_end()
            .w_full()
            .px(px(24.))
            .mt(px(27.))
            .pb(px(24.))
            .gap(px(8.))
            .child(cancel)
            .child(delete);

        let card = v_flex()
            .w(px(560.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(INPUT_BORDER))
            .rounded(px(8.))
            .shadow_lg()
            .child(header)
            .child(body)
            .child(footer);

        Some(
            modal_layer("delete-modal", true)
                .child(card)
                .into_any_element(),
        )
    }
}

/// One 32 px context-menu row (icon 15 + label 14; danger rows in red).
fn menu_item(
    view: &Entity<AppShell>,
    key: &'static str,
    action: MenuAction,
    label: &'static str,
    icon: Icon,
    danger: bool,
) -> Stateful<Div> {
    let color = if danger { DANGER } else { TEXT };
    let view = view.clone();
    h_flex()
        .id(format!("menu-item-{key}"))
        .h(px(32.))
        .mx(px(6.))
        .px(px(8.))
        .gap(px(8.))
        .items_center()
        .rounded(px(4.))
        .occlude()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(PRIMARY_SOFT)))
        .on_mouse_down(MouseButton::Left, |_, window, cx| {
            window.prevent_default();
            cx.stop_propagation();
        })
        .child(icon.size(px(15.)).flex_shrink_0().text_color(rgb(color)))
        .child(
            div()
                .text_size(px(14.))
                .text_color(rgb(color))
                .whitespace_nowrap()
                .child(label),
        )
        .on_click(move |_, window, cx| {
            view.update(cx, |this, cx| this.on_menu_action(action, window, cx));
        })
}

/// 1 px divider with the design's 4 px vertical margin.
fn menu_separator() -> Div {
    div().mx(px(6.)).my(px(4.)).h(px(1.)).bg(rgb(DIVIDER))
}
