//! Settings page (designs 19 / 20): an independent tab opened from the global
//! title-bar gear button.
//!
//! Inside the page a left navigation column switches between categories
//! (常规 / 外观 / 数据与日志 / 关于与更新); the right content area hosts the cards
//! for the active category. All changes save immediately.

use std::path::{Path, PathBuf};

use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppShell;
use crate::assets::ExtraIcon;
use crate::config::PermissionFormat;
use crate::ui::components::{SegmentedOption, segmented_control, settings_icon_tile, surface_card};
use crate::ui::font_picker::FontPickerKind;
use crate::ui::font_scale::font_px;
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
    /// Version, license and software update information.
    About,
}

/// Stable key persisted in saved tab snapshots for a settings category.
pub(crate) fn settings_section_key(section: SettingsSection) -> &'static str {
    match section {
        SettingsSection::General => "general",
        SettingsSection::Appearance => "appearance",
        SettingsSection::DataLogs => "data_logs",
        SettingsSection::About => "about",
    }
}

/// Parses a persisted settings category key (unknown keys fall back to 常规).
pub(crate) fn settings_section_from_key(key: &str) -> SettingsSection {
    match key.trim() {
        "appearance" => SettingsSection::Appearance,
        "data_logs" => SettingsSection::DataLogs,
        "about" => SettingsSection::About,
        _ => SettingsSection::General,
    }
}

/// Labels for the five UI font levels (1..=5).
const FONT_LEVEL_LABELS: [&str; 5] = ["小", "中", "大", "超大", "最大"];

/// Repository link shown on the About & Updates page.
const REPOSITORY_URL: &str = "https://github.com/Yuuine/RFM";
/// License section link (README lists both MIT and Apache-2.0).
const LICENSE_URL: &str = "https://github.com/Yuuine/RFM#许可证";

/// Blue text link that opens an external URL in the default browser.
fn external_link(
    view: &Entity<AppShell>,
    id: &'static str,
    label: &'static str,
    url: &'static str,
) -> Stateful<Div> {
    let view_click = view.clone();
    yang_btn(id, label, 30., 12.).on_click(move |_, _, cx| {
        view_click.update(cx, |_, cx| cx.open_url(url));
    })
}

/// Blue text link that opens the in-app 新功能 tab.
fn whats_new_link(view: &Entity<AppShell>) -> Stateful<Div> {
    let view_click = view.clone();
    yang_btn("about-whats-new-link", "此版本新功能", 30., 12.).on_click(move |_, window, cx| {
        view_click.update(cx, |this, cx| this.open_whats_new_tab(window, cx));
    })
}

/// Top information block on the About & Updates page (app icon, name,
/// version, license and external links).
fn about_info(view: &Entity<AppShell>) -> Div {
    h_flex()
        .w_full()
        .items_center()
        .child(
            div()
                .size(px(76.))
                .flex()
                .items_center()
                .justify_center()
                .flex_shrink_0()
                .rounded(px(20.))
                .bg(rgb(WHITE))
                .border_1()
                .border_color(rgb(PRIMARY_BORDER))
                .shadow_sm()
                .child(app_icon_logo(52.)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .ml(px(20.))
                .child(
                    div()
                        .text_size(font_px(26.))
                        .font_weight(FontWeight::BOLD)
                        .line_height(font_px(34.))
                        .text_color(rgb(TEXT))
                        .child("RFM"),
                )
                .child(
                    div()
                        .mt(px(2.))
                        .text_size(font_px(13.5))
                        .line_height(font_px(18.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child("Remote File Manager"),
                )
                .child(
                    div()
                        .mt(px(10.))
                        .text_size(font_px(14.))
                        .line_height(font_px(20.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(format!("版本 {}", env!("CARGO_PKG_VERSION"))),
                )
                .child(
                    div()
                        .mt(px(4.))
                        .text_size(font_px(14.))
                        .line_height(font_px(20.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child("协议许可证：MIT OR Apache-2.0"),
                )
                .child(
                    h_flex()
                        .mt(px(10.))
                        .items_center()
                        .gap(px(16.))
                        .child(external_link(
                            view,
                            "about-github-link",
                            "GitHub 仓库",
                            REPOSITORY_URL,
                        ))
                        .child(external_link(
                            view,
                            "about-license-link",
                            "许可证",
                            LICENSE_URL,
                        ))
                        .child(whats_new_link(view)),
                ),
        )
}

/// Settings row for the "更新后显示新功能" switch (title + description +
/// switch, without an icon; whole row is clickable and keyboard focusable).
fn whats_new_toggle_row(
    view: &Entity<AppShell>,
    window: &Window,
    id: &'static str,
    switch_id: &'static str,
    focus: &FocusHandle,
    checked: bool,
    action: impl Fn(&mut AppShell, &mut Context<AppShell>) + 'static,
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
        .hover(|s| s.bg(rgb(0xF2F7FC)))
        .focus(|s| s.bg(rgb(0xF2F7FC)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, window, cx| {
            window.focus(&focus_click, cx);
            view_click.update(cx, |this, cx| action(this, cx));
        })
        .child(
            v_flex().flex_1().min_w_0().mr(px(16.)).child(
                div()
                    .text_size(font_px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(font_px(20.))
                    .text_color(rgb(TEXT))
                    .child("更新后显示新功能"),
            ),
        )
        .child(switch(switch_id, checked, focused))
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
        .hover(|s| s.bg(rgb(0xF2F7FC)))
        .focus(|s| s.bg(rgb(0xF2F7FC)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, window, cx| {
            window.focus(&focus_click, cx);
            view_click.update(cx, |this, cx| action(this, window, cx));
        })
        .child(settings_icon_tile(icon))
        .child(
            v_flex().flex_1().min_w_0().ml(px(14.)).mr(px(14.)).child(
                div()
                    .text_size(font_px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(font_px(20.))
                    .text_color(rgb(TEXT))
                    .child(title),
            ),
        )
        .child(switch(switch_id, checked, focused))
}

/// Dropdown-like trigger showing the current font family and a chevron; opens
/// the font picker modal when clicked.
fn font_select_trigger(
    view: &Entity<AppShell>,
    id: &'static str,
    kind: FontPickerKind,
    family: String,
) -> Stateful<Div> {
    let view_click = view.clone();
    h_flex()
        .id(id)
        .w(px(200.))
        .h(px(32.))
        .flex_shrink_0()
        .items_center()
        .justify_between()
        .gap(px(8.))
        .px(px(10.))
        .rounded(px(8.))
        .bg(rgb(WHITE))
        .border_1()
        .border_color(rgb(BORDER))
        .occlude()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0xF2F7FC)))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .on_click(move |_, _, cx| {
            view_click.update(cx, |this, cx| this.open_font_picker(kind, cx));
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(font_px(13.))
                .text_color(rgb(TEXT))
                .whitespace_nowrap()
                .truncate()
                .child(family),
        )
        .child(
            Icon::new(ExtraIcon::ChevronDown)
                .size(px(14.))
                .flex_shrink_0()
                .text_color(rgb(TEXT_SECONDARY)),
        )
}

/// One settings row for choosing a font family (title, description and the
/// picker trigger on the right).
fn font_setting_row(
    icon: ExtraIcon,
    title: &'static str,
    description: String,
    trigger: Stateful<Div>,
) -> Div {
    h_flex()
        .w_full()
        .min_h(px(72.))
        .py(px(14.))
        .px(px(20.))
        .items_center()
        .child(settings_icon_tile(icon))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .ml(px(14.))
                .mr(px(14.))
                .child(
                    div()
                        .text_size(font_px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(font_px(20.))
                        .text_color(rgb(TEXT))
                        .child(title),
                )
                .child(
                    div()
                        .mt(px(3.))
                        .text_size(font_px(12.5))
                        .line_height(font_px(17.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(description),
                ),
        )
        .child(trigger)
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
            self.schedule_tabs_save(cx);
            cx.notify();
        }
    }

    fn settings_header(title: &'static str) -> impl IntoElement {
        v_flex().child(
            div()
                .text_size(font_px(28.))
                .font_weight(FontWeight::BOLD)
                .line_height(font_px(38.))
                .text_color(rgb(TEXT))
                .child(title),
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
            .mx(px(10.))
            .mb(px(4.))
            .h(px(38.))
            .px(px(12.))
            .gap(px(10.))
            .items_center()
            .rounded(px(10.))
            .occlude()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, _window, cx| {
                view.update(cx, |this, cx| this.set_settings_section(section, cx));
            })
            .child(
                Icon::new(icon)
                    .size(px(17.))
                    .flex_shrink_0()
                    .text_color(rgb(if active { PRIMARY } else { TEXT_SECONDARY })),
            )
            .child(
                div()
                    .text_size(font_px(13.5))
                    .font_weight(if active {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(rgb(if active { PRIMARY } else { TEXT }))
                    .whitespace_nowrap()
                    .child(label),
            );
        if active {
            item = item.bg(rgb(PRIMARY_SOFT));
        } else {
            item = item.hover(|s| s.bg(rgb(0xEAF2FB)));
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
        let viewport_width = f32::from(window.viewport_size().width);
        let content_px = if viewport_width < 1200. { 28. } else { 44. };
        let content_pt = if viewport_width < 1200. { 36. } else { 48. };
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
            .rounded(px(14.))
            .bg(rgb(NAV_BG))
            .border_1()
            .border_color(rgb(BORDER))
            .overflow_hidden()
            .pt(px(12.))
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
            .child(div().mx(px(16.)).my(px(12.)).h(px(1.)).bg(rgb(DIVIDER)))
            .child(self.settings_nav_item(
                &view,
                "settings-nav-about",
                SettingsSection::About,
                ExtraIcon::Info,
                "关于与更新",
            ));

        // ---- right content --------------------------------------------------
        let row_divider = div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER));

        let content = match self.settings_section {
            SettingsSection::General => {
                let remember_tabs = self.settings.settings().remember_tabs;
                let remember_tabs_row = toggle_row(
                    &view,
                    window,
                    "settings-row-remember-tabs",
                    "remember-tabs",
                    &self.settings_remember_tabs_focus,
                    ExtraIcon::AppWindow,
                    "记住打开的标签页",
                    remember_tabs,
                    |this, _window, cx| this.toggle_remember_tabs(cx),
                );
                let hidden_row = toggle_row(
                    &view,
                    window,
                    "settings-row-show-hidden",
                    "show-hidden",
                    &self.settings_show_hidden_focus,
                    ExtraIcon::Eye,
                    "显示隐藏文件",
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
                    remember,
                    |this, window, cx| this.toggle_remember_window_geometry(window, cx),
                );
                let show_permission = self.settings.settings().show_permission_column;
                let permission_format = self.settings.settings().permission_format;
                let permission_row = toggle_row(
                    &view,
                    window,
                    "settings-row-show-permission",
                    "show-permission",
                    &self.settings_show_permission_focus,
                    ExtraIcon::Lock,
                    "显示权限列",
                    show_permission,
                    |this, _window, cx| this.toggle_show_permission_column(cx),
                );
                let mut general_card = surface_card("settings-card-general")
                    .mt(px(24.))
                    .child(hidden_row)
                    .child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)))
                    .child(remember_row)
                    .child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)))
                    .child(remember_tabs_row)
                    .child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)))
                    .child(permission_row);
                let view_format = view.clone();
                let format_control = segmented_control(
                    &[
                        SegmentedOption {
                            id: "permission-format-rwx".to_string(),
                            value: PermissionFormat::Rwx,
                            label: "rwx".into(),
                            width: 58.,
                        },
                        SegmentedOption {
                            id: "permission-format-numeric".to_string(),
                            value: PermissionFormat::Numeric,
                            label: "数字".into(),
                            width: 58.,
                        },
                    ],
                    permission_format,
                    show_permission,
                    move |format, _window, cx| {
                        view_format.update(cx, |this, cx| {
                            this.set_permission_format(format, cx);
                        });
                    },
                );
                let mut format_label = h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .child(settings_icon_tile(ExtraIcon::SlidersHorizontal))
                    .child(
                        v_flex().flex_1().min_w_0().ml(px(14.)).mr(px(14.)).child(
                            div()
                                .text_size(font_px(14.))
                                .font_weight(FontWeight::MEDIUM)
                                .line_height(font_px(20.))
                                .text_color(rgb(TEXT))
                                .child("权限格式"),
                        ),
                    );
                if !show_permission {
                    format_label = format_label.opacity(0.45);
                }
                let format_row = h_flex()
                    .w_full()
                    .min_h(px(64.))
                    .py(px(12.))
                    .px(px(20.))
                    .items_center()
                    .child(format_label)
                    .child(format_control);
                general_card = general_card
                    .child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)))
                    .child(format_row);
                v_flex()
                    .child(Self::settings_header("常规"))
                    .child(general_card)
            }
            SettingsSection::Appearance => {
                let fixed_theme = h_flex()
                    .w(px(100.))
                    .h(px(28.))
                    .px(px(10.))
                    .flex_shrink_0()
                    .items_center()
                    .justify_between()
                    .rounded(px(8.))
                    .bg(rgb(SECONDARY_BG))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .text_size(font_px(13.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .child("浅色"),
                    )
                    .child(
                        Icon::new(ExtraIcon::ChevronDown)
                            .size(px(12.))
                            .text_color(rgb(TEXT_DISABLED)),
                    );
                let font_level = self.settings.settings().font_level;
                let view_font = view.clone();
                let font_options: Vec<SegmentedOption<u8>> = (1..=5u8)
                    .map(|level| SegmentedOption {
                        id: format!("font-level-{level}"),
                        value: level,
                        label: FONT_LEVEL_LABELS[(level - 1) as usize].into(),
                        width: 44.,
                    })
                    .collect();
                let font_control = segmented_control(
                    &font_options,
                    font_level,
                    true,
                    move |level, _window, cx| {
                        view_font.update(cx, |this, cx| {
                            this.set_font_level(level, cx);
                        });
                    },
                );
                let ui_family = self.fonts.ui_family.clone();
                let ui_trigger = font_select_trigger(
                    &view,
                    "settings-ui-font-trigger",
                    FontPickerKind::Ui,
                    ui_family,
                );
                let mono_family = self.fonts.mono_family.clone();
                let mono_trigger = font_select_trigger(
                    &view,
                    "settings-mono-font-trigger",
                    FontPickerKind::Mono,
                    mono_family,
                );
                v_flex().child(Self::settings_header("外观")).child(
                    surface_card("settings-card-appearance")
                        .mt(px(24.))
                        .child(
                            h_flex()
                                .w_full()
                                .min_h(px(72.))
                                .py(px(14.))
                                .px(px(20.))
                                .items_center()
                                .child(settings_icon_tile(ExtraIcon::Palette))
                                .child(
                                    v_flex().flex_1().min_w_0().ml(px(14.)).mr(px(14.)).child(
                                        div()
                                            .text_size(font_px(14.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .line_height(font_px(20.))
                                            .text_color(rgb(TEXT))
                                            .child("主题"),
                                    ),
                                )
                                .child(fixed_theme),
                        )
                        .child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)))
                        .child(
                            h_flex()
                                .w_full()
                                .min_h(px(64.))
                                .py(px(12.))
                                .px(px(20.))
                                .items_center()
                                .child(settings_icon_tile(ExtraIcon::SlidersHorizontal))
                                .child(
                                    v_flex().flex_1().min_w_0().ml(px(14.)).mr(px(14.)).child(
                                        div()
                                            .text_size(font_px(14.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .line_height(font_px(20.))
                                            .text_color(rgb(TEXT))
                                            .child("字体大小"),
                                    ),
                                )
                                .child(font_control),
                        )
                        .child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)))
                        .child(font_setting_row(
                            ExtraIcon::Palette,
                            "界面字体",
                            "用于菜单、按钮和文件列表".to_string(),
                            ui_trigger,
                        ))
                        .child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)))
                        .child(font_setting_row(
                            ExtraIcon::SlidersHorizontal,
                            "等宽字体",
                            "用于日志、路径和代码块".to_string(),
                            mono_trigger,
                        )),
                )
            }
            SettingsSection::DataLogs => {
                let folder_row = |label: &'static str,
                                  path_text: String,
                                  button_id: &'static str,
                                  dir: PathBuf| {
                    h_flex()
                        .w_full()
                        .min_h(px(72.))
                        .py(px(14.))
                        .px(px(20.))
                        .items_center()
                        .child(settings_icon_tile(ExtraIcon::Folder))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .ml(px(14.))
                                .mr(px(14.))
                                .child(
                                    div()
                                        .text_size(font_px(14.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .line_height(font_px(20.))
                                        .text_color(rgb(TEXT))
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .mt(px(4.))
                                        .min_w_0()
                                        .font_family(mono.clone())
                                        .text_size(font_px(12.5))
                                        .line_height(font_px(18.))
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
                                .text_size(font_px(13.))
                                .on_click(move |_, _window, _cx| {
                                    open_folder(&dir);
                                }),
                        )
                };
                v_flex().child(Self::settings_header("数据与日志")).child(
                    surface_card("settings-card-data")
                        .mt(px(24.))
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
            SettingsSection::About => {
                let show_whats_new = self.settings.settings().show_whats_new;
                let whats_new = whats_new_toggle_row(
                    &view,
                    window,
                    "settings-row-whats-new",
                    "whats-new",
                    &self.settings_show_whats_new_focus,
                    show_whats_new,
                    |this, cx| this.toggle_show_whats_new(cx),
                )
                .into_any_element();
                v_flex()
                    .child(Self::settings_header("关于与更新"))
                    .child(about_info(&view).mt(px(28.)))
                    .child(
                        self.render_settings_update_card(&view, whats_new)
                            .mt(px(28.)),
                    )
            }
        };

        let content_area = v_flex()
            .id("settings-content")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .rounded(px(14.))
            .bg(rgb(WHITE))
            .border_1()
            .border_color(rgb(BORDER))
            .overflow_hidden()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w_full()
                    .px(px(content_px))
                    .pt(px(content_pt))
                    .pb(px(36.))
                    .child(content),
            );

        h_flex()
            .id("settings-page")
            .flex_1()
            .min_h_0()
            .w_full()
            .p(px(10.))
            .gap(px(10.))
            .bg(rgb(BAR_BG))
            .child(sidebar)
            .child(content_area)
    }
}
