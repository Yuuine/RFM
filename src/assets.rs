//! Embedded assets: the default GPUI Kit component icons plus the extra
//! Lucide icons the screens use (lock, server, house, pencil, trash,
//! log-out, plug, x, funnel). Only these extra SVGs are embedded — not the full ~1800
//! icon catalog — to keep the single exe light.

use std::borrow::Cow;

use gpui_kit::assets::icon_assets;
use gpui_kit::{AssetSource, SharedString};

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
