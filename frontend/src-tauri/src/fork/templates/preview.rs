//! FORK: "Preview on a past meeting" in the template editor.
//!
//! The summariser can only work on a meeting that exists in the database, so
//! a preview runs on a hidden temporary meeting that carries the chosen
//! meeting's transcript. It is never listed, never written to the meetings
//! folder, and is removed when the preview is closed (and at launch).

use serde::Serialize;
use sqlx::SqlitePool;
use tauri::{AppHandle, Runtime};

use super::library;
use crate::database::repositories::setting::SettingsRepository;
use crate::fork::export::gather;
use crate::summary::templates::Template;

/// Ids of the hidden meetings previews run on.
pub const ID_PREFIX: &str = "fork-preview-";

pub fn is_preview(meeting_id: &str) -> bool {
    meeting_id.starts_with(ID_PREFIX)
}

#[derive(Debug, Clone, Serialize)]
pub struct Started {
    /// Pass to `api_get_summary` (as the meeting id) to follow progress, and
    /// to `fork_templates_preview_finish` when done.
    pub preview_id: String,
    pub process_id: String,
}

/// Removes every preview meeting and preview template.
pub async fn clear(pool: &SqlitePool) {
    let like = format!("{}%", ID_PREFIX);
    for table in ["summary_processes", "transcript_chunks"] {
        let _ = sqlx::query(&format!("DELETE FROM {} WHERE meeting_id LIKE ?", table))
            .bind(&like)
            .execute(pool)
            .await;
    }
    let _ = sqlx::query("DELETE FROM meetings WHERE id LIKE ?")
        .bind(&like)
        .execute(pool)
        .await;
    if let Some(dir) = library::custom_dir() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with(library::PREVIEW_PREFIX)
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// Starts summarising `meeting_id`'s transcript with `template` (which need
/// not be saved). Only one preview exists at a time.
pub async fn start<R: Runtime>(
    app: &AppHandle<R>,
    pool: &SqlitePool,
    meeting_id: &str,
    template: &Template,
) -> Result<Started, String> {
    template.validate()?;
    let (doc, _) = gather::load(pool, meeting_id)
        .await?
        .ok_or("That meeting no longer exists.")?;
    let text = crate::fork::autosummary::transcript_text(&doc);
    if text.is_empty() {
        return Err("That meeting has no transcript to summarise.".to_string());
    }
    let config = match SettingsRepository::get_model_config(pool).await {
        Ok(Some(config)) if !config.provider.is_empty() && !config.model.is_empty() => config,
        _ => return Err("Set up a summary model first (Settings → Summary).".to_string()),
    };

    clear(pool).await;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let preview_id = format!("{}{}", ID_PREFIX, token);
    let template_id = library::save_preview(&token, template)?;
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, folder_path) VALUES (?, ?, ?, ?, NULL)")
        .bind(&preview_id)
        .bind("Template preview")
        .bind(&now)
        .bind(&now)
        .execute(pool)
        .await
        .map_err(|e| format!("Could not start the preview: {}", e))?;

    let started = crate::summary::commands::start_summary(
        app.clone(),
        pool.clone(),
        text,
        config.provider,
        config.model,
        preview_id.clone(),
        String::new(),
        template_id,
        None,
        40000,
        1000,
    )
    .await;
    match started {
        Ok(response) => Ok(Started {
            preview_id,
            process_id: response.process_id,
        }),
        Err(e) => {
            clear(pool).await;
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fork::export::store::test_support::*;

    #[tokio::test]
    async fn clearing_removes_only_preview_meetings() {
        let pool = pool().await;
        insert_meeting(&pool, "m1", "Real", "2026-12-03T14:35:00+00:00", None).await;
        insert_meeting(
            &pool,
            "fork-preview-abc",
            "Template preview",
            "2026-12-03T14:35:00+00:00",
            None,
        )
        .await;
        insert_summary(&pool, "fork-preview-abc", "completed", Some("{}")).await;
        assert!(is_preview("fork-preview-abc") && !is_preview("m1"));

        clear(&pool).await;

        let ids: Vec<(String,)> = sqlx::query_as("SELECT id FROM meetings")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(ids, vec![("m1".to_string(),)]);
        let left: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM summary_processes")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left.0, 0);
    }
}
