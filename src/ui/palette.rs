//! RFM Light palette and metrics used by the M1b views.
//!
//! Values mirror `themes/rfm-light.json` (设计 token).

/// White card / page surface.
pub const WHITE: u32 = 0xFFFFFF;
/// Primary text.
pub const TEXT: u32 = 0x1C2430;
/// Secondary text.
pub const TEXT_SECONDARY: u32 = 0x647082;
/// Disabled text / placeholder icons.
pub const TEXT_DISABLED: u32 = 0xA3AEBB;
/// Muted label text ("上次连接", "从未连接", helper captions; design 01).
pub const TEXT_MUTED: u32 = 0x6F7A88;
/// Secondary surface (code/fingerprint boxes, hover rows).
pub const SECONDARY_BG: u32 = 0xF7FAFD;
/// Title bar / muted surface (#EDF2F8).
pub const BAR_BG: u32 = 0xEDF2F8;
/// Left navigation column background (#F5F8FC).
pub const NAV_BG: u32 = 0xF5F8FC;
/// Hairline under the title bar and active tab border (#D9E2EF).
pub const TITLE_BORDER: u32 = 0xD9E2EF;
/// Short solid light divider at the title-bar column boundary (#AFBED1).
pub const TITLE_DIVIDER: u32 = 0xAFBED1;
/// Brand text and active tab label on the title bar (#15263C).
pub const TITLE_TEXT: u32 = 0x15263C;
/// Tab label / icon colour (#546783).
pub const TAB_TEXT: u32 = 0x546783;
/// Connected tab status dot (#16AC73, Web TitleBar `.dot`).
pub const TAB_DOT_CONNECTED: u32 = 0x16AC73;
/// Inactive tab hover background (#E3E9F2).
pub const TAB_HOVER_BG: u32 = 0xE3E9F2;
/// Left column separator below the title bar (#D6E0EC).
pub const NAV_BORDER: u32 = 0xD6E0EC;
/// Status bar background (#F8FAFD).
pub const STATUS_BG: u32 = 0xF8FAFD;
/// Status bar top border (#DFE5EE).
pub const STATUS_BORDER: u32 = 0xDFE5EE;
/// Standard border.
pub const BORDER: u32 = 0xDCE5EF;
/// Divider line.
pub const DIVIDER: u32 = 0xE9EFF5;
/// Dialog / input outline.
pub const INPUT_BORDER: u32 = 0xD5DFEB;
/// Accent (#0067C0).
pub const PRIMARY: u32 = 0x1676D2;
/// Accent hover (#005A9E).
pub const PRIMARY_HOVER: u32 = 0x1266B8;
/// Accent pressed (#004E8C).
pub const PRIMARY_ACTIVE: u32 = 0x0F57A0;
/// Toolbar default icon colour (#44546B, playground `.toolbar ... svg`).
pub const TOOLBAR_ICON: u32 = 0x44546B;
/// Disabled toolbar icon/text colour (#ACB6C4, playground `.sbtn:disabled`).
pub const TOOLBAR_DISABLED: u32 = 0xACB6C4;
/// Selected row background (#E5F1FB).
pub const PRIMARY_SOFT: u32 = 0xE3F0FD;
/// Selected file/search row inset outline (#8BB8F4).
pub const SELECTED_ROW_BORDER: u32 = 0x8BB8F4;
/// Soft primary outline used by "阳印" text buttons.
pub const PRIMARY_BORDER: u32 = 0xB8D7F5;
/// Success green (#107C10).
pub const SUCCESS: u32 = 0x15803D;
/// Warning amber (#9D5D00).
pub const WARNING: u32 = 0xB45309;
/// Warning soft background (#FFF4CE).
pub const WARNING_BG: u32 = 0xFFF6E8;
/// Danger red (#C42B1C).
pub const DANGER: u32 = 0xC0392B;
/// Danger hover.
pub const DANGER_HOVER: u32 = 0xA93226;
/// Danger pressed.
pub const DANGER_ACTIVE: u32 = 0x922B21;
/// Danger soft background (#FDE7E9).
pub const DANGER_BG: u32 = 0xFDECEC;
/// Outline-danger button border (06b "更新指纹并继续").
pub const DANGER_BORDER: u32 = 0xE8A5A0;
/// Hovered connection card border (01-home first card).
pub const CARD_HOVER_BORDER: u32 = 0xB8D3EE;
/// Connection tile background, default state.
pub const ICON_TILE_BG: u32 = 0xEAF2FB;
/// Connection tile icon colour, default state.
pub const ICON_TILE_FG: u32 = 0x5F7C9C;
/// Connection tile background, hovered state.
pub const ICON_TILE_ACTIVE_BG: u32 = 0xDCEBFA;
/// Unchecked checkbox outline.
pub const CHECKBOX_BORDER: u32 = 0xBFCBDA;
/// Scrollbar thumb at rest.
pub const SCROLLBAR_THUMB: u32 = 0xC5CFDB;
/// Scrollbar thumb hovered.
pub const SCROLLBAR_THUMB_HOVER: u32 = 0xAEBBCC;
/// Scrollbar thumb while dragging.
pub const SCROLLBAR_THUMB_ACTIVE: u32 = 0x8FA0B5;
/// Scrollbar track while dragging.
pub const SCROLLBAR_TRACK_ACTIVE: u32 = 0xEDF4FC;
/// Disabled button/input background.
pub const DISABLED_BG: u32 = 0xF0F5FA;
/// Modal overlay (theme `overlay`, #00000033).
pub const OVERLAY: u32 = 0x0F172A3D;
/// Segmented-control track background (light gray-blue).
pub const SEGMENTED_TRACK_BG: u32 = 0xF2F6FB;

/// Window design width (1120×720).
pub const WINDOW_WIDTH: f32 = 1120.0;
/// Window design height.
pub const WINDOW_HEIGHT: f32 = 720.0;
/// Minimum window width (keeps the transfer table and home panel usable).
pub const MIN_WINDOW_WIDTH: f32 = 1040.0;
/// Minimum window height (keeps dialogs and the fixed home panel usable).
pub const MIN_WINDOW_HEIGHT: f32 = 640.0;
/// Remote view navigation bar height (contract: 56 px).
pub const REMOTE_TOP_BAR_HEIGHT: f32 = 56.0;
/// Standard left navigation width (contract: 196 px).
pub const NAV_WIDTH: f32 = 196.0;
/// Compact left navigation width when the viewport is at most 1080 px.
pub const NAV_WIDTH_COMPACT: f32 = 177.0;
/// Left navigation width for a viewport: 196 px normally, 177 px at ≤1080 px.
pub fn nav_width(viewport_width: f32) -> f32 {
    if viewport_width <= 1080.0 {
        NAV_WIDTH_COMPACT
    } else {
        NAV_WIDTH
    }
}
/// Status bar height (contract: 32 px).
pub const STATUS_BAR_HEIGHT: f32 = 32.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nav_width_switches_to_compact_at_1080() {
        assert_eq!(NAV_WIDTH, 196.0);
        assert_eq!(nav_width(1120.0), 196.0);
        assert_eq!(nav_width(1081.0), 196.0);
        assert_eq!(nav_width(1080.0), 177.0);
        assert_eq!(nav_width(1040.0), 177.0);
    }

    #[test]
    fn workspace_metrics_and_colors_match_the_contract() {
        assert_eq!(REMOTE_TOP_BAR_HEIGHT, 56.0);
        assert_eq!(STATUS_BAR_HEIGHT, 32.0);
        assert_eq!(BAR_BG, 0xEDF2F8);
        assert_eq!(NAV_BG, 0xF5F8FC);
        assert_eq!(TITLE_BORDER, 0xD9E2EF);
        assert_eq!(TITLE_DIVIDER, 0xAFBED1);
        assert_eq!(TAB_TEXT, 0x546783);
        assert_eq!(TAB_DOT_CONNECTED, 0x16AC73);
        assert_eq!(TAB_HOVER_BG, 0xE3E9F2);
        assert_eq!(NAV_BORDER, 0xD6E0EC);
        assert_eq!(STATUS_BG, 0xF8FAFD);
        assert_eq!(STATUS_BORDER, 0xDFE5EE);
        assert_eq!(TOOLBAR_ICON, 0x44546B);
        assert_eq!(TOOLBAR_DISABLED, 0xACB6C4);
        assert_eq!(SELECTED_ROW_BORDER, 0x8BB8F4);
    }
}
