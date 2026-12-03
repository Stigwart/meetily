//! FORK: Tauri commands that exist only in the fork.

use super::legacy_import::ImportOutcome;

/// What happened to the one-time import on this launch, for the UI to show.
/// `None` when no import was attempted this launch.
#[tauri::command]
pub fn fork_import_outcome() -> Option<ImportOutcome> {
    match super::import_outcome() {
        Some(ImportOutcome::NotNeeded { .. }) | None => None,
        Some(outcome) => Some(outcome.clone()),
    }
}

/// Whether the audio converter (FFmpeg) the app needs for saving audio is present.
#[tauri::command]
pub fn fork_ffmpeg_available() -> bool {
    crate::audio::ffmpeg::find_ffmpeg_path().is_some()
}

/// User-started repair: download the exact FFmpeg this build shipped with.
#[tauri::command]
pub async fn fork_ffmpeg_redownload() -> Result<(), String> {
    super::ffmpeg_repair::redownload().await.map(|_| ())
}
