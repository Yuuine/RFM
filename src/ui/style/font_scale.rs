//! App-level UI font scaling (5 levels, default level 2 = 14 px baseline).
//!
//! The five levels use 13/14/15/16/17 px base sizes, matching the Web
//! prototype's font levels. Level 2 is the 14 px baseline, so `font_px(14.)`
//! is 14 px at the default level and existing call sites are not shifted
//! globally. UI text sizes and their line heights go through [`font_px`], and
//! the gpui-kit base font sizes are updated through
//! [`crate::theme::apply_font_scale`].

use std::sync::atomic::{AtomicU32, Ordering};

use gpui_kit::{Pixels, px};

use crate::config::{MAX_FONT_LEVEL, MIN_FONT_LEVEL};

/// Base UI pixel sizes for levels 1..=5 (13/14/15/16/17).
const LEVEL_BASE_PX: [u32; 5] = [13, 14, 15, 16, 17];
/// Level-2 reference base (`font_px(14.) == 14 px`).
const REFERENCE_BASE_PX: u32 = 14;

static CURRENT_BASE_PX: AtomicU32 = AtomicU32::new(REFERENCE_BASE_PX);

/// Clamps a persisted/search value to the supported 1..=5 levels.
pub(crate) fn clamp_level(level: u8) -> u8 {
    level.clamp(MIN_FONT_LEVEL, MAX_FONT_LEVEL)
}

fn base_for_level(level: u8) -> u32 {
    LEVEL_BASE_PX[(clamp_level(level) - 1) as usize]
}

/// Scale factor for a level relative to the level-2 (14 px) baseline.
#[cfg(test)]
pub(crate) fn scale_for_level(level: u8) -> f32 {
    base_for_level(level) as f32 / REFERENCE_BASE_PX as f32
}

/// Updates the global scale used by [`font_px`].
pub(crate) fn set_level(level: u8) {
    CURRENT_BASE_PX.store(base_for_level(level), Ordering::Relaxed);
}

/// Current global scale factor (level 2 = 1.0).
pub(crate) fn current_scale() -> f32 {
    CURRENT_BASE_PX.load(Ordering::Relaxed) as f32 / REFERENCE_BASE_PX as f32
}

/// Scales `size` from the 14 px baseline to `base_px`. Level 2 is an exact
/// identity; other levels compute `size * base / 14`, so 14 px maps to
/// exactly 13/14/15/16/17 px for levels 1..=5.
fn scaled_size(size: f32, base_px: u32) -> f32 {
    if base_px == REFERENCE_BASE_PX {
        size
    } else {
        size * base_px as f32 / REFERENCE_BASE_PX as f32
    }
}

/// Scales a logical pixel size by the current font level.
pub(crate) fn font_px(size: f32) -> Pixels {
    px(scaled_size(size, CURRENT_BASE_PX.load(Ordering::Relaxed)))
}

/// Default level (level 2 = 14 px baseline).
#[cfg(test)]
pub(crate) fn default_level() -> u8 {
    crate::config::DEFAULT_FONT_LEVEL
}

#[cfg(test)]
mod tests {
    use super::{
        LEVEL_BASE_PX, REFERENCE_BASE_PX, clamp_level, current_scale, default_level, font_px,
        scale_for_level, scaled_size, set_level,
    };
    use crate::config::{MAX_FONT_LEVEL, MIN_FONT_LEVEL};
    use gpui_kit::px;

    #[test]
    fn five_levels_use_13_to_17_px_with_level_two_as_the_14_px_baseline() {
        assert_eq!(default_level(), 2);
        assert_eq!((MIN_FONT_LEVEL, MAX_FONT_LEVEL), (1, 5));
        assert_eq!(LEVEL_BASE_PX, [13, 14, 15, 16, 17]);
        assert_eq!(REFERENCE_BASE_PX, 14);
        assert_eq!(clamp_level(0), 1);
        assert_eq!(clamp_level(9), 5);
        assert_eq!(scale_for_level(2), 1.0);
        for pair in [1u8, 2, 3, 4] {
            assert!(scale_for_level(pair) < scale_for_level(pair + 1));
        }
        for (index, base) in LEVEL_BASE_PX.iter().enumerate() {
            assert_eq!(scale_for_level(index as u8 + 1), *base as f32 / 14.0);
        }
    }

    #[test]
    fn font_px_14_maps_to_the_five_base_sizes_without_a_global_shift() {
        for (index, base) in LEVEL_BASE_PX.iter().enumerate() {
            assert_eq!(
                scaled_size(14.0, *base),
                *base as f32,
                "level {}",
                index + 1
            );
        }
        // Level 2 keeps every logical size unchanged (no global +1 px).
        for size in [11.5, 12.0, 12.5, 13.0, 13.5, 14.0, 16.0] {
            assert_eq!(scaled_size(size, REFERENCE_BASE_PX), size);
        }
        assert_eq!(scaled_size(13.5, 13), 13.5 * 13.0 / 14.0);
    }

    #[test]
    fn font_px_at_the_default_level_is_fourteen_px() {
        set_level(2);
        assert_eq!(current_scale(), 1.0);
        assert_eq!(font_px(14.), px(14.));
    }
}
