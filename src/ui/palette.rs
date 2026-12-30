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
/// Top bar / status bar / muted surface.
pub const BAR_BG: u32 = 0xF2F6FB;
/// Navigation column background.
pub const NAV_BG: u32 = 0xF7FAFD;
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
/// Selected row background (#E5F1FB).
pub const PRIMARY_SOFT: u32 = 0xE3F0FD;
/// Selected file/search row outline (1 px solid black).
pub const SELECTED_ROW_BORDER: u32 = 0x000000;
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
/// Segmented-control track background (neutral grey).
pub const SEGMENTED_TRACK_BG: u32 = 0xEEF1F5;
/// Segmented-control inactive option hover background.
pub const SEGMENTED_HOVER_BG: u32 = 0xE3E8F0;

/// Window design width (1120×720).
pub const WINDOW_WIDTH: f32 = 1120.0;
/// Window design height.
pub const WINDOW_HEIGHT: f32 = 720.0;
/// Minimum window width (keeps the transfer table and home panel usable).
pub const MIN_WINDOW_WIDTH: f32 = 1040.0;
/// Minimum window height (keeps dialogs and the fixed home panel usable).
pub const MIN_WINDOW_HEIGHT: f32 = 640.0;
/// Remote view top bar height (design 02 / 设计规范: 顶栏 48).
pub const REMOTE_TOP_BAR_HEIGHT: f32 = 48.0;
/// Remote view left navigation width (设计规范: 导航栏 208).
pub const NAV_WIDTH: f32 = 208.0;
/// Status bar height (设计规范: 状态栏 24).
pub const STATUS_BAR_HEIGHT: f32 = 24.0;
