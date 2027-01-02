//! Shared update-prompt action list, focus targets and activation validation.

use crate::ui::components::BtnKind;
use crate::update::UpdateState;

/// User-visible action semantics; rendered buttons, clicks and keyboard
/// activation all resolve through the same semantic value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PromptAction {
    SkipVersion,
    RemindTomorrow,
    Download,
    OpenReleases,
    CancelDownload,
    Background,
    Later,
    Install,
    Close,
    RetryDownload,
    RetryCheck,
    Check,
}

/// Focusable prompt controls: real footer actions plus the release-notes
/// expand/collapse toggle in the notes heading. Kept separate from
/// [`PromptAction`] because the toggle does not dispatch a controller action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PromptTarget {
    Action(PromptAction),
    NotesToggle,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct PromptActionSpec {
    pub(super) id: &'static str,
    pub(super) label: &'static str,
    pub(super) kind: BtnKind,
    pub(super) action: PromptAction,
    pub(super) safe: bool,
}

const fn action(
    id: &'static str,
    label: &'static str,
    kind: BtnKind,
    action: PromptAction,
    safe: bool,
) -> PromptActionSpec {
    PromptActionSpec {
        id,
        label,
        kind,
        action,
        safe,
    }
}

/// Ordered visible actions for the current update state. Only real actions are
/// included; transient disabled indicators (e.g. "正在取消…") stay outside.
pub(super) fn prompt_actions(
    state: &UpdateState,
    portable: bool,
    canceling: bool,
) -> Vec<PromptActionSpec> {
    use PromptAction::*;
    match state {
        UpdateState::Available(_) => {
            let mut actions = vec![
                action(
                    "update-prompt-skip",
                    "跳过此版本",
                    BtnKind::Secondary,
                    SkipVersion,
                    false,
                ),
                action(
                    "update-prompt-tomorrow",
                    "明天提醒",
                    BtnKind::Secondary,
                    RemindTomorrow,
                    true,
                ),
            ];
            if portable {
                actions.push(action(
                    "update-prompt-download",
                    "前往下载页",
                    BtnKind::Primary,
                    OpenReleases,
                    false,
                ));
            } else {
                actions.push(action(
                    "update-prompt-download",
                    "下载更新",
                    BtnKind::Primary,
                    Download,
                    false,
                ));
            }
            actions
        }
        UpdateState::Downloading { .. } => {
            let mut actions = Vec::new();
            if !canceling {
                actions.push(action(
                    "update-prompt-cancel",
                    "取消",
                    BtnKind::Secondary,
                    CancelDownload,
                    false,
                ));
            }
            actions.push(action(
                "update-prompt-background",
                "转后台",
                BtnKind::Primary,
                Background,
                true,
            ));
            actions
        }
        UpdateState::Verifying(_) => vec![action(
            "update-prompt-background",
            "转后台",
            BtnKind::Secondary,
            Background,
            true,
        )],
        UpdateState::Ready { .. } if portable => vec![
            action(
                "update-prompt-later",
                "稍后",
                BtnKind::Secondary,
                Later,
                true,
            ),
            action(
                "update-prompt-open-releases",
                "前往下载页",
                BtnKind::Primary,
                OpenReleases,
                false,
            ),
        ],
        UpdateState::Ready { .. } => vec![
            action(
                "update-prompt-later",
                "稍后安装",
                BtnKind::Secondary,
                Later,
                true,
            ),
            action(
                "update-prompt-install",
                "安装并重启",
                BtnKind::Primary,
                Install,
                false,
            ),
        ],
        UpdateState::Error {
            manifest: Some(_), ..
        } => vec![
            action(
                "update-prompt-close",
                "关闭",
                BtnKind::Secondary,
                Close,
                false,
            ),
            action(
                "update-prompt-retry-download",
                "重试下载",
                BtnKind::Primary,
                RetryDownload,
                true,
            ),
        ],
        UpdateState::Error { manifest: None, .. } => vec![
            action(
                "update-prompt-close",
                "关闭",
                BtnKind::Secondary,
                Close,
                false,
            ),
            action(
                "update-prompt-retry-check",
                "重试检查",
                BtnKind::Primary,
                RetryCheck,
                true,
            ),
        ],
        UpdateState::Idle => vec![
            action(
                "update-prompt-close",
                "关闭",
                BtnKind::Secondary,
                Close,
                false,
            ),
            action(
                "update-prompt-check",
                "检查更新",
                BtnKind::Primary,
                Check,
                true,
            ),
        ],
        UpdateState::Checking | UpdateState::UpToDate => vec![action(
            "update-prompt-close",
            "关闭",
            BtnKind::Secondary,
            Close,
            true,
        )],
    }
}

/// Focus order for keyboard cycling: footer actions followed by the notes
/// toggle when notes are present. The safe default action stays first-class.
pub(super) fn prompt_targets(
    actions: &[PromptActionSpec],
    notes_toggle: bool,
) -> Vec<PromptTarget> {
    let mut targets: Vec<PromptTarget> = actions
        .iter()
        .map(|spec| PromptTarget::Action(spec.action))
        .collect();
    if notes_toggle {
        targets.push(PromptTarget::NotesToggle);
    }
    targets
}

/// Resolves a captured semantic action against the current action list.
/// Returns `None` for stale or invalid actions instead of matching by position.
pub(super) fn available_action(
    actions: &[PromptActionSpec],
    action: PromptAction,
) -> Option<PromptActionSpec> {
    actions.iter().copied().find(|spec| spec.action == action)
}

/// Checks whether a captured target is still offered by the current dialog.
pub(super) fn target_is_available(
    actions: &[PromptActionSpec],
    notes_toggle: bool,
    target: PromptTarget,
) -> bool {
    match target {
        PromptTarget::Action(action) => available_action(actions, action).is_some(),
        PromptTarget::NotesToggle => notes_toggle && actions_support_notes(actions),
    }
}

/// Release notes are rendered only for Available, Ready and manifest-backed
/// Error states; their action lists always include at least one of these
/// actions, unlike Downloading/Verifying/plain Error/Idle states.
fn actions_support_notes(actions: &[PromptActionSpec]) -> bool {
    actions.iter().any(|spec| {
        matches!(
            spec.action,
            PromptAction::SkipVersion
                | PromptAction::RemindTomorrow
                | PromptAction::Download
                | PromptAction::OpenReleases
                | PromptAction::Later
                | PromptAction::Install
                | PromptAction::RetryDownload
        )
    })
}

/// Enter/Space activation is ignored for auto-repeated key-down events so a
/// held key cannot confirm an action after the action set changes.
pub(super) fn activation_key_allowed(key: &str, is_held: bool) -> bool {
    !is_held && matches!(key, "enter" | "space")
}

pub(super) fn safe_action_index(actions: &[PromptActionSpec]) -> usize {
    actions.iter().position(|spec| spec.safe).unwrap_or(0)
}

pub(super) fn safe_target_index(actions: &[PromptActionSpec], targets: &[PromptTarget]) -> usize {
    if targets.is_empty() {
        return 0;
    }
    safe_action_index(actions).min(targets.len() - 1)
}

pub(super) fn cycle_index(index: usize, len: usize, forward: bool) -> usize {
    if len == 0 {
        return 0;
    }
    let index = index.min(len - 1);
    if forward {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    }
}

#[cfg(test)]
mod tests {
    use super::super::UpdatePromptUi;
    use super::{
        PromptAction, PromptTarget, activation_key_allowed, available_action, cycle_index,
        prompt_actions, prompt_targets, safe_action_index, safe_target_index, target_is_available,
    };
    use crate::update::UpdateState;
    use crate::update::manifest::demo_manifest;

    fn manifest() -> crate::update::UpdateManifest {
        demo_manifest()
    }

    #[test]
    fn action_lists_render_real_actions_in_order_with_safe_defaults() {
        let available = prompt_actions(&UpdateState::Available(manifest()), false, false);
        assert_eq!(
            available.iter().map(|a| a.label).collect::<Vec<_>>(),
            vec!["跳过此版本", "明天提醒", "下载更新"]
        );
        assert_eq!(safe_action_index(&available), 1);
        assert_eq!(available[1].action, PromptAction::RemindTomorrow);

        let portable = prompt_actions(&UpdateState::Available(manifest()), true, false);
        assert_eq!(portable.last().unwrap().label, "前往下载页");
        assert_eq!(portable.last().unwrap().action, PromptAction::OpenReleases);

        let downloading = prompt_actions(
            &UpdateState::Downloading {
                manifest: manifest(),
                received: 1,
                total: 2,
            },
            false,
            false,
        );
        assert_eq!(
            downloading.iter().map(|a| a.label).collect::<Vec<_>>(),
            vec!["取消", "转后台"]
        );
        assert_eq!(safe_action_index(&downloading), 1);
        let canceling = prompt_actions(
            &UpdateState::Downloading {
                manifest: manifest(),
                received: 1,
                total: 2,
            },
            false,
            true,
        );
        assert_eq!(canceling.len(), 1);
        assert_eq!(canceling[0].action, PromptAction::Background);

        let ready = prompt_actions(
            &UpdateState::Ready {
                manifest: manifest(),
                installer_path: "RFM-Setup.exe".into(),
            },
            false,
            false,
        );
        assert_eq!(
            ready.iter().map(|a| a.label).collect::<Vec<_>>(),
            vec!["稍后安装", "安装并重启"]
        );
        assert_eq!(safe_action_index(&ready), 0);

        let retry = prompt_actions(
            &UpdateState::Error {
                message: "network".to_string(),
                manifest: Some(manifest()),
            },
            false,
            false,
        );
        assert_eq!(retry[1].action, PromptAction::RetryDownload);
        assert_eq!(safe_action_index(&retry), 1);
        let check = prompt_actions(
            &UpdateState::Error {
                message: "network".to_string(),
                manifest: None,
            },
            false,
            false,
        );
        assert_eq!(check[1].action, PromptAction::RetryCheck);
        assert_eq!(safe_action_index(&check), 1);

        assert_eq!(
            safe_action_index(&prompt_actions(
                &UpdateState::Verifying(manifest()),
                false,
                false
            )),
            0
        );
        assert_eq!(
            safe_action_index(&prompt_actions(&UpdateState::Checking, false, false)),
            0
        );
        assert_eq!(
            safe_action_index(&prompt_actions(&UpdateState::UpToDate, false, false)),
            0
        );
        assert_eq!(
            safe_action_index(&prompt_actions(&UpdateState::Idle, false, false)),
            1
        );
    }

    #[test]
    fn stale_background_and_cancel_are_rejected_against_ready_and_verifying() {
        let downloading = prompt_actions(
            &UpdateState::Downloading {
                manifest: manifest(),
                received: 1,
                total: 2,
            },
            false,
            false,
        );
        assert!(target_is_available(
            &downloading,
            false,
            PromptTarget::Action(PromptAction::Background)
        ));
        assert!(target_is_available(
            &downloading,
            false,
            PromptTarget::Action(PromptAction::CancelDownload)
        ));

        let ready = prompt_actions(
            &UpdateState::Ready {
                manifest: manifest(),
                installer_path: "RFM-Setup.exe".into(),
            },
            false,
            false,
        );
        assert_eq!(ready[1].action, PromptAction::Install);
        assert!(target_is_available(
            &ready,
            false,
            PromptTarget::Action(PromptAction::Install)
        ));
        assert!(!target_is_available(
            &ready,
            false,
            PromptTarget::Action(PromptAction::Background)
        ));
        assert!(!target_is_available(
            &ready,
            false,
            PromptTarget::Action(PromptAction::CancelDownload)
        ));
        // A stale Background click must never be reinterpreted as Ready's
        // position-1 Install action.
        assert!(available_action(&ready, PromptAction::Background).is_none());
        assert_eq!(
            available_action(&ready, PromptAction::Install).map(|spec| spec.action),
            Some(PromptAction::Install)
        );

        let verifying = prompt_actions(&UpdateState::Verifying(manifest()), false, false);
        assert_eq!(verifying.len(), 1);
        assert!(target_is_available(
            &verifying,
            false,
            PromptTarget::Action(PromptAction::Background)
        ));
        assert!(!target_is_available(
            &verifying,
            false,
            PromptTarget::Action(PromptAction::CancelDownload)
        ));
        assert!(!target_is_available(
            &verifying,
            false,
            PromptTarget::Action(PromptAction::Install)
        ));

        let canceling = prompt_actions(
            &UpdateState::Downloading {
                manifest: manifest(),
                received: 1,
                total: 2,
            },
            false,
            true,
        );
        assert!(!target_is_available(
            &canceling,
            false,
            PromptTarget::Action(PromptAction::CancelDownload)
        ));
        assert!(target_is_available(
            &canceling,
            false,
            PromptTarget::Action(PromptAction::Background)
        ));
    }

    #[test]
    fn invalid_actions_and_unavailable_notes_toggle_are_rejected() {
        let available = prompt_actions(&UpdateState::Available(manifest()), false, false);
        for invalid in [
            PromptAction::Install,
            PromptAction::OpenReleases,
            PromptAction::RetryDownload,
            PromptAction::Close,
        ] {
            assert!(!target_is_available(
                &available,
                false,
                PromptTarget::Action(invalid)
            ));
        }
        assert!(target_is_available(
            &available,
            true,
            PromptTarget::NotesToggle
        ));
        assert!(!target_is_available(
            &available,
            false,
            PromptTarget::NotesToggle
        ));

        let downloading = prompt_actions(
            &UpdateState::Downloading {
                manifest: manifest(),
                received: 1,
                total: 2,
            },
            false,
            false,
        );
        assert!(!target_is_available(
            &downloading,
            false,
            PromptTarget::Action(PromptAction::Download)
        ));
        assert!(!target_is_available(
            &downloading,
            true,
            PromptTarget::NotesToggle
        ));

        let ready = prompt_actions(
            &UpdateState::Ready {
                manifest: manifest(),
                installer_path: "RFM-Setup.exe".into(),
            },
            false,
            false,
        );
        assert!(!target_is_available(
            &ready,
            false,
            PromptTarget::Action(PromptAction::OpenReleases)
        ));
        let portable_ready = prompt_actions(
            &UpdateState::Ready {
                manifest: manifest(),
                installer_path: "RFM-Setup.exe".into(),
            },
            true,
            false,
        );
        assert!(!target_is_available(
            &portable_ready,
            false,
            PromptTarget::Action(PromptAction::Install)
        ));
        assert!(target_is_available(
            &portable_ready,
            false,
            PromptTarget::Action(PromptAction::OpenReleases)
        ));

        let error_download = prompt_actions(
            &UpdateState::Error {
                message: "network".to_string(),
                manifest: Some(manifest()),
            },
            false,
            false,
        );
        assert!(!target_is_available(
            &error_download,
            false,
            PromptTarget::Action(PromptAction::RetryCheck)
        ));
        assert!(target_is_available(
            &error_download,
            true,
            PromptTarget::NotesToggle
        ));
        let error_check = prompt_actions(
            &UpdateState::Error {
                message: "network".to_string(),
                manifest: None,
            },
            false,
            false,
        );
        assert!(!target_is_available(
            &error_check,
            false,
            PromptTarget::Action(PromptAction::RetryDownload)
        ));
        assert!(!target_is_available(
            &error_check,
            true,
            PromptTarget::NotesToggle
        ));
    }

    #[test]
    fn tab_cycle_wraps_all_targets_and_notes_toggle_reuses_focus_model() {
        let actions = prompt_actions(&UpdateState::Available(manifest()), false, false);
        let targets = prompt_targets(&actions, true);
        assert_eq!(
            targets,
            vec![
                PromptTarget::Action(PromptAction::SkipVersion),
                PromptTarget::Action(PromptAction::RemindTomorrow),
                PromptTarget::Action(PromptAction::Download),
                PromptTarget::NotesToggle,
            ]
        );
        assert_eq!(safe_target_index(&actions, &targets), 1);
        assert_eq!(cycle_index(2, 3, true), 0);
        assert_eq!(cycle_index(0, 3, false), 2);
        assert_eq!(cycle_index(0, 0, true), 0);

        let mut ui = UpdatePromptUi::default();
        ui.sync_controls(&actions, true, false);
        assert_eq!(
            ui.focused_target(),
            Some(PromptTarget::Action(PromptAction::RemindTomorrow))
        );
        ui.cycle_focus(&actions, true);
        assert_eq!(
            ui.focused_target(),
            Some(PromptTarget::Action(PromptAction::Download))
        );
        ui.cycle_focus(&actions, true);
        assert_eq!(ui.focused_target(), Some(PromptTarget::NotesToggle));
        ui.cycle_focus(&actions, true);
        assert_eq!(
            ui.focused_target(),
            Some(PromptTarget::Action(PromptAction::SkipVersion))
        );
        ui.cycle_focus(&actions, false);
        assert_eq!(ui.focused_target(), Some(PromptTarget::NotesToggle));

        // Expanding/collapsing keeps the same target list and toggle focus.
        ui.sync_controls(&actions, true, false);
        assert_eq!(ui.focused_target(), Some(PromptTarget::NotesToggle));
        // Losing the notes toggle changes targets and resets to the safe action.
        ui.sync_controls(&actions, false, false);
        assert_eq!(
            ui.focused_target(),
            Some(PromptTarget::Action(PromptAction::RemindTomorrow))
        );
        ui.focused = None;
        ui.cycle_focus(&actions, true);
        assert_eq!(
            ui.focused_target(),
            Some(PromptTarget::Action(PromptAction::RemindTomorrow))
        );
    }

    #[test]
    fn window_ui_resets_to_safe_target_on_action_set_changes_and_key_repeat_is_ignored() {
        let mut ui = UpdatePromptUi::default();
        let downloading = prompt_actions(
            &UpdateState::Downloading {
                manifest: manifest(),
                received: 1,
                total: 2,
            },
            false,
            false,
        );
        ui.sync_controls(&downloading, false, false);
        assert_eq!(
            ui.focused_target(),
            Some(PromptTarget::Action(PromptAction::Background))
        );

        // Background was index 1 in Downloading; after the download finishes,
        // Ready index 1 is Install. The semantic target must reset to safe Later.
        let ready = prompt_actions(
            &UpdateState::Ready {
                manifest: manifest(),
                installer_path: "RFM-Setup.exe".into(),
            },
            false,
            false,
        );
        ui.sync_controls(&ready, false, false);
        assert_eq!(
            ui.focused_target(),
            Some(PromptTarget::Action(PromptAction::Later))
        );

        // Install is reachable only through explicit Tab navigation.
        ui.cycle_focus(&ready, true);
        assert_eq!(
            ui.focused_target(),
            Some(PromptTarget::Action(PromptAction::Install))
        );
        ui.sync_controls(&ready, false, false);
        assert_eq!(
            ui.focused_target(),
            Some(PromptTarget::Action(PromptAction::Install))
        );
        ui.sync_controls(&ready, false, true);
        assert_eq!(
            ui.focused_target(),
            Some(PromptTarget::Action(PromptAction::Later))
        );

        // Cancel focused before verification resets to the safe Background.
        let mut cancel_ui = UpdatePromptUi::default();
        cancel_ui.sync_controls(&downloading, false, false);
        cancel_ui.focus_target(PromptTarget::Action(PromptAction::CancelDownload));
        let verifying = prompt_actions(&UpdateState::Verifying(manifest()), false, false);
        cancel_ui.sync_controls(&verifying, false, false);
        assert_eq!(
            cancel_ui.focused_target(),
            Some(PromptTarget::Action(PromptAction::Background))
        );

        assert!(activation_key_allowed("enter", false));
        assert!(activation_key_allowed("space", false));
        assert!(!activation_key_allowed("enter", true));
        assert!(!activation_key_allowed("space", true));
        assert!(!activation_key_allowed("tab", false));
    }
}
