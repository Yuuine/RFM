//! Lightweight Windows suspend/resume notification used by the SSH worker to
//! probe connections after the machine wakes up. Registering the callback
//! does not load any extra crate; on non-Windows platforms the subscription
//! simply never fires.

use std::sync::OnceLock;

use tokio::sync::watch;

static WAKE_TX: OnceLock<watch::Sender<u64>> = OnceLock::new();

/// Returns a receiver whose value changes whenever the system resumes from
/// sleep. The channel is created (and the Windows callback registered) once
/// per process.
pub(crate) fn subscribe() -> watch::Receiver<u64> {
    let tx = WAKE_TX.get_or_init(|| {
        let (tx, _rx) = watch::channel(0u64);
        #[cfg(target_os = "windows")]
        register_windows();
        tx
    });
    tx.subscribe()
}

#[cfg(target_os = "windows")]
mod windows {
    use std::ffi::c_void;

    use super::WAKE_TX;

    pub(super) const DEVICE_NOTIFY_CALLBACK: u32 = 2;
    pub(super) const PBT_APMRESUMESUSPEND: u32 = 0x0007;
    pub(super) const PBT_APMRESUMEAUTOMATIC: u32 = 0x0012;

    #[repr(C)]
    pub(super) struct DeviceNotifySubscribeParameters {
        pub(super) callback: Option<
            unsafe extern "system" fn(
                context: *mut c_void,
                event_type: u32,
                setting: *mut c_void,
            ) -> u32,
        >,
        pub(super) context: *mut c_void,
    }

    #[link(name = "powrprof")]
    unsafe extern "system" {
        pub(super) fn PowerRegisterSuspendResumeNotification(
            flags: u32,
            recipient: *const DeviceNotifySubscribeParameters,
            registration_handle: *mut *mut c_void,
        ) -> u32;
    }

    pub(super) unsafe extern "system" fn callback(
        context: *mut c_void,
        event_type: u32,
        _setting: *mut c_void,
    ) -> u32 {
        if matches!(event_type, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) {
            // SAFETY: `context` is the leaked pointer to the static WAKE_TX
            // cell passed to PowerRegisterSuspendResumeNotification.
            let cell = unsafe {
                &*(context as *const std::sync::OnceLock<tokio::sync::watch::Sender<u64>>)
            };
            if let Some(tx) = cell.get() {
                tx.send_modify(|value| *value = value.wrapping_add(1));
            }
        }
        0
    }

    /// Registers the process-wide resume callback. Failures are ignored: the
    /// SSH keepalive still detects dead connections as a fallback.
    pub(super) fn register() {
        let params = Box::leak(Box::new(DeviceNotifySubscribeParameters {
            callback: Some(callback),
            context: (&WAKE_TX as *const _ as *mut c_void),
        }));
        let mut handle: *mut c_void = std::ptr::null_mut();
        // SAFETY: `params` lives for the rest of the process and the callback
        // only touches the static WAKE_TX cell.
        let _ = unsafe {
            PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK, params, &mut handle)
        };
    }
}

#[cfg(target_os = "windows")]
fn register_windows() {
    windows::register();
}
