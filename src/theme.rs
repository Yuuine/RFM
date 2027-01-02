//! RFM Light theme, design tokens and Chinese-capable font selection.
//!
//! Ported from the validated Spike S-3 / S-4 theme code with only what the
//! application needs. GPUI Kit 1.1.0 / GPUI Component 1.1.0 expose a global
//! `Theme` and a `ThemeRegistry` that accepts extra themes at runtime. We
//! embed the RFM Light palette (`themes/rfm-light.json`), inject
//! the probed font families into it, register it and apply it through
//! `Theme::update(|theme| theme.apply_config)`.
//!
//! Font probing: GPUI's DirectWrite backend panics when text is laid out in a
//! family that is not installed (the theme config accepts only one family, no
//! fallback list), so we probe the preferred families first. Pre-seeding the
//! global theme with explicit families before `gpui_kit::init` also skips the
//! library's ~0.3 s missing-font probe (see docs/architecture.md, §4).

use std::sync::OnceLock;

use gpui_kit::component::theme::{Theme, ThemeColor, ThemeMode, ThemeRegistry};
use gpui_kit::*;
use serde::Deserialize;

/// Product name and main-window title (design 01-home).
pub const APP_NAME: &str = "RFM";

pub const RFM_THEME_NAME: &str = "RFM Light";
pub const RFM_THEME_JSON: &str = include_str!("../themes/rfm-light.json");
/// Shared visual values read by both the native UI and the Web prototype.
pub const RFM_VISUAL_JSON: &str = include_str!("../themes/rfm-visual.json");

/// Shared visual values from `themes/rfm-visual.json`: list row heights,
/// file icon/gap metrics and body/meta text sizes.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct VisualTokens {
    /// Row heights for compact, standard and comfortable density (30/35/42).
    pub row_heights: [f32; 3],
    /// File-list icon edge in pixels (20).
    pub file_icon_size: f32,
    /// Gap between a file icon and its name in pixels (10).
    pub file_gap: f32,
    /// Default body text size in pixels at font level 2 (14).
    pub body_size: f32,
    /// Secondary / meta text size in pixels at font level 2 (13).
    pub meta_size: f32,
}

/// Returns the shared visual values parsed once from the embedded JSON.
/// Render code reads this cached reference; the JSON is never re-parsed on
/// the render hot path.
pub fn visual() -> &'static VisualTokens {
    static VISUAL: OnceLock<VisualTokens> = OnceLock::new();
    VISUAL.get_or_init(|| {
        serde_json::from_str(RFM_VISUAL_JSON).expect("embedded themes/rfm-visual.json is valid")
    })
}

/// UI family preference matching the Web prototype: Segoe UI Variable Text,
/// Segoe UI, Microsoft YaHei UI, then the CJK/system fallbacks.
pub const UI_FONT_CANDIDATES: [&str; 5] = [
    "Segoe UI Variable Text",
    "Segoe UI",
    "Microsoft YaHei UI",
    "Microsoft YaHei",
    "Noto Sans SC",
];
/// Monospace preference matching the Web prototype: Consolas, then
/// Cascadia Mono.
pub const MONO_FONT_CANDIDATES: [&str; 2] = ["Consolas", "Cascadia Mono"];
/// Family GPUI falls back to when none of the preferred families is installed.
pub const SYSTEM_FONT_FAMILY: &str = ".SystemUIFont";

/// Curated UI font presets shown in Settings → 外观.
pub const UI_FONT_PRESETS: [&str; 5] = [
    "Segoe UI Variable Text",
    "Segoe UI",
    "Microsoft YaHei UI",
    "Noto Sans SC",
    "DengXian",
];

/// Curated monospace font presets shown in Settings → 外观.
pub const MONO_FONT_PRESETS: [&str; 5] = [
    "Consolas",
    "Cascadia Mono",
    "JetBrains Mono",
    "Cascadia Code",
    "Lucida Console",
];

/// Runtime font availability and effective families for the current window.
#[derive(Clone, Debug)]
pub struct FontState {
    /// Effective UI family applied to the theme.
    pub ui_family: String,
    /// Effective monospace family applied to the theme.
    pub mono_family: String,
    /// Probed default UI family (used when the setting is `None`).
    pub default_ui: String,
    /// Probed default monospace family (used when the setting is `None`).
    pub default_mono: String,
    /// UI presets paired with whether each family is installed.
    pub ui_presets: Vec<(&'static str, bool)>,
    /// Monospace presets paired with whether each family is installed.
    pub mono_presets: Vec<(&'static str, bool)>,
}

/// Design tokens (RFM Light palette).
/// Test oracle only: the UI reads colors from the applied theme, and the tests
/// assert that every token here is present in `themes/rfm-light.json`.
#[cfg(test)]
pub const DESIGN_TOKENS: [(&str, &str); 22] = [
    ("主色", "#1676D2"),
    ("强调悬停", "#1266B8"),
    ("选中底", "#E3F0FD"),
    ("白卡片", "#FFFFFF"),
    ("次背景", "#F7FAFD"),
    ("标题栏底", "#EDF2F8"),
    ("左栏底", "#F5F8FC"),
    ("左栏描边", "#D6E0EC"),
    ("状态栏底", "#F8FAFD"),
    ("标题栏线", "#D9E2EF"),
    ("边框", "#DCE5EF"),
    ("输入描边", "#D5DFEB"),
    ("分割线", "#E9EFF5"),
    ("主文本", "#1C2430"),
    ("次文本", "#647082"),
    ("禁用", "#A3AEBB"),
    ("成功", "#15803D"),
    ("警告", "#B45309"),
    ("警告底", "#FFF6E8"),
    ("危险", "#C0392B"),
    ("危险底", "#FDECEC"),
    ("选中行描边", "#8BB8F4"),
];

#[derive(Clone, Debug, Default)]
pub struct ThemeInfo {
    /// True when the embedded `RFM Light` theme was registered and applied.
    pub loaded: bool,
    /// Why the theme was not applied (the default light theme is used instead).
    pub error: Option<String>,
}

/// Probed font families chosen before `gpui_kit::init` runs.
#[derive(Clone, Debug, Default)]
pub struct FontChoice {
    pub ui_font: String,
    pub mono_font: String,
    pub ui_fallback: bool,
    pub mono_fallback: bool,
}

/// Resolves the font family to name in the theme config: the first installed
/// candidate in preference order, or `SYSTEM_FONT_FAMILY` (with
/// `fallback = true`) when none of the preferred families is installed.
pub fn choose_font_family(
    candidates: &[&'static str],
    is_installed: impl Fn(&str) -> bool,
) -> (String, bool) {
    match candidates
        .iter()
        .copied()
        .find(|family| is_installed(family))
    {
        Some(family) => (family.to_string(), false),
        None => (SYSTEM_FONT_FAMILY.to_string(), true),
    }
}

/// Returns whether `family` resolves directly through GPUI's text system
/// (not via the fallback stack). Missing fonts must never be laid out.
pub fn font_installed(cx: &App, family: &str) -> bool {
    let text_system = cx.text_system();
    let font_id = text_system.resolve_font(&font(family));
    text_system
        .get_font_for_id(font_id)
        .is_some_and(|resolved| resolved.family == family)
}

/// Resolves a requested font family against the probed default. Returns the
/// effective family plus the requested name when it is missing (fallback).
pub fn resolve_requested_font(
    default: &str,
    requested: Option<&str>,
    is_installed: impl Fn(&str) -> bool,
) -> (String, Option<String>) {
    let Some(requested) = requested.map(str::trim).filter(|name| !name.is_empty()) else {
        return (default.to_string(), None);
    };
    if is_installed(requested) {
        (requested.to_string(), None)
    } else {
        (default.to_string(), Some(requested.to_string()))
    }
}

/// Probes `candidates` with GPUI's text system and picks the first family
/// that resolves directly (not through GPUI's fallback stack).
fn pick_font(cx: &App, candidates: &[&'static str]) -> (String, bool) {
    choose_font_family(candidates, |family| font_installed(cx, family))
}

/// Resolves the effective UI/mono families for the persisted preferences and
/// snapshots which presets are installed for the font picker.
pub fn resolve_fonts(
    cx: &App,
    requested_ui: Option<&str>,
    requested_mono: Option<&str>,
) -> FontState {
    let defaults = probe_fonts(cx);
    let (ui_family, _) = resolve_requested_font(&defaults.ui_font, requested_ui, |family| {
        font_installed(cx, family)
    });
    let (mono_family, _) = resolve_requested_font(&defaults.mono_font, requested_mono, |family| {
        font_installed(cx, family)
    });
    let ui_presets = UI_FONT_PRESETS
        .iter()
        .map(|family| (*family, font_installed(cx, family)))
        .collect();
    let mono_presets = MONO_FONT_PRESETS
        .iter()
        .map(|family| (*family, font_installed(cx, family)))
        .collect();
    FontState {
        ui_family,
        mono_family,
        default_ui: defaults.ui_font,
        default_mono: defaults.mono_font,
        ui_presets,
        mono_presets,
    }
}

/// Applies the effective UI and monospace families to the gpui-kit theme.
/// `Theme::update` refreshes open windows so all text re-layouts immediately.
pub fn apply_font_families(cx: &mut App, ui_family: &str, mono_family: &str) {
    let ui_family: SharedString = ui_family.to_string().into();
    let mono_family: SharedString = mono_family.to_string().into();
    Theme::update(cx, move |theme| {
        theme.font_family = ui_family;
        theme.mono_font_family = mono_family;
    });
}

/// Probes the design's font candidates once at startup (after the platform's
/// DirectWrite text system exists, before `gpui_kit::init`).
pub fn probe_fonts(cx: &App) -> FontChoice {
    let (ui_font, ui_fallback) = pick_font(cx, &UI_FONT_CANDIDATES);
    let (mono_font, mono_fallback) = pick_font(cx, &MONO_FONT_CANDIDATES);
    FontChoice {
        ui_font,
        mono_font,
        ui_fallback,
        mono_fallback,
    }
}

/// Installs an explicit light `Theme` **before** `gpui_kit::init` so the
/// library's default missing-font probe is skipped (cold-start optimization
/// from Spike S-3).
pub fn preseed_theme(cx: &mut App, choice: &FontChoice) -> bool {
    if cx.has_global::<Theme>() {
        return false;
    }
    if choice.ui_fallback || choice.mono_fallback {
        return false;
    }
    let colors = ThemeColor::light();
    let mut theme = Theme::from(&*colors);
    theme.font_family = choice.ui_font.clone().into();
    theme.mono_font_family = choice.mono_font.clone().into();
    theme.mode = ThemeMode::Light;
    cx.set_global(theme);
    true
}

/// Applies the current app-level font scale to the gpui-kit base font sizes.
pub fn apply_font_scale(cx: &mut App) {
    let ui_size = crate::ui::style::font_scale::font_px(visual().body_size);
    let mono_size = crate::ui::style::font_scale::font_px(12.);
    Theme::update(cx, move |theme| {
        theme.font_size = ui_size;
        theme.mono_font_size = mono_size;
    });
}

/// Registers and applies the embedded `RFM Light` theme with the probed fonts.
/// Must be called after `gpui_kit::init(cx)` (which creates `ThemeRegistry`).
pub fn apply_rfm_theme(cx: &mut App, choice: &FontChoice) -> ThemeInfo {
    let mut info = ThemeInfo::default();

    let json = RFM_THEME_JSON
        .replace("__UI_FONT__", &choice.ui_font)
        .replace("__MONO_FONT__", &choice.mono_font);

    match ThemeRegistry::global_mut(cx).load_themes_from_str(&json) {
        Ok(()) => {
            let config = ThemeRegistry::global(cx)
                .themes()
                .get(RFM_THEME_NAME)
                .cloned();
            match config {
                Some(config) => {
                    Theme::update(cx, |theme| theme.apply_config(&config));
                    info.loaded = true;
                }
                None => {
                    info.error = Some(format!(
                        "theme {RFM_THEME_NAME:?} missing from ThemeRegistry after load"
                    ));
                }
            }
        }
        Err(err) => {
            info.error = Some(format!("ThemeRegistry::load_themes_from_str failed: {err}"));
        }
    }

    if !info.loaded {
        // Fallback: default light theme + explicit fonts/sizes/radii.
        Theme::change(ThemeMode::Light, None, cx);
        Theme::update(cx, |theme| {
            theme.font_family = choice.ui_font.clone().into();
            theme.mono_font_family = choice.mono_font.clone().into();
            theme.font_size = px(visual().body_size);
            theme.mono_font_size = px(12.);
            theme.radius = px(4.);
            theme.radius_lg = px(8.);
        });
    }

    info
}

#[cfg(test)]
mod tests {
    // Import items explicitly so GPUI's `test` macro (re-exported by
    // `gpui_kit::*`) never shadows the built-in `#[test]` attribute.
    use super::{
        DESIGN_TOKENS, MONO_FONT_CANDIDATES, MONO_FONT_PRESETS, RFM_THEME_JSON, RFM_THEME_NAME,
        RFM_VISUAL_JSON, SYSTEM_FONT_FAMILY, UI_FONT_CANDIDATES, UI_FONT_PRESETS,
        choose_font_family, resolve_requested_font, visual,
    };

    fn parsed_theme() -> serde_json::Value {
        serde_json::from_str(RFM_THEME_JSON).expect("embedded RFM Light theme is valid JSON")
    }

    #[test]
    fn embedded_visual_json_parses_with_the_shared_contract_values() {
        let root: serde_json::Value =
            serde_json::from_str(RFM_VISUAL_JSON).expect("embedded rfm-visual.json is valid JSON");
        assert_eq!(root["row_heights"], serde_json::json!([30, 35, 42]));
        assert_eq!(root["file_icon_size"], 20);
        assert_eq!(root["file_gap"], 10);
        assert_eq!(root["body_size"], 14);
        assert_eq!(root["meta_size"], 13);
    }

    #[test]
    fn visual_tokens_are_parsed_once_and_expose_the_shared_values() {
        let tokens = visual();
        assert_eq!(tokens.row_heights, [30.0, 35.0, 42.0]);
        assert_eq!(tokens.file_icon_size, 20.0);
        assert_eq!(tokens.file_gap, 10.0);
        assert_eq!(tokens.body_size, 14.0);
        assert_eq!(tokens.meta_size, 13.0);
        // Cached: repeated render-path reads return the same static reference.
        assert!(std::ptr::eq(tokens, visual()));
    }

    #[test]
    fn embedded_theme_json_parses_with_the_expected_shape() {
        let root = parsed_theme();
        // `load_themes_from_str` parses a `ThemeSet` (`{ name, themes: [...] }`).
        assert_eq!(root["name"], "RemoteFileManager");
        let themes = root["themes"].as_array().expect("themes array");
        assert_eq!(themes.len(), 1);
        assert_eq!(themes[0]["name"], RFM_THEME_NAME);
        assert_eq!(themes[0]["mode"], "light");
        assert!(themes[0]["colors"].is_object(), "colors object");
    }

    #[test]
    fn theme_json_carries_the_design_tokens_and_font_placeholders() {
        let root = parsed_theme();
        let theme = &root["themes"][0];
        let colors = theme["colors"].as_object().expect("colors object");

        // Font families are injected at startup after probing.
        assert_eq!(theme["font.family"], "__UI_FONT__");
        assert_eq!(theme["mono_font.family"], "__MONO_FONT__");

        // Key palette values and metrics.
        assert_eq!(colors["primary.background"], "#1676D2");
        assert_eq!(colors["primary.hover.background"], "#1266B8");
        assert_eq!(colors["foreground"], "#1C2430");
        assert_eq!(colors["border"], "#DCE5EF");
        assert_eq!(colors["input.border"], "#D5DFEB");
        assert_eq!(colors["danger.background"], "#C0392B");
        assert_eq!(colors["success.background"], "#15803D");
        assert_eq!(colors["warning.background"], "#B45309");
        assert_eq!(theme["radius"], 6);
        assert_eq!(theme["radius.lg"], 12);
        assert_eq!(theme["font.size"], 14);
        assert_eq!(theme["mono_font.size"], 12);

        // Workspace surfaces and selection outline stay in sync with palette.rs.
        let expected_colors = [
            ("title_bar.background", "#EDF2F8"),
            ("title_bar.border", "#D9E2EF"),
            ("tab_bar.background", "#EDF2F8"),
            ("tab_bar.segmented.background", "#EDF2F8"),
            ("sidebar.background", "#F5F8FC"),
            ("sidebar.border", "#D6E0EC"),
            ("status_bar.background", "#F8FAFD"),
            ("status_bar.border", "#DFE5EE"),
            ("muted.background", "#EDF2F8"),
            ("tab.foreground", "#546783"),
            ("tab.active.background", "#FFFFFF"),
            ("tab.active.foreground", "#15263C"),
            ("list.active.border", "#8BB8F4"),
            ("table.active.border", "#8BB8F4"),
        ];
        for (key, hex) in expected_colors {
            assert_eq!(
                colors.get(key).and_then(|value| value.as_str()),
                Some(hex),
                "theme color {key} must be {hex}"
            );
        }

        // Every documented design token exists as a color in the palette.
        let palette: Vec<String> = colors
            .values()
            .filter_map(|value| value.as_str())
            .map(|value| value.to_ascii_uppercase())
            .collect();
        for (name, hex) in DESIGN_TOKENS {
            assert!(
                palette.iter().any(|value| value == hex),
                "design token {name} ({hex}) is missing from RFM Light"
            );
        }
    }

    #[test]
    fn injected_font_families_produce_a_valid_theme_json() {
        let json = RFM_THEME_JSON
            .replace("__UI_FONT__", "Segoe UI Variable Text")
            .replace("__MONO_FONT__", "Consolas");
        assert!(!json.contains("__UI_FONT__"));
        assert!(!json.contains("__MONO_FONT__"));
        let root: serde_json::Value =
            serde_json::from_str(&json).expect("valid JSON after font injection");
        assert_eq!(root["themes"][0]["font.family"], "Segoe UI Variable Text");
        assert_eq!(root["themes"][0]["mono_font.family"], "Consolas");
    }

    #[test]
    fn font_choice_takes_the_first_installed_candidate_in_preference_order() {
        assert_eq!(
            choose_font_family(&UI_FONT_CANDIDATES, |_| true),
            ("Segoe UI Variable Text".to_string(), false)
        );
        assert_eq!(
            choose_font_family(&UI_FONT_CANDIDATES, |family| family
                != "Segoe UI Variable Text"),
            ("Segoe UI".to_string(), false)
        );
        assert_eq!(
            choose_font_family(&UI_FONT_CANDIDATES, |family| family
                != "Segoe UI Variable Text"
                && family != "Segoe UI"),
            ("Microsoft YaHei UI".to_string(), false)
        );
        assert_eq!(
            choose_font_family(&UI_FONT_CANDIDATES, |family| family == "Microsoft YaHei"),
            ("Microsoft YaHei".to_string(), false)
        );
        assert_eq!(
            choose_font_family(&UI_FONT_CANDIDATES, |family| family == "Noto Sans SC"),
            ("Noto Sans SC".to_string(), false)
        );
        assert_eq!(
            choose_font_family(&MONO_FONT_CANDIDATES, |_| true),
            ("Consolas".to_string(), false)
        );
        assert_eq!(
            choose_font_family(&MONO_FONT_CANDIDATES, |family| family == "Cascadia Mono"),
            ("Cascadia Mono".to_string(), false)
        );
    }

    #[test]
    fn font_choice_falls_back_to_the_system_family_when_nothing_is_installed() {
        assert_eq!(
            choose_font_family(&UI_FONT_CANDIDATES, |_| false),
            (SYSTEM_FONT_FAMILY.to_string(), true)
        );
        assert_eq!(
            choose_font_family(&MONO_FONT_CANDIDATES, |_| false),
            (SYSTEM_FONT_FAMILY.to_string(), true)
        );
        assert_eq!(SYSTEM_FONT_FAMILY, ".SystemUIFont");
    }
    #[test]
    fn font_presets_cover_defaults_and_jetbrains_mono() {
        assert!(UI_FONT_PRESETS.contains(&UI_FONT_CANDIDATES[0]));
        assert!(MONO_FONT_PRESETS.contains(&MONO_FONT_CANDIDATES[0]));
        // Fallback families and the existing picker choices stay available.
        assert!(UI_FONT_PRESETS.contains(&"Microsoft YaHei UI"));
        assert!(UI_FONT_PRESETS.contains(&"Noto Sans SC"));
        assert!(MONO_FONT_PRESETS.contains(&"Cascadia Mono"));
        assert!(MONO_FONT_PRESETS.contains(&"JetBrains Mono"));
        assert!(!UI_FONT_PRESETS.contains(&"JetBrains Mono"));
    }

    #[test]
    fn requested_font_falls_back_when_missing() {
        let default = "Segoe UI Variable Text";
        assert_eq!(
            resolve_requested_font(default, None, |_| false),
            (default.to_string(), None)
        );
        assert_eq!(
            resolve_requested_font(default, Some("  "), |_| false),
            (default.to_string(), None)
        );
        assert_eq!(
            resolve_requested_font(default, Some("Noto Sans SC"), |family| family
                == "Noto Sans SC"),
            ("Noto Sans SC".to_string(), None)
        );
        assert_eq!(
            resolve_requested_font(default, Some("JetBrains Mono"), |_| false),
            (default.to_string(), Some("JetBrains Mono".to_string()))
        );
    }
}
