//! Minimal HTTP(S) transport for update checks/downloads.
//!
//! Windows uses WinHTTP (`winhttp.dll`, a system DLL) so no TLS/HTTP crate is
//! added to the single-exe build. Tests inject a fake [`Fetcher`].

use std::sync::atomic::{AtomicBool, Ordering};

use super::{UpdateError, UpdateErrorKind};

/// Blocking transport abstraction used by the update service.
pub trait Fetcher: Send + Sync {
    /// Downloads a small document (manifest) with a size cap.
    fn fetch_manifest(
        &self,
        url: &str,
        max_bytes: u64,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, UpdateError>;

    /// Streams a download into `on_chunk`; `max_bytes` is a hard upper bound.
    fn download(
        &self,
        url: &str,
        max_bytes: u64,
        cancel: &AtomicBool,
        on_chunk: &mut dyn FnMut(&[u8]) -> Result<(), UpdateError>,
    ) -> Result<(), UpdateError>;
}

/// WinHTTP-backed fetcher (HTTPS only, system proxy and redirects).
#[derive(Clone, Copy, Debug, Default)]
pub struct WinHttpFetcher;

impl Fetcher for WinHttpFetcher {
    fn fetch_manifest(
        &self,
        url: &str,
        max_bytes: u64,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, UpdateError> {
        let mut bytes = Vec::new();
        with_response(url, cancel, |request| {
            read_chunks(request, cancel, &mut |chunk| {
                if bytes.len() as u64 + chunk.len() as u64 > max_bytes {
                    return Err(UpdateError::new(
                        UpdateErrorKind::Manifest,
                        "更新清单过大，已停止下载",
                    ));
                }
                bytes.extend_from_slice(chunk);
                Ok(())
            })
        })?;
        Ok(bytes)
    }

    fn download(
        &self,
        url: &str,
        max_bytes: u64,
        cancel: &AtomicBool,
        on_chunk: &mut dyn FnMut(&[u8]) -> Result<(), UpdateError>,
    ) -> Result<(), UpdateError> {
        let mut total: u64 = 0;
        with_response(url, cancel, |request| {
            read_chunks(request, cancel, &mut |chunk| {
                total = total.saturating_add(chunk.len() as u64);
                if total > max_bytes {
                    return Err(UpdateError::new(
                        UpdateErrorKind::Verify,
                        "安装包大小超出限制",
                    ));
                }
                on_chunk(chunk)
            })
        })
    }
}

/// Keeps a blocking WinHTTP call cancellable between chunks without touching
/// the handle from another thread (the receive timeout bounds the wait).
fn check_cancel(cancel: &AtomicBool) -> Result<(), UpdateError> {
    if cancel.load(Ordering::Relaxed) {
        Err(UpdateError::canceled())
    } else {
        Ok(())
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::c_void;

    type Hinter = *mut c_void;

    // Windows 8.1+: use the system (WinINet / Internet Options) proxy
    // settings, including PAC/WPAD; DEFAULT_PROXY only reads the static
    // WinHTTP registry configuration and ignores typical browser proxies.
    const WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
    const WINHTTP_ACCESS_TYPE_DEFAULT_PROXY: u32 = 0;
    const WINHTTP_NO_PROXY_NAME: *const u16 = std::ptr::null();
    const WINHTTP_NO_PROXY_BYPASS: *const u16 = std::ptr::null();
    const WINHTTP_FLAG_SECURE: u32 = 0x0080_0000;
    const WINHTTP_QUERY_STATUS_CODE: u32 = 19;
    const WINHTTP_QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
    const INTERNET_DEFAULT_HTTPS_PORT: u16 = 443;
    const WINHTTP_NO_REFERER: *const u16 = std::ptr::null();
    const WINHTTP_DEFAULT_ACCEPT_TYPES: *const *const u16 = std::ptr::null();

    #[link(name = "winhttp")]
    unsafe extern "system" {
        fn WinHttpOpen(
            agent: *const u16,
            access_type: u32,
            proxy: *const u16,
            proxy_bypass: *const u16,
            flags: u32,
        ) -> Hinter;
        fn WinHttpConnect(
            session: Hinter,
            server_name: *const u16,
            server_port: u16,
            reserved: u32,
        ) -> Hinter;
        fn WinHttpOpenRequest(
            connect: Hinter,
            verb: *const u16,
            object_name: *const u16,
            version: *const u16,
            referrer: *const u16,
            accept_types: *const *const u16,
            flags: u32,
        ) -> Hinter;
        fn WinHttpSetTimeouts(
            handle: Hinter,
            resolve_timeout: i32,
            connect_timeout: i32,
            send_timeout: i32,
            receive_timeout: i32,
        ) -> i32;
        fn WinHttpSendRequest(
            request: Hinter,
            headers: *const u16,
            headers_length: u32,
            optional: *mut c_void,
            optional_length: u32,
            total_length: u32,
            context: usize,
        ) -> i32;
        fn WinHttpReceiveResponse(request: Hinter, reserved: *mut c_void) -> i32;
        fn WinHttpQueryHeaders(
            request: Hinter,
            info_level: u32,
            name: *const u16,
            buffer: *mut c_void,
            buffer_length: *mut u32,
            index: *mut u32,
        ) -> i32;
        fn WinHttpQueryDataAvailable(request: Hinter, available: *mut u32) -> i32;
        fn WinHttpReadData(
            request: Hinter,
            buffer: *mut c_void,
            to_read: u32,
            read: *mut u32,
        ) -> i32;
        fn WinHttpCloseHandle(handle: Hinter) -> i32;
    }

    struct Handle(Hinter);

    impl Drop for Handle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe {
                    WinHttpCloseHandle(self.0);
                }
            }
        }
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn network_error() -> UpdateError {
        let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
        let message = if code != 0 {
            format!("无法连接更新服务器（错误 {code}），请检查网络或系统代理设置后重试")
        } else {
            "无法连接更新服务器，请检查网络或系统代理设置后重试".to_string()
        };
        UpdateError::new(UpdateErrorKind::Network, message)
    }

    fn parse_url(url: &str) -> Result<(String, u16, String), UpdateError> {
        let rest = url
            .strip_prefix("https://")
            .ok_or_else(|| UpdateError::new(UpdateErrorKind::Manifest, "更新地址必须使用 HTTPS"))?;
        if rest.is_empty() || rest.chars().any(char::is_whitespace) {
            return Err(UpdateError::new(UpdateErrorKind::Manifest, "更新地址无效"));
        }
        let (authority, path) = match rest.find('/') {
            Some(index) => (&rest[..index], &rest[index..]),
            None => (rest, "/"),
        };
        if authority.is_empty() || authority.contains('@') {
            return Err(UpdateError::new(UpdateErrorKind::Manifest, "更新地址无效"));
        }
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => {
                let port = port
                    .parse::<u16>()
                    .map_err(|_| UpdateError::new(UpdateErrorKind::Manifest, "更新地址端口无效"))?;
                (host, port)
            }
            None => (authority, INTERNET_DEFAULT_HTTPS_PORT),
        };
        if host.is_empty() || port == 0 {
            return Err(UpdateError::new(UpdateErrorKind::Manifest, "更新地址无效"));
        }
        Ok((host.to_string(), port, path.to_string()))
    }

    pub(super) fn with_response<T>(
        url: &str,
        cancel: &AtomicBool,
        action: impl FnOnce(Hinter) -> Result<T, UpdateError>,
    ) -> Result<T, UpdateError> {
        check_cancel(cancel)?;
        let (host, port, path) = parse_url(url)?;

        let agent = wide(&format!("RFM/{}", env!("CARGO_PKG_VERSION")));
        let mut session_handle = unsafe {
            WinHttpOpen(
                agent.as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                WINHTTP_NO_PROXY_NAME,
                WINHTTP_NO_PROXY_BYPASS,
                0,
            )
        };
        if session_handle.is_null() {
            // Fall back on older systems where the automatic proxy mode is
            // unavailable.
            session_handle = unsafe {
                WinHttpOpen(
                    agent.as_ptr(),
                    WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                    WINHTTP_NO_PROXY_NAME,
                    WINHTTP_NO_PROXY_BYPASS,
                    0,
                )
            };
        }
        let session = Handle(session_handle);
        if session.0.is_null() {
            return Err(network_error());
        }
        unsafe {
            WinHttpSetTimeouts(session.0, 5_000, 5_000, 5_000, 15_000);
        }

        let host_wide = wide(&host);
        let connect = Handle(unsafe { WinHttpConnect(session.0, host_wide.as_ptr(), port, 0) });
        if connect.0.is_null() {
            return Err(network_error());
        }

        let verb = wide("GET");
        let path_wide = wide(&path);
        let request = Handle(unsafe {
            WinHttpOpenRequest(
                connect.0,
                verb.as_ptr(),
                path_wide.as_ptr(),
                std::ptr::null(),
                WINHTTP_NO_REFERER,
                WINHTTP_DEFAULT_ACCEPT_TYPES,
                WINHTTP_FLAG_SECURE,
            )
        });
        if request.0.is_null() {
            return Err(network_error());
        }

        check_cancel(cancel)?;
        let sent = unsafe {
            WinHttpSendRequest(
                request.0,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                0,
                0,
            )
        };
        if sent == 0 {
            return Err(network_error());
        }
        let received = unsafe { WinHttpReceiveResponse(request.0, std::ptr::null_mut()) };
        if received == 0 {
            return Err(network_error());
        }

        let mut status: u32 = 0;
        let mut status_len = std::mem::size_of::<u32>() as u32;
        let queried = unsafe {
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                std::ptr::null(),
                (&mut status as *mut u32).cast::<c_void>(),
                &mut status_len,
                std::ptr::null_mut(),
            )
        };
        if queried == 0 || !(200..300).contains(&status) {
            return Err(if queried == 0 {
                network_error()
            } else {
                UpdateError::new(
                    UpdateErrorKind::Network,
                    if status == 404 {
                        "更新服务器上尚未发布更新清单（HTTP 404）".to_string()
                    } else {
                        format!("更新服务器返回错误（HTTP {status}）")
                    },
                )
            });
        }

        action(request.0)
    }

    pub(super) fn read_chunks(
        request: Hinter,
        cancel: &AtomicBool,
        on_chunk: &mut dyn FnMut(&[u8]) -> Result<(), UpdateError>,
    ) -> Result<(), UpdateError> {
        loop {
            check_cancel(cancel)?;
            let mut available: u32 = 0;
            if unsafe { WinHttpQueryDataAvailable(request, &mut available) } == 0 {
                return Err(network_error());
            }
            if available == 0 {
                return Ok(());
            }
            let mut buffer = vec![0u8; available.min(64 * 1024) as usize];
            let mut read: u32 = 0;
            if unsafe {
                WinHttpReadData(
                    request,
                    buffer.as_mut_ptr().cast::<c_void>(),
                    buffer.len() as u32,
                    &mut read,
                )
            } == 0
            {
                return Err(network_error());
            }
            if read == 0 {
                return Ok(());
            }
            buffer.truncate(read as usize);
            on_chunk(&buffer)?;
        }
    }
}

#[cfg(windows)]
use platform::{read_chunks, with_response};

#[cfg(not(windows))]
fn with_response<T>(
    _url: &str,
    _cancel: &AtomicBool,
    _action: impl FnOnce(()) -> Result<T, UpdateError>,
) -> Result<T, UpdateError> {
    Err(UpdateError::new(
        UpdateErrorKind::Unsupported,
        "当前平台不支持应用内更新",
    ))
}

#[cfg(not(windows))]
fn read_chunks(
    _request: (),
    _cancel: &AtomicBool,
    _on_chunk: &mut dyn FnMut(&[u8]) -> Result<(), UpdateError>,
) -> Result<(), UpdateError> {
    Err(UpdateError::new(
        UpdateErrorKind::Unsupported,
        "当前平台不支持应用内更新",
    ))
}
