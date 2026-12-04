//! FORK: Tauri commands for Settings -> Auto-record.

use serde::Serialize;
use tauri::{AppHandle, Runtime};

use super::service::{self, Report};
use super::settings::{self, AutoRecordSettings};

#[tauri::command]
pub fn fork_autorecord_get_settings<R: Runtime>(app: AppHandle<R>) -> AutoRecordSettings {
    settings::load(&app)
}

#[tauri::command]
pub fn fork_autorecord_set_settings<R: Runtime>(
    app: AppHandle<R>,
    settings: AutoRecordSettings,
) -> Result<AutoRecordSettings, String> {
    let cleaned = settings.clamped();
    settings::save(&app, &cleaned)?;
    Ok(cleaned)
}

#[tauri::command]
pub fn fork_autorecord_default_ignored_apps() -> Vec<String> {
    super::rules::default_ignored_apps()
}

#[tauri::command]
pub fn fork_autorecord_status() -> Report {
    service::report()
}

#[tauri::command]
pub fn fork_autorecord_cancel<R: Runtime>(app: AppHandle<R>) -> bool {
    service::cancel_start(&app)
}

#[tauri::command]
pub fn fork_autorecord_keep<R: Runtime>(app: AppHandle<R>) -> bool {
    service::keep_recording(&app)
}

/// An app using the microphone right now, for the "ignore this app" picker.
#[derive(Debug, Serialize)]
pub struct MicApp {
    pub bundle_id: String,
    pub name: Option<String>,
}

/// Apps using the microphone right now (helper processes folded into their app).
#[tauri::command]
pub async fn fork_autorecord_mic_apps() -> Vec<MicApp> {
    let snapshot = tokio::task::spawn_blocking(super::detector::snapshot)
        .await
        .unwrap_or_default();
    let mut apps: Vec<MicApp> = Vec::new();
    for user in snapshot.mic_users {
        let bundle_id = super::rules::app_key(&user.bundle_id).to_string();
        if !apps.iter().any(|app| app.bundle_id == bundle_id) {
            apps.push(MicApp {
                bundle_id,
                name: user.name,
            });
        }
    }
    apps
}

/// One row of the permissions checklist.
#[derive(Debug, Serialize)]
pub struct Permission {
    pub id: &'static str,
    pub name: &'static str,
    pub why: &'static str,
    /// granted | denied | unknown
    pub state: &'static str,
}

#[cfg(target_os = "macos")]
fn microphone_state() -> &'static str {
    use cidre::av;
    match av::CaptureDevice::authorization_status_for_media_type(av::MediaType::audio()) {
        Ok(av::AuthorizationStatus::Authorized) => "granted",
        Ok(av::AuthorizationStatus::Denied) | Ok(av::AuthorizationStatus::Restricted) => "denied",
        _ => "unknown",
    }
}

#[cfg(not(target_os = "macos"))]
fn microphone_state() -> &'static str {
    "unknown"
}

#[tauri::command]
pub async fn fork_autorecord_permissions() -> Vec<Permission> {
    let screen =
        tokio::task::spawn_blocking(crate::audio::permissions::check_screen_recording_permission)
            .await
            .unwrap_or(false);
    let automation = match service::report().chrome_automation {
        service::AutomationState::Granted => "granted",
        service::AutomationState::Denied => "denied",
        service::AutomationState::Unknown => "unknown",
    };
    vec![
        Permission {
            id: "microphone",
            name: "Microphone",
            why: "To record your side of the call.",
            state: microphone_state(),
        },
        Permission {
            id: "screen_audio",
            name: "Screen & System Audio Recording",
            why: "To record the other participants.",
            state: if screen { "granted" } else { "denied" },
        },
        Permission {
            id: "automation",
            name: "Automation (Google Chrome)",
            why: "Optional. Lets Notewright see whether a Chrome call is Google Meet, Zoom or Slack. macOS asks the first time Chrome uses the microphone while auto-record is on.",
            state: automation,
        },
        Permission {
            id: "notifications",
            name: "Notifications",
            why: "To tell you when a recording is about to start or stop. macOS does not let Notewright read this setting, so check it in System Settings.",
            state: "unknown",
        },
    ]
}

fn settings_pane(id: &str) -> Option<&'static str> {
    Some(match id {
        "microphone" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
        }
        "screen_audio" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
        }
        "automation" => {
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Automation"
        }
        "notifications" => "x-apple.systempreferences:com.apple.Notifications-Settings.extension",
        _ => return None,
    })
}

/// Opens the System Settings pane for one row of the checklist.
#[tauri::command]
pub fn fork_autorecord_open_permission(id: String) -> Result<(), String> {
    let pane = settings_pane(&id).ok_or_else(|| format!("Unknown permission: {}", id))?;
    open::that(pane).map_err(|e| format!("Could not open System Settings: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_checklist_row_has_a_settings_pane() {
        for id in ["microphone", "screen_audio", "automation", "notifications"] {
            assert!(settings_pane(id)
                .unwrap()
                .starts_with("x-apple.systempreferences:"));
        }
        assert_eq!(settings_pane("../etc"), None);
    }
}
