//! Update-check scheduling and notification policy.
//!
//! All timestamps are UTC Unix seconds. Manual checks bypass the time and
//! skipped-version gates in the update controller.

use crate::config::UpdateSchedule;

const HOUR_SECS: u64 = 60 * 60;
const DAY_SECS: u64 = 24 * HOUR_SECS;
const FAILURE_BACKOFF_SECS: [u64; 3] = [HOUR_SECS, 6 * HOUR_SECS, DAY_SECS];
const SNOOZE_SECS: u64 = DAY_SECS;

fn normalized_version(version: &str) -> &str {
    version.trim()
}

impl UpdateSchedule {
    /// Whether an automatic update check is due at `now`.
    ///
    /// Disabled schedules never fire. Future stored timestamps (clock rollback
    /// or corrupt data) are treated as due so checks cannot be blocked
    /// indefinitely.
    pub(crate) fn is_due(&self, now: u64) -> bool {
        if !self.auto_check {
            return false;
        }
        if self.consecutive_failures > 0 {
            let Some(last_failure_at) = self.last_failure_at else {
                return true;
            };
            if now < last_failure_at {
                return true;
            }
            let step = usize::from(self.consecutive_failures)
                .saturating_sub(1)
                .min(FAILURE_BACKOFF_SECS.len() - 1);
            return now - last_failure_at >= FAILURE_BACKOFF_SECS[step];
        }
        let Some(last_success_at) = self.last_success_at else {
            return true;
        };
        if now < last_success_at {
            return true;
        }
        now - last_success_at >= DAY_SECS
    }

    /// Records a successful check at `now` and resets failure backoff.
    pub(crate) fn record_success(&mut self, now: u64) {
        self.last_success_at = Some(now);
        self.last_failure_at = None;
        self.consecutive_failures = 0;
    }

    /// Records a failed check at `now` and advances the 1h/6h/24h backoff.
    pub(crate) fn record_failure(&mut self, now: u64) {
        self.last_failure_at = Some(now);
        self.consecutive_failures = self.consecutive_failures.saturating_add(1).min(3);
    }

    /// Whether an available `version` may be announced at `now`.
    pub(crate) fn can_notify(&self, version: &str, now: u64) -> bool {
        if !self.auto_check || self.is_skipped(version) {
            return false;
        }
        let version = normalized_version(version);
        if version.is_empty() {
            return true;
        }
        if self.snoozed_version.as_deref() == Some(version)
            && let Some(snoozed_at) = self.snoozed_at
            && now >= snoozed_at
            && now - snoozed_at < SNOOZE_SECS
        {
            return false;
        }
        true
    }

    /// Skips notifications for this exact `version` only.
    pub(crate) fn skip(&mut self, version: &str) {
        let version = normalized_version(version);
        if !version.is_empty() {
            self.skipped_version = Some(version.to_string());
        }
    }

    /// Reminds about this exact `version` again after 24 hours.
    pub(crate) fn snooze(&mut self, version: &str, now: u64) {
        let version = normalized_version(version);
        if !version.is_empty() {
            self.snoozed_version = Some(version.to_string());
            self.snoozed_at = Some(now);
        }
    }

    /// Whether exactly `version` was skipped.
    pub(crate) fn is_skipped(&self, version: &str) -> bool {
        let version = normalized_version(version);
        !version.is_empty() && self.skipped_version.as_deref() == Some(version)
    }
}

#[cfg(test)]
mod tests {
    use super::{DAY_SECS, HOUR_SECS};
    use crate::config::UpdateSchedule;

    const T: u64 = 1_700_000_000;

    #[test]
    fn default_is_enabled_and_due_immediately() {
        let schedule = UpdateSchedule::default();
        assert!(schedule.auto_check);
        assert_eq!(schedule.last_success_at, None);
        assert!(schedule.is_due(0));
        assert!(schedule.is_due(T));
        assert!(schedule.can_notify("0.2.0", T));
    }

    #[test]
    fn success_waits_exactly_24h_and_disabled_never_due() {
        let mut schedule = UpdateSchedule::default();
        schedule.record_success(T);
        assert_eq!(schedule.last_success_at, Some(T));
        assert!(!schedule.is_due(T));
        assert!(!schedule.is_due(T + DAY_SECS - 1));
        assert!(schedule.is_due(T + DAY_SECS));
        assert!(schedule.is_due(T + DAY_SECS + 1));

        schedule.auto_check = false;
        assert!(!schedule.is_due(T + 100 * DAY_SECS));
        schedule.auto_check = true;
        assert!(schedule.is_due(T + DAY_SECS));
    }

    #[test]
    fn failure_backoff_is_one_six_and_twenty_four_hours_from_last_attempt() {
        let mut schedule = UpdateSchedule::default();
        schedule.record_failure(T);
        assert!(!schedule.is_due(T + HOUR_SECS - 1));
        assert!(schedule.is_due(T + HOUR_SECS));

        let second = T + HOUR_SECS;
        schedule.record_failure(second);
        assert!(!schedule.is_due(second + 6 * HOUR_SECS - 1));
        assert!(schedule.is_due(second + 6 * HOUR_SECS));

        let third = second + 6 * HOUR_SECS;
        schedule.record_failure(third);
        assert!(!schedule.is_due(third + DAY_SECS - 1));
        assert!(schedule.is_due(third + DAY_SECS));

        let fourth = third + DAY_SECS;
        schedule.record_failure(fourth);
        assert!(!schedule.is_due(fourth + DAY_SECS - 1));
        assert!(schedule.is_due(fourth + DAY_SECS));

        let success = fourth + DAY_SECS;
        schedule.record_success(success);
        assert_eq!(schedule.last_success_at, Some(success));
        assert_eq!(schedule.consecutive_failures, 0);
        assert_eq!(schedule.last_failure_at, None);
        assert!(!schedule.is_due(success + DAY_SECS - 1));
        assert!(schedule.is_due(success + DAY_SECS));

        // A later failure starts the backoff over at one hour.
        schedule.record_failure(success + DAY_SECS);
        assert!(!schedule.is_due(success + DAY_SECS + HOUR_SECS - 1));
        assert!(schedule.is_due(success + DAY_SECS + HOUR_SECS));
    }

    #[test]
    fn clock_rollback_and_future_corrupt_timestamps_do_not_block_checks() {
        let mut schedule = UpdateSchedule::default();
        schedule.record_success(T);
        assert!(schedule.is_due(T - 1));

        let future_success = UpdateSchedule {
            last_success_at: Some(u64::MAX),
            ..UpdateSchedule::default()
        };
        assert!(future_success.is_due(T));

        let future_failure = UpdateSchedule {
            last_failure_at: Some(u64::MAX),
            consecutive_failures: u8::MAX,
            ..UpdateSchedule::default()
        };
        assert!(future_failure.is_due(T));

        let corrupt_failure = UpdateSchedule {
            consecutive_failures: 9,
            ..UpdateSchedule::default()
        };
        assert!(corrupt_failure.is_due(T));
    }

    #[test]
    fn snooze_is_version_scoped_for_24h_and_does_not_block_newer_versions() {
        let mut schedule = UpdateSchedule::default();
        schedule.snooze("0.2.0", T);
        assert!(!schedule.can_notify("0.2.0", T));
        assert!(!schedule.can_notify("0.2.0", T + DAY_SECS - 1));
        assert!(schedule.can_notify("0.2.0", T + DAY_SECS));
        assert!(schedule.can_notify("0.2.1", T));
        assert!(schedule.can_notify("0.2.1", T + HOUR_SECS));
        // A clock rollback must not keep the snooze suppressing notifications.
        assert!(schedule.can_notify("0.2.0", T - 1));
        // Snoozing does not affect automatic check scheduling.
        assert!(schedule.is_due(T));
    }

    #[test]
    fn skip_is_version_scoped_and_newer_versions_still_notify() {
        let mut schedule = UpdateSchedule::default();
        schedule.skip("0.2.0");
        assert!(schedule.is_skipped("0.2.0"));
        assert!(!schedule.is_skipped("0.2.1"));
        assert!(!schedule.can_notify("0.2.0", T));
        assert!(schedule.can_notify("0.2.1", T));
        // Skipping does not disable automatic checks or notifications for others.
        assert!(schedule.is_due(T));
        schedule.auto_check = false;
        assert!(!schedule.can_notify("0.2.1", T));
    }
}
