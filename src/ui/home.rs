//! Home view: connection list (below the shared title / tab bar).
//!
//! A centred white panel holds the header ("连接" + primary "新建连接"), a
//! scrollable list of 84 px connection cards (tile, name + `user@host:port`,
//! last-used block, outlined "连接" action, "…" menu). With no saved profiles
//! an empty-state guide is shown instead (US-101 AC3).
//!
//! Interactions: "连接" / double-click / menu "连接" connect (directly with
//! the saved credential, or through the dialog when no secret is saved);
//! "…" and right-click open the card context menu (编辑 / 复制 / 删除).

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::AppShell;
use crate::config::Profile;
use crate::ui::connect_dialog::DialogMode;
use crate::ui::font_scale::font_px;
use crate::ui::icons::{IconSlot, UiIcon, icon as render_icon};
use crate::ui::palette::*;
use crate::ui::state::{PendingConnect, format_last_used, local_offset_secs};
use crate::ui::widgets::*;

/// Connection / empty pages share the soft workspace canvas background.
const HOME_PAGE_BG: u32 = 0xF2F6FB;

impl AppShell {
    /// Shown instead of the Home connection list while a `+` / `Ctrl+T` tab
    /// follows the previously connected service and is still connecting. It
    /// switches to the remote home directory as soon as the session connects.
    pub(crate) fn render_follow_connecting(&self) -> Div {
        let name = self
            .active
            .ui
            .pending
            .as_ref()
            .map(|pending| pending.display_name.clone())
            .unwrap_or_default();
        v_flex()
            .flex_1()
            .w_full()
            .bg(rgb(HOME_PAGE_BG))
            .items_center()
            .justify_center()
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(spinner("spinner-follow-connecting", 18., rgb(PRIMARY)))
                    .child(
                        div()
                            .text_size(font_px(13.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .child(format!("正在连接 {name}…")),
                    ),
            )
    }

    /// Home page below the top bar: Airy connection list or empty-state guide.
    pub(crate) fn render_home(&mut self, window: &Window, cx: &mut Context<Self>) -> Div {
        let profiles: Vec<Profile> = self.store.profiles().to_vec();
        let pending = self.active.ui.pending.clone();
        let offset = local_offset_secs();
        let view = cx.entity();
        let viewport = window.viewport_size();
        let panel_width = (f32::from(viewport.width) * 0.72).clamp(640., 1040.);

        let page = v_flex()
            .flex_1()
            .w_full()
            .bg(rgb(HOME_PAGE_BG))
            .px(px(20.))
            .py(px(14.));
        if profiles.is_empty() {
            return page.items_center().justify_center().child(
                v_flex()
                    .w(px(panel_width))
                    .max_w_full()
                    .max_h(px(668.))
                    .flex_1()
                    .min_h_0()
                    .pt(px(20.))
                    .px(px(28.))
                    .pb(px(18.))
                    .rounded(px(20.))
                    .bg(rgb(WHITE))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .shadow_sm()
                    .items_center()
                    .justify_center()
                    .child(empty_state(&view)),
            );
        }

        let last_profile_id = self.settings.settings().last_profile_id.clone();
        let cards = profiles.iter().map(|profile| {
            let highlighted = last_profile_id
                .as_deref()
                .is_some_and(|id| id == profile.id.as_str());
            profile_card(profile, pending.as_ref(), offset, highlighted, &view)
        });
        page.items_center().justify_center().child(
            v_flex()
                .w(px(panel_width))
                .max_w_full()
                .max_h(px(668.))
                .flex_1()
                .min_h_0()
                .pt(px(20.))
                .px(px(28.))
                .pb(px(18.))
                .rounded(px(20.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(BORDER))
                .shadow_sm()
                .child(
                    h_flex()
                        .w_full()
                        .flex_shrink_0()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(font_px(28.))
                                .font_weight(FontWeight::BOLD)
                                .line_height(font_px(36.))
                                .text_color(rgb(TEXT))
                                .child("连接"),
                        )
                        .child(new_connection_button(view.clone(), true)),
                )
                .child(
                    v_flex()
                        .id("home-profile-list")
                        .w_full()
                        .flex_1()
                        .min_h_0()
                        .mt(px(16.))
                        .overflow_y_scroll()
                        .child(v_flex().w_full().gap(px(10.)).pb(px(4.)).children(cards)),
                ),
        )
    }
}

/// Empty-state guide shown when no profile is saved (US-101 AC3).
fn empty_state(view: &Entity<AppShell>) -> Div {
    v_flex()
        .items_center()
        .child(
            div()
                .size(px(64.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(16.))
                .bg(rgb(PRIMARY_SOFT))
                .text_color(rgb(PRIMARY))
                .child(render_icon(UiIcon::Server, IconSlot::Custom(30.))),
        )
        .child(
            div()
                .mt(px(18.))
                .text_size(font_px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT))
                .child("还没有保存的连接"),
        )
        .child(
            div()
                .mt(px(8.))
                .text_size(font_px(13.))
                .text_color(rgb(TEXT_SECONDARY))
                .child("新建一个 SFTP 连接，开始管理远程 Linux 文件。"),
        )
        .child(
            h_flex()
                .mt(px(24.))
                .child(new_connection_button(view.clone(), true)),
        )
}

/// "新建连接" button: white outline or filled primary with a leading plus.
fn new_connection_button(view: Entity<AppShell>, primary: bool) -> Stateful<Div> {
    let base = h_flex()
        .id("new-connection")
        .h(px(36.))
        .min_w(px(96.))
        .px(px(14.))
        .gap(px(6.))
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .occlude()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default());
    let base = if primary {
        base.bg(rgb(PRIMARY))
            .hover(|s| s.bg(rgb(PRIMARY_HOVER)))
            .active(|s| s.bg(rgb(PRIMARY_ACTIVE)))
    } else {
        base.bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .hover(|s| s.bg(rgb(0xF2F7FC)))
            .active(|s| s.bg(rgb(0xE7F0F9)))
    };
    let text_color = if primary { WHITE } else { TEXT };
    base.child(
        render_icon(UiIcon::Plus, IconSlot::Menu)
            .flex_shrink_0()
            .text_color(rgb(text_color)),
    )
    .child(
        div()
            .text_size(font_px(13.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(text_color))
            .whitespace_nowrap()
            .child("新建连接"),
    )
    .on_click(move |_, window, cx| {
        view.update(cx, |this, cx| {
            this.open_connect_dialog(DialogMode::New, None, window, cx)
        });
    })
}

/// One 640×84 connection card.
fn profile_card(
    profile: &Profile,
    pending: Option<&PendingConnect>,
    offset: i64,
    highlighted: bool,
    view: &Entity<AppShell>,
) -> Stateful<Div> {
    let id = profile.id.clone();
    let key = id.as_str().to_string();
    let group: SharedString = format!("conn-card-{key}").into();
    let display_name = profile.display_name();
    let endpoint = format!("{}@{}", profile.username, profile.endpoint());
    let last_used = if profile.last_used_at.is_some() {
        format!(
            "上次连接 · {}",
            format_last_used(profile.last_used_at.as_deref(), offset)
        )
    } else {
        "从未连接".to_string()
    };
    let is_connecting = pending.is_some_and(|p| p.profile_id == id);
    let any_pending = pending.is_some();
    let connect_label: &'static str = if is_connecting {
        "连接中…"
    } else {
        "连接"
    };
    let connect_enabled = !any_pending;

    let tile_group = group.clone();
    let tile = div()
        .size(px(44.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(12.))
        .bg(rgb(ICON_TILE_BG))
        .text_color(rgb(ICON_TILE_FG))
        .group_hover(tile_group, |s| {
            s.bg(rgb(ICON_TILE_ACTIVE_BG)).text_color(rgb(PRIMARY))
        })
        .child(render_icon(UiIcon::Server, IconSlot::Custom(21.)));

    let name_block = v_flex()
        .flex_1()
        .min_w_0()
        .ml(px(18.))
        .justify_center()
        .child(
            div()
                .text_size(font_px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(font_px(21.))
                .text_color(rgb(TEXT))
                .whitespace_nowrap()
                .truncate()
                .child(display_name),
        )
        .child(
            div()
                .mt(px(2.))
                .text_size(font_px(12.))
                .line_height(font_px(16.))
                .text_color(rgb(TEXT_SECONDARY))
                .whitespace_nowrap()
                .truncate()
                .child(endpoint),
        )
        .child(
            div()
                .mt(px(4.))
                .text_size(font_px(11.5))
                .line_height(font_px(16.))
                .text_color(rgb(TEXT_MUTED))
                .whitespace_nowrap()
                .child(last_used),
        );

    let connect_id: ElementId = format!("connect-{key}").into();
    let connect_button = if connect_enabled {
        let view = view.clone();
        let click_id = id.clone();
        div()
            .id(connect_id)
            .min_w(px(86.))
            .h(px(36.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .px(px(14.))
            .rounded(px(10.))
            .occlude()
            .cursor_pointer()
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(PRIMARY_BORDER))
            .text_color(rgb(PRIMARY))
            .text_size(font_px(13.))
            .font_weight(FontWeight::MEDIUM)
            .hover(|s| s.bg(rgb(0xEAF2FB)).border_color(rgb(PRIMARY)))
            .active(|s| {
                s.bg(rgb(0xDCEBFA))
                    .border_color(rgb(PRIMARY_ACTIVE))
                    .text_color(rgb(PRIMARY_ACTIVE))
            })
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, window, cx| {
                view.update(cx, |this, cx| {
                    this.connect_profile(click_id.clone(), window, cx)
                });
            })
            .child(connect_label)
    } else {
        div()
            .id(connect_id)
            .min_w(px(86.))
            .h(px(36.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .px(px(14.))
            .rounded(px(10.))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .bg(rgb(0xF5F8FB))
            .border_1()
            .border_color(rgb(BORDER))
            .text_color(rgb(TEXT_DISABLED))
            .text_size(font_px(13.))
            .font_weight(FontWeight::MEDIUM)
            .child(connect_label)
    };

    let view_menu = view.clone();
    let menu_id = id.clone();
    let ellipsis = h_flex()
        .id(format!("profile-menu-{key}"))
        .size(px(32.))
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded(px(9.))
        .occlude()
        .cursor_pointer()
        .text_color(rgb(TEXT_SECONDARY))
        .hover(|s| s.bg(rgb(0xE8F1FA)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(render_icon(UiIcon::More, IconSlot::Menu).text_color(rgb(TEXT_SECONDARY)))
        .on_click(move |event: &ClickEvent, window, cx| {
            let (x, y) = click_position(event);
            let menu_id = menu_id.clone();
            view_menu.update(cx, |this, cx| {
                this.open_profile_menu(menu_id.clone(), x - px(176.), y + px(8.), window, cx)
            });
        });

    let view_double = view.clone();
    let double_id = id.clone();
    let view_right = view.clone();
    let right_id = id.clone();

    h_flex()
        .id(format!("profile-card-{key}"))
        .group(group.clone())
        .w_full()
        .min_h(px(84.))
        .flex_shrink_0()
        .px(px(24.))
        .items_center()
        .rounded(px(12.))
        .bg(rgb(WHITE))
        .border_1()
        .border_color(rgb(if highlighted { PRIMARY } else { BORDER }))
        .when(highlighted, |el| el.border_color(rgb(PRIMARY)))
        .hover(|s| s.border_color(rgb(CARD_HOVER_BORDER)).shadow_sm())
        .on_click(move |event: &ClickEvent, window, cx| {
            let double_click = matches!(
                event,
                ClickEvent::Mouse(mouse) if mouse.down.click_count >= 2
            );
            if double_click {
                view_double.update(cx, |this, cx| {
                    this.connect_profile(double_id.clone(), window, cx)
                });
            }
        })
        .on_mouse_down(
            MouseButton::Right,
            move |event: &MouseDownEvent, window, cx| {
                let menu_id = right_id.clone();
                view_right.update(cx, |this, cx| {
                    this.open_profile_menu(
                        menu_id.clone(),
                        event.position.x,
                        event.position.y,
                        window,
                        cx,
                    )
                });
            },
        )
        .child(tile)
        .child(name_block)
        .child(
            h_flex()
                .flex_shrink_0()
                .items_center()
                .ml(px(12.))
                .gap(px(6.))
                .child(connect_button)
                .child(ellipsis),
        )
}

/// Window-space position of a click (used to anchor context menus).
pub(crate) fn click_position(event: &ClickEvent) -> (Pixels, Pixels) {
    match event {
        ClickEvent::Mouse(mouse) => (mouse.up.position.x, mouse.up.position.y),
        ClickEvent::Keyboard(_) => (px(0.), px(0.)),
        ClickEvent::Touch(touch) => (touch.position.x, touch.position.y),
    }
}
