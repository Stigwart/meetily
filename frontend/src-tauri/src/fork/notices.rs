//! FORK: problems the user must be told about that upstream only logged.

use tauri::{AppHandle, Emitter, Runtime};
use tauri_plugin_notification::NotificationExt;

/// Frontend event carrying `{ title, message }`, shown as an error toast.
pub const EVENT_NOTICE: &str = "fork-notice";

#[derive(Clone, serde::Serialize)]
struct Notice {
    title: &'static str,
    message: String,
}

/// The audio of a finished recording could not be saved. The transcript is
/// unaffected. Upstream wrote this to the log and carried on silently.
pub fn audio_not_saved<R: Runtime>(app: &AppHandle<R>, error: &str) {
    let title = "Recording audio was not saved";
    let message = format!("{} The transcript was kept.", audio_error_text(error));
    if let Err(e) = app
        .notification()
        .builder()
        .title(title)
        .body(&message)
        .show()
    {
        log::warn!("Could not show notification: {}", e);
    }
    let _ = app.emit(EVENT_NOTICE, Notice { title, message });
}

fn audio_error_text(error: &str) -> String {
    if error.contains("FFmpeg not found") {
        "The audio converter (FFmpeg) that ships with Meetnote is missing. Reinstall Meetnote to restore it.".to_string()
    } else {
        format!("{}.", error.trim_end_matches('.'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_ffmpeg_gets_a_plain_explanation_and_other_errors_pass_through() {
        assert!(
            audio_error_text("FFmpeg not found. Please install FFmpeg to save recordings.")
                .contains("Reinstall Meetnote")
        );
        assert_eq!(audio_error_text("Disk full."), "Disk full.");
        assert_eq!(audio_error_text("Disk full"), "Disk full.");
    }
}
