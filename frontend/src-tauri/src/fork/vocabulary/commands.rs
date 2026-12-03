//! FORK: Tauri commands for Settings -> Vocabulary.

use serde::Serialize;
use tauri::{AppHandle, Manager, Runtime};

use super::service::{self, ApplyReport};
use super::settings::{self, Vocabulary};
use crate::database::repositories::setting::SettingsRepository;
use crate::state::AppState;

#[derive(Debug, Serialize)]
pub struct VocabularyView {
    pub vocabulary: Vocabulary,
    /// The transcription engine in use (`parakeet`, `localWhisper`...).
    pub engine: String,
    /// Whether that engine can be given the terms before it transcribes.
    /// Only Whisper can; Parakeet has no such input.
    pub engine_uses_terms: bool,
}

#[tauri::command]
pub async fn fork_vocabulary_get<R: Runtime>(app: AppHandle<R>) -> Result<VocabularyView, String> {
    let engine = match app.try_state::<AppState>() {
        Some(state) => SettingsRepository::get_transcript_config(state.db_manager.pool())
            .await
            .ok()
            .flatten()
            .map(|config| config.provider)
            .unwrap_or_default(),
        None => String::new(),
    };
    Ok(VocabularyView {
        vocabulary: settings::load(&app),
        engine_uses_terms: engine.to_lowercase().contains("whisper"),
        engine,
    })
}

#[tauri::command]
pub fn fork_vocabulary_set<R: Runtime>(
    app: AppHandle<R>,
    vocabulary: Vocabulary,
) -> Result<Vocabulary, String> {
    settings::save(&app, &vocabulary)?;
    let saved = settings::load(&app);
    service::remember(saved.clone());
    Ok(saved)
}

/// Applies the correction pairs to every past meeting (database backed up first).
#[tauri::command]
pub async fn fork_vocabulary_apply_to_past<R: Runtime>(
    app: AppHandle<R>,
) -> Result<ApplyReport, String> {
    service::apply_to_past(&app).await
}
