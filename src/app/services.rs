//! Application services opened from the resolved data paths before the main
//! window exists.

use std::sync::Arc;

use crate::config::{ProfileStore, SettingsStore, StoreNotice, WindowGeometry, system_clock};
use crate::credentials::{CredentialStore, KeyringCredentialStore, MemoryCredentialStore};
use crate::launch::AppPaths;
use crate::logging::{AppLog, install_raw_log_bridge};
use crate::ssh::SshServiceConfig;

/// Services opened from the resolved data paths before the window exists.
pub struct AppServices {
    pub(super) store: ProfileStore,
    pub(super) settings: SettingsStore,
    pub(super) ssh_config: SshServiceConfig,
    pub(super) log: AppLog,
    pub(super) store_notice: Option<StoreNotice>,
    pub(super) settings_notice: Option<StoreNotice>,
    /// Whether this launch may schedule automatic update checks. [`Self::open`]
    /// leaves it `false`; only the normal startup path opts in after resolving
    /// the launch mode.
    pub(crate) allow_auto_updates: bool,
}

impl AppServices {
    /// Opens the profile store and starts the SSH engine.
    ///
    /// Production uses `%APPDATA%\RemoteFileManager` and the Windows
    /// Credential Manager; automation launches can redirect both through
    /// `AppPaths` (`--data-dir` / `RFM_DATA_DIR`) and an in-memory credential
    /// store (`--memory-credentials`). The engine config has the same
    /// defaults as `SshServiceConfig::with_default_paths()` but with the
    /// resolved paths and the same credential store as the profile store.
    pub fn open(paths: &AppPaths, memory_credentials: bool) -> std::result::Result<Self, String> {
        let clock = system_clock();
        let credentials: Arc<dyn CredentialStore> = if memory_credentials {
            Arc::new(MemoryCredentialStore::new())
        } else {
            Arc::new(KeyringCredentialStore::new())
        };
        let (store, store_notice) = ProfileStore::open(
            paths.profiles_path.clone(),
            credentials.clone(),
            clock.clone(),
        );
        let log = AppLog::new(paths.log_path.clone(), clock.clone());
        crate::logging::clear_stale_crash_metadata(&paths.log_path, std::process::id());
        #[cfg(not(test))]
        crate::logging::install_panic_hook(log.clone());
        install_raw_log_bridge(log.clone());
        let ssh_config =
            SshServiceConfig::new(paths.known_hosts_path.clone(), Some(paths.log_path.clone()))
                .with_clock(clock.clone())
                .with_credentials(credentials)
                .with_log(log.clone());
        let (settings, settings_notice) = SettingsStore::open(paths.settings_path.clone(), clock);
        Ok(Self {
            store,
            settings,
            ssh_config,
            log,
            store_notice,
            settings_notice,
            allow_auto_updates: false,
        })
    }

    /// Shared application logger (used by the crash guard report path).
    pub fn log(&self) -> &AppLog {
        &self.log
    }

    /// Persisted main-window geometry, if any (read before the window opens).
    /// `None` when the user turned off "remember window position and size".
    pub fn window_geometry(&self) -> Option<WindowGeometry> {
        let settings = self.settings.settings();
        settings
            .remember_window_geometry
            .then_some(settings.window)
            .flatten()
    }
}
