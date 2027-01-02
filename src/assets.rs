//! Embedded application assets.
//!
//! RFM's line and file icons are compiled static SVG data in `src/icons/web.rs`,
//! `src/icons/app.rs` and `src/ui/file_icons.rs`. [`AppAssets`] only exposes the
//! limited default GPUI Kit component bundle needed by framework widgets
//! (input clear/eye, spinner, dialogs and similar), keeping the executable
//! small without duplicating icons in an extra asset list.

#[path = "icons/web.rs"]
pub(crate) mod web_icons;

#[path = "icons/app.rs"]
pub(crate) mod app_icons;

use std::borrow::Cow;

use gpui_kit::{AssetSource, SharedString};

/// Application asset source backed by the default GPUI Kit component bundle.
#[derive(Clone, Copy, Debug, Default)]
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::AppAssets;
    use gpui_kit::AssetSource as _;
    use gpui_kit::assets::IconName;

    #[test]
    fn framework_component_icons_are_loadable() {
        for name in [
            IconName::LoaderCircle,
            IconName::Close,
            IconName::EyeOff,
            IconName::ChevronDown,
            IconName::Check,
            IconName::CircleCheck,
            IconName::CircleX,
            IconName::Info,
            IconName::TriangleAlert,
        ] {
            let path = name.path();
            let bytes = AppAssets
                .load(&path)
                .unwrap_or_else(|error| panic!("icon lookup failed for {path}: {error}"))
                .unwrap_or_else(|| panic!("framework icon missing: {path}"));
            assert!(!bytes.is_empty(), "framework icon is empty: {path}");
        }
    }

    #[test]
    fn asset_index_lists_unique_icon_paths() {
        let paths = AppAssets.list("icons/").expect("framework icon list");
        assert!(!paths.is_empty());
        let mut seen = HashSet::new();
        for path in &paths {
            assert!(
                seen.insert(path.to_string()),
                "duplicate framework icon path: {path}"
            );
        }
        assert!(seen.contains("icons/loader-circle.svg"));
        assert!(seen.contains("icons/close.svg"));
    }
}
