//! RFM internal UI component layer: reusable styled controls built on top of
//! GPUI Kit primitives and the RFM palette tokens.
//!
//! Keep feature-specific business logic out of this module; pages pass state
//! and callbacks into these components so disabled/hover/focus/typography
//! behavior stays consistent across the app.

pub(crate) mod badge;
pub(crate) mod button;
pub(crate) mod card;
pub(crate) mod checkbox;
pub(crate) mod dot;
pub(crate) mod icon_tile;
pub(crate) mod modal;
pub(crate) mod radio;
pub(crate) mod segmented;
pub(crate) mod spinner;
pub(crate) mod switch;

pub(crate) use badge::badge;
pub(crate) use button::{BtnKind, btn, btn_disabled, icon_btn, yang_btn};
pub(crate) use card::surface_card;
pub(crate) use checkbox::checkbox;
pub(crate) use dot::dot;
pub(crate) use icon_tile::{icon_tile, settings_icon_tile};
pub(crate) use modal::{modal_card, modal_layer};
pub(crate) use radio::radio;
pub(crate) use segmented::{SegmentedOption, segmented_control, segmented_control_colored};
pub(crate) use spinner::spinner;
pub(crate) use switch::switch;
