use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use pasting_domain::{DomainError, DomainResult};
use pasting_protocol::{PlatformArtifact, ReleaseManifest};
use reqwest::blocking::Client;
use semver::Version;
use sha2::{Digest, Sha256};

/// Default GitHub Releases update manifest endpoint checked automatically when Pasting opens.
pub const DEFAULT_UPDATE_MANIFEST_URL: &str =
    "https://github.com/VerstandTech/pasting/releases/latest/download/latest.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub notes: String,
    pub artifact: PlatformArtifact,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate(String),
    Available(UpdateInfo),
    Downloading(String),
    Restarting(String),
    Dismissed,
    Failed(String),
}

/// Returns `true` when `candidate` is strictly newer than `current` using Semantic Versioning.
pub fn is_newer_version(current: &str, candidate: &str) -> DomainResult<bool> {
    let cur = parse_semver(current)?;
    let next = parse_semver(candidate)?;
    Ok(next > cur)
}

fn parse_semver(raw: &str) -> DomainResult<Version> {
    let clean = raw.trim().strip_prefix('v').unwrap_or(raw.trim());
    Version::parse(clean)
        .map_err(|err| DomainError::Validation(format!("invalid semver '{raw}': {err}")))
}

/// Strictly verifies the SHA-256 checksum of downloaded update bytes (fail-closed).
pub fn verify_sha256(bytes: &[u8], expected_hex: &str) -> DomainResult<()> {
    let expected = expected_hex.trim().to_ascii_lowercase();
    if expected.len() != 64 || !expected.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(DomainError::Validation(
            "expected SHA-256 digest must be 64 hex characters".into(),
        ));
    }
    let actual = hex::encode(Sha256::digest(bytes));
    if actual != expected {
        return Err(DomainError::Crypto(format!(
            "update SHA-256 mismatch: expected {expected}, got {actual}"
        )));
    }
    Ok(())
}

/// Fetches `latest.json` and returns `Some(UpdateInfo)` when a newer release exists for `platform_key`.
pub fn check_for_update(
    manifest_url: &str,
    current_version: &str,
    platform_key: &str,
) -> DomainResult<Option<UpdateInfo>> {
    let client = Client::builder()
        .timeout(Duration::from_secs(8))
        .user_agent(format!("Pasting/{current_version}"))
        .build()
        .map_err(|err| DomainError::Sync(format!("init updater http client: {err}")))?;

    let resp = client
        .get(manifest_url)
        .send()
        .map_err(|err| DomainError::Sync(format!("fetch update manifest: {err}")))?;

    if !resp.status().is_success() {
        return Err(DomainError::Sync(format!(
            "update manifest returned HTTP {}",
            resp.status()
        )));
    }

    let manifest: ReleaseManifest = resp
        .json()
        .map_err(|err| DomainError::Sync(format!("decode release manifest: {err}")))?;

    if !is_newer_version(current_version, &manifest.version)? {
        return Ok(None);
    }

    let Some(artifact) = manifest.artifacts.get(platform_key).cloned() else {
        return Ok(None);
    };

    Ok(Some(UpdateInfo {
        version: manifest.version,
        notes: manifest.notes,
        artifact,
    }))
}

/// Downloads the release artifact, verifies its SHA-256 digest strictly, and writes it to `dest_dir`.
pub fn download_and_verify_artifact(
    artifact: &PlatformArtifact,
    dest_dir: &Path,
) -> DomainResult<PathBuf> {
    fs::create_dir_all(dest_dir)
        .map_err(|err| DomainError::Storage(format!("create update staging dir: {err}")))?;

    let client = Client::builder()
        .timeout(Duration::from_secs(120))
        .user_agent("Pasting-Updater")
        .build()
        .map_err(|err| DomainError::Sync(format!("init download client: {err}")))?;

    let resp = client
        .get(&artifact.url)
        .send()
        .map_err(|err| DomainError::Sync(format!("download update artifact: {err}")))?;

    if !resp.status().is_success() {
        return Err(DomainError::Sync(format!(
            "artifact download failed with HTTP {}",
            resp.status()
        )));
    }

    let bytes = resp
        .bytes()
        .map_err(|err| DomainError::Sync(format!("read update artifact bytes: {err}")))?;

    // Fail-closed integrity verification before touching disk or executing anything
    verify_sha256(&bytes, &artifact.sha256)?;

    let filename = artifact
        .url
        .rsplit('/')
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("pasting-update.bin");
    let target = dest_dir.join(filename);

    fs::write(&target, &bytes)
        .map_err(|err| DomainError::Storage(format!("write verified update artifact: {err}")))?;

    Ok(target)
}

/// Applies a verified downloaded update artifact and schedules a clean app relaunch.
///
/// - **macOS `.app` bundle:** extracts `.tar.gz`, atomically replaces `Pasting.app`, relaunches via `open -n`.
/// - **Linux `.AppImage` / binary:** replaces current executable in place and relaunches.
/// - **Windows installer:** runs the verified NSIS setup silently (`/S`).
pub fn apply_verified_update(verified_artifact: &Path) -> DomainResult<()> {
    let current_exe = std::env::current_exe()
        .map_err(|err| DomainError::Platform(format!("resolve current executable: {err}")))?;

    #[cfg(target_os = "macos")]
    {
        apply_macos_bundle_update(verified_artifact, &current_exe)
    }

    #[cfg(target_os = "linux")]
    {
        apply_linux_update(verified_artifact, &current_exe)
    }

    #[cfg(target_os = "windows")]
    {
        apply_windows_update(verified_artifact, &current_exe)
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = (verified_artifact, current_exe);
        Err(DomainError::Platform(
            "auto-update is unsupported on this OS".into(),
        ))
    }
}

#[cfg(target_os = "macos")]
fn apply_macos_bundle_update(verified_archive: &Path, current_exe: &Path) -> DomainResult<()> {
    // Expected bundle path: /Applications/Pasting.app/Contents/MacOS/pasting-desktop
    let app_bundle = current_exe
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .filter(|p| p.extension().is_some_and(|ext| ext == "app"));

    let Some(app_bundle) = app_bundle else {
        return Err(DomainError::Platform(format!(
            "running outside Pasting.app bundle; verified update saved at {}",
            verified_archive.display()
        )));
    };

    let stage_dir = verified_archive
        .parent()
        .unwrap_or_else(|| Path::new("/tmp"))
        .join("extracted");
    let _ = fs::remove_dir_all(&stage_dir);
    fs::create_dir_all(&stage_dir)
        .map_err(|err| DomainError::Platform(format!("create extract dir: {err}")))?;

    let status = std::process::Command::new("tar")
        .args(["-xzf"])
        .arg(verified_archive)
        .arg("-C")
        .arg(&stage_dir)
        .status()
        .map_err(|err| DomainError::Platform(format!("extract macOS update tar.gz: {err}")))?;

    if !status.success() {
        return Err(DomainError::Platform(
            "failed to extract macOS update archive".into(),
        ));
    }

    let new_app = stage_dir.join("Pasting.app");
    if !new_app.exists() {
        return Err(DomainError::Platform(
            "update archive did not contain Pasting.app".into(),
        ));
    }

    // Detached swapper waits for current process to exit, swaps bundle, and relaunches
    let script = r#"sleep 0.6 && rm -rf "$1" && mv "$2" "$1" && open -n "$1""#;
    std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(script)
        .arg("pasting-updater")
        .arg(app_bundle)
        .arg(&new_app)
        .spawn()
        .map_err(|err| DomainError::Platform(format!("spawn macOS relaunch helper: {err}")))?;

    Ok(())
}

#[cfg(target_os = "linux")]
fn apply_linux_update(verified_artifact: &Path, current_exe: &Path) -> DomainResult<()> {
    use std::os::unix::fs::PermissionsExt;

    let target = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .unwrap_or_else(|| current_exe.to_path_buf());

    let mut perms = fs::metadata(verified_artifact)
        .map_err(|err| DomainError::Platform(format!("stat update artifact: {err}")))?
        .permissions();
    perms.set_mode(0o755);
    fs::set_permissions(verified_artifact, perms)
        .map_err(|err| DomainError::Platform(format!("chmod update artifact: {err}")))?;

    let backup = target.with_extension("old");
    let _ = fs::remove_file(&backup);
    fs::rename(&target, &backup)
        .map_err(|err| DomainError::Platform(format!("backup current binary: {err}")))?;
    if let Err(err) = fs::copy(verified_artifact, &target) {
        let _ = fs::rename(&backup, &target);
        return Err(DomainError::Platform(format!(
            "replace binary with update: {err}"
        )));
    }
    let _ = fs::remove_file(&backup);

    std::process::Command::new(&target)
        .spawn()
        .map_err(|err| DomainError::Platform(format!("relaunch updated binary: {err}")))?;
    Ok(())
}

#[cfg(target_os = "windows")]
fn apply_windows_update(verified_artifact: &Path, _current_exe: &Path) -> DomainResult<()> {
    std::process::Command::new(verified_artifact)
        .arg("/S")
        .spawn()
        .map_err(|err| DomainError::Platform(format!("launch Windows NSIS updater: {err}")))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semantic_versions_with_and_without_v_prefix() {
        assert!(is_newer_version("0.1.0", "0.2.0").unwrap());
        assert!(is_newer_version("v0.1.0", "v0.1.1").unwrap());
        assert!(!is_newer_version("0.2.0", "0.2.0").unwrap());
        assert!(!is_newer_version("0.3.0", "0.2.9").unwrap());
        assert!(is_newer_version("0.2.0-beta.1", "0.2.0").unwrap());
        assert!(is_newer_version("not-semver", "0.2.0").is_err());
    }

    #[test]
    fn verifies_sha256_and_fails_closed_on_tampering() {
        let payload = b"verified-pasting-release-archive";
        let digest = hex::encode(Sha256::digest(payload));

        assert!(verify_sha256(payload, &digest).is_ok());
        assert!(verify_sha256(payload, &digest.to_ascii_uppercase()).is_ok());
        assert!(verify_sha256(b"tampered-bytes", &digest).is_err());
        assert!(verify_sha256(payload, "short-hash").is_err());
    }
}
