//! Remote-view shell (M1b): 02-remote-view.png top bar, left navigation,
//! connection pill with its menu and the 28 px status bar.
//!
//! M1b draws the shell only — M2 mounts the GPUI Kit `DataTable` (virtualised
//! file list), the toolbar actions and the directory navigation here. The
//! main area shows an honest placeholder instead of fake file rows, and the
//! navigation buttons / path bar / filter box are inert placeholders (no
//! click handlers) so nothing misfires before the file browser exists. The
//! two live controls are the connection pill menu (新建连接… / 断开连接) and
//! the status bar, which reflects the engine's connected session.

use gpui_kit::component::{ActiveTheme as _, Icon, IconName, TitleBar, h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppShell;
use crate::assets::ExtraIcon;
use crate::ssh::ConnectionState;
use crate::ui::home::click_position;
use crate::ui::palette::*;
use crate::ui::state::{RemoteSession, Screen};
use crate::ui::widgets::*;

impl AppShell {
    /// Remote top bar (design 02, 48 px, #F3F3F3): inert navigation icons,
    /// the "主目录" path bar, the filter placeholder and the connection pill.
    /// The pill carries `.occlude()` so its clicks are not swallowed by the
    /// title-bar drag area on Windows.
    pub(crate) fn render_remote_top_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut bar = TitleBar::new()
            .h(px(REMOTE_TOP_BAR_HEIGHT))
            .pl(px(8.))
            .bg(rgb(BAR_BG))
            .border_color(rgb(BORDER));

        if let Screen::Remote(session) = &self.ui.screen {
            let nav = h_flex()
                .items_center()
                .flex_shrink_0()
                .child(nav_placeholder(
                    "remote-nav-back",
                    IconName::ArrowLeft,
                    TEXT,
                ))
                .child(nav_placeholder(
                    "remote-nav-forward",
                    IconName::ArrowRight,
                    TEXT_DISABLED,
                ))
                .child(nav_placeholder("remote-nav-up", IconName::ArrowUp, TEXT))
                .child(nav_placeholder(
                    "remote-nav-refresh",
                    IconName::RefreshCw,
                    TEXT,
                ));

            // Path bar: M1b only shows the 主目录 root; breadcrumbs arrive M2.
            let path_bar = h_flex()
                .flex_1()
                .min_w_0()
                .h(px(32.))
                .ml(px(12.))
                .px(px(12.))
                .gap(px(10.))
                .items_center()
                .rounded(px(4.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(BORDER))
                .child(
                    Icon::new(ExtraIcon::House)
                        .size(px(16.))
                        .text_color(rgb(TEXT)),
                )
                .child(
                    div()
                        .text_size(px(14.))
                        .text_color(rgb(TEXT))
                        .whitespace_nowrap()
                        .child("主目录"),
                );

            // Filter box placeholder: M2 replaces it with a real input.
            let filter = h_flex()
                .items_center()
                .flex_shrink_0()
                .w(px(196.))
                .h(px(32.))
                .ml(px(14.))
                .px(px(11.))
                .gap(px(6.))
                .rounded(px(16.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(BORDER))
                .child(
                    Icon::new(IconName::Search)
                        .size(px(16.))
                        .text_color(rgb(TEXT_SECONDARY)),
                )
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(TEXT_MUTED))
                        .whitespace_nowrap()
                        .child("过滤当前目录"),
                );

            let disconnecting = self.ui.state == ConnectionState::Disconnecting;
            let (dot_color, pill_label) = if disconnecting {
                (TEXT_DISABLED, "正在断开…".to_string())
            } else {
                (SUCCESS, format!("已连接 · {}", session.display_name))
            };
            let view_pill = cx.entity();
            let pill = h_flex()
                .id("remote-connection-pill")
                .flex_shrink_0()
                .ml(px(14.))
                .items_center()
                .h(px(32.))
                .px(px(12.))
                .gap(px(7.))
                .rounded(px(16.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(BORDER))
                .occlude()
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                .hover(|s| s.bg(rgb(0xF7F7F7)))
                .active(|s| s.bg(rgb(0xF0F0F0)))
                .child(dot(7., dot_color))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(TEXT))
                        .whitespace_nowrap()
                        .child(pill_label),
                )
                .child(
                    Icon::new(IconName::ChevronDown)
                        .size(px(14.))
                        .text_color(rgb(TEXT_SECONDARY)),
                )
                .on_click(move |event: &ClickEvent, window, cx| {
                    let (x, y) = click_position(event);
                    view_pill.update(cx, |this, cx| {
                        this.open_pill_menu(x - px(100.), y + px(8.), window, cx)
                    });
                });

            bar = bar.child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .pr(px(8.))
                    .child(nav)
                    .child(path_bar)
                    .child(filter)
                    .child(pill),
            );
        }
        bar
    }

    /// Below the top bar: 208 px navigation column, white main area and the
    /// 28 px status bar.
    pub(crate) fn render_remote_body(&mut self, cx: &mut Context<Self>) -> Div {
        let Screen::Remote(session) = &self.ui.screen else {
            return div();
        };
        let session = session.clone();
        let mono = cx.theme().mono_font_family.clone();

        // Left navigation (208 px, #F7F7F7): 远程 group, the connection row,
        // 主目录 (selected) and 根目录 /. The two directory rows are inert
        // placeholders until M2 wires directory navigation.
        let selected_home = h_flex()
            .relative()
            .ml(px(8.))
            .w(px(192.))
            .h(px(30.))
            .pl(px(16.))
            .gap(px(8.))
            .items_center()
            .rounded(px(4.))
            .bg(rgb(PRIMARY_SOFT))
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(7.))
                    .w(px(3.))
                    .h(px(16.))
                    .rounded(px(2.))
                    .bg(rgb(PRIMARY)),
            )
            .child(
                Icon::new(ExtraIcon::House)
                    .size(px(16.))
                    .text_color(rgb(PRIMARY)),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(rgb(PRIMARY))
                    .whitespace_nowrap()
                    .child("主目录"),
            );
        let root_row = h_flex()
            .ml(px(8.))
            .w(px(192.))
            .h(px(30.))
            .pl(px(16.))
            .gap(px(8.))
            .items_center()
            .rounded(px(4.))
            .child(
                Icon::new(IconName::HardDrive)
                    .size(px(16.))
                    .text_color(rgb(TEXT_SECONDARY)),
            )
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(rgb(TEXT))
                    .whitespace_nowrap()
                    .child("根目录 /"),
            );

        let sidebar = v_flex()
            .w(px(NAV_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(NAV_BG))
            .border_r_1()
            .border_color(rgb(BORDER))
            .pt(px(14.))
            .child(
                div()
                    .pl(px(16.))
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child("远程"),
            )
            .child(
                h_flex()
                    .items_center()
                    .h(px(28.))
                    .mt(px(8.))
                    .pl(px(18.))
                    .pr(px(12.))
                    .gap(px(8.))
                    .child(dot(7., SUCCESS))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(TEXT))
                            .whitespace_nowrap()
                            .truncate()
                            .child(session.display_name.clone()),
                    ),
            )
            .child(v_flex().mt(px(6.)).child(selected_home).child(root_row));

        // Main area: M2 mounts the GPUI Kit DataTable (virtualised file list)
        // and toolbar here. M1b shows an honest placeholder, never fake rows.
        let main = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(WHITE))
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(px(56.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(12.))
                    .bg(rgb(ICON_TILE_BG))
                    .text_color(rgb(ICON_TILE_FG))
                    .child(Icon::new(IconName::FolderOpen).size(px(28.))),
            )
            .child(
                div()
                    .mt(px(16.))
                    .text_size(px(14.))
                    .text_color(rgb(TEXT))
                    .child(format!("已连接到 {}", session.display_name)),
            )
            .child(
                div()
                    .mt(px(6.))
                    .font_family(mono.clone())
                    .text_size(px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(format!("远程目录 {}", session.home_dir)),
            )
            .child(
                div()
                    .mt(px(10.))
                    .text_size(px(12.))
                    .text_color(rgb(TEXT_MUTED))
                    .child("文件列表将在后续版本中显示。"),
            );

        let middle = h_flex()
            .flex_1()
            .min_w_0()
            .w_full()
            .child(sidebar)
            .child(main);

        let status = self.render_status_bar(&session, &mono);

        v_flex()
            .flex_1()
            .min_w_0()
            .w_full()
            .child(middle)
            .child(status)
    }

    /// Status bar (28 px, #F3F3F3): connection state + display name on the
    /// left, remote home directory next to it. Transfer speed / counts are
    /// added in M3.
    fn render_status_bar(&self, session: &RemoteSession, mono: &SharedString) -> Div {
        let disconnecting = self.ui.state == ConnectionState::Disconnecting;
        h_flex()
            .items_center()
            .w_full()
            .h(px(STATUS_BAR_HEIGHT))
            .flex_shrink_0()
            .bg(rgb(BAR_BG))
            .border_t_1()
            .border_color(rgb(BORDER))
            .pl(px(16.))
            .gap(px(8.))
            .child(dot(
                7.,
                if disconnecting {
                    TEXT_DISABLED
                } else {
                    SUCCESS
                },
            ))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(TEXT))
                    .whitespace_nowrap()
                    .child(format!("已连接 {}", session.display_name)),
            )
            .child(
                div()
                    .ml(px(16.))
                    .flex_1()
                    .min_w_0()
                    .font_family(mono.clone())
                    .text_size(px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .whitespace_nowrap()
                    .truncate()
                    .child(session.home_dir.clone()),
            )
    }
}

/// Inert navigation icon placeholder (34×32 hit box, 16 px icon).
fn nav_placeholder(id: &'static str, icon: IconName, color: u32) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(34.))
        .flex()
        .items_center()
        .justify_center()
        .child(Icon::new(icon).size(px(16.)).text_color(rgb(color)))
}
