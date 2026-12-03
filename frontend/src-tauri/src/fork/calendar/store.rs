//! FORK: what is remembered about each meeting's calendar event
//! (table `fork_meeting_calendar`).

use sqlx::SqlitePool;

use super::model::Event;

/// The calendar could not be reached; matching is retried later.
pub const STATUS_PENDING: &str = "pending";
pub const STATUS_MATCHED: &str = "matched";
/// The calendar was read and no event fits.
pub const STATUS_NONE: &str = "none";
/// The user removed the event from the meeting; never matched automatically again.
pub const STATUS_CLEARED: &str = "cleared";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub status: String,
    pub matched_by: Option<String>,
    pub event: Option<Event>,
    pub meet_code: Option<String>,
    pub applied_title: Option<String>,
}

type RawRow = (
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn from_raw((status, matched_by, event_json, meet_code, applied_title): RawRow) -> Row {
    Row {
        status,
        matched_by,
        event: event_json.and_then(|json| serde_json::from_str(&json).ok()),
        meet_code,
        applied_title,
    }
}

pub async fn get(pool: &SqlitePool, meeting_id: &str) -> Result<Option<Row>, sqlx::Error> {
    let raw: Option<RawRow> = sqlx::query_as(
        "SELECT status, matched_by, event_json, meet_code, applied_title FROM fork_meeting_calendar WHERE meeting_id = ?",
    )
    .bind(meeting_id)
    .fetch_optional(pool)
    .await?;
    Ok(raw.map(from_raw))
}

pub async fn save(pool: &SqlitePool, meeting_id: &str, row: &Row) -> Result<(), sqlx::Error> {
    let event_json = row
        .event
        .as_ref()
        .and_then(|event| serde_json::to_string(event).ok());
    sqlx::query(
        "INSERT INTO fork_meeting_calendar (meeting_id, status, matched_by, event_json, meet_code, applied_title, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(meeting_id) DO UPDATE SET
            status = excluded.status,
            matched_by = excluded.matched_by,
            event_json = excluded.event_json,
            meet_code = excluded.meet_code,
            applied_title = excluded.applied_title,
            updated_at = excluded.updated_at",
    )
    .bind(meeting_id)
    .bind(&row.status)
    .bind(&row.matched_by)
    .bind(event_json)
    .bind(&row.meet_code)
    .bind(&row.applied_title)
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(pool)
    .await?;
    Ok(())
}

/// Meetings still waiting for the calendar to become reachable.
pub async fn pending_ids(pool: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String,)> = sqlx::query_as(
        "SELECT c.meeting_id FROM fork_meeting_calendar c JOIN meetings m ON m.id = c.meeting_id WHERE c.status = ?",
    )
    .bind(STATUS_PENDING)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|row| row.0).collect())
}

pub async fn delete(pool: &SqlitePool, meeting_id: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM fork_meeting_calendar WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(pool)
        .await?;
    Ok(())
}
