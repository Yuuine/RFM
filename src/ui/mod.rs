//! M1b connection-loop views: home list, connection dialog, host-key modals,
//! remote-view shell, toasts and menus.
//!
//! Layout:
//! * [`palette`]: RFM Light colours and layout metrics from the design;
//! * [`widgets`]: small buttons / checkbox / radio / modal cards;
//! * [`state`]: pure UI state machine and formatting helpers (unit tested);
//! * [`home`]: 01-home connection list and top bar;
//! * [`connect_dialog`]: 05a/05b new / edit connection dialog;
//! * [`hostkey`]: 06/06b host-key confirmation and changed-key warning;
//! * [`tabs`]: multi-tab window support (per-tab slot, tab bar, shortcuts);
//! * [`remote`]: 02-remote-view shell (top bar, navigation, list);
//! * [`overlays`]: toasts (11), context menus (13) and delete confirmation.
//!
//! The controller (`AppShell` in `crate::app`) owns the state; the view
//! modules implement `impl AppShell` blocks that render pieces of it.

pub mod clipboard;
pub mod components;
pub mod connect_dialog;
pub mod console_command;
pub mod crash;
pub mod file_icons;
pub mod files;
pub mod font_picker;
pub mod font_scale;
pub mod home;
pub mod hostkey;
pub mod icons;
pub mod log_console;
pub mod overlays;
pub mod palette;
pub mod recovery;
pub mod remote;
pub mod search;
pub mod settings;
pub mod state;
pub mod tabs;
pub mod transfer;
pub mod update;
pub mod whats_new;
pub mod widgets;
