//! FORK (decision N5): lets the user restore a missing FFmpeg.
//!
//! Upstream silently downloaded and ran FFmpeg from a third-party site. Here
//! the download only happens when the user asks for it, comes from the same
//! address the build took its bundled copy from, and is only accepted if it is
//! byte-for-byte the FFmpeg this build shipped with (SHA-256 recorded at build
//! time). It is stored in the app's own data folder; nothing else is touched.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use sha2::{Digest, Sha256};

const EXPECTED_SHA256: &str = env!("FORK_FFMPEG_SHA256");
const DOWNLOAD_URL: &str = env!("FORK_FFMPEG_URL");
/// The bundled FFmpeg is about 50 MB; anything far beyond that is not it.
const MAX_BYTES: u64 = 300 * 1024 * 1024;

#[cfg(not(windows))]
const EXECUTABLE_NAME: &str = "ffmpeg";
#[cfg(windows)]
const EXECUTABLE_NAME: &str = "ffmpeg.exe";

static INSTALL_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Call once at startup with the app data folder.
pub fn init(app_data_dir: &Path) {
    let _ = INSTALL_DIR.set(app_data_dir.join("bin"));
}

fn target_path() -> Option<PathBuf> {
    INSTALL_DIR.get().map(|dir| dir.join(EXECUTABLE_NAME))
}

/// The restored FFmpeg, if the user has downloaded one.
pub fn installed_path() -> Option<PathBuf> {
    target_path().filter(|path| path.is_file())
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn verify(bytes: &[u8], expected: &str) -> Result<(), String> {
    let actual = sha256_hex(bytes);
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err("The downloaded file is not the FFmpeg this version of Notewright was built with, so it was discarded.".to_string())
    }
}

/// Pulls the FFmpeg program out of the downloaded archive. A download that is
/// not a zip archive is treated as the program itself.
fn extract(archive: &[u8]) -> Result<Vec<u8>, String> {
    let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(archive)) else {
        return Ok(archive.to_vec());
    };
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|e| format!("Could not read the download: {}", e))?;
        let is_ffmpeg = entry
            .enclosed_name()
            .and_then(|p| p.file_name().map(|n| n == EXECUTABLE_NAME))
            .unwrap_or(false);
        if entry.is_file() && is_ffmpeg {
            if entry.size() > MAX_BYTES {
                return Err("The downloaded file is unexpectedly large.".to_string());
            }
            let mut bytes = Vec::with_capacity(entry.size() as usize);
            entry
                .by_ref()
                .take(MAX_BYTES)
                .read_to_end(&mut bytes)
                .map_err(|e| format!("Could not unpack the download: {}", e))?;
            return Ok(bytes);
        }
    }
    Err("The download did not contain FFmpeg.".to_string())
}

/// Verifies an archive and installs the FFmpeg inside it at `dest`.
fn install_from_archive(archive: &[u8], expected_sha256: &str, dest: &Path) -> Result<(), String> {
    let program = extract(archive)?;
    verify(&program, expected_sha256)?;
    let dir = dest.parent().ok_or("Invalid install location")?;
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("Could not create {}: {}", dir.display(), e))?;
    let tmp = dir.join(format!(".{}.tmp", EXECUTABLE_NAME));
    let result = (|| {
        std::fs::write(&tmp, &program)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
        }
        std::fs::rename(&tmp, dest)
    })();
    result.map_err(|e: std::io::Error| {
        let _ = std::fs::remove_file(&tmp);
        format!("Could not save FFmpeg: {}", e)
    })
}

/// Downloads, verifies and installs FFmpeg. Only ever called from a user action.
pub async fn redownload() -> Result<PathBuf, String> {
    let dest = target_path().ok_or("The app data folder is not ready yet.")?;
    log::info!(
        "User asked to restore FFmpeg; downloading from {}",
        DOWNLOAD_URL
    );
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(600))
        .build()
        .map_err(|e| format!("Could not start the download: {}", e))?;
    let response = client
        .get(DOWNLOAD_URL)
        .send()
        .await
        .map_err(|e| format!("Could not download FFmpeg (are you online?): {}", e))?;
    if !response.status().is_success() {
        return Err(format!(
            "The download server answered {}.",
            response.status()
        ));
    }
    if response.content_length().unwrap_or(0) > MAX_BYTES {
        return Err("The download is unexpectedly large.".to_string());
    }
    let archive = response
        .bytes()
        .await
        .map_err(|e| format!("The download was interrupted: {}", e))?;
    if archive.len() as u64 > MAX_BYTES {
        return Err("The download is unexpectedly large.".to_string());
    }
    let install_to = dest.clone();
    tokio::task::spawn_blocking(move || {
        install_from_archive(&archive, EXPECTED_SHA256, &install_to)
    })
    .await
    .map_err(|e| e.to_string())??;
    log::info!("FFmpeg restored and verified at {}", dest.display());
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_with(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, bytes) in entries {
            writer
                .start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn installs_a_download_that_matches_the_expected_checksum() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("bin").join(EXECUTABLE_NAME);
        let program = b"pretend ffmpeg program";
        let nested = format!("some-folder/{}", EXECUTABLE_NAME);
        let archive = zip_with(&[("readme.txt", b"hello"), (nested.as_str(), program)]);

        install_from_archive(&archive, &sha256_hex(program), &dest).unwrap();

        assert_eq!(std::fs::read(&dest).unwrap(), program);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&dest).unwrap().permissions().mode() & 0o777,
                0o755
            );
        }
        let leftovers: Vec<_> = std::fs::read_dir(dest.parent().unwrap())
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(leftovers.len(), 1, "no temporary file left behind");
    }

    #[test]
    fn rejects_a_download_with_the_wrong_contents_and_installs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("bin").join(EXECUTABLE_NAME);
        let archive = zip_with(&[(EXECUTABLE_NAME, b"tampered program")]);

        let error =
            install_from_archive(&archive, &sha256_hex(b"the real one"), &dest).unwrap_err();

        assert!(error.contains("discarded"), "{}", error);
        assert!(!dest.exists());
        assert!(!dir.path().join("bin").exists());
    }

    #[test]
    fn rejects_an_archive_without_ffmpeg() {
        let dir = tempfile::tempdir().unwrap();
        let archive = zip_with(&[("something-else", b"x")]);
        let error =
            install_from_archive(&archive, "00", &dir.path().join(EXECUTABLE_NAME)).unwrap_err();
        assert!(error.contains("did not contain FFmpeg"), "{}", error);
    }

    #[test]
    fn build_recorded_a_checksum_and_an_https_address() {
        assert_eq!(EXPECTED_SHA256.len(), 64);
        assert!(EXPECTED_SHA256.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(DOWNLOAD_URL.starts_with("https://"));
    }

    /// Real download. Run with: cargo test --lib ffmpeg_repair -- --ignored
    #[tokio::test]
    #[ignore = "downloads about 25 MB from the network"]
    async fn real_download_verifies_and_runs() {
        let dir = tempfile::tempdir().unwrap();
        init(dir.path());
        let path = redownload().await.unwrap();
        assert_eq!(installed_path(), Some(path.clone()));
        let output = std::process::Command::new(&path)
            .arg("-version")
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(String::from_utf8_lossy(&output.stdout).starts_with("ffmpeg version"));
    }
}
