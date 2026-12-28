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

use gpui_kit::component::theme::{Theme, ThemeColor, ThemeMode, ThemeRegistry};
use gpui_kit::*;

/// Product name and main-window title (design 01-home).
pub const APP_NAME: &str = "RFM";

pub const RFM_THEME_NAME: &str = "RFM Light";
pub const RFM_THEME_JSON: &str = include_str!("../themes/rfm-light.json");

/// UI family preference from the design spec: Microsoft YaHei UI, then Segoe UI,
/// then Noto Sans SC.
pub const UI_FONT_CANDIDATES: [&str; 3] = ["Microsoft YaHei UI", "Segoe UI", "Noto Sans SC"];
/// Monospace preference from the design spec: Cascadia Mono, then Consolas.
pub const MONO_FONT_CANDIDATES: [&str; 2] = ["Cascadia Mono", "Consolas"];
/// Family GPUI falls back to when none of the preferred families is installed.
pub const SYSTEM_FONT_FAMILY: &str = ".SystemUIFont";

/// Design tokens (RFM Light palette).
/// Test oracle only: the UI reads colors from the applied theme, and the tests
/// assert that every token here is present in `themes/rfm-light.json`.
#[cfg(test)]
pub const DESIGN_TOKENS: [(&str, &str); 18] = [
    ("主色", "#1676D2"),
    ("强调悬停", "#1266B8"),
    ("选中底", "#E3F0FD"),
    ("白卡片", "#FFFFFF"),
    ("次背景", "#F7FAFD"),
    ("页面背景", "#F7FAFD"),
    ("顶栏底", "#F2F6FB"),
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

/// Probes `candidates` with GPUI's text system and picks the first family
/// that resolves directly (not through GPUI's fallback stack).
fn pick_font(cx: &App, candidates: &[&'static str]) -> (String, bool) {
    let text_system = cx.text_system();
    choose_font_family(candidates, |family| {
        let font_id = text_system.resolve_font(&font(family));
        // A direct hit returns the requested `Font` from GPUI's cache; a miss
        // is cached as `Fallback` and `get_font_for_id` either returns `None`
        // or the fallback family's own `Font`.
        text_system
            .get_font_for_id(font_id)
            .is_some_and(|resolved| resolved.family == family)
    })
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
    let ui_size = crate::ui::font_scale::font_px(14.);
    let mono_size = crate::ui::font_scale::font_px(12.);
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
            theme.font_size = px(14.);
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
        DESIGN_TOKENS, MONO_FONT_CANDIDATES, RFM_THEME_JSON, RFM_THEME_NAME, SYSTEM_FONT_FAMILY,
        UI_FONT_CANDIDATES, choose_font_family,
    };

    fn parsed_theme() -> serde_json::Value {
        serde_json::from_str(RFM_THEME_JSON).expect("embedded RFM Light theme is valid JSON")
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
            .replace("__UI_FONT__", "Microsoft YaHei UI")
            .replace("__MONO_FONT__", "Cascadia Mono");
        assert!(!json.contains("__UI_FONT__"));
        assert!(!json.contains("__MONO_FONT__"));
        let root: serde_json::Value =
            serde_json::from_str(&json).expect("valid JSON after font injection");
        assert_eq!(root["themes"][0]["font.family"], "Microsoft YaHei UI");
        assert_eq!(root["themes"][0]["mono_font.family"], "Cascadia Mono");
    }

    #[test]
    fn font_choice_takes_the_first_installed_candidate_in_preference_order() {
        assert_eq!(
            choose_font_family(&UI_FONT_CANDIDATES, |_| true),
            ("Microsoft YaHei UI".to_string(), false)
        );
        assert_eq!(
            choose_font_family(&UI_FONT_CANDIDATES, |family| family != "Microsoft YaHei UI"),
            ("Segoe UI".to_string(), false)
        );
        assert_eq!(
            choose_font_family(&UI_FONT_CANDIDATES, |family| family == "Noto Sans SC"),
            ("Noto Sans SC".to_string(), false)
        );
        assert_eq!(
            choose_font_family(&MONO_FONT_CANDIDATES, |family| family == "Consolas"),
            ("Consolas".to_string(), false)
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
}
