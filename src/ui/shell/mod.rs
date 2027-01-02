//! Shell state, notifications, time helpers, tabs and title bar.

pub(crate) mod notifications;
pub(crate) mod shortcuts;
pub(crate) mod state;
pub(crate) mod tabs;
pub(crate) mod time;
pub(crate) mod titlebar;

#[cfg(test)]
mod test_support {
    use crate::config::{AuthMethod, Profile, ProfileId};

    pub(super) fn demo_profile() -> Profile {
        Profile {
            id: ProfileId::from("tab-demo"),
            name: Some("linux-lab".to_string()),
            host: "192.0.2.10".to_string(),
            port: 22,
            username: "user".to_string(),
            auth: AuthMethod::Password,
            remember_password: false,
            remember_passphrase: false,
            last_used_at: None,
        }
    }
}
