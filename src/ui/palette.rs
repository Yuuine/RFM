//! RFM Light palette and metrics used by the M1b views.
//!
//! Values mirror `themes/rfm-light.json` / `docs/design/12-design-system.png`
//! (设计 token) and the per-screen measurements of `docs/design/*.png`.

/// White card / page surface.
pub const WHITE: u32 = 0xFFFFFF;
/// Primary text.
pub const TEXT: u32 = 0x1B1B1B;
/// Secondary text.
pub const TEXT_SECONDARY: u32 = 0x616161;
/// Disabled text / placeholder icons.
pub const TEXT_DISABLED: u32 = 0xA6A6A6;
/// Muted label text ("上次连接", "从未连接", helper captions; design 01).
pub const TEXT_MUTED: u32 = 0x8A8A8A;
/// Secondary surface (code/fingerprint boxes, hover rows).
pub const SECONDARY_BG: u32 = 0xFAFAFA;
/// Top bar / status bar / muted surface.
pub const BAR_BG: u32 = 0xF3F3F3;
/// Navigation column background.
pub const NAV_BG: u32 = 0xF7F7F7;
/// Standard border.
pub const BORDER: u32 = 0xE0E0E0;
/// Divider line.
pub const DIVIDER: u32 = 0xECECEC;
/// Dialog / input outline.
pub const INPUT_BORDER: u32 = 0xD2D2D2;
/// Accent (#0067C0).
pub const PRIMARY: u32 = 0x0067C0;
/// Accent hover (#005A9E).
pub const PRIMARY_HOVER: u32 = 0x005A9E;
/// Accent pressed (#004E8C).
pub const PRIMARY_ACTIVE: u32 = 0x004E8C;
/// Selected row background (#E5F1FB).
pub const PRIMARY_SOFT: u32 = 0xE5F1FB;
/// Success green (#107C10).
pub const SUCCESS: u32 = 0x107C10;
/// Warning amber (#9D5D00).
pub const WARNING: u32 = 0x9D5D00;
/// Warning soft background (#FFF4CE).
pub const WARNING_BG: u32 = 0xFFF4CE;
/// Danger red (#C42B1C).
pub const DANGER: u32 = 0xC42B1C;
/// Danger hover.
pub const DANGER_HOVER: u32 = 0xB3261A;
/// Danger pressed.
pub const DANGER_ACTIVE: u32 = 0x9F2117;
/// Danger soft background (#FDE7E9).
pub const DANGER_BG: u32 = 0xFDE7E9;
/// Outline-danger button border (06b "更新指纹并继续").
pub const DANGER_BORDER: u32 = 0xE8918A;
/// Hovered connection card border (01-home first card).
pub const CARD_HOVER_BORDER: u32 = 0xC9D9EA;
/// Connection tile background, default state.
pub const ICON_TILE_BG: u32 = 0xF0F3F7;
/// Connection tile icon colour, default state.
pub const ICON_TILE_FG: u32 = 0x728092;
/// Connection tile background, hovered state.
pub const ICON_TILE_ACTIVE_BG: u32 = 0xE3EFFA;
/// Unchecked checkbox outline.
pub const CHECKBOX_BORDER: u32 = 0xC8C8C8;
/// Scrollbar thumb at rest.
pub const SCROLLBAR_THUMB: u32 = 0xD2D2D2;
/// Scrollbar thumb hovered.
pub const SCROLLBAR_THUMB_HOVER: u32 = 0xB8B8B8;
/// Scrollbar thumb while dragging.
pub const SCROLLBAR_THUMB_ACTIVE: u32 = 0x8A8A8A;
/// Scrollbar track while dragging.
pub const SCROLLBAR_TRACK_ACTIVE: u32 = 0xF3F3F3;
/// Disabled button/input background.
pub const DISABLED_BG: u32 = 0xF3F3F3;
/// Modal overlay (theme `overlay`, #00000033).
pub const OVERLAY: u32 = 0x00000033;

/// Window design width (docs/design/12: 窗口 1120×720).
pub const WINDOW_WIDTH: f32 = 1120.0;
/// Window design height.
pub const WINDOW_HEIGHT: f32 = 720.0;
/// Home top bar height (design 01).
pub const HOME_TOP_BAR_HEIGHT: f32 = 56.0;
/// Remote view top bar height (design 02 / 设计规范: 顶栏 48).
pub const REMOTE_TOP_BAR_HEIGHT: f32 = 48.0;
/// Remote view left navigation width (设计规范: 导航栏 208).
pub const NAV_WIDTH: f32 = 208.0;
/// Status bar height (设计规范: 状态栏 28).
pub const STATUS_BAR_HEIGHT: f32 = 28.0;
