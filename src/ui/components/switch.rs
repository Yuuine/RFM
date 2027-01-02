//! Animated toggle switch visual (40×22 track, 18 px knob, focus halo).

use std::time::Duration;

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::ui::style::palette::*;

/// Mixes two `0xRRGGBB` colours by `t` (0.0 → `a`, 1.0 → `b`).
fn mix_rgb(a: u32, b: u32, t: f32) -> u32 {
    let channel = |shift: u32| {
        let from = ((a >> shift) & 0xFF) as f32;
        let to = ((b >> shift) & 0xFF) as f32;
        ((from + (to - from) * t).round().clamp(0., 255.) as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// Visual toggle switch (40×22 track, 18 px white knob, focus halo).
/// The surrounding settings row owns the click / keyboard handling; this
/// element only renders the current state and animates between off and on
/// (about 140 ms ease-out) when `checked` changes.
pub fn switch(id: &'static str, checked: bool, focused: bool) -> impl IntoElement {
    const TRACK_OFF: u32 = 0xC9D5E3;
    const TRACK_W: f32 = 40.0;
    const TRACK_H: f32 = 22.0;
    const KNOB: f32 = 18.0;
    const KNOB_INSET: f32 = 2.0;
    let knob_on = TRACK_W - KNOB - KNOB_INSET;
    let (from_left, to_left) = if checked {
        (KNOB_INSET, knob_on)
    } else {
        (knob_on, KNOB_INSET)
    };
    let (from_bg, to_bg) = if checked {
        (TRACK_OFF, PRIMARY)
    } else {
        (PRIMARY, TRACK_OFF)
    };
    let track = div()
        .relative()
        .w(px(TRACK_W))
        .h(px(TRACK_H))
        .rounded_full()
        .with_animation(
            format!("switch-{id}-{checked}"),
            Animation::new(Duration::from_millis(140)).with_easing(ease_out_quint()),
            move |track, delta| {
                let t = delta.clamp(0., 1.);
                track.bg(rgb(mix_rgb(from_bg, to_bg, t))).child(
                    div()
                        .absolute()
                        .left(px(from_left + (to_left - from_left) * t))
                        .top(px(KNOB_INSET))
                        .size(px(KNOB))
                        .rounded_full()
                        .bg(rgb(WHITE))
                        .shadow_sm(),
                )
            },
        );
    div()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .w(px(TRACK_W + 4.0))
        .h(px(TRACK_H + 4.0))
        .rounded_full()
        .when(focused, |el| {
            el.bg(rgb(PRIMARY_SOFT))
                .border_1()
                .border_color(rgb(PRIMARY))
        })
        .child(track)
}
