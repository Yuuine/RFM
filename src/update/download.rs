//! Installer download, size/SHA-256 verification and temporary file handling.

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};

use super::manifest::UpdateAsset;
use super::{Fetcher, UpdateError, UpdateErrorKind};

/// Default directory for downloaded updates under the user's temp folder.
pub fn updates_root_dir() -> PathBuf {
    std::env::temp_dir()
        .join(crate::config::app_dir_name())
        .join("updates")
}

/// A fully downloaded `.part` file whose size matches the manifest; hash
/// verification and the final rename happen in [`verify_and_finalize`].
#[derive(Debug)]
pub struct DownloadedInstaller {
    part_path: PathBuf,
    final_path: PathBuf,
    sha256: String,
}

impl DownloadedInstaller {
    /// Path of the `.part` file (used by tests).
    #[cfg(test)]
    pub fn part_path(&self) -> &Path {
        &self.part_path
    }
}

/// Streams `asset.url` to a `.part` file while hashing and reporting progress.
pub fn download_part(
    fetcher: &dyn Fetcher,
    asset: &UpdateAsset,
    version: &str,
    root: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<DownloadedInstaller, UpdateError> {
    if !version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return Err(UpdateError::new(
            UpdateErrorKind::Manifest,
            "更新版本号无效",
        ));
    }
    let dir = root.join(version);
    fs::create_dir_all(&dir).map_err(|error| {
        UpdateError::new(UpdateErrorKind::Io, format!("无法创建更新目录：{error}"))
    })?;
    let part_path = dir.join("RFM-Setup.exe.part");
    let final_path = dir.join("RFM-Setup.exe");
    let _ = fs::remove_file(&part_path);

    let file = File::create(&part_path).map_err(|error| {
        UpdateError::new(UpdateErrorKind::Io, format!("无法创建更新文件：{error}"))
    })?;
    let mut writer = BufWriter::new(file);
    let mut hasher = Sha256::new();
    let mut received: u64 = 0;
    let progress_cb = progress;

    let result = fetcher.download(&asset.url, asset.size, cancel, &mut |chunk| {
        if cancel.load(Ordering::Relaxed) {
            return Err(UpdateError::canceled());
        }
        let next = received.saturating_add(chunk.len() as u64);
        if next > asset.size {
            return Err(UpdateError::new(
                UpdateErrorKind::Verify,
                "安装包大小与更新清单不一致",
            ));
        }
        writer.write_all(chunk).map_err(|error| {
            UpdateError::new(UpdateErrorKind::Io, format!("无法写入更新文件：{error}"))
        })?;
        hasher.update(chunk);
        received = next;
        progress_cb(received, asset.size);
        Ok(())
    });

    if let Err(error) = result {
        drop(writer);
        let _ = fs::remove_file(&part_path);
        return Err(error);
    }
    if received != asset.size {
        drop(writer);
        let _ = fs::remove_file(&part_path);
        return Err(UpdateError::new(
            UpdateErrorKind::Verify,
            "安装包大小与更新清单不一致",
        ));
    }
    if let Err(error) = writer.flush() {
        drop(writer);
        let _ = fs::remove_file(&part_path);
        return Err(UpdateError::new(
            UpdateErrorKind::Io,
            format!("无法写入更新文件：{error}"),
        ));
    }
    drop(writer);
    let digest = hasher.finalize();
    let sha256 = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    Ok(DownloadedInstaller {
        part_path,
        final_path,
        sha256,
    })
}

/// Compares the streamed SHA-256 with the manifest and atomically renames
/// the verified `.part` file to `RFM-Setup.exe`.
pub fn verify_and_finalize(
    downloaded: DownloadedInstaller,
    asset: &UpdateAsset,
) -> Result<PathBuf, UpdateError> {
    if !downloaded
        .sha256
        .eq_ignore_ascii_case(asset.sha256.as_str())
    {
        let _ = fs::remove_file(&downloaded.part_path);
        return Err(UpdateError::new(
            UpdateErrorKind::Verify,
            "安装包校验失败，请重试或前往 Releases 手动下载",
        ));
    }
    let _ = fs::remove_file(&downloaded.final_path);
    fs::rename(&downloaded.part_path, &downloaded.final_path).map_err(|error| {
        let _ = fs::remove_file(&downloaded.part_path);
        UpdateError::new(UpdateErrorKind::Io, format!("无法保存更新安装包：{error}"))
    })?;
    Ok(downloaded.final_path)
}

/// Download + verify in one call (used by tests).
#[cfg(test)]
pub fn download_installer(
    fetcher: &dyn Fetcher,
    asset: &UpdateAsset,
    version: &str,
    root: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, UpdateError> {
    let downloaded = download_part(fetcher, asset, version, root, cancel, progress)?;
    verify_and_finalize(downloaded, asset)
}

/// Computes the SHA-256 hex digest of a file (used by tests/diagnostics).
#[cfg(test)]
pub fn sha256_file(path: &Path) -> Result<String, UpdateError> {
    let bytes = fs::read(path).map_err(|error| {
        UpdateError::new(UpdateErrorKind::Io, format!("无法读取更新文件：{error}"))
    })?;
    let digest = Sha256::digest(&bytes);
    Ok(digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>())
}
