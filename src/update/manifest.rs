//! Update manifest (`latest.json`) schema, validation and version comparison.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use super::{UpdateError, UpdateErrorKind};

/// Fixed manifest URL served from the latest published GitHub Release.
pub const MANIFEST_URL: &str = "https://github.com/Yuuine/RFM/releases/latest/download/latest.json";
/// Releases page opened for portable executables.
pub const RELEASES_PAGE_URL: &str = "https://github.com/Yuuine/RFM/releases/latest";
/// Manifest schema version understood by this build.
pub const MANIFEST_SCHEMA: u32 = 1;
/// Maximum accepted manifest response size (bytes).
pub const MANIFEST_MAX_BYTES: u64 = 256 * 1024;
/// Maximum accepted installer/portable asset size (bytes).
pub const ASSET_MAX_BYTES: u64 = 200 * 1024 * 1024;

const ASSET_URL_PREFIX: &str = "https://github.com/Yuuine/RFM/releases/";
const NOTES_MAX_CHARS: usize = 32 * 1024;

/// Parsed, validated update manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    /// Manifest schema version (must be [`MANIFEST_SCHEMA`]).
    pub schema: u32,
    /// Semantic version (`X.Y.Z`) of the published build.
    pub version: String,
    /// Git tag, expected to be `v{version}`.
    pub tag: String,
    /// Publish time (informational).
    #[serde(default)]
    pub published_at: String,
    /// Release notes / changelog excerpt shown in the settings page.
    #[serde(default)]
    pub notes: String,
    /// Downloadable release assets.
    pub assets: UpdateAssets,
}

/// Asset entries for the two distribution formats.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateAssets {
    /// Inno Setup installer (`RFM-Setup.exe`).
    pub installer: UpdateAsset,
    /// Portable executable (`RFM.exe`).
    pub portable: UpdateAsset,
}

/// One downloadable asset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateAsset {
    /// HTTPS URL on the RFM GitHub Releases host.
    pub url: String,
    /// Exact expected byte size.
    pub size: u64,
    /// Expected SHA-256 digest (64 hexadecimal characters).
    pub sha256: String,
}

impl UpdateManifest {
    /// Parses and validates a manifest from raw JSON bytes.
    pub fn parse(bytes: &[u8]) -> Result<Self, UpdateError> {
        let mut manifest: Self = serde_json::from_slice(bytes).map_err(|_| {
            UpdateError::new(UpdateErrorKind::Manifest, "更新清单格式无效，请稍后重试")
        })?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Validates every field and normalises the SHA-256 digests to lowercase.
    pub fn validate(&mut self) -> Result<(), UpdateError> {
        if self.schema != MANIFEST_SCHEMA {
            return Err(UpdateError::new(
                UpdateErrorKind::Manifest,
                "当前版本不支持此更新清单格式",
            ));
        }
        parse_version(&self.version)
            .map_err(|_| UpdateError::new(UpdateErrorKind::Manifest, "更新清单中的版本号无效"))?;
        if self.tag != format!("v{}", self.version) {
            return Err(UpdateError::new(
                UpdateErrorKind::Manifest,
                "更新清单中的 tag 与版本不一致",
            ));
        }
        if self.notes.chars().count() > NOTES_MAX_CHARS {
            return Err(UpdateError::new(
                UpdateErrorKind::Manifest,
                "更新说明内容过长",
            ));
        }
        validate_asset(&mut self.assets.installer, "RFM-Setup.exe")?;
        validate_asset(&mut self.assets.portable, "RFM.exe")?;
        Ok(())
    }

    /// Whether this manifest version is newer than `current`.
    pub fn is_newer_than(&self, current: &str) -> Result<bool, UpdateError> {
        parse_version(current)
            .map_err(|_| UpdateError::new(UpdateErrorKind::Manifest, "当前应用版本号无法解析"))?;
        Ok(compare_versions(&self.version, current)? == Ordering::Greater)
    }
}

fn validate_asset(asset: &mut UpdateAsset, expected_suffix: &str) -> Result<(), UpdateError> {
    if !asset.url.starts_with(ASSET_URL_PREFIX)
        || !asset.url.ends_with(expected_suffix)
        || asset.url.chars().any(char::is_whitespace)
    {
        return Err(UpdateError::new(
            UpdateErrorKind::Manifest,
            "更新清单中的下载地址无效",
        ));
    }
    if asset.size == 0 || asset.size > ASSET_MAX_BYTES {
        return Err(UpdateError::new(
            UpdateErrorKind::Manifest,
            "更新清单中的安装包大小无效",
        ));
    }
    if asset.sha256.len() != 64 || !asset.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(UpdateError::new(
            UpdateErrorKind::Manifest,
            "更新清单中的 SHA-256 校验值无效",
        ));
    }
    asset.sha256 = asset.sha256.to_ascii_lowercase();
    Ok(())
}

/// Parses a three-part numeric version (`MAJOR.MINOR.PATCH`).
pub fn parse_version(value: &str) -> Result<(u64, u64, u64), UpdateError> {
    let mut parts = value.split('.');
    let major = parse_part(parts.next())?;
    let minor = parse_part(parts.next())?;
    let patch = parse_part(parts.next())?;
    if parts.next().is_some() {
        return Err(UpdateError::new(
            UpdateErrorKind::Manifest,
            "版本号格式无效",
        ));
    }
    Ok((major, minor, patch))
}

fn parse_part(part: Option<&str>) -> Result<u64, UpdateError> {
    let part = part.ok_or_else(|| UpdateError::new(UpdateErrorKind::Manifest, "版本号格式无效"))?;
    if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
        return Err(UpdateError::new(
            UpdateErrorKind::Manifest,
            "版本号格式无效",
        ));
    }
    part.parse::<u64>()
        .map_err(|_| UpdateError::new(UpdateErrorKind::Manifest, "版本号格式无效"))
}

/// Compares two three-part numeric versions.
pub fn compare_versions(a: &str, b: &str) -> Result<Ordering, UpdateError> {
    Ok(parse_version(a)?.cmp(&parse_version(b)?))
}

/// Demo manifest used by the `update-available` automation scenario.
pub(crate) fn demo_manifest() -> UpdateManifest {
    UpdateManifest {
        schema: MANIFEST_SCHEMA,
        version: "99.0.0".to_string(),
        tag: "v99.0.0".to_string(),
        published_at: "2026-12-28T10:00:00Z".to_string(),
        notes:
            "新增应用内更新检查与安装。\n修复文件列表排序与隐藏文件显示。\n提升连接与传输稳定性。"
                .to_string(),
        assets: UpdateAssets {
            installer: UpdateAsset {
                url: "https://github.com/Yuuine/RFM/releases/latest/download/RFM-Setup.exe"
                    .to_string(),
                size: 8_937_000,
                sha256: "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
                    .to_string(),
            },
            portable: UpdateAsset {
                url: "https://github.com/Yuuine/RFM/releases/latest/download/RFM.exe".to_string(),
                size: 29_216_000,
                sha256: "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
                    .to_string(),
            },
        },
    }
}
