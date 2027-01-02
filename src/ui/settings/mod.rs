//! Settings page (designs 19 / 20): an independent tab opened from the global
//! title-bar gear button.
//!
//! Inside the page a left navigation column switches between categories
//! (常规 / 外观 / 数据与日志 / 关于与更新); the right content area hosts the cards
//! for the active category. All changes save immediately.

pub(crate) mod font_picker;
pub(crate) mod update;
pub(crate) mod whats_new;

use std::path::{Path, PathBuf};

use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::*;

use self::font_picker::FontPickerKind;
use crate::app::AppShell;
use crate::config::PermissionFormat;
use crate::ui::components::{
    BtnKind, SegmentedOption, btn, segmented_control, settings_icon_tile, surface_card, switch,
};
use crate::ui::icons::{IconSlot, UiIcon, app_logo, icon as render_icon};
use crate::ui::style::font_scale::{current_scale, font_px};
use crate::ui::style::palette::*;
use crate::ui::system::recovery::display_path;
use crate::update::UpdateState;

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

/// Software-update actions rendered in the Settings → 关于与更新 card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UpdateSettingsAction {
    Details,
    ManualCheck,
    Check,
    RetryDownload,
    Cancel,
    OpenReleases,
    Install,
}

impl UpdateSettingsAction {
    /// Whether this action's button is rendered for the current update state.
    pub(crate) fn is_mounted(self, state: &UpdateState, portable: bool, canceling: bool) -> bool {
        match self {
            Self::Details | Self::ManualCheck => matches!(state, UpdateState::Available(_)),
            Self::Check => matches!(
                state,
                UpdateState::Idle | UpdateState::UpToDate | UpdateState::Error { .. }
            ),
            Self::RetryDownload => {
                matches!(
                    state,
                    UpdateState::Error {
                        manifest: Some(_),
                        ..
                    }
                )
            }
            Self::Cancel => matches!(state, UpdateState::Downloading { .. }) && !canceling,
            Self::OpenReleases => matches!(state, UpdateState::Ready { .. }) && portable,
            Self::Install => matches!(state, UpdateState::Ready { .. }) && !portable,
        }
    }
}

/// Mounted-state rule for one settings focus target, used to detect stale
/// window focus after a control unmounts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SettingsFocusSlot {
    /// Left navigation item; always present on the settings page.
    Nav,
    /// One of the 常规 switch rows.
    GeneralRow,
    /// One of the 关于与更新 switch rows.
    AboutRow,
    /// One software-update action button.
    Update(UpdateSettingsAction),
}

impl SettingsFocusSlot {
    /// Whether the element owning this slot is rendered in the given state.
    pub(crate) fn is_mounted(
        self,
        on_settings: bool,
        section: SettingsSection,
        state: &UpdateState,
        portable: bool,
        canceling: bool,
    ) -> bool {
        if !on_settings {
            return false;
        }
        match self {
            Self::Nav => true,
            Self::GeneralRow => section == SettingsSection::General,
            Self::AboutRow => section == SettingsSection::About,
            Self::Update(action) => {
                section == SettingsSection::About && action.is_mounted(state, portable, canceling)
            }
        }
    }
}

/// Focus targets for the settings navigation and update-card actions. Every
/// action owns a distinct handle so focus can never map one action onto another
/// after the update state changes.
pub(crate) struct SettingsFocus {
    nav_general: FocusHandle,
    nav_appearance: FocusHandle,
    nav_data_logs: FocusHandle,
    nav_about: FocusHandle,
    update_details: FocusHandle,
    update_manual_check: FocusHandle,
    update_check: FocusHandle,
    update_retry_download: FocusHandle,
    update_cancel: FocusHandle,
    update_open_releases: FocusHandle,
    update_install: FocusHandle,
}

impl SettingsFocus {
    pub(crate) fn new(cx: &App) -> Self {
        Self {
            nav_general: cx.focus_handle().tab_stop(true),
            nav_appearance: cx.focus_handle().tab_stop(true),
            nav_data_logs: cx.focus_handle().tab_stop(true),
            nav_about: cx.focus_handle().tab_stop(true),
            update_details: cx.focus_handle().tab_stop(true),
            update_manual_check: cx.focus_handle().tab_stop(true),
            update_check: cx.focus_handle().tab_stop(true),
            update_retry_download: cx.focus_handle().tab_stop(true),
            update_cancel: cx.focus_handle().tab_stop(true),
            update_open_releases: cx.focus_handle().tab_stop(true),
            update_install: cx.focus_handle().tab_stop(true),
        }
    }

    pub(crate) fn nav(&self, section: SettingsSection) -> &FocusHandle {
        match section {
            SettingsSection::General => &self.nav_general,
            SettingsSection::Appearance => &self.nav_appearance,
            SettingsSection::DataLogs => &self.nav_data_logs,
            SettingsSection::About => &self.nav_about,
        }
    }

    pub(crate) fn update(&self, action: UpdateSettingsAction) -> &FocusHandle {
        match action {
            UpdateSettingsAction::Details => &self.update_details,
            UpdateSettingsAction::ManualCheck => &self.update_manual_check,
            UpdateSettingsAction::Check => &self.update_check,
            UpdateSettingsAction::RetryDownload => &self.update_retry_download,
            UpdateSettingsAction::Cancel => &self.update_cancel,
            UpdateSettingsAction::OpenReleases => &self.update_open_releases,
            UpdateSettingsAction::Install => &self.update_install,
        }
    }

    /// Maps a focused handle owned by this group back to its mounted-state rule.
    pub(crate) fn slot(&self, focused: &FocusHandle) -> Option<SettingsFocusSlot> {
        let slot = if focused == &self.nav_general
            || focused == &self.nav_appearance
            || focused == &self.nav_data_logs
            || focused == &self.nav_about
        {
            SettingsFocusSlot::Nav
        } else if focused == &self.update_details {
            SettingsFocusSlot::Update(UpdateSettingsAction::Details)
        } else if focused == &self.update_manual_check {
            SettingsFocusSlot::Update(UpdateSettingsAction::ManualCheck)
        } else if focused == &self.update_check {
            SettingsFocusSlot::Update(UpdateSettingsAction::Check)
        } else if focused == &self.update_retry_download {
            SettingsFocusSlot::Update(UpdateSettingsAction::RetryDownload)
        } else if focused == &self.update_cancel {
            SettingsFocusSlot::Update(UpdateSettingsAction::Cancel)
        } else if focused == &self.update_open_releases {
            SettingsFocusSlot::Update(UpdateSettingsAction::OpenReleases)
        } else if focused == &self.update_install {
            SettingsFocusSlot::Update(UpdateSettingsAction::Install)
        } else {
            return None;
        };
        Some(slot)
    }

    /// Whether `focused` is one of the handles owned by this group.
    pub(crate) fn contains(&self, focused: &FocusHandle) -> bool {
        self.slot(focused).is_some()
    }
}

/// Sidebar width follows the shared workspace navigation width so the
/// settings column aligns with the remote navigation rail.
fn settings_sidebar_width(viewport_width: f32) -> f32 {
    crate::ui::style::palette::nav_width(viewport_width)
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
    text_link(id, label).on_click(move |_, _, cx| {
        view_click.update(cx, |_, cx| cx.open_url(url));
    })
}

/// Blue text link that opens the in-app 新功能 tab.
fn whats_new_link(view: &Entity<AppShell>) -> Stateful<Div> {
    let view_click = view.clone();
    text_link("about-whats-new-link", "此版本新功能").on_click(move |_, window, cx| {
        view_click.update(cx, |this, cx| this.open_whats_new_tab(window, cx));
    })
}

/// Borderless inline text link matching the Web settings on-about links.
fn text_link(id: &'static str, label: &'static str) -> Stateful<Div> {
    h_flex()
        .id(id)
        .h(px(24.))
        .items_center()
        .rounded(px(4.))
        .occlude()
        .cursor_pointer()
        .whitespace_nowrap()
        .text_size(font_px(13.))
        .text_color(rgb(PRIMARY))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .hover(|s| s.text_color(rgb(PRIMARY_HOVER)))
        .child(label)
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
                .child(app_logo(52.)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .ml(px(20.))
                .child(
                    div()
                        .text_size(font_px(24.))
                        .font_weight(FontWeight::BOLD)
                        .line_height(font_px(32.))
                        .text_color(rgb(TEXT))
                        .child("RFM"),
                )
                .child(
                    div()
                        .mt(px(2.))
                        .text_size(font_px(13.))
                        .line_height(font_px(18.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child("Remote File Manager"),
                )
                .child(
                    div()
                        .mt(px(8.))
                        .text_size(font_px(14.))
                        .line_height(font_px(20.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child(format!("版本 {}", env!("CARGO_PKG_VERSION"))),
                )
                .child(
                    div()
                        .mt(px(2.))
                        .text_size(font_px(14.))
                        .line_height(font_px(20.))
                        .text_color(rgb(TEXT_SECONDARY))
                        .child("协议许可证：MIT OR Apache-2.0"),
                )
                .child(
                    h_flex()
                        .mt(px(8.))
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

/// Settings row for an About-page switch (title + optional description +
/// switch, without an icon; whole row is clickable and keyboard focusable).
#[allow(clippy::too_many_arguments)]
fn about_toggle_row(
    view: &Entity<AppShell>,
    window: &Window,
    id: &'static str,
    switch_id: &'static str,
    focus: &FocusHandle,
    title: &'static str,
    description: Option<&'static str>,
    checked: bool,
    action: impl Fn(&mut AppShell, &mut Context<AppShell>) + 'static,
) -> Stateful<Div> {
    let focused = focus.is_focused(window);
    let view_click = view.clone();
    let focus_click = focus.clone();
    let mut copy = v_flex().flex_1().min_w_0().mr(px(14.)).child(
        div()
            .text_size(font_px(14.))
            .font_weight(FontWeight::NORMAL)
            .line_height(font_px(20.))
            .text_color(rgb(TEXT))
            .child(title),
    );
    if let Some(description) = description {
        copy = copy.child(
            div()
                .mt(px(3.))
                .text_size(font_px(13.))
                .line_height(font_px(18.))
                .text_color(rgb(TEXT_SECONDARY))
                .child(description),
        );
    }
    h_flex()
        .id(id)
        .w_full()
        .min_h(px(60.))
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
        .child(copy)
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
    icon: UiIcon,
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
                    .font_weight(FontWeight::NORMAL)
                    .line_height(font_px(20.))
                    .text_color(rgb(TEXT))
                    .child(title),
            ),
        )
        .child(switch(switch_id, checked, focused))
}

/// Width of the font-family select trigger: 200 px at baseline and scaled up
/// at large font levels so long family names remain readable.
fn font_trigger_width(scale: f32) -> f32 {
    (200.0 * scale.max(1.0)).ceil()
}

/// Two-line live font preview at the bottom of the Appearance card. Uses the
/// current UI/monospace families and active font scale; text wraps instead of
/// truncating at narrow windows or large font levels.
fn appearance_preview(ui_family: String, mono_family: String) -> Div {
    v_flex()
        .w_full()
        .items_start()
        .gap(px(6.))
        .px(px(20.))
        .pt(px(16.))
        .pb(px(18.))
        .bg(rgb(0xFBFCFE))
        .child(
            div()
                .text_size(font_px(11.))
                .font_weight(FontWeight::MEDIUM)
                .line_height(font_px(16.))
                .text_color(rgb(TEXT_SECONDARY))
                .child("预览"),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .font_family(ui_family)
                .text_size(font_px(14.))
                .line_height(font_px(20.))
                .text_color(rgb(TEXT))
                .child("RFM 文件管理器 Aa 123"),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .font_family(mono_family)
                .text_size(font_px(14.))
                .line_height(font_px(20.))
                .text_color(rgb(TEXT_SECONDARY))
                .child("10:26:15 app.log /home/demo/report.txt"),
        )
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
        .w(px(font_trigger_width(current_scale())))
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
        .hover(|s| s.bg(rgb(0xF2F7FC)).border_color(rgb(0xCBD8E6)))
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
            render_icon(UiIcon::ChevronDown, IconSlot::Inline)
                .flex_shrink_0()
                .text_color(rgb(TEXT_SECONDARY)),
        )
}

/// One settings row for choosing a font family (title, description and the
/// picker trigger on the right).
fn font_setting_row(
    icon: UiIcon,
    title: &'static str,
    description: String,
    trigger: Stateful<Div>,
) -> Div {
    h_flex()
        .w_full()
        .min_h(px(64.))
        .py(px(12.))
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
                        .font_weight(FontWeight::NORMAL)
                        .line_height(font_px(20.))
                        .text_color(rgb(TEXT))
                        .child(title),
                )
                .child(
                    div()
                        .mt(px(3.))
                        .text_size(font_px(13.))
                        .line_height(font_px(18.))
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
        icon: UiIcon,
        label: &'static str,
    ) -> Stateful<Div> {
        let active = self.settings_section == section;
        let focus = self.settings_focus.nav(section).clone();
        let focus_click = focus.clone();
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
            .track_focus(&focus)
            .tab_stop(true)
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |_, window, cx| {
                window.focus(&focus_click, cx);
                view.update(cx, |this, cx| this.set_settings_section(section, cx));
            })
            .child(
                render_icon(icon, IconSlot::Toolbar)
                    .flex_shrink_0()
                    .text_color(rgb(if active { PRIMARY } else { TEXT })),
            )
            .child(
                div()
                    .text_size(font_px(13.))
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
            item = item
                .hover(|s| s.bg(rgb(0xEAF2FB)))
                .focus(|s| s.bg(rgb(0xEAF2FB)));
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
            .w(px(settings_sidebar_width(viewport_width)))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(NAV_BG))
            .border_r_1()
            .border_color(rgb(NAV_BORDER))
            .overflow_hidden()
            .pt(px(12.))
            .child(self.settings_nav_item(
                &view,
                "settings-nav-general",
                SettingsSection::General,
                UiIcon::General,
                "常规",
            ))
            .child(self.settings_nav_item(
                &view,
                "settings-nav-appearance",
                SettingsSection::Appearance,
                UiIcon::Appearance,
                "外观",
            ))
            .child(self.settings_nav_item(
                &view,
                "settings-nav-data",
                SettingsSection::DataLogs,
                UiIcon::Folder,
                "数据与日志",
            ))
            .child(div().mx(px(16.)).my(px(8.)).h(px(1.)).bg(rgb(DIVIDER)))
            .child(self.settings_nav_item(
                &view,
                "settings-nav-about",
                SettingsSection::About,
                UiIcon::Info,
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
                    UiIcon::Window,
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
                    UiIcon::Eye,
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
                    UiIcon::Window,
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
                    UiIcon::Lock,
                    "显示权限列",
                    show_permission,
                    |this, _window, cx| this.toggle_show_permission_column(cx),
                );
                let mut general_card = surface_card("settings-card-general")
                    .mt(px(22.))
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
                            icon: None,
                        },
                        SegmentedOption {
                            id: "permission-format-numeric".to_string(),
                            value: PermissionFormat::Numeric,
                            label: "数字".into(),
                            width: 58.,
                            icon: None,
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
                    .child(settings_icon_tile(UiIcon::General))
                    .child(
                        v_flex().flex_1().min_w_0().ml(px(14.)).mr(px(14.)).child(
                            div()
                                .text_size(font_px(14.))
                                .font_weight(FontWeight::NORMAL)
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
                    .h(px(28.))
                    .px(px(10.))
                    .gap(px(7.))
                    .flex_shrink_0()
                    .items_center()
                    .rounded(px(8.))
                    .bg(rgb(WHITE))
                    .border_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .size(px(12.))
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(0xC5D2E2))
                            .bg(rgb(WHITE))
                            .child(div().size(px(6.)).rounded_full().bg(rgb(PRIMARY))),
                    )
                    .child(
                        div()
                            .text_size(font_px(13.))
                            .text_color(rgb(TEXT_SECONDARY))
                            .whitespace_nowrap()
                            .child("浅色"),
                    )
                    .child(
                        render_icon(UiIcon::Check, IconSlot::Indicator)
                            .flex_shrink_0()
                            .text_color(rgb(PRIMARY)),
                    );
                let font_level = self.settings.settings().font_level;
                let view_font = view.clone();
                let font_options: Vec<SegmentedOption<u8>> = (1..=5u8)
                    .map(|level| SegmentedOption {
                        id: format!("font-level-{level}"),
                        value: level,
                        label: FONT_LEVEL_LABELS[(level - 1) as usize].into(),
                        width: 44.,
                        icon: None,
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
                        .mt(px(22.))
                        .child(
                            h_flex()
                                .w_full()
                                .min_h(px(64.))
                                .py(px(12.))
                                .px(px(20.))
                                .items_center()
                                .child(settings_icon_tile(UiIcon::Appearance))
                                .child(
                                    v_flex().flex_1().min_w_0().ml(px(14.)).mr(px(14.)).child(
                                        div()
                                            .text_size(font_px(14.))
                                            .font_weight(FontWeight::NORMAL)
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
                                .child(settings_icon_tile(UiIcon::List))
                                .child(
                                    v_flex().flex_1().min_w_0().ml(px(14.)).mr(px(14.)).child(
                                        div()
                                            .text_size(font_px(14.))
                                            .font_weight(FontWeight::NORMAL)
                                            .line_height(font_px(20.))
                                            .text_color(rgb(TEXT))
                                            .child("字体大小"),
                                    ),
                                )
                                .child(font_control),
                        )
                        .child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)))
                        .child(font_setting_row(
                            UiIcon::File,
                            "界面字体",
                            "用于菜单、按钮和文件列表".to_string(),
                            ui_trigger,
                        ))
                        .child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)))
                        .child(font_setting_row(
                            UiIcon::Code,
                            "等宽字体",
                            "用于日志、路径和代码块".to_string(),
                            mono_trigger,
                        ))
                        .child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)))
                        .child(appearance_preview(
                            self.fonts.ui_family.clone(),
                            self.fonts.mono_family.clone(),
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
                        .min_h(px(64.))
                        .py(px(12.))
                        .px(px(20.))
                        .items_center()
                        .child(settings_icon_tile(UiIcon::Folder))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .ml(px(14.))
                                .mr(px(14.))
                                .child(
                                    div()
                                        .text_size(font_px(14.))
                                        .font_weight(FontWeight::NORMAL)
                                        .line_height(font_px(20.))
                                        .text_color(rgb(TEXT))
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .mt(px(3.))
                                        .min_w_0()
                                        .font_family(mono.clone())
                                        .text_size(font_px(13.))
                                        .line_height(font_px(18.))
                                        .text_color(rgb(TEXT_SECONDARY))
                                        .whitespace_nowrap()
                                        .truncate()
                                        .child(path_text),
                                ),
                        )
                        .child(
                            btn(button_id, "打开", BtnKind::Secondary, 30., 12.)
                                .flex_shrink_0()
                                .on_click(move |_, _window, _cx| {
                                    open_folder(&dir);
                                }),
                        )
                };
                v_flex().child(Self::settings_header("数据与日志")).child(
                    surface_card("settings-card-data")
                        .mt(px(22.))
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
                let auto_check = self.settings.settings().update_schedule.auto_check;
                let auto_check_row = about_toggle_row(
                    &view,
                    window,
                    "settings-row-auto-check",
                    "auto-check",
                    &self.settings_auto_check_focus,
                    "自动检查更新",
                    Some("每天检查一次更新，发现新版本时提示"),
                    auto_check,
                    |this, cx| this.toggle_auto_check(cx),
                );
                let show_whats_new = self.settings.settings().show_whats_new;
                let whats_new = about_toggle_row(
                    &view,
                    window,
                    "settings-row-whats-new",
                    "whats-new",
                    &self.settings_show_whats_new_focus,
                    "更新后显示新功能",
                    None,
                    show_whats_new,
                    |this, cx| this.toggle_show_whats_new(cx),
                );
                let toggles = v_flex()
                    .w_full()
                    .child(auto_check_row)
                    .child(div().mx(px(20.)).h(px(1.)).bg(rgb(DIVIDER)))
                    .child(whats_new)
                    .into_any_element();
                v_flex()
                    .child(Self::settings_header("关于与更新"))
                    .child(about_info(&view).mt(px(24.)))
                    .child(self.render_settings_update_card(&view, toggles).mt(px(22.)))
            }
        };

        let content_area = v_flex()
            .id("settings-content")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .bg(rgb(WHITE))
            .overflow_hidden()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(860.))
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
            .bg(rgb(BAR_BG))
            .child(sidebar)
            .child(content_area)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        SettingsFocusSlot, SettingsSection, UpdateSettingsAction, font_trigger_width,
        settings_section_from_key, settings_section_key, settings_sidebar_width,
    };
    use std::path::PathBuf;

    use crate::update::UpdateState;
    use crate::update::manifest::demo_manifest;

    #[test]
    fn font_trigger_widens_for_maximum_font_scale() {
        assert_eq!(font_trigger_width(1.0), 200.0);
        assert!(font_trigger_width(16.0 / 13.0) >= 246.0);
    }

    #[test]
    fn sidebar_aligns_with_shared_navigation_width() {
        assert_eq!(settings_sidebar_width(1120.0), 196.0);
        assert_eq!(settings_sidebar_width(1081.0), 196.0);
        assert_eq!(settings_sidebar_width(1080.0), 177.0);
        assert_eq!(settings_sidebar_width(1040.0), 177.0);
    }

    #[test]
    fn section_keys_round_trip_and_unknown_keys_fall_back_to_general() {
        for section in [
            SettingsSection::General,
            SettingsSection::Appearance,
            SettingsSection::DataLogs,
            SettingsSection::About,
        ] {
            assert_eq!(
                settings_section_from_key(settings_section_key(section)),
                section
            );
        }
        assert_eq!(
            settings_section_from_key("unknown"),
            SettingsSection::General
        );
    }

    #[test]
    fn update_actions_mount_only_in_their_own_states() {
        let manifest = demo_manifest();
        let available = UpdateState::Available(manifest.clone());
        let downloading = UpdateState::Downloading {
            manifest: manifest.clone(),
            received: 10,
            total: 100,
        };
        let ready = UpdateState::Ready {
            manifest: manifest.clone(),
            installer_path: PathBuf::from("RFM-Setup.exe"),
        };
        let failed_retry = UpdateState::Error {
            message: "下载失败".to_string(),
            manifest: Some(manifest.clone()),
        };
        let failed_check = UpdateState::Error {
            message: "检查失败".to_string(),
            manifest: None,
        };

        assert!(UpdateSettingsAction::Details.is_mounted(&available, false, false));
        assert!(UpdateSettingsAction::ManualCheck.is_mounted(&available, false, false));
        assert!(UpdateSettingsAction::Check.is_mounted(&UpdateState::Idle, false, false));
        assert!(UpdateSettingsAction::Check.is_mounted(&UpdateState::UpToDate, false, false));
        assert!(UpdateSettingsAction::Check.is_mounted(&failed_retry, false, false));
        assert!(UpdateSettingsAction::Check.is_mounted(&failed_check, false, false));
        assert!(UpdateSettingsAction::RetryDownload.is_mounted(&failed_retry, false, false));
        assert!(!UpdateSettingsAction::RetryDownload.is_mounted(&failed_check, false, false));
        assert!(UpdateSettingsAction::Cancel.is_mounted(&downloading, false, false));
        assert!(!UpdateSettingsAction::Cancel.is_mounted(&downloading, false, true));
        assert!(UpdateSettingsAction::OpenReleases.is_mounted(&ready, true, false));
        assert!(!UpdateSettingsAction::OpenReleases.is_mounted(&ready, false, false));
        assert!(UpdateSettingsAction::Install.is_mounted(&ready, false, false));
        assert!(!UpdateSettingsAction::Install.is_mounted(&ready, true, false));
        assert!(!UpdateSettingsAction::Install.is_mounted(&UpdateState::Checking, false, false));
        for action in [
            UpdateSettingsAction::Details,
            UpdateSettingsAction::ManualCheck,
            UpdateSettingsAction::Check,
            UpdateSettingsAction::RetryDownload,
            UpdateSettingsAction::Cancel,
            UpdateSettingsAction::OpenReleases,
        ] {
            assert!(!action.is_mounted(&ready, false, false));
        }
    }

    #[test]
    fn settings_focus_slots_require_settings_page_and_matching_section() {
        let ready = UpdateState::Ready {
            manifest: demo_manifest(),
            installer_path: PathBuf::from("RFM-Setup.exe"),
        };
        let nav = SettingsFocusSlot::Nav;
        assert!(nav.is_mounted(true, SettingsSection::General, &ready, false, false));
        assert!(!nav.is_mounted(false, SettingsSection::About, &ready, false, false));

        let install = SettingsFocusSlot::Update(UpdateSettingsAction::Install);
        assert!(!install.is_mounted(true, SettingsSection::General, &ready, false, false));
        assert!(!install.is_mounted(true, SettingsSection::About, &ready, true, false));
        assert!(install.is_mounted(true, SettingsSection::About, &ready, false, false));

        let general = SettingsFocusSlot::GeneralRow;
        assert!(general.is_mounted(true, SettingsSection::General, &ready, false, false));
        assert!(!general.is_mounted(true, SettingsSection::Appearance, &ready, false, false));
        assert!(!general.is_mounted(false, SettingsSection::General, &ready, false, false));

        let about = SettingsFocusSlot::AboutRow;
        assert!(about.is_mounted(true, SettingsSection::About, &ready, false, false));
        assert!(!about.is_mounted(true, SettingsSection::General, &ready, false, false));
    }
}
