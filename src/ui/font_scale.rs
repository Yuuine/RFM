//! App-level UI font scaling (5 levels, default level 2 = 100%).
//!
//! Level 2 matches the original design baseline (dominant 13 px body text);
//! the five levels correspond to a 12/13/14/15/16 px base scale. UI text
//! sizes and their line heights go through [`font_px`], and the gpui-kit
//! base font sizes are updated through [`crate::theme::apply_font_scale`].

use std::sync::atomic::{AtomicU32, Ordering};

use gpui_kit::{Pixels, px};

use crate::config::{MAX_FONT_LEVEL, MIN_FONT_LEVEL};

/// Scale factors in per-mille for levels 1..=5 (12/13/14/15/16 relative to 13).
const LEVEL_SCALES_PER_MILLE: [u32; 5] = [923, 1000, 1077, 1154, 1231];

static CURRENT_SCALE_PER_MILLE: AtomicU32 = AtomicU32::new(1000);

/// Clamps a persisted/search value to the supported 1..=5 levels.
pub(crate) fn clamp_level(level: u8) -> u8 {
    level.clamp(MIN_FONT_LEVEL, MAX_FONT_LEVEL)
}

/// Scale factor for a level (level 2 = 100%).
#[cfg(test)]
pub(crate) fn scale_for_level(level: u8) -> f32 {
    LEVEL_SCALES_PER_MILLE[(clamp_level(level) - 1) as usize] as f32 / 1000.0
}

/// Updates the global scale used by [`font_px`].
pub(crate) fn set_level(level: u8) {
    CURRENT_SCALE_PER_MILLE.store(
        LEVEL_SCALES_PER_MILLE[(clamp_level(level) - 1) as usize],
        Ordering::Relaxed,
    );
}

/// Current global scale factor.
pub(crate) fn current_scale() -> f32 {
    CURRENT_SCALE_PER_MILLE.load(Ordering::Relaxed) as f32 / 1000.0
}

/// Scales a logical pixel size by the current font level.
pub(crate) fn font_px(size: f32) -> Pixels {
    px(size * current_scale())
}

/// Default level (level 2, on the smaller side).
#[cfg(test)]
pub(crate) fn default_level() -> u8 {
    crate::config::DEFAULT_FONT_LEVEL
}

#[cfg(test)]
mod tests {
    use super::{clamp_level, default_level, scale_for_level};

    #[test]
    fn five_levels_are_strictly_increasing_with_level_two_is_baseline() {
        assert_eq!(default_level(), 2);
        assert_eq!(clamp_level(0), 1);
        assert_eq!(clamp_level(9), 5);
        assert!((scale_for_level(2) - 1.0).abs() < 1e-6);
        for pair in [1u8, 2, 3, 4] {
            assert!(scale_for_level(pair) < scale_for_level(pair + 1));
        }
        assert!((scale_for_level(1) - 12.0 / 13.0).abs() < 0.001);
        assert!((scale_for_level(5) - 16.0 / 13.0).abs() < 0.001);
    }
}
