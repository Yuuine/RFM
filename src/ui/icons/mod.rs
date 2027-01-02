//! Semantic icon catalog, slot sizes and rendering.
//!
//! [`UiIcon`] is the only icon vocabulary exposed to UI components and pages.
//! Every variant maps exhaustively at compile time to static 24 px/1.75
//! round-stroke SVG data; there is no runtime fallback. [`icon`] returns a
//! sized GPUI `Icon` whose colour is inherited or supplied by the caller.
//! [`entry_icon`] centralises coloured file icons and symlinks, and
//! [`app_logo`] composes the three-layer application logo.

use gpui_kit::component::Icon;
use gpui_kit::*;

use crate::assets::app_icons;
use crate::sftp::EntryKind;
use crate::ui::style::palette::PRIMARY;

mod file;

pub(crate) use file::entry_type_label;

/// Single source of truth for the icon catalog: each variant and its static
/// SVG constant are declared once; the macro generates the enum, the
/// exhaustive mapping, and the test iteration list.
macro_rules! declare_ui_icons {
    ($($variant:ident => $constant:ident),+ $(,)?) => {
        /// Semantic line icons used by the native UI.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum UiIcon {
            $($variant),+
        }

        #[cfg(test)]
        const ALL_ICONS: &[UiIcon] = &[$(UiIcon::$variant),+];

        fn svg(glyph: UiIcon) -> &'static str {
            match glyph {
                $(UiIcon::$variant => $crate::assets::web_icons::$constant,)+
            }
        }
    };
}

declare_ui_icons! {
    Back => BACK,
    Forward => FORWARD,
    Up => UP,
    Down => DOWN,
    Refresh => REFRESH,
    Home => HOME,
    Root => ROOT,
    SearchScope => SEARCH_SCOPE,
    NewFile => NEW_FILE,
    NewFolder => NEW_FOLDER,
    UploadFolder => UPLOAD_FOLDER,
    Rename => RENAME,
    Delete => DELETE,
    Connect => CONNECT,
    Disconnect => DISCONNECT,
    General => SETTINGS,
    Appearance => APPEARANCE,
    Window => SQUARE,
    Details => DETAILS,
    Transfer => TRANSFER,
    Log => LOG,
    Close => CLOSE,
    Alert => ALERT,
    Error => ERROR,
    Warning => WARNING,
    Success => SUCCESS,
    More => MORE,
    Filter => FILTER,
    Minimize => MINIMIZE,
    Maximize => SQUARE,
    Restore => RESTORE,
    Paste => PASTE,
    Search => SEARCH,
    Star => STAR,
    Terminal => TERMINAL,
    ChevronDown => CHEVRON_DOWN,
    ChevronRight => CHEVRON_RIGHT,
    Plus => PLUS,
    Upload => UPLOAD,
    Download => DOWNLOAD,
    Copy => COPY,
    Folder => FOLDER,
    FolderOpen => FOLDER_OPEN,
    File => FILE,
    Link => LINK,
    Server => SERVER,
    Lock => LOCK,
    Eye => EYE,
    EyeOff => EYE_OFF,
    Settings => SETTINGS,
    Info => INFO,
    Check => CHECK,
    List => LIST,
    Shield => SHIELD,
    Code => CODE,
}

/// Named icon sizes from the UI contract; `Custom` is reserved for
/// non-standard, special or otherwise scaled glyphs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum IconSlot {
    Indicator,
    Inline,
    Menu,
    Toolbar,
    Navigation,
    Custom(f32),
}

impl IconSlot {
    /// Logical pixel edge length for this slot.
    pub(crate) fn px(self) -> f32 {
        match self {
            Self::Indicator => 13.0,
            Self::Inline => 14.0,
            Self::Menu => 16.0,
            Self::Toolbar => 17.0,
            Self::Navigation => 18.0,
            Self::Custom(size) => size,
        }
    }
}

/// Renders `glyph` at the edge length defined by `slot`. Colour is left unset
/// so callers can apply `.text_color(rgb(..))` or inherit the parent colour.
pub(crate) fn icon(glyph: UiIcon, slot: IconSlot) -> Icon {
    Icon::default()
        .data(svg(glyph).as_bytes())
        .size(px(slot.px()))
}

/// Unified entry icon: symlinks use the semantic link glyph in the shared
/// accent colour; all other entries delegate to the coloured file-icon module.
pub(crate) fn entry_icon(kind: EntryKind, name: &str, size: f32) -> Div {
    match kind {
        EntryKind::Symlink => div()
            .size(px(size))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(icon(UiIcon::Link, IconSlot::Custom(size)).text_color(rgb(PRIMARY))),
        EntryKind::Directory | EntryKind::File | EntryKind::Other => {
            file::entry_icon(kind, name, size)
        }
    }
}

fn logo_layer(svg: &'static str, color: u32, size: f32) -> Icon {
    Icon::default()
        .data(svg.as_bytes())
        .size(px(size))
        .text_color(rgb(color))
}

/// Stacked three-colour RFM application icon.
pub(crate) fn app_logo(size: f32) -> Div {
    let blue = logo_layer(app_icons::BLUE_SVG, app_icons::BLUE_COLOR, size);
    let navy = logo_layer(app_icons::NAVY_SVG, app_icons::NAVY_COLOR, size);
    let white = logo_layer(app_icons::WHITE_SVG, app_icons::WHITE_COLOR, size);
    div()
        .relative()
        .size(px(size))
        .flex_shrink_0()
        .child(blue)
        .child(div().absolute().top_0().left_0().child(navy))
        .child(div().absolute().top_0().left_0().child(white))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::{ALL_ICONS, IconSlot, UiIcon, app_logo, entry_icon, icon, svg};
    use crate::assets::web_icons;
    use crate::sftp::EntryKind;

    #[test]
    fn every_ui_icon_maps_to_a_static_24_grid_round_stroke_svg() {
        assert_eq!(ALL_ICONS.len(), 55);
        for &glyph in ALL_ICONS {
            let data = svg(glyph);
            assert!(data.starts_with("<svg "), "{glyph:?} is not an SVG");
            assert!(
                data.contains(r#"viewBox="0 0 24 24""#),
                "{glyph:?} must use the 24 px grid"
            );
            assert!(
                data.contains(r#"fill="none""#),
                "{glyph:?} must keep unfilled geometry"
            );
            assert!(
                data.contains(r#"stroke="currentColor""#),
                "{glyph:?} must be tintable"
            );
            assert!(
                data.contains(r#"stroke-linecap="round""#)
                    && data.contains(r#"stroke-linejoin="round""#),
                "{glyph:?} must keep round caps/joins"
            );
            let stroke = if glyph == UiIcon::More {
                r#"stroke-width="3.4""#
            } else {
                r#"stroke-width="1.75""#
            };
            assert!(data.contains(stroke), "{glyph:?} must use stroke {stroke}");
            assert!(data.contains("<path "), "{glyph:?} has no path data");
            assert!(!data.contains("{main}") && !data.contains("{accent}"));
        }
    }

    #[test]
    fn semantic_fixes_are_not_silent_fallbacks() {
        assert_eq!(svg(UiIcon::Disconnect), web_icons::DISCONNECT);
        assert_ne!(svg(UiIcon::Disconnect), svg(UiIcon::Connect));
        assert!(!svg(UiIcon::Disconnect).contains("M7 18h-1"));
        assert_eq!(svg(UiIcon::Appearance), web_icons::APPEARANCE);
        assert!(!svg(UiIcon::Appearance).contains("M3 5h18v14H3Z"));
        assert_eq!(svg(UiIcon::NewFile), web_icons::NEW_FILE);
        assert_eq!(svg(UiIcon::NewFolder), web_icons::NEW_FOLDER);
        assert_eq!(svg(UiIcon::UploadFolder), web_icons::UPLOAD_FOLDER);
        assert_eq!(svg(UiIcon::Paste), web_icons::PASTE);
        assert!(svg(UiIcon::NewFile).contains("M12 12v6M9 15h6"));
        assert!(svg(UiIcon::NewFolder).contains("M12 11v6M9 14h6"));
        assert!(svg(UiIcon::UploadFolder).contains("M12 17v-6"));
        assert!(svg(UiIcon::Paste).contains("M9 4H7q-1 0-1 1v14"));
    }

    #[test]
    fn only_the_two_documented_alias_pairs_share_a_static_payload() {
        assert_eq!(svg(UiIcon::General), svg(UiIcon::Settings));
        assert_eq!(svg(UiIcon::Window), svg(UiIcon::Maximize));

        let mut first_by_payload: HashMap<&'static str, UiIcon> = HashMap::new();
        for &glyph in ALL_ICONS {
            let payload = svg(glyph);
            if let Some(&first) = first_by_payload.get(payload) {
                let allowed_alias = matches!(
                    (first, glyph),
                    (UiIcon::General, UiIcon::Settings)
                        | (UiIcon::Settings, UiIcon::General)
                        | (UiIcon::Window, UiIcon::Maximize)
                        | (UiIcon::Maximize, UiIcon::Window)
                );
                assert!(
                    allowed_alias,
                    "unexpected shared payload between {first:?} and {glyph:?}"
                );
            } else {
                first_by_payload.insert(payload, glyph);
            }
        }
        assert_eq!(first_by_payload.len(), ALL_ICONS.len() - 2);
    }

    #[test]
    fn icon_slots_match_the_size_contract() {
        assert_eq!(IconSlot::Indicator.px(), 13.0);
        assert_eq!(IconSlot::Inline.px(), 14.0);
        assert_eq!(IconSlot::Menu.px(), 16.0);
        assert_eq!(IconSlot::Toolbar.px(), 17.0);
        assert_eq!(IconSlot::Navigation.px(), 18.0);
        assert_eq!(IconSlot::Custom(37.5).px(), 37.5);
        let _ = icon(UiIcon::Search, IconSlot::Menu);
    }

    #[test]
    fn entry_icon_and_logo_build_for_every_kind_and_size() {
        for kind in [
            EntryKind::Directory,
            EntryKind::File,
            EntryKind::Symlink,
            EntryKind::Other,
        ] {
            let _ = entry_icon(kind, "README.md", 20.0);
        }
        let _ = entry_icon(EntryKind::Symlink, "link", 18.0);
        let _ = app_logo(26.0);
        let _ = app_logo(52.0);
    }
}
