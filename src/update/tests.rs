use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use sha2::{Digest, Sha256};

use super::download::{download_installer, download_part, sha256_file, verify_and_finalize};
use super::install::matches_install_location;
use super::manifest::{
    ASSET_MAX_BYTES, MANIFEST_SCHEMA, UpdateAsset, UpdateManifest, compare_versions, parse_version,
};
use super::{Fetcher, UpdateError, UpdateErrorKind};

static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let n = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("rfm-update-test-{}-{tag}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn valid_asset(bytes: &[u8], suffix: &str) -> UpdateAsset {
    UpdateAsset {
        url: format!("https://github.com/Yuuine/RFM/releases/latest/download/{suffix}"),
        size: bytes.len() as u64,
        sha256: sha256_hex(bytes),
    }
}

fn valid_manifest_json(installer: &UpdateAsset) -> String {
    serde_json::json!({
        "schema": MANIFEST_SCHEMA,
        "version": "0.2.0",
        "tag": "v0.2.0",
        "published_at": "2026-12-28T10:00:00Z",
        "notes": "更新内容",
        "assets": {
            "installer": {
                "url": installer.url,
                "size": installer.size,
                "sha256": installer.sha256.to_ascii_uppercase(),
            },
            "portable": {
                "url": "https://github.com/Yuuine/RFM/releases/latest/download/RFM.exe",
                "size": 10,
                "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            }
        }
    })
    .to_string()
}

struct FakeFetcher {
    payload: Vec<u8>,
    chunk_size: usize,
}

impl FakeFetcher {
    fn new(payload: &[u8], chunk_size: usize) -> Self {
        Self {
            payload: payload.to_vec(),
            chunk_size,
        }
    }
}

impl Fetcher for FakeFetcher {
    fn fetch_manifest(
        &self,
        _url: &str,
        _max_bytes: u64,
        _cancel: &AtomicBool,
    ) -> Result<Vec<u8>, UpdateError> {
        Ok(Vec::new())
    }

    fn download(
        &self,
        _url: &str,
        _max_bytes: u64,
        cancel: &AtomicBool,
        on_chunk: &mut dyn FnMut(&[u8]) -> Result<(), UpdateError>,
    ) -> Result<(), UpdateError> {
        for chunk in self.payload.chunks(self.chunk_size.max(1)) {
            if cancel.load(Ordering::Relaxed) {
                return Err(UpdateError::canceled());
            }
            on_chunk(chunk)?;
        }
        Ok(())
    }
}

#[test]
fn manifest_parses_and_normalizes_digest() {
    let bytes = b"installer-payload";
    let asset = valid_asset(bytes, "RFM-Setup.exe");
    let raw = valid_manifest_json(&asset);
    let manifest = UpdateManifest::parse(raw.as_bytes()).unwrap();
    assert_eq!(manifest.schema, 1);
    assert_eq!(manifest.version, "0.2.0");
    assert_eq!(manifest.tag, "v0.2.0");
    assert_eq!(manifest.notes, "更新内容");
    assert_eq!(manifest.assets.installer.sha256, sha256_hex(bytes));
    assert_eq!(manifest.assets.portable.size, 10);
}

#[test]
fn manifest_rejects_invalid_fields() {
    let bytes = b"installer";
    let asset = valid_asset(bytes, "RFM-Setup.exe");

    let mut doc: serde_json::Value = serde_json::from_str(&valid_manifest_json(&asset)).unwrap();
    doc["schema"] = serde_json::json!(2);
    assert!(UpdateManifest::parse(doc.to_string().as_bytes()).is_err());

    let mut doc: serde_json::Value = serde_json::from_str(&valid_manifest_json(&asset)).unwrap();
    doc["tag"] = serde_json::json!("v9.9.9");
    assert!(UpdateManifest::parse(doc.to_string().as_bytes()).is_err());

    let mut doc: serde_json::Value = serde_json::from_str(&valid_manifest_json(&asset)).unwrap();
    doc["version"] = serde_json::json!("0.2");
    assert!(UpdateManifest::parse(doc.to_string().as_bytes()).is_err());

    let mut bad_url = asset.clone();
    bad_url.url = "http://example.com/RFM-Setup.exe".to_string();
    assert!(UpdateManifest::parse(valid_manifest_json(&bad_url).as_bytes()).is_err());

    let mut bad_suffix = asset.clone();
    bad_suffix.url = "https://github.com/Yuuine/RFM/releases/latest/download/RFM.exe".to_string();
    assert!(UpdateManifest::parse(valid_manifest_json(&bad_suffix).as_bytes()).is_err());

    let mut bad_size = asset.clone();
    bad_size.size = 0;
    assert!(UpdateManifest::parse(valid_manifest_json(&bad_size).as_bytes()).is_err());

    let mut too_big = asset.clone();
    too_big.size = ASSET_MAX_BYTES + 1;
    assert!(UpdateManifest::parse(valid_manifest_json(&too_big).as_bytes()).is_err());

    let mut bad_hash = asset.clone();
    bad_hash.sha256 = "xyz".to_string();
    assert!(UpdateManifest::parse(valid_manifest_json(&bad_hash).as_bytes()).is_err());

    assert!(UpdateManifest::parse(b"{not json").is_err());
}

#[test]
fn version_comparison_is_numeric_three_part() {
    assert_eq!(parse_version("0.1.2").unwrap(), (0, 1, 2));
    assert_eq!(
        compare_versions("0.1.10", "0.1.2").unwrap(),
        std::cmp::Ordering::Greater
    );
    assert_eq!(
        compare_versions("0.2.0", "0.1.99").unwrap(),
        std::cmp::Ordering::Greater
    );
    assert_eq!(
        compare_versions("1.0.0", "1.0.0").unwrap(),
        std::cmp::Ordering::Equal
    );
    assert!(parse_version("1.0").is_err());
    assert!(parse_version("1.0.0.1").is_err());
    assert!(parse_version("1.x.0").is_err());

    let bytes = b"installer";
    let asset = valid_asset(bytes, "RFM-Setup.exe");
    let manifest = UpdateManifest::parse(valid_manifest_json(&asset).as_bytes()).unwrap();
    assert!(manifest.is_newer_than("0.1.1").unwrap());
    assert!(!manifest.is_newer_than("0.2.0").unwrap());
    assert!(!manifest.is_newer_than("0.2.1").unwrap());
}

#[test]
fn download_verifies_and_moves_installer_into_place() {
    let tmp = TempDir::new("download-ok");
    let payload = b"simulated-installer-bytes";
    let asset = valid_asset(payload, "RFM-Setup.exe");
    let fetcher = FakeFetcher::new(payload, 5);
    let cancel = AtomicBool::new(false);
    let mut last_progress = 0;
    let path = download_installer(
        &fetcher,
        &asset,
        "0.2.0",
        &tmp.0,
        &cancel,
        &mut |received, _total| last_progress = received,
    )
    .unwrap();
    assert_eq!(path, tmp.0.join("0.2.0").join("RFM-Setup.exe"));
    assert_eq!(fs::read(&path).unwrap(), payload);
    assert_eq!(last_progress, payload.len() as u64);
    assert!(!tmp.0.join("0.2.0").join("RFM-Setup.exe.part").exists());
    assert_eq!(sha256_file(&path).unwrap(), sha256_hex(payload));
}

#[test]
fn download_rejects_hash_mismatch_and_cleans_partial_file() {
    let tmp = TempDir::new("hash-mismatch");
    let payload = b"simulated-installer-bytes";
    let mut asset = valid_asset(payload, "RFM-Setup.exe");
    asset.sha256 = "0".repeat(64);
    let fetcher = FakeFetcher::new(payload, 8);
    let cancel = AtomicBool::new(false);
    let error =
        download_installer(&fetcher, &asset, "0.2.0", &tmp.0, &cancel, &mut |_, _| {}).unwrap_err();
    assert_eq!(error.kind, UpdateErrorKind::Verify);
    assert!(!tmp.0.join("0.2.0").join("RFM-Setup.exe").exists());
    assert!(!tmp.0.join("0.2.0").join("RFM-Setup.exe.part").exists());
}

#[test]
fn download_rejects_size_mismatch() {
    let tmp = TempDir::new("size-mismatch");
    let payload = b"short";
    let asset = valid_asset(payload, "RFM-Setup.exe");
    let fetcher = FakeFetcher::new(payload, 2);
    let cancel = AtomicBool::new(false);
    let mut asset_short = asset.clone();
    asset_short.size += 10;
    let error = download_installer(
        &fetcher,
        &asset_short,
        "0.2.0",
        &tmp.0,
        &cancel,
        &mut |_, _| {},
    )
    .unwrap_err();
    assert_eq!(error.kind, UpdateErrorKind::Verify);
    assert!(!tmp.0.join("0.2.0").join("RFM-Setup.exe.part").exists());

    let mut asset_long = asset;
    asset_long.size = 2;
    let error = download_part(
        &fetcher,
        &asset_long,
        "0.2.1",
        &tmp.0,
        &cancel,
        &mut |_, _| {},
    )
    .unwrap_err();
    assert_eq!(error.kind, UpdateErrorKind::Verify);
    assert!(!tmp.0.join("0.2.1").join("RFM-Setup.exe.part").exists());
}

#[test]
fn download_cancel_cleans_partial_file() {
    let tmp = TempDir::new("cancel");
    let payload = b"installer";
    let asset = valid_asset(payload, "RFM-Setup.exe");
    let fetcher = FakeFetcher::new(payload, 4);
    let cancel = AtomicBool::new(true);
    let error =
        download_installer(&fetcher, &asset, "0.2.0", &tmp.0, &cancel, &mut |_, _| {}).unwrap_err();
    assert_eq!(error.kind, UpdateErrorKind::Canceled);
    assert!(!tmp.0.join("0.2.0").join("RFM-Setup.exe.part").exists());
}

#[test]
fn download_rejects_path_like_version() {
    let tmp = TempDir::new("bad-version");
    let payload = b"installer";
    let asset = valid_asset(payload, "RFM-Setup.exe");
    let fetcher = FakeFetcher::new(payload, 4);
    let cancel = AtomicBool::new(false);
    let error = download_installer(
        &fetcher,
        &asset,
        "../escape",
        &tmp.0,
        &cancel,
        &mut |_, _| {},
    )
    .unwrap_err();
    assert_eq!(error.kind, UpdateErrorKind::Manifest);
}

#[test]
fn verify_accepts_downloaded_part() {
    let tmp = TempDir::new("verify-direct");
    let payload = b"abc";
    let asset = valid_asset(payload, "RFM-Setup.exe");
    let fetcher = FakeFetcher::new(payload, 1);
    let cancel = AtomicBool::new(false);
    let downloaded =
        download_part(&fetcher, &asset, "0.2.0", &tmp.0, &cancel, &mut |_, _| {}).unwrap();
    assert!(downloaded.part_path().exists());
    let path = verify_and_finalize(downloaded, &asset).unwrap();
    assert!(path.exists());
    assert_eq!(path.file_name().unwrap(), "RFM-Setup.exe");
}

#[test]
fn install_locations_match_by_canonical_path() {
    let tmp = TempDir::new("install-location");
    let current = tmp.0.join("install-dir");
    let other = tmp.0.join("other-dir");
    fs::create_dir_all(&current).unwrap();
    fs::create_dir_all(&other).unwrap();
    assert!(matches_install_location(
        std::slice::from_ref(&current),
        Path::new(&format!("{}\\", current.display()))
    ));
    assert!(!matches_install_location(&[other], &current));
}

#[test]
fn demo_manifest_is_valid_and_newer_than_current() {
    let manifest = super::manifest::demo_manifest();
    assert!(manifest.is_newer_than(env!("CARGO_PKG_VERSION")).unwrap());
    assert_eq!(manifest.tag, format!("v{}", manifest.version));
    assert!(!manifest.notes.is_empty());
}

#[test]
fn update_state_tracks_busy_and_manifest() {
    use super::{UpdateManifest, UpdateState};
    let bytes = b"installer";
    let asset = valid_asset(bytes, "RFM-Setup.exe");
    let manifest = UpdateManifest::parse(valid_manifest_json(&asset).as_bytes()).unwrap();
    assert!(UpdateState::Idle.manifest().is_none());
    assert!(!UpdateState::Idle.is_busy());
    assert!(UpdateState::Checking.is_busy());
    assert!(
        UpdateState::Available(manifest.clone())
            .manifest()
            .is_some()
    );
    assert!(
        UpdateState::Downloading {
            manifest: manifest.clone(),
            received: 1,
            total: 2,
        }
        .is_busy()
    );
    assert!(UpdateState::Verifying(manifest.clone()).is_busy());
    assert!(
        UpdateState::Error {
            message: "x".to_string(),
            manifest: Some(manifest),
        }
        .manifest()
        .is_some()
    );
}
