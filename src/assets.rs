//! Embedded assets: the default GPUI Kit component icons plus the extra
//! Lucide icons the screens use (lock, server, house, pencil, trash,
//! log-out, plug, x, funnel). Only these extra SVGs are embedded — not the full ~1800
//! icon catalog — to keep the single exe light.

#[path = "icons/material_icons.rs"]
pub(crate) mod material_icons;

use std::borrow::Cow;

use gpui_kit::assets::icon_assets;
use gpui_kit::component::Icon;
use gpui_kit::{AssetSource, SharedString, Styled as _, rgb};

icon_assets!(
    ExtraIcons,
    [
        Lock,
        Server,
        House,
        Pencil,
        Trash,
        LogOut,
        Plug,
        X,
        Upload,
        Download,
        FolderPlus,
        FolderUp,
        FilePlus,
        Folder,
        FolderTree,
        Eye,
        AppWindow,
        SlidersHorizontal,
        Palette,
        Info,
        ChevronDown,
        Link,
        Funnel,
        ArrowUpDown
    ]
);

/// Application asset source: the default component bundle (TitleBar controls,
/// input eye/clear icons, toast icons, …) plus [`ExtraIcons`].
#[derive(Clone, Copy, Debug, Default)]
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// Full-catalog icon names used by M1b screens that are not part of the
/// default component bundle (re-exported for shorter imports in the views).
pub use gpui_kit::assets::IconName as ExtraIcon;

// ---------------------------------------------------------------------------
// Application icon (title-bar logo). GPUI paints each SVG with a single tint,
// so the transparent Penpot app icon is split into three solid-colour layers
// (blue folder, navy separation band + globe base, white globe lines) that are
// stacked in the same 1254 viewBox. This avoids bundling the PNG image decoder.
// ---------------------------------------------------------------------------

const APP_ICON_BLUE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1254" height="1254" viewBox="0 0 1254 1254"><path d="M113.413 197.923 H483.313 Q504.913 197.923 521.113 216.823 L577.813 278.923 Q591.313 293.773 611.563 293.773 H1044.913 Q1104.313 293.773 1104.313 353.173 V891.823 Q1104.313 948.523 1047.613 948.523 H113.413 Q56.713 948.523 56.713 891.823 V254.623 Q56.713 197.923 113.413 197.923 Z" fill="currentColor"/><path d="M121.513 378.823 H1039.513 Q1104.313 378.823 1104.313 443.623 V894.523 Q1104.313 959.323 1039.513 959.323 H121.513 Q56.713 959.323 56.713 894.523 V443.623 Q56.713 378.823 121.513 378.823 Z" fill="currentColor"/></svg>"#;
const APP_ICON_NAVY_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1254" height="1254" viewBox="0 0 1254 1254"><path d="M56.713 374.908 A94.5 94.5 0 0 1 121.513 349.123 H1039.513 A94.5 94.5 0 0 1 1104.313 374.908 V443.623 A64.8 64.8 0 0 0 1039.513 378.823 H121.513 A64.8 64.8 0 0 0 56.713 443.623 Z" fill="currentColor"/><circle cx="965.627" cy="824.417" r="231.66" fill="currentColor"/></svg>"#;
const APP_ICON_WHITE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1254" height="1254" viewBox="0 0 1254 1254"><rect x="796.337" y="749.573" width="338.58" height="33.858" fill="currentColor"/><rect x="796.337" y="865.403" width="338.58" height="33.858" fill="currentColor"/><ellipse cx="965.627" cy="824.417" rx="63.796" ry="164.835" fill="none" stroke="currentColor" stroke-width="32.967"/><ellipse cx="965.627" cy="824.417" rx="169.29" ry="163.944" fill="none" stroke="currentColor" stroke-width="35.64"/></svg>"#;

/// The three stacked [`Icon`] layers that compose the RFM application icon.
pub(crate) fn app_icon_layers() -> [Icon; 3] {
    [
        Icon::default()
            .data(APP_ICON_BLUE_SVG.as_bytes())
            .text_color(rgb(0x327FFD)),
        Icon::default()
            .data(APP_ICON_NAVY_SVG.as_bytes())
            .text_color(rgb(0x05173B)),
        Icon::default()
            .data(APP_ICON_WHITE_SVG.as_bytes())
            .text_color(rgb(0xFFFFFF)),
    ]
}

// ---------------------------------------------------------------------------
// Dual-tone toolbar glyphs (design 17). Each SVG template uses `{main}` and
// `{accent}` placeholders so the same geometry renders in normal, disabled
// and danger tones without shipping several copies.
// ---------------------------------------------------------------------------

const GLYPH_UPLOAD_FILE: &str = include_str!("icons/toolbar-upload-file.svg");
const GLYPH_UPLOAD_FOLDER: &str = include_str!("icons/toolbar-upload-folder.svg");
const GLYPH_DOWNLOAD: &str = include_str!("icons/toolbar-download.svg");
const GLYPH_RENAME: &str = include_str!("icons/toolbar-rename.svg");
const GLYPH_DELETE: &str = include_str!("icons/toolbar-delete.svg");
const GLYPH_PASTE: &str = include_str!("icons/toolbar-paste.svg");
const GLYPH_PLUS_CIRCLE: &str = include_str!("icons/plus-circle.svg");
const GLYPH_CHEVRON_DOWN: &str = include_str!("icons/chevron-down.svg");
const GLYPH_MENU_NEW_FOLDER: &str = include_str!("icons/menu-new-folder.svg");
const GLYPH_MENU_NEW_FILE: &str = include_str!("icons/menu-new-file.svg");

/// Toolbar glyph stroke colours (design 17).
const GLYPH_MAIN: u32 = 0x424242;
const GLYPH_ACCENT: u32 = 0x1676D2;
const GLYPH_DISABLED: u32 = 0xA6A6A6;
const GLYPH_DANGER: u32 = 0xC42B1C;
const GLYPH_MENU_MAIN: u32 = 0x616161;

/// Two stacked single-colour layers rendered with one tint each: GPUI's
/// `svg()` element paints every path in the element's text colour, so a
/// dual-tone glyph is built from a main-stroke SVG and an accent-stroke SVG.
#[derive(Clone)]
pub(crate) struct LayeredIcon {
    pub(crate) main: Icon,
    pub(crate) accent: Icon,
}

fn layer(template: &str, marker: &str, color: u32, view_box: f32) -> Icon {
    let paths: String = template
        .lines()
        .filter(|line| line.contains(marker))
        .map(|line| line.replace(marker, "currentColor"))
        .collect::<Vec<_>>()
        .join("");
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{view_box}\" height=\"{view_box}\" viewBox=\"0 0 {view_box} {view_box}\" fill=\"none\">{paths}</svg>"
    );
    Icon::default().data(svg.as_bytes()).text_color(rgb(color))
}

fn layered(template: &str, main: u32, accent: u32, view_box: f32) -> LayeredIcon {
    LayeredIcon {
        main: layer(template, "{main}", main, view_box),
        accent: layer(template, "{accent}", accent, view_box),
    }
}

fn single(template: &str, color: u32) -> Icon {
    let svg = template
        .replace("{main}", "currentColor")
        .replace("{accent}", "currentColor");
    Icon::default().data(svg.as_bytes()).text_color(rgb(color))
}

/// Toolbar glyphs (20 px) from design 17.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolbarGlyph {
    UploadFile,
    UploadFolder,
    Paste,
    Download,
    Rename,
    Delete,
}

impl ToolbarGlyph {
    fn template(self) -> &'static str {
        match self {
            Self::UploadFile => GLYPH_UPLOAD_FILE,
            Self::UploadFolder => GLYPH_UPLOAD_FOLDER,
            Self::Paste => GLYPH_PASTE,
            Self::Download => GLYPH_DOWNLOAD,
            Self::Rename => GLYPH_RENAME,
            Self::Delete => GLYPH_DELETE,
        }
    }

    /// ViewBox size of the glyph's source grid (Bootstrap icons use 16).
    fn view_box(self) -> f32 {
        match self {
            Self::Paste => 16.0,
            _ => 24.0,
        }
    }

    /// Default enabled look: neutral strokes with blue accents.
    pub(crate) fn normal(self) -> LayeredIcon {
        layered(self.template(), GLYPH_MAIN, GLYPH_ACCENT, self.view_box())
    }

    /// Disabled look: single muted grey.
    pub(crate) fn disabled(self) -> LayeredIcon {
        layered(
            self.template(),
            GLYPH_DISABLED,
            GLYPH_DISABLED,
            self.view_box(),
        )
    }

    /// Danger hover look for the delete button.
    pub(crate) fn danger(self) -> LayeredIcon {
        layered(self.template(), GLYPH_DANGER, GLYPH_DANGER, self.view_box())
    }
}

/// Plus-in-circle icon (18 px) for the `新建 ▾` button.
pub(crate) fn plus_circle(color: u32) -> Icon {
    single(GLYPH_PLUS_CIRCLE, color)
}

/// Down chevron (12 px) for the `新建 ▾` button.
pub(crate) fn chevron_down(color: u32) -> Icon {
    single(GLYPH_CHEVRON_DOWN, color)
}

/// Single-colour clipboard icon (16 px) for paste menu entries and the paste
/// confirmation dialog.
pub(crate) fn paste_icon(color: u32) -> Icon {
    single(GLYPH_PASTE, color)
}

/// Folder-plus menu icon (16 px) for `新建文件夹`; muted when disabled.
pub(crate) fn menu_new_folder(enabled: bool) -> LayeredIcon {
    if enabled {
        layered(GLYPH_MENU_NEW_FOLDER, GLYPH_MENU_MAIN, GLYPH_MAIN, 16.0)
    } else {
        layered(GLYPH_MENU_NEW_FOLDER, GLYPH_DISABLED, GLYPH_DISABLED, 16.0)
    }
}

/// File-plus menu icon (16 px) for `新建文件`; muted when disabled.
pub(crate) fn menu_new_file(enabled: bool) -> LayeredIcon {
    if enabled {
        layered(GLYPH_MENU_NEW_FILE, GLYPH_MENU_MAIN, GLYPH_MAIN, 16.0)
    } else {
        layered(GLYPH_MENU_NEW_FILE, GLYPH_DISABLED, GLYPH_DISABLED, 16.0)
    }
}
