//! FORK: Tauri commands for speaker labels.

use std::collections::HashMap;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use super::live::{self, Heard};
use super::settings::{self, SpeakerSettings};
use super::{store, EVENT_CHANGED};
use crate::state::AppState;

#[tauri::command]
pub fn fork_speakers_get_settings<R: Runtime>(app: AppHandle<R>) -> SpeakerSettings {
    settings::load(&app)
}

/// Takes effect from the next recording.
#[tauri::command]
pub fn fork_speakers_set_settings<R: Runtime>(
    app: AppHandle<R>,
    settings: SpeakerSettings,
) -> Result<SpeakerSettings, String> {
    settings::save(&app, &settings)?;
    let saved = settings::load(&app);
    live::remember(saved.clone());
    let _ = app.emit(EVENT_CHANGED, "");
    Ok(saved)
}

#[derive(Debug, Serialize)]
pub struct MeetingSpeakers {
    /// What to show for `mic` lines.
    pub my_name: String,
    /// Transcript line id -> `mic` | `system`.
    pub labels: HashMap<String, String>,
}

#[tauri::command]
pub async fn fork_speakers_for_meeting<R: Runtime>(
    app: AppHandle<R>,
    meeting_id: String,
) -> Result<MeetingSpeakers, String> {
    let state = app
        .try_state::<AppState>()
        .ok_or("The database is not ready yet.")?;
    Ok(MeetingSpeakers {
        my_name: live::current().my_name,
        labels: store::labels(state.db_manager.pool(), &meeting_id)
            .await
            .map_err(|e| e.to_string())?,
    })
}

/// A recording was saved: label its lines with what was heard live, remove
/// echo, and remember that its audio is a left/right recording.
pub async fn recording_saved<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    heard: Vec<Heard>,
    split: bool,
) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let pool = state.db_manager.pool();
    if split {
        if let Err(e) = store::mark_split(pool, meeting_id).await {
            log::error!(
                "Speaker labels: could not mark meeting {}: {}",
                meeting_id,
                e
            );
        }
    }
    if heard.is_empty() {
        return;
    }
    match store::label_from_heard(pool, meeting_id, &heard).await {
        Ok(n) => log::info!(
            "Speaker labels: labelled {} line(s) of meeting {}",
            n,
            meeting_id
        ),
        Err(e) => {
            log::error!(
                "Speaker labels: could not label meeting {}: {}",
                meeting_id,
                e
            );
            return;
        }
    }
    match store::remove_echoes(pool, meeting_id).await {
        Ok(0) => {}
        Ok(n) => log::info!(
            "Speaker labels: removed {} echoed line(s) from meeting {}",
            n,
            meeting_id
        ),
        Err(e) => log::error!(
            "Speaker labels: echo check failed for meeting {}: {}",
            meeting_id,
            e
        ),
    }
    let _ = app.emit(EVENT_CHANGED, meeting_id);
}
