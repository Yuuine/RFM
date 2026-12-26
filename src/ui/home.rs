//! Home view: 01-home connection list (below the shared tab bar).
//!
//! Layout follows `docs/design/01-home.png` (1120×720): a 640 px column
//! centred on the page, 76 px connection cards (tile, name + `user@host:port`,
//! last-used block, primary "连接" button, "…" menu) and a "新建连接" button
//! below the list. With no saved profiles an empty-state guide is shown
//! instead (US-101 AC3).
//!
//! Interactions: "连接" / double-click / menu "连接" connect (directly with
//! the saved credential, or through the dialog when no secret is saved);
//! "…" and right-click open the card context menu (编辑 / 复制 / 删除).

use gpui_kit::component::{Icon, IconName, h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppShell;
use crate::assets::ExtraIcon;
use crate::config::Profile;
use crate::ui::connect_dialog::DialogMode;
use crate::ui::palette::*;
use crate::ui::state::{PendingConnect, format_last_used, local_offset_secs};
use crate::ui::widgets::*;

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
            .bg(rgb(WHITE))
            .items_center()
            .justify_center()
            .child(
                h_flex()
                    .items_center()
                    .gap(px(8.))
                    .child(spinning_icon(
                        "spinner-follow-connecting",
                        Icon::new(IconName::LoaderCircle)
                            .size(px(18.))
                            .text_color(rgb(PRIMARY)),
                    ))
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .child(format!("正在连接 {name}…")),
                    ),
            )
    }

    /// Home page below the top bar: connection list or empty-state guide.
    pub(crate) fn render_home(&mut self, cx: &mut Context<Self>) -> Div {
        let profiles: Vec<Profile> = self.store.profiles().to_vec();
        let pending = self.active.ui.pending.clone();
        let offset = local_offset_secs();
        let view = cx.entity();

        let page = v_flex().flex_1().w_full().bg(rgb(WHITE));
        if profiles.is_empty() {
            return page
                .items_center()
                .justify_center()
                .child(empty_state(&view));
        }

        let last_profile_id = self.settings.settings().last_profile_id.clone();
        let cards = profiles.iter().map(|profile| {
            let highlighted = last_profile_id
                .as_deref()
                .is_some_and(|id| id == profile.id.as_str());
            profile_card(profile, pending.as_ref(), offset, highlighted, &view)
        });
        page.items_center().child(
            v_flex()
                .w(px(640.))
                .pt(px(57.))
                .child(
                    div()
                        .text_size(px(24.))
                        .font_weight(FontWeight::BOLD)
                        .line_height(px(34.))
                        .text_color(rgb(TEXT))
                        .child("连接到远程 Linux"),
                )
                .child(
                    div()
                        .mt(px(8.))
                        .text_size(px(14.))
                        .line_height(px(20.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child("选择已保存的连接，或新建一个 SFTP 连接。"),
                )
                .child(v_flex().mt(px(30.)).gap(px(12.)).children(cards))
                .child(
                    h_flex()
                        .mt(px(20.))
                        .child(new_connection_button(view.clone(), false)),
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
                .size(px(56.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(12.))
                .bg(rgb(ICON_TILE_BG))
                .text_color(rgb(ICON_TILE_FG))
                .child(Icon::new(ExtraIcon::Server).size(px(28.))),
        )
        .child(
            div()
                .mt(px(16.))
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(TEXT))
                .child("还没有保存的连接"),
        )
        .child(
            div()
                .mt(px(6.))
                .text_size(px(14.))
                .text_color(rgb(TEXT_SECONDARY))
                .child("新建一个 SFTP 连接，开始管理远程 Linux 文件。"),
        )
        .child(
            h_flex()
                .mt(px(20.))
                .child(new_connection_button(view.clone(), true)),
        )
}

/// "新建连接" button: white outline button on the list (132×36, left-aligned
/// icon + label) or the filled primary button in the empty state.
fn new_connection_button(view: Entity<AppShell>, primary: bool) -> Stateful<Div> {
    let base = h_flex()
        .id("new-connection")
        .h(px(36.))
        .min_w(px(132.))
        .px(px(15.))
        .gap(px(6.))
        .items_center()
        .rounded(px(4.))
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
            .hover(|s| s.bg(rgb(0xF7F7F7)))
            .active(|s| s.bg(rgb(0xF0F0F0)))
    };
    let (icon_color, text_color) = if primary {
        (WHITE, WHITE)
    } else {
        (TEXT, TEXT)
    };
    base.child(
        Icon::new(IconName::Plus)
            .size(px(14.))
            .text_color(rgb(icon_color)),
    )
    .child(
        div()
            .text_size(px(13.5))
            .font_weight(FontWeight::NORMAL)
            .text_color(rgb(text_color))
            .child("新建连接"),
    )
    .on_click(move |_, window, cx| {
        view.update(cx, |this, cx| {
            this.open_connect_dialog(DialogMode::New, None, window, cx)
        });
    })
}

/// One 640×76 connection card (design 01).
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
    let last_used = format_last_used(profile.last_used_at.as_deref(), offset);
    let has_last_used = profile.last_used_at.is_some();
    let is_connecting = pending.is_some_and(|p| p.profile_id == id);
    let any_pending = pending.is_some();
    let connect_label: &'static str = if is_connecting {
        "连接中…"
    } else {
        "连接"
    };
    let connect_enabled = !any_pending;

    // Tile: 44×44 rounded 8, #F0F3F7 with #728092 icon; hover turns it
    // #E3EFFA with the primary-coloured icon.
    let tile_group = group.clone();
    let tile = div()
        .size(px(44.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(8.))
        .bg(rgb(ICON_TILE_BG))
        .text_color(rgb(ICON_TILE_FG))
        .group_hover(tile_group, |s| {
            s.bg(rgb(ICON_TILE_ACTIVE_BG)).text_color(rgb(PRIMARY))
        })
        .child(Icon::new(ExtraIcon::Server).size(px(20.)));

    // Name + `user@host:port`.
    let name_block = v_flex()
        .flex_1()
        .min_w_0()
        .ml(px(15.))
        .justify_center()
        .child(
            div()
                .text_size(px(15.))
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(px(20.))
                .text_color(rgb(TEXT))
                .whitespace_nowrap()
                .truncate()
                .child(display_name),
        )
        .child(
            div()
                .mt(px(2.))
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(rgb(TEXT_SECONDARY))
                .whitespace_nowrap()
                .truncate()
                .child(endpoint),
        );

    // "上次连接" block (right-aligned; muted label, date or "从未连接").
    let last_used_block = v_flex()
        .flex_shrink_0()
        .items_end()
        .mr(px(16.))
        .child(
            div()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(rgb(TEXT_MUTED))
                .whitespace_nowrap()
                .child("上次连接"),
        )
        .child(
            div()
                .mt(px(2.))
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(rgb(if has_last_used {
                    TEXT_SECONDARY
                } else {
                    TEXT_MUTED
                }))
                .whitespace_nowrap()
                .child(last_used),
        );

    // Primary "连接" button: 72×32, 13 px semibold.
    let connect_id: ElementId = format!("connect-{key}").into();
    let connect_button = if connect_enabled {
        let view = view.clone();
        let click_id = id.clone();
        div()
            .id(connect_id)
            .w(px(72.))
            .h(px(32.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .occlude()
            .cursor_pointer()
            .bg(rgb(PRIMARY))
            .text_color(rgb(WHITE))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .hover(|s| s.bg(rgb(PRIMARY_HOVER)))
            .active(|s| s.bg(rgb(PRIMARY_ACTIVE)))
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
            .w(px(72.))
            .h(px(32.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .bg(rgb(DISABLED_BG))
            .border_1()
            .border_color(rgb(BORDER))
            .text_color(rgb(TEXT_DISABLED))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(connect_label)
    };

    // "…" menu button (opens the profile context menu).
    let view_menu = view.clone();
    let menu_id = id.clone();
    let ellipsis = icon_btn(
        format!("profile-menu-{key}"),
        Icon::new(IconName::Ellipsis),
        24.,
        16.,
        TEXT_SECONDARY,
        0xF0F0F0,
    )
    .ml(px(8.))
    .on_click(move |event: &ClickEvent, window, cx| {
        let (x, y) = click_position(event);
        let menu_id = menu_id.clone();
        view_menu.update(cx, |this, cx| {
            this.open_profile_menu(menu_id.clone(), x - px(176.), y + px(8.), window, cx)
        });
    });

    // Double-click anywhere on the card connects; right-click opens the menu.
    let view_double = view.clone();
    let double_id = id.clone();
    let view_right = view.clone();
    let right_id = id.clone();

    h_flex()
        .id(format!("profile-card-{key}"))
        .group(group.clone())
        .w_full()
        .h(px(76.))
        .px(px(16.))
        .items_center()
        .rounded(px(8.))
        .bg(rgb(if highlighted { 0xF5FAFE } else { WHITE }))
        .border_1()
        .border_color(rgb(if highlighted { PRIMARY } else { BORDER }))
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
        .child(last_used_block)
        .child(connect_button)
        .child(ellipsis)
}

/// Window-space position of a click (used to anchor context menus).
pub(crate) fn click_position(event: &ClickEvent) -> (Pixels, Pixels) {
    match event {
        ClickEvent::Mouse(mouse) => (mouse.up.position.x, mouse.up.position.y),
        ClickEvent::Keyboard(_) => (px(0.), px(0.)),
        ClickEvent::Touch(touch) => (touch.position.x, touch.position.y),
    }
}
