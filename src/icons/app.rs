//! Static colour layers for the RFM application logo.
//!
//! GPUI paints each SVG with a single tint, so `assets/app-icon.svg` is split
//! into three solid-colour layers that share the original 1254 px viewBox and
//! are stacked by [`crate::ui::icons::app_logo`].

pub(crate) const BLUE_COLOR: u32 = 0x327FFD;
pub(crate) const NAVY_COLOR: u32 = 0x05173B;
pub(crate) const WHITE_COLOR: u32 = 0xFFFFFF;

pub(crate) const BLUE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1254" height="1254" viewBox="0 0 1254 1254"><path d="M113.413 197.923 H483.313 Q504.913 197.923 521.113 216.823 L577.813 278.923 Q591.313 293.773 611.563 293.773 H1044.913 Q1104.313 293.773 1104.313 353.173 V891.823 Q1104.313 948.523 1047.613 948.523 H113.413 Q56.713 948.523 56.713 891.823 V254.623 Q56.713 197.923 113.413 197.923 Z" fill="currentColor"/><path d="M121.513 378.823 H1039.513 Q1104.313 378.823 1104.313 443.623 V894.523 Q1104.313 959.323 1039.513 959.323 H121.513 Q56.713 959.323 56.713 894.523 V443.623 Q56.713 378.823 121.513 378.823 Z" fill="currentColor"/></svg>"#;
pub(crate) const NAVY_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1254" height="1254" viewBox="0 0 1254 1254"><path d="M56.713 374.908 A94.5 94.5 0 0 1 121.513 349.123 H1039.513 A94.5 94.5 0 0 1 1104.313 374.908 V443.623 A64.8 64.8 0 0 0 1039.513 378.823 H121.513 A64.8 64.8 0 0 0 56.713 443.623 Z" fill="currentColor"/><circle cx="965.627" cy="824.417" r="231.66" fill="currentColor"/></svg>"#;
pub(crate) const WHITE_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="1254" height="1254" viewBox="0 0 1254 1254"><rect x="796.337" y="749.573" width="338.58" height="33.858" fill="currentColor"/><rect x="796.337" y="865.403" width="338.58" height="33.858" fill="currentColor"/><ellipse cx="965.627" cy="824.417" rx="63.796" ry="164.835" fill="none" stroke="currentColor" stroke-width="32.967"/><ellipse cx="965.627" cy="824.417" rx="169.29" ry="163.944" fill="none" stroke="currentColor" stroke-width="35.64"/></svg>"#;

#[cfg(test)]
mod tests {
    use super::{BLUE_COLOR, BLUE_SVG, NAVY_COLOR, NAVY_SVG, WHITE_COLOR, WHITE_SVG};

    #[test]
    fn logo_layers_keep_the_1254_grid_and_brand_colours() {
        assert_eq!(BLUE_COLOR, 0x327FFD);
        assert_eq!(NAVY_COLOR, 0x05173B);
        assert_eq!(WHITE_COLOR, 0xFFFFFF);
        for svg in [BLUE_SVG, NAVY_SVG, WHITE_SVG] {
            assert!(svg.contains(r#"width="1254" height="1254" viewBox="0 0 1254 1254""#));
            assert!(svg.contains(r#"fill="currentColor""#));
            assert!(!svg.contains('{'));
        }
        assert!(WHITE_SVG.contains(r#"stroke-width="32.967""#));
        assert!(WHITE_SVG.contains(r#"stroke-width="35.64""#));
    }
}
