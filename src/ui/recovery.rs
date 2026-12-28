//! Startup recovery window (M4-3, US-605 AC4, design 15).
//!
//! When `profiles.json` or `settings.json` exists but cannot be read, parsed
//! or has an unsupported version, the app opens this standalone 560×352 window
//! instead of the main window. Nothing is modified until the user chooses
//! 「备份并重建」; 「退出程序」 (or closing the window) exits without touching
//! any file. The window has no close button and must be answered.

use std::ffi::OsString;

use gpui_kit::component::{ActiveTheme as _, Icon, IconName, TitleBar, h_flex, v_flex};
use gpui_kit::*;

use crate::app::{AppServices, AppShell, window_options_with_geometry as main_window_options};
use crate::config::ConfigProblem;
use crate::launch::{AppPaths, AutomationScenario};
use crate::theme::APP_NAME;
use crate::ui::font_scale::font_px;
use crate::ui::palette::*;
use crate::ui::widgets::*;

/// Fixed width of the recovery window (design 15).
pub const RECOVERY_WIDTH: f32 = 560.0;
/// Height with one problem; each extra problem adds room for another path group.
pub const RECOVERY_HEIGHT: f32 = 352.0;
/// Additional height per extra corrupt file (two files → 416).
const RECOVERY_EXTRA_HEIGHT: f32 = 64.0;

/// Window height for `count` corrupt files: 352 with one, taller with more.
pub fn recovery_window_height(count: usize) -> f32 {
    if count > 1 {
        RECOVERY_HEIGHT + RECOVERY_EXTRA_HEIGHT * (count - 1) as f32
    } else {
        RECOVERY_HEIGHT
    }
}

/// Window options for the standalone recovery window (560 wide, no native
/// titlebar controls, not resizable).
pub fn recovery_window_options(cx: &mut App, problem_count: usize) -> WindowOptions {
    let height = recovery_window_height(problem_count);
    let mut options = TitleBar::window_options();
    options.window_bounds = Some(WindowBounds::Windowed(Bounds::centered(
        None,
        size(px(RECOVERY_WIDTH), px(height)),
        cx,
    )));
    options.titlebar = Some(TitlebarOptions {
        title: Some(APP_NAME.into()),
        ..TitleBar::title_bar_options()
    });
    options.is_resizable = false;
    options.is_minimizable = false;
    options.window_min_size = Some(size(px(RECOVERY_WIDTH), px(height)));
    options
}

/// Abbreviates the known environment prefixes (`%APPDATA%`, `%LOCALAPPDATA%`,
/// `%USERPROFILE%`) for display, matching the design 15 path style.
pub(crate) fn abbreviate_path(
    path: &str,
    appdata: Option<&str>,
    local_appdata: Option<&str>,
    user_profile: Option<&str>,
) -> String {
    for (name, prefix) in [
        ("APPDATA", appdata),
        ("LOCALAPPDATA", local_appdata),
        ("USERPROFILE", user_profile),
    ] {
        let Some(prefix) = prefix.map(|p| p.trim_end_matches(['\\', '/'])) else {
            continue;
        };
        if prefix.is_empty() || path.len() <= prefix.len() {
            continue;
        }
        let is_prefix = path.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes());
        let rest = &path[prefix.len()..];
        if is_prefix && (rest.starts_with('\\') || rest.starts_with('/')) {
            return format!("%{name}%{rest}");
        }
    }
    path.to_string()
}

pub(crate) fn display_path(path: &std::path::Path) -> String {
    let appdata = std::env::var("APPDATA").ok();
    let local = std::env::var("LOCALAPPDATA").ok();
    let profile = std::env::var("USERPROFILE").ok();
    abbreviate_path(
        &path.display().to_string(),
        appdata.as_deref(),
        local.as_deref(),
        profile.as_deref(),
    )
}

/// Inputs for launching the standalone recovery window.
pub struct RecoveryLaunch {
    pub problems: Vec<ConfigProblem>,
    pub paths: AppPaths,
    pub memory_credentials: bool,
    pub exit_after_ms: Option<u64>,
    pub scenario: Option<AutomationScenario>,
    pub forwarded_args: Vec<OsString>,
}

/// Standalone startup recovery view (design 15).
pub struct RecoveryView {
    problems: Vec<ConfigProblem>,
    paths: AppPaths,
    memory_credentials: bool,
    exit_after_ms: Option<u64>,
    scenario: Option<AutomationScenario>,
    forwarded_args: Vec<OsString>,
    error: Option<String>,
}

impl RecoveryView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>, launch: RecoveryLaunch) -> Self {
        let RecoveryLaunch {
            problems,
            paths,
            memory_credentials,
            exit_after_ms,
            scenario,
            forwarded_args,
        } = launch;
        if let Some(ms) = exit_after_ms {
            cx.spawn_in(window, async move |_this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(ms))
                    .await;
                let _ = cx.update(|_window, cx| cx.quit());
            })
            .detach();
        }
        Self {
            problems,
            paths,
            memory_credentials,
            exit_after_ms,
            scenario,
            forwarded_args,
            error: None,
        }
    }

    fn quit(&mut self, cx: &mut Context<Self>) {
        cx.quit();
    }

    /// 「备份并重建」: open the services (which backs up only the corrupt
    /// files), then swap this window for the main window.
    fn backup_and_rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        let services = match AppServices::open(&self.paths, self.memory_credentials) {
            Ok(services) => services,
            Err(message) => {
                self.error = Some(format!("无法启动主窗口：{message}"));
                cx.notify();
                return;
            }
        };
        crate::crash_guard::spawn_guard_logged(services.log(), &self.forwarded_args);
        let geometry = services.window_geometry();
        let exit_after_ms = self.exit_after_ms;
        let scenario = self
            .scenario
            .filter(|scenario| !matches!(scenario, AutomationScenario::StartupRecovery));
        let options = main_window_options(cx, geometry);
        let task = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| AppShell::new(window, cx, services, exit_after_ms, scenario, true))
        });
        let recovery_window = window.window_handle();
        cx.spawn(async move |this, cx| {
            if task.await.is_ok() {
                cx.update(|cx| {
                    let _ = recovery_window.update(cx, |_, window, _| window.remove_window());
                });
            } else {
                let _ = this.update(cx, |this, cx| {
                    this.error = Some("无法打开主窗口，请重试或退出程序。".to_string());
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

fn path_group(problem: &ConfigProblem, mono: &SharedString) -> AnyElement {
    let row = |label: &'static str, value: String| {
        h_flex()
            .items_center()
            .gap(px(16.))
            .child(
                div()
                    .w(px(48.))
                    .flex_shrink_0()
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child(label),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .font_family(mono.clone())
                    .text_size(font_px(12.))
                    .text_color(rgb(TEXT))
                    .whitespace_nowrap()
                    .truncate()
                    .child(value),
            )
    };
    v_flex()
        .w_full()
        .gap(px(8.))
        .child(row("文件", display_path(&problem.path)))
        .child(row("备份为", display_path(&problem.backup_path)))
        .into_any_element()
}

impl Render for RecoveryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        let mono = cx.theme().mono_font_family.clone();
        let corner_radii = gpui_kit::component::window_corner_radii(window, cx);

        let header = h_flex()
            .items_center()
            .gap(px(8.))
            .h(px(24.))
            .child(
                Icon::new(IconName::TriangleAlert)
                    .size(px(18.))
                    .text_color(rgb(WARNING)),
            )
            .child(
                div()
                    .text_size(font_px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(TEXT))
                    .child("配置文件无法读取"),
            )
            .on_mouse_down(MouseButton::Left, |_, window, _| {
                window.start_window_move();
            });

        let description = div()
            .mt(px(14.))
            .text_size(font_px(14.))
            .line_height(font_px(22.))
            .text_color(rgb(TEXT))
            .child("读取连接列表或设置时出错，文件可能已损坏或被其他程序占用。可以先将现有文件备份，再以默认配置启动。");

        let mut groups: Vec<AnyElement> = Vec::new();
        for (index, problem) in self.problems.iter().enumerate() {
            if index > 0 {
                groups.push(
                    div()
                        .w_full()
                        .h(px(1.))
                        .mt(px(8.))
                        .mb(px(8.))
                        .bg(rgb(DIVIDER))
                        .into_any_element(),
                );
            }
            groups.push(path_group(problem, &mono));
        }
        let info_card = v_flex()
            .w_full()
            .mt(px(14.))
            .px(px(16.))
            .py(px(12.))
            .rounded(px(12.))
            .bg(rgb(SECONDARY_BG))
            .border_1()
            .border_color(rgb(BORDER))
            .children(groups);

        let warning = h_flex()
            .items_center()
            .w_full()
            .mt(px(12.))
            .px(px(12.))
            .py(px(8.))
            .gap(px(8.))
            .rounded(px(9.))
            .bg(rgb(WARNING_BG))
            .border_1()
            .border_color(rgb(0xF1D08A))
            .child(
                Icon::new(IconName::TriangleAlert)
                    .size(px(15.))
                    .flex_shrink_0()
                    .text_color(rgb(WARNING)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(font_px(12.))
                    .line_height(font_px(18.))
                    .text_color(rgb(TEXT_SECONDARY))
                    .child("备份文件保存在同一目录，原文件不会被删除；如需排查可查看日志。"),
            );

        let view_quit = view.clone();
        let quit_button = btn("recovery-quit", "退出程序", BtnKind::Secondary, 36., 24.)
            .min_w(px(84.))
            .on_click(move |_, _window, cx| {
                view_quit.update(cx, |this, cx| this.quit(cx));
            });
        let view_rebuild = view.clone();
        let rebuild_button = btn("recovery-rebuild", "备份并重建", BtnKind::Primary, 36., 24.)
            .min_w(px(112.))
            .on_click(move |_, window, cx| {
                view_rebuild.update(cx, |this, cx| this.backup_and_rebuild(window, cx));
            });

        let mut footer = h_flex()
            .items_center()
            .justify_end()
            .w_full()
            .mt(px(14.))
            .gap(px(8.));
        if let Some(error) = &self.error {
            footer = footer.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(font_px(12.))
                    .text_color(rgb(DANGER))
                    .child(error.clone()),
            );
        }
        let footer = footer.child(quit_button).child(rebuild_button);

        v_flex()
            .id("recovery-root")
            .size_full()
            .bg(rgb(WHITE))
            .rounded_tl(corner_radii.top_left)
            .rounded_tr(corner_radii.top_right)
            .rounded_bl(corner_radii.bottom_left)
            .rounded_br(corner_radii.bottom_right)
            .text_color(rgb(TEXT))
            .px(px(24.))
            .pt(px(20.))
            .pb(px(20.))
            .occlude()
            .child(header)
            .child(description)
            .child(info_card)
            .child(warning)
            .child(div().w_full().h(px(1.)).mt(px(14.)).bg(rgb(DIVIDER)))
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::{abbreviate_path, recovery_window_height};

    #[test]
    fn recovery_height_is_352_for_one_file_and_grows_for_two() {
        assert_eq!(recovery_window_height(1), 352.0);
        assert_eq!(recovery_window_height(0), 352.0);
        assert_eq!(recovery_window_height(2), 416.0);
    }

    #[test]
    fn abbreviate_path_uses_env_placeholders_for_known_roots() {
        let path = r"C:\Users\demo\AppData\Roaming\RemoteFileManager\profiles.json";
        assert_eq!(
            abbreviate_path(
                path,
                Some(r"C:\Users\demo\AppData\Roaming"),
                Some(r"C:\Users\demo\AppData\Local"),
                Some(r"C:\Users\demo"),
            ),
            r"%APPDATA%\RemoteFileManager\profiles.json"
        );
        let local = r"C:\Users\demo\AppData\Local\RemoteFileManager\logs\app.log";
        assert_eq!(
            abbreviate_path(local, None, Some(r"C:\Users\demo\AppData\Local"), None),
            r"%LOCALAPPDATA%\RemoteFileManager\logs\app.log"
        );
        // Case-insensitive Windows prefix match; unrelated roots stay as-is.
        assert_eq!(
            abbreviate_path(
                r"c:\users\demo\AppData\Roaming\RemoteFileManager\settings.json",
                Some(r"C:\Users\demo\AppData\Roaming"),
                None,
                None,
            ),
            r"%APPDATA%\RemoteFileManager\settings.json"
        );
        assert_eq!(
            abbreviate_path(r"D:\rfm\profiles.json", Some(r"C:\Users\demo"), None, None),
            r"D:\rfm\profiles.json"
        );
    }
}
