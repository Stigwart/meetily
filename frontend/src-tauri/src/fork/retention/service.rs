//! FORK: finding old audio, moving it to the Trash, and the daily schedule.

use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, SecondsFormat, Utc};
use serde::Serialize;
use sqlx::SqlitePool;
use tauri::{AppHandle, Manager, Runtime};

use super::settings::{self, LastRun};
use crate::fork::export::{gather, hooks, service as export_service, writer};
use crate::fork::templates::preview;
use crate::state::AppState;

const FIRST_RUN_AFTER: Duration = Duration::from_secs(90);
const RUN_EVERY: Duration = Duration::from_secs(24 * 60 * 60);

/// A meeting that still has (or may have) its audio.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub meeting_id: String,
    pub started: DateTime<Utc>,
    /// The folder the audio is in (`.../raw`).
    pub folder: PathBuf,
}

/// The rule: a meeting is due once `days` whole days have passed since it started.
pub fn is_due(started: DateTime<Utc>, now: DateTime<Utc>, days: u32) -> bool {
    now.signed_duration_since(started) >= chrono::Duration::days(days as i64)
}

pub fn due(candidates: Vec<Candidate>, now: DateTime<Utc>, days: u32) -> Vec<Candidate> {
    candidates
        .into_iter()
        .filter(|c| is_due(c.started, now, days))
        .collect()
}

/// Every meeting whose audio has not been removed by the clean-up yet.
pub async fn candidates(pool: &SqlitePool) -> Result<Vec<Candidate>, String> {
    let rows: Vec<(String, String, Option<String>, Option<String>)> = sqlx::query_as(
        "SELECT m.id, m.created_at, m.folder_path, meta.started_at
         FROM meetings m LEFT JOIN fork_meeting_meta meta ON meta.meeting_id = m.id
         WHERE m.folder_path IS NOT NULL AND m.folder_path != ''
           AND meta.audio_removed_at IS NULL",
    )
    .fetch_all(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .filter(|(id, ..)| !preview::is_preview(id))
        .filter_map(|(meeting_id, created_at, folder, started_at)| {
            let started = started_at
                .as_deref()
                .and_then(gather::parse_db_time)
                .or_else(|| gather::parse_db_time(&created_at))?;
            Some(Candidate {
                meeting_id,
                started,
                folder: PathBuf::from(folder?),
            })
        })
        .collect())
}

/// What the clean-up would remove right now.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Preview {
    pub recordings: usize,
    pub bytes: u64,
}

struct Found {
    candidate: Candidate,
    audio: PathBuf,
    bytes: u64,
}

/// The due meetings whose audio file is really there (and reachable) now.
fn with_audio(due: Vec<Candidate>) -> Vec<Found> {
    due.into_iter()
        .filter_map(|candidate| {
            let audio = writer::find_audio(&candidate.folder)?;
            let bytes = std::fs::metadata(&audio).map(|m| m.len()).unwrap_or(0);
            Some(Found {
                candidate,
                audio,
                bytes,
            })
        })
        .collect()
}

pub async fn preview(pool: &SqlitePool, days: u32, now: DateTime<Utc>) -> Result<Preview, String> {
    let due = due(candidates(pool).await?, now, days);
    let found = tokio::task::spawn_blocking(move || with_audio(due))
        .await
        .map_err(|e| e.to_string())?;
    Ok(Preview {
        recordings: found.len(),
        bytes: found.iter().map(|f| f.bytes).sum(),
    })
}

async fn mark_removed(pool: &SqlitePool, meeting_id: &str, days: u32) -> Result<(), sqlx::Error> {
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    sqlx::query(
        "INSERT INTO fork_meeting_meta (meeting_id, audio_removed_at, audio_removed_days, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(meeting_id) DO UPDATE SET
            audio_removed_at = excluded.audio_removed_at,
            audio_removed_days = excluded.audio_removed_days,
            updated_at = excluded.updated_at",
    )
    .bind(meeting_id)
    .bind(&now)
    .bind(days as i64)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await
    .map(|_| ())
}

/// Removes the audio of every due meeting using `remove` (the Trash in the
/// app, a plain delete in tests) and records it. Returns the ids and bytes.
pub async fn clean<F>(
    pool: &SqlitePool,
    days: u32,
    now: DateTime<Utc>,
    remove: F,
) -> Result<Vec<(String, u64)>, String>
where
    F: Fn(&Path) -> Result<(), String> + Send + Sync + 'static,
{
    let due = due(candidates(pool).await?, now, days);
    let removed = tokio::task::spawn_blocking(move || {
        with_audio(due)
            .into_iter()
            .filter_map(|found| match remove(&found.audio) {
                Ok(()) => Some((found.candidate.meeting_id, found.bytes)),
                Err(e) => {
                    log::error!(
                        "Audio clean-up: could not remove the audio of meeting {}: {}",
                        found.candidate.meeting_id,
                        e
                    );
                    None
                }
            })
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|e| e.to_string())?;
    for (meeting_id, bytes) in &removed {
        mark_removed(pool, meeting_id, days)
            .await
            .map_err(|e| e.to_string())?;
        log::info!(
            "Audio clean-up: moved the audio of meeting {} to the Trash ({} bytes, older than {} days)",
            meeting_id,
            bytes,
            days
        );
    }
    Ok(removed)
}

fn app_pool<R: Runtime>(app: &AppHandle<R>) -> Option<SqlitePool> {
    app.try_state::<AppState>()
        .map(|state| state.db_manager.pool().clone())
}

/// Runs the clean-up now if it is switched on. Returns what was removed.
pub async fn run<R: Runtime>(app: &AppHandle<R>) -> Result<LastRun, String> {
    let pool = app_pool(app).ok_or("The database is not ready yet.")?;
    let mut current = settings::load(app);
    let Some(days) = current.active_days() else {
        return Err("The audio clean-up is not switched on.".to_string());
    };
    let removed = clean(&pool, days, Utc::now(), export_service::move_to_trash).await?;
    for (meeting_id, _) in &removed {
        // The meeting's files and index line should no longer mention the audio.
        hooks::meeting_edited(app, meeting_id);
    }
    let report = LastRun {
        at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
        removed: removed.len(),
        bytes: removed.iter().map(|r| r.1).sum(),
    };
    log::info!(
        "Audio clean-up finished: {} recording(s), {} bytes",
        report.removed,
        report.bytes
    );
    current.last_run = Some(report.clone());
    settings::save(app, &current)?;
    Ok(report)
}

/// Background task: shortly after launch, then once a day.
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_RUN_AFTER).await;
        loop {
            if settings::load(&app).active_days().is_some() {
                if let Err(e) = run(&app).await {
                    log::error!("Audio clean-up failed: {}", e);
                }
            }
            tokio::time::sleep(RUN_EVERY).await;
        }
    });
}

/// Set when the clean-up removed this meeting's audio.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Removed {
    pub at: String,
    pub days: i64,
}

pub async fn removed_for(pool: &SqlitePool, meeting_id: &str) -> Result<Option<Removed>, String> {
    let row: Option<(Option<String>, Option<i64>)> = sqlx::query_as(
        "SELECT audio_removed_at, audio_removed_days FROM fork_meeting_meta WHERE meeting_id = ?",
    )
    .bind(meeting_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| e.to_string())?;
    Ok(row.and_then(|(at, days)| {
        Some(Removed {
            at: at?,
            days: days.unwrap_or(0),
        })
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fork::export::store::test_support::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn a_meeting_is_due_after_the_full_number_of_days() {
        let started = at("2026-11-01T10:00:00Z");
        assert!(!is_due(started, at("2026-11-30T23:59:59Z"), 30));
        assert!(!is_due(started, at("2026-12-01T09:59:59Z"), 30));
        assert!(is_due(started, at("2026-12-01T10:00:00Z"), 30));
        assert!(is_due(started, at("2027-06-01T00:00:00Z"), 30));
        assert!(
            !is_due(at("2026-12-05T10:00:00Z"), at("2026-12-01T10:00:00Z"), 30),
            "clock went backwards"
        );
    }

    fn meeting_folder(root: &Path, name: &str, with_audio: bool) -> String {
        let raw = root.join(name).join("raw");
        std::fs::create_dir_all(&raw).unwrap();
        std::fs::write(raw.join("transcripts.json"), b"{}").unwrap();
        std::fs::write(root.join(name).join("transcript.md"), b"words").unwrap();
        if with_audio {
            std::fs::write(raw.join("audio.mp4"), vec![0u8; 1000]).unwrap();
        }
        raw.to_string_lossy().to_string()
    }

    #[tokio::test]
    async fn only_old_audio_is_removed_and_everything_else_stays() {
        let dir = tempfile::tempdir().unwrap();
        let pool = pool().await;
        let old = meeting_folder(dir.path(), "old", true);
        let recent = meeting_folder(dir.path(), "recent", true);
        let silent = meeting_folder(dir.path(), "old-no-audio", false);
        insert_meeting(&pool, "old", "Old", "2026-10-01T10:00:00+00:00", Some(&old)).await;
        insert_meeting(
            &pool,
            "recent",
            "Recent",
            "2026-11-25T10:00:00+00:00",
            Some(&recent),
        )
        .await;
        insert_meeting(
            &pool,
            "silent",
            "No audio",
            "2026-10-01T10:00:00+00:00",
            Some(&silent),
        )
        .await;
        insert_meeting(
            &pool,
            "offline",
            "Drive away",
            "2026-10-01T10:00:00+00:00",
            Some("/Volumes/not-there/raw"),
        )
        .await;
        insert_meeting(
            &pool,
            "nowhere",
            "No folder",
            "2026-10-01T10:00:00+00:00",
            None,
        )
        .await;
        let now = at("2026-12-03T12:00:00Z");

        assert_eq!(
            preview(&pool, 30, now).await,
            Ok(Preview {
                recordings: 1,
                bytes: 1000
            })
        );
        assert_eq!(preview(&pool, 5, now).await.unwrap().recordings, 2);
        assert!(
            Path::new(&old).join("audio.mp4").exists(),
            "a preview removes nothing"
        );

        let delete = |p: &Path| std::fs::remove_file(p).map_err(|e| e.to_string());
        let removed = clean(&pool, 30, now, delete).await.unwrap();
        assert_eq!(removed, vec![("old".to_string(), 1000)]);
        assert!(!Path::new(&old).join("audio.mp4").exists());
        assert!(Path::new(&old).join("transcripts.json").exists());
        assert!(dir.path().join("old").join("transcript.md").exists());
        assert!(Path::new(&recent).join("audio.mp4").exists());

        let note = removed_for(&pool, "old").await.unwrap().unwrap();
        assert_eq!(note.days, 30);
        assert_eq!(removed_for(&pool, "recent").await, Ok(None));
        assert_eq!(
            removed_for(&pool, "silent").await,
            Ok(None),
            "it never had audio"
        );

        // Running again finds nothing more to do.
        assert!(clean(&pool, 30, now, delete).await.unwrap().is_empty());
        assert_eq!(preview(&pool, 30, now).await.unwrap().recordings, 0);
    }

    #[tokio::test]
    async fn a_failed_removal_is_not_recorded_as_removed() {
        let dir = tempfile::tempdir().unwrap();
        let pool = pool().await;
        let old = meeting_folder(dir.path(), "old", true);
        insert_meeting(&pool, "old", "Old", "2026-10-01T10:00:00+00:00", Some(&old)).await;
        let now = at("2026-12-03T12:00:00Z");

        let removed = clean(&pool, 30, now, |_| Err("Trash unavailable".to_string()))
            .await
            .unwrap();
        assert!(removed.is_empty());
        assert_eq!(removed_for(&pool, "old").await, Ok(None));
        assert_eq!(
            preview(&pool, 30, now).await.unwrap().recordings,
            1,
            "tried again next time"
        );
    }

    #[tokio::test]
    async fn the_recorded_start_time_wins_over_the_saved_time() {
        let dir = tempfile::tempdir().unwrap();
        let pool = pool().await;
        let folder = meeting_folder(dir.path(), "imported", true);
        // Saved (imported) today, but the meeting itself happened in September.
        insert_meeting(
            &pool,
            "imported",
            "Imported",
            "2026-12-03T10:00:00+00:00",
            Some(&folder),
        )
        .await;
        sqlx::query(
            "INSERT INTO fork_meeting_meta (meeting_id, started_at, created_at, updated_at)
             VALUES ('imported', '2026-09-01T10:00:00+00:00', 'x', 'x')",
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            preview(&pool, 30, at("2026-12-03T12:00:00Z"))
                .await
                .unwrap()
                .recordings,
            1
        );
    }
}
