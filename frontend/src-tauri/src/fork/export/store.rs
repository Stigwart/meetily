//! FORK: reads and writes the `fork_meeting_meta` table.

use chrono::Utc;
use sqlx::SqlitePool;

pub const STATUS_NONE: &str = "none";
/// Waiting for the summary (or the grace period) before the first export.
pub const STATUS_SCHEDULED: &str = "scheduled";
/// Destination was unavailable; retried when it comes back and at launch.
pub const STATUS_QUEUED: &str = "queued";
pub const STATUS_EXPORTED: &str = "exported";
pub const STATUS_FAILED: &str = "failed";

#[derive(Debug, Clone, Default, PartialEq, sqlx::FromRow)]
pub struct Meta {
    pub meeting_id: String,
    pub source: Option<String>,
    pub auto_recorded: bool,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub duration_seconds: Option<f64>,
    pub template_id: Option<String>,
    pub summary_model: Option<String>,
    pub language: Option<String>,
    pub export_status: String,
    pub export_base_name: Option<String>,
    pub export_index_line: Option<String>,
    pub export_error: Option<String>,
    pub exported_at: Option<String>,
    pub deleted_at: Option<String>,
}

/// Facts to remember about a meeting. `None` fields leave the stored value alone.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Facts {
    pub source: Option<String>,
    pub auto_recorded: Option<bool>,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub duration_seconds: Option<f64>,
    pub template_id: Option<String>,
    pub summary_model: Option<String>,
    pub language: Option<String>,
}

fn now() -> String {
    Utc::now().to_rfc3339()
}

pub async fn ensure(pool: &SqlitePool, meeting_id: &str) -> Result<(), sqlx::Error> {
    let now = now();
    sqlx::query(
        "INSERT OR IGNORE INTO fork_meeting_meta (meeting_id, created_at, updated_at) VALUES (?, ?, ?)",
    )
    .bind(meeting_id)
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get(pool: &SqlitePool, meeting_id: &str) -> Result<Option<Meta>, sqlx::Error> {
    sqlx::query_as::<_, Meta>(
        "SELECT meeting_id, source, auto_recorded, started_at, ended_at, duration_seconds,
                template_id, summary_model, language, export_status, export_base_name,
                export_index_line, export_error, exported_at, deleted_at
         FROM fork_meeting_meta WHERE meeting_id = ?",
    )
    .bind(meeting_id)
    .fetch_optional(pool)
    .await
}

pub async fn set_facts(
    pool: &SqlitePool,
    meeting_id: &str,
    facts: &Facts,
) -> Result<(), sqlx::Error> {
    ensure(pool, meeting_id).await?;
    sqlx::query(
        "UPDATE fork_meeting_meta SET
            source = COALESCE(?, source),
            auto_recorded = COALESCE(?, auto_recorded),
            started_at = COALESCE(?, started_at),
            ended_at = COALESCE(?, ended_at),
            duration_seconds = COALESCE(?, duration_seconds),
            template_id = COALESCE(?, template_id),
            summary_model = COALESCE(?, summary_model),
            language = COALESCE(?, language),
            updated_at = ?
         WHERE meeting_id = ?",
    )
    .bind(&facts.source)
    .bind(facts.auto_recorded)
    .bind(&facts.started_at)
    .bind(&facts.ended_at)
    .bind(facts.duration_seconds)
    .bind(&facts.template_id)
    .bind(&facts.summary_model)
    .bind(&facts.language)
    .bind(now())
    .bind(meeting_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Sets the status and error. An already exported meeting keeps `exported_at`.
pub async fn set_status(
    pool: &SqlitePool,
    meeting_id: &str,
    status: &str,
    error: Option<&str>,
) -> Result<(), sqlx::Error> {
    ensure(pool, meeting_id).await?;
    sqlx::query(
        "UPDATE fork_meeting_meta SET export_status = ?, export_error = ?, updated_at = ? WHERE meeting_id = ?",
    )
    .bind(status)
    .bind(error)
    .bind(now())
    .bind(meeting_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Marks a meeting as waiting for its first export, unless it already has one.
pub async fn schedule_if_new(pool: &SqlitePool, meeting_id: &str) -> Result<(), sqlx::Error> {
    ensure(pool, meeting_id).await?;
    sqlx::query(
        "UPDATE fork_meeting_meta SET export_status = ?, updated_at = ?
         WHERE meeting_id = ? AND export_status = ? AND exported_at IS NULL",
    )
    .bind(STATUS_SCHEDULED)
    .bind(now())
    .bind(meeting_id)
    .bind(STATUS_NONE)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn set_base_name(
    pool: &SqlitePool,
    meeting_id: &str,
    base_name: &str,
) -> Result<(), sqlx::Error> {
    ensure(pool, meeting_id).await?;
    sqlx::query(
        "UPDATE fork_meeting_meta SET export_base_name = ?, updated_at = ? WHERE meeting_id = ?",
    )
    .bind(base_name)
    .bind(now())
    .bind(meeting_id)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn set_exported(
    pool: &SqlitePool,
    meeting_id: &str,
    base_name: &str,
    index_line: &str,
) -> Result<(), sqlx::Error> {
    ensure(pool, meeting_id).await?;
    let now = now();
    sqlx::query(
        "UPDATE fork_meeting_meta SET export_status = ?, export_base_name = ?, export_index_line = ?,
                export_error = NULL, exported_at = ?, updated_at = ?, layout = 2
         WHERE meeting_id = ?",
    )
    .bind(STATUS_EXPORTED)
    .bind(base_name)
    .bind(index_line)
    .bind(&now)
    .bind(&now)
    .bind(meeting_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Points the app at the folder the recording's own files now live in.
pub async fn set_folder_path(
    pool: &SqlitePool,
    meeting_id: &str,
    folder: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE meetings SET folder_path = ? WHERE id = ?")
        .bind(folder)
        .bind(meeting_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Meetings that are not yet in the one-folder-per-meeting layout, oldest first.
pub async fn ids_in_old_layout(pool: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT m.id FROM meetings m
         LEFT JOIN fork_meeting_meta f ON f.meeting_id = m.id
         WHERE COALESCE(f.layout, 1) < 2 ORDER BY m.created_at",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|r| r.0).collect())
}

pub async fn mark_deleted(pool: &SqlitePool, meeting_id: &str) -> Result<(), sqlx::Error> {
    let now = now();
    sqlx::query(
        "UPDATE fork_meeting_meta SET deleted_at = ?, export_status = ?, updated_at = ? WHERE meeting_id = ?",
    )
    .bind(&now)
    .bind(STATUS_NONE)
    .bind(&now)
    .bind(meeting_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// Meetings (that still exist) whose export has one of the given statuses, oldest first.
pub async fn ids_with_status(
    pool: &SqlitePool,
    statuses: &[&str],
) -> Result<Vec<String>, sqlx::Error> {
    if statuses.is_empty() {
        return Ok(Vec::new());
    }
    let placeholders = vec!["?"; statuses.len()].join(", ");
    let sql = format!(
        "SELECT f.meeting_id FROM fork_meeting_meta f
         JOIN meetings m ON m.id = f.meeting_id
         WHERE f.export_status IN ({}) AND f.deleted_at IS NULL
         ORDER BY m.created_at",
        placeholders
    );
    let mut query = sqlx::query_as::<_, (String,)>(&sql);
    for status in statuses {
        query = query.bind(*status);
    }
    Ok(query
        .fetch_all(pool)
        .await?
        .into_iter()
        .map(|r| r.0)
        .collect())
}

pub async fn all_meeting_ids(pool: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String,)> = sqlx::query_as("SELECT id FROM meetings ORDER BY created_at")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(|r| r.0).collect())
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Counts {
    pub meetings: i64,
    pub exported: i64,
    pub queued: i64,
    pub failed: i64,
}

pub async fn counts(pool: &SqlitePool) -> Result<Counts, sqlx::Error> {
    let (meetings,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM meetings")
        .fetch_one(pool)
        .await?;
    let count = |status: &'static str| async move {
        sqlx::query_as::<_, (i64,)>(
            "SELECT COUNT(*) FROM fork_meeting_meta f JOIN meetings m ON m.id = f.meeting_id
             WHERE f.export_status = ? AND f.deleted_at IS NULL",
        )
        .bind(status)
        .fetch_one(pool)
        .await
        .map(|r| r.0)
    };
    Ok(Counts {
        meetings,
        exported: count(STATUS_EXPORTED).await?,
        queued: count(STATUS_QUEUED).await?,
        failed: count(STATUS_FAILED).await?,
    })
}

#[cfg(test)]
pub(crate) mod test_support {
    use sqlx::sqlite::SqlitePoolOptions;
    use sqlx::SqlitePool;

    /// In-memory database with the app's real migrations applied.
    pub async fn pool() -> SqlitePool {
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect("sqlite::memory:")
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();
        pool
    }

    pub async fn insert_meeting(
        pool: &SqlitePool,
        id: &str,
        title: &str,
        created_at: &str,
        folder: Option<&str>,
    ) {
        sqlx::query("INSERT INTO meetings (id, title, created_at, updated_at, folder_path) VALUES (?, ?, ?, ?, ?)")
            .bind(id)
            .bind(title)
            .bind(created_at)
            .bind(created_at)
            .bind(folder)
            .execute(pool)
            .await
            .unwrap();
    }

    pub async fn insert_segment(
        pool: &SqlitePool,
        meeting_id: &str,
        n: u32,
        text: &str,
        start: Option<f64>,
        end: Option<f64>,
    ) {
        sqlx::query(
            "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time, duration)
             VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(format!("transcript-{}-{}", meeting_id, n))
        .bind(meeting_id)
        .bind(text)
        .bind("12:00:00")
        .bind(start)
        .bind(end)
        .bind(match (start, end) {
            (Some(s), Some(e)) => Some(e - s),
            _ => None,
        })
        .execute(pool)
        .await
        .unwrap();
    }

    pub async fn insert_summary(
        pool: &SqlitePool,
        meeting_id: &str,
        status: &str,
        result: Option<&str>,
    ) {
        sqlx::query(
            "INSERT OR REPLACE INTO summary_processes (meeting_id, status, created_at, updated_at, result)
             VALUES (?, ?, '2026-12-03T15:00:00+00:00', '2026-12-03T15:00:00+00:00', ?)",
        )
        .bind(meeting_id)
        .bind(status)
        .bind(result)
        .execute(pool)
        .await
        .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    #[tokio::test]
    async fn migration_creates_the_table_and_rows_start_empty() {
        let pool = pool().await;
        assert_eq!(get(&pool, "m1").await.unwrap(), None);
        ensure(&pool, "m1").await.unwrap();
        ensure(&pool, "m1").await.unwrap();
        let meta = get(&pool, "m1").await.unwrap().unwrap();
        assert_eq!(meta.export_status, STATUS_NONE);
        assert!(!meta.auto_recorded);
        assert_eq!(meta.export_base_name, None);
    }

    #[tokio::test]
    async fn facts_merge_without_wiping_earlier_values() {
        let pool = pool().await;
        set_facts(
            &pool,
            "m1",
            &Facts {
                source: Some("manual".into()),
                started_at: Some("2026-12-03T14:05:00+00:00".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        set_facts(
            &pool,
            "m1",
            &Facts {
                template_id: Some("standard_meeting".into()),
                summary_model: Some("ollama:llama3.1".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let meta = get(&pool, "m1").await.unwrap().unwrap();
        assert_eq!(meta.source.as_deref(), Some("manual"));
        assert_eq!(
            meta.started_at.as_deref(),
            Some("2026-12-03T14:05:00+00:00")
        );
        assert_eq!(meta.template_id.as_deref(), Some("standard_meeting"));
        assert_eq!(meta.summary_model.as_deref(), Some("ollama:llama3.1"));
    }

    #[tokio::test]
    async fn status_lifecycle_and_queries() {
        let pool = pool().await;
        for id in ["m1", "m2", "m3"] {
            insert_meeting(
                &pool,
                id,
                id,
                &format!("2026-12-0{}T10:00:00+00:00", &id[1..]),
                None,
            )
            .await;
        }
        schedule_if_new(&pool, "m1").await.unwrap();
        set_status(&pool, "m2", STATUS_QUEUED, Some("drive unplugged"))
            .await
            .unwrap();
        set_exported(&pool, "m3", "2026-12-03 1000 - m3", "{}")
            .await
            .unwrap();
        // Scheduling never downgrades an exported meeting.
        schedule_if_new(&pool, "m3").await.unwrap();

        assert_eq!(
            ids_with_status(&pool, &[STATUS_SCHEDULED, STATUS_QUEUED])
                .await
                .unwrap(),
            vec!["m1", "m2"]
        );
        assert_eq!(
            counts(&pool).await.unwrap(),
            Counts {
                meetings: 3,
                exported: 1,
                queued: 1,
                failed: 0
            }
        );
        let m2 = get(&pool, "m2").await.unwrap().unwrap();
        assert_eq!(m2.export_error.as_deref(), Some("drive unplugged"));
        let m3 = get(&pool, "m3").await.unwrap().unwrap();
        assert_eq!(m3.export_status, STATUS_EXPORTED);
        assert!(m3.exported_at.is_some());

        // The meta row survives deletion of the meeting and drops out of the queues.
        sqlx::query("DELETE FROM meetings WHERE id = 'm2'")
            .execute(&pool)
            .await
            .unwrap();
        mark_deleted(&pool, "m2").await.unwrap();
        assert!(get(&pool, "m2")
            .await
            .unwrap()
            .unwrap()
            .deleted_at
            .is_some());
        assert_eq!(
            ids_with_status(&pool, &[STATUS_QUEUED]).await.unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(all_meeting_ids(&pool).await.unwrap(), vec!["m1", "m3"]);
    }
}
