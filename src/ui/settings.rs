//! Settings page (designs 19 / 20): an independent tab opened from the global
//! title-bar gear button.
//!
//! Inside the page a left navigation column switches between categories
//! (常规 / 外观 / 数据与日志 / 关于); the right content area hosts the cards
//! for the active category. All changes save immediately.

use std::path::{Path, PathBuf};

use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppShell;
use crate::assets::ExtraIcon;
use crate::ui::palette::*;
use crate::ui::recovery::display_path;
use crate::ui::widgets::*;

/// Categories shown in the settings tab's left navigation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SettingsSection {
    /// Hidden-files switch and window-geometry memory.
    #[default]
    General,
    /// Theme / language (light-only, read-only note for now).
    Appearance,
    /// Configuration and log folders with "open" actions.
    DataLogs,
    /// Version and license information.
    About,
}

/// Opens a directory in the system file manager (creating it first).
fn open_folder(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer").arg(dir).spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    }
}

fn group_label(label: &'static str) -> Div {
    div()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .line_height(px(18.))
        .text_color(rgb(TEXT_SECONDARY))
        .child(label)
}

/// One clickable / focusable switch row: the whole row toggles on click,
/// Enter or Space; hover and keyboard focus show a subtle row highlight and
/// a focus halo around the switch. Long descriptions wrap without pushing
/// the switch out of the card.
#[allow(clippy::too_many_arguments)]
fn toggle_row(
    view: &Entity<AppShell>,
    window: &Window,
    id: &'static str,
    switch_id: &'static str,
    focus: &FocusHandle,
    icon: ExtraIcon,
    title: &'static str,
    desc: &'static str,
    checked: bool,
    action: impl Fn(&mut AppShell, &mut Window, &mut Context<AppShell>) + 'static,
) -> Stateful<Div> {
    let focused = focus.is_focused(window);
    let view_click = view.clone();
    let focus_click = focus.clone();
    h_flex()
        .id(id)
        .w_full()
        .min_h(px(64.))
        .py(px(12.))
        .px(px(20.))
        .items_center()
        .occlude()
        .cursor_pointer()
        .track_focus(focus)
        .tab_stop(true)
        .hover(|s| s.bg(rgb(0xF7F7F7)))
        .focus(|s| s.bg(rgb(0xF7F7F7)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, window, cx| {
            window.focus(&focus_click, cx);
            view_click.update(cx, |this, cx| action(this, window, cx));
        })
        .child(
            Icon::new(icon)
                .size(px(16.))
                .flex_shrink_0()
                .text_color(rgb(TEXT_SECONDARY)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .ml(px(12.))
                .mr(px(12.))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(px(20.))
                        .text_color(rgb(TEXT))
                        .child(title),
                )
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .whitespace_normal()
                        .child(desc),
                ),
        )
        .child(switch(switch_id, checked, focused))
}

impl AppShell {
    /// Switches the active category in the settings page.
    pub(crate) fn set_settings_section(
        &mut self,
        section: SettingsSection,
        cx: &mut Context<Self>,
    ) {
        if self.settings_section != section {
            self.settings_section = section;
            cx.notify();
        }
    }

    fn settings_header(title: &'static str, subtitle: &'static str) -> impl IntoElement {
        v_flex()
            .child(
                div()
                    .text_size(px(24.))
                    .font_weight(FontWeight::BOLD)
                    .line_height(px(34.))
                    .text_color(rgb(TEXT))
                    .child(title),
            )
            .child(
                div()
                    .mt(px(8.))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(subtitle),
            )
    }

    fn settings_nav_item(
        &self,
        view: &Entity<AppShell>,
        id: &'static str,
        section: SettingsSection,
        icon: ExtraIcon,
        label: &'static str,
    ) -> Stateful<Div> {
        let active = self.settings_section == section;
        let view = view.clone();
        let mut item = h_flex()
            .id(id)
            .mx(px(8.))
            .mb(px(2.))
            .h(px(36.))
            .px(px(12.))
            .gap(px(8.))
            .items_center()
            .rounded(px(6.))
            .occlude()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, _window, cx| {
                view.update(cx, |this, cx| this.set_settings_section(section, cx));
            })
            .child(
                Icon::new(icon)
                    .size(px(16.))
                    .flex_shrink_0()
                    .text_color(rgb(TEXT_SECONDARY)),
            )
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(if active {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(rgb(TEXT))
                    .whitespace_nowrap()
                    .child(label),
            );
        if active {
            item = item.bg(rgb(0xE5E5E5));
        } else {
            item = item.hover(|s| s.bg(rgb(0xEFEFEF)));
        }
        item
    }

    /// Renders the settings tab page (designs 19 / 20): category sidebar on
    /// the left and the active category's cards on the right.
    pub(crate) fn render_settings_page(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let view = cx.entity();
        let mono = cx.theme().mono_font_family.clone();
        let show_hidden = self.settings.settings().show_hidden;
        let remember = self.settings.settings().remember_window_geometry;
        let config_dir = self
            .settings
            .path()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let log_dir = self
            .log
            .path()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let config_text = display_path(&config_dir);
        let log_text = display_path(&log_dir);

        // ---- left navigation ------------------------------------------------
        let sidebar = v_flex()
            .id("settings-sidebar")
            .w(px(208.))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(NAV_BG))
            .border_r_1()
            .border_color(rgb(BORDER))
            .pt(px(8.))
            .child(self.settings_nav_item(
                &view,
                "settings-nav-general",
                SettingsSection::General,
                ExtraIcon::SlidersHorizontal,
                "常规",
            ))
            .child(self.settings_nav_item(
                &view,
                "settings-nav-appearance",
                SettingsSection::Appearance,
                ExtraIcon::Palette,
                "外观",
            ))
            .child(self.settings_nav_item(
                &view,
                "settings-nav-data",
                SettingsSection::DataLogs,
                ExtraIcon::Folder,
                "数据与日志",
            ))
            .child(div().mx(px(16.)).my(px(10.)).h(px(1.)).bg(rgb(BORDER)))
            .child(self.settings_nav_item(
                &view,
                "settings-nav-about",
                SettingsSection::About,
                ExtraIcon::Info,
                "关于",
            ));

        // ---- right content --------------------------------------------------
        let card = |id: &'static str| {
            v_flex()
                .id(id)
                .w_full()
                .rounded(px(8.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(BORDER))
                .overflow_hidden()
        };
        let row_divider = div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER));

        let content = match self.settings_section {
            SettingsSection::General => {
                let hidden_row = toggle_row(
                    &view,
                    window,
                    "settings-row-show-hidden",
                    "show-hidden",
                    &self.settings_show_hidden_focus,
                    ExtraIcon::Eye,
                    "显示隐藏文件",
                    "在远程文件列表中显示以「.」开头的隐藏文件和文件夹。",
                    show_hidden,
                    |this, window, cx| this.toggle_show_hidden(window, cx),
                );
                let remember_row = toggle_row(
                    &view,
                    window,
                    "settings-row-remember-window",
                    "remember-window",
                    &self.settings_remember_focus,
                    ExtraIcon::AppWindow,
                    "记住窗口位置与大小",
                    "启动时恢复上次窗口的位置、大小及最大化状态。",
                    remember,
                    |this, window, cx| this.toggle_remember_window_geometry(window, cx),
                );
                v_flex()
                    .child(Self::settings_header("常规", "管理文件列表显示及窗口行为"))
                    .child(group_label("文件列表与窗口").mt(px(28.)))
                    .child(
                        card("settings-card-general")
                            .mt(px(10.))
                            .child(hidden_row)
                            .child(row_divider)
                            .child(remember_row),
                    )
            }
            SettingsSection::Appearance => {
                let fixed_theme = h_flex()
                    .w(px(100.))
                    .h(px(28.))
                    .px(px(10.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .rounded(px(4.))
                    .bg(rgb(SECONDARY_BG))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .child("浅色"),
                    )
                    .child(
                        Icon::new(ExtraIcon::ChevronDown)
                            .size(px(12.))
                            .text_color(rgb(TEXT_DISABLED)),
                    );
                v_flex()
                    .child(Self::settings_header("外观", "主题与界面语言"))
                    .child(group_label("主题").mt(px(28.)))
                    .child(
                        card("settings-card-appearance")
                            .mt(px(10.))
                            .child(
                                h_flex()
                                    .w_full()
                                    .min_h(px(64.))
                                    .py(px(12.))
                                    .px(px(20.))
                                    .items_center()
                                    .child(
                                        Icon::new(ExtraIcon::Palette)
                                            .size(px(16.))
                                            .flex_shrink_0()
                                            .text_color(rgb(TEXT_SECONDARY)),
                                    )
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .ml(px(12.))
                                            .mr(px(12.))
                                            .child(
                                                div()
                                                    .text_size(px(14.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .line_height(px(20.))
                                                    .text_color(rgb(TEXT))
                                                    .child("主题"),
                                            )
                                            .child(
                                                div()
                                                    .mt(px(4.))
                                                    .text_size(px(13.))
                                                    .line_height(px(18.))
                                                    .text_color(rgb(TEXT_SECONDARY))
                                                    .whitespace_normal()
                                                    .child("当前仅提供浅色主题；深色主题、跟随系统与英文界面将在后续版本提供。"),
                                            ),
                                    )
                                    .child(fixed_theme),
                            ),
                    )
            }
            SettingsSection::DataLogs => {
                let folder_row = |label: &'static str,
                                  path_text: String,
                                  button_id: &'static str,
                                  dir: PathBuf| {
                    h_flex()
                        .w_full()
                        .min_h(px(64.))
                        .py(px(12.))
                        .px(px(20.))
                        .items_center()
                        .child(
                            Icon::new(ExtraIcon::Folder)
                                .size(px(16.))
                                .flex_shrink_0()
                                .text_color(rgb(TEXT_SECONDARY)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .ml(px(12.))
                                .mr(px(12.))
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .line_height(px(20.))
                                        .text_color(rgb(TEXT))
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .mt(px(4.))
                                        .min_w_0()
                                        .font_family(mono.clone())
                                        .text_size(px(12.5))
                                        .line_height(px(18.))
                                        .text_color(rgb(TEXT_SECONDARY))
                                        .whitespace_nowrap()
                                        .truncate()
                                        .child(path_text),
                                ),
                        )
                        .child(
                            btn(button_id, "打开", BtnKind::Secondary, 28., 16.)
                                .w(px(64.))
                                .flex_shrink_0()
                                .text_size(px(13.))
                                .on_click(move |_, _window, _cx| {
                                    open_folder(&dir);
                                }),
                        )
                };
                v_flex()
                    .child(Self::settings_header("数据与日志", "配置、日志与诊断"))
                    .child(group_label("文件夹").mt(px(28.)))
                    .child(
                        card("settings-card-data")
                            .mt(px(10.))
                            .child(folder_row(
                                "配置文件夹",
                                config_text,
                                "settings-open-config",
                                config_dir,
                            ))
                            .child(row_divider)
                            .child(folder_row(
                                "日志文件夹",
                                log_text,
                                "settings-open-logs",
                                log_dir,
                            )),
                    )
            }
            SettingsSection::About => v_flex()
                .child(Self::settings_header("关于", "版本与许可"))
                .child(group_label("应用信息").mt(px(28.)))
                .child(
                    card("settings-card-about").mt(px(10.)).child(
                        h_flex()
                            .w_full()
                            .min_h(px(64.))
                            .py(px(12.))
                            .px(px(20.))
                            .items_center()
                            .child(
                                Icon::new(ExtraIcon::Info)
                                    .size(px(16.))
                                    .flex_shrink_0()
                                    .text_color(rgb(TEXT_SECONDARY)),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .ml(px(12.))
                                    .child(
                                        div()
                                            .text_size(px(14.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .line_height(px(20.))
                                            .text_color(rgb(TEXT))
                                            .child("RFM · Remote File Manager"),
                                    )
                                    .child(
                                        div()
                                            .mt(px(4.))
                                            .text_size(px(13.))
                                            .line_height(px(18.))
                                            .text_color(rgb(TEXT_SECONDARY))
                                            .child(format!(
                                                "版本 {} · MIT OR Apache-2.0",
                                                env!("CARGO_PKG_VERSION")
                                            )),
                                    ),
                            ),
                    ),
                ),
        };

        let content_area = v_flex()
            .id("settings-content")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .bg(rgb(WHITE))
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w_full()
                    .px(px(40.))
                    .pt(px(56.))
                    .pb(px(32.))
                    .child(content),
            );

        h_flex()
            .id("settings-page")
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(rgb(WHITE))
            .child(sidebar)
            .child(content_area)
    }
}
