//! RFM UI layer.
//!
//! Shared foundations live in `style`, `icons`, `components` and `shell`;
//! `overlays` owns global overlays, while feature views live in `connection`,
//! `remote`, `activity`, `settings` and `system`.

pub(crate) mod activity;
pub(crate) mod components;
pub(crate) mod connection;
pub(crate) mod icons;
pub(crate) mod overlays;
pub(crate) mod remote;
pub(crate) mod settings;
pub(crate) mod shell;
pub(crate) mod style;
pub(crate) mod system;
