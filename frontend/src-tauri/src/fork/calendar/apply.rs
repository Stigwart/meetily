//! FORK: applies a calendar match to a saved meeting: remembers the event and
//! sets the meeting's title. Works on the database only, so it is tested
//! without Google.

use chrono::{Local, Utc};
use sqlx::SqlitePool;

use super::matching::{self, MatchedBy, Recording};
use super::model::Event;
use super::store::{self, Row, STATUS_CLEARED, STATUS_MATCHED, STATUS_NONE, STATUS_PENDING};
use crate::database::repositories::meeting::MeetingsRepository;
use crate::fork::export::gather;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub status: String,
    /// The meeting's title was changed to this.
    pub new_title: Option<String>,
}

/// A title the app made up ("Meeting 03_12_26_14_05_09", "New Meeting"), as
/// opposed to one the user typed.
pub fn is_default_title(title: &str) -> bool {
    let title = title.trim();
    if title.is_empty() || title == "New Meeting" || title == "New Call" {
        return true;
    }
    match title.strip_prefix("Meeting ") {
        Some(rest) => {
            !rest.is_empty()
                && rest
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, '_' | '-' | ':' | ' '))
        }
        None => false,
    }
}

/// The title may be replaced if the app made it up or this feature set it.
fn may_retitle(current: &str, applied: Option<&str>) -> bool {
    is_default_title(current) || applied == Some(current.trim())
}

/// A copy of the event as it is stored: agenda trimmed.
fn stored(event: &Event) -> Event {
    let mut event = event.clone();
    event.description = event.trimmed_description();
    event
}

async fn set_title(
    pool: &SqlitePool,
    meeting_id: &str,
    current: &str,
    wanted: &str,
) -> Option<String> {
    let wanted = wanted.trim();
    if wanted.is_empty() || wanted == current.trim() {
        return None;
    }
    match MeetingsRepository::update_meeting_title(pool, meeting_id, wanted).await {
        Ok(true) => Some(wanted.to_string()),
        Ok(false) => None,
        Err(e) => {
            log::error!("Could not set the title of meeting {}: {}", meeting_id, e);
            None
        }
    }
}

/// When the recording happened and what it is.
pub struct MeetingFacts {
    pub recording: Recording,
    pub source: String,
    pub title: String,
}

pub async fn facts(
    pool: &SqlitePool,
    meeting_id: &str,
    meet_code: Option<String>,
) -> Result<Option<MeetingFacts>, String> {
    let Some((doc, _)) = gather::load(pool, meeting_id).await? else {
        return Ok(None);
    };
    Ok(Some(MeetingFacts {
        recording: Recording {
            start: doc.start.with_timezone(&Utc),
            end: doc.end.map(|end| end.with_timezone(&Utc)),
            meet_code,
        },
        source: doc.source,
        title: doc.title,
    }))
}

/// Matches the meeting against `events`. `complete` is false when some
/// calendar could not be read: with no match the meeting then stays
/// "pending" and is tried again later.
pub async fn automatic(
    pool: &SqlitePool,
    meeting_id: &str,
    events: &[Event],
    complete: bool,
    meet_code: Option<String>,
) -> Result<Option<Outcome>, String> {
    let existing = store::get(pool, meeting_id)
        .await
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    if existing.status == STATUS_CLEARED {
        return Ok(Some(Outcome {
            status: existing.status,
            new_title: None,
        }));
    }
    let meet_code = meet_code.or(existing.meet_code.clone());
    let Some(facts) = facts(pool, meeting_id, meet_code.clone()).await? else {
        return Ok(None);
    };
    let retitle = may_retitle(&facts.title, existing.applied_title.as_deref());

    let (row, wanted_title) = match matching::find(events, &facts.recording) {
        Some((event, by)) => (
            Row {
                status: STATUS_MATCHED.to_string(),
                matched_by: Some(by.as_str().to_string()),
                event: Some(stored(event)),
                meet_code,
                applied_title: None,
            },
            Some(matching::titled(
                facts.recording.start.with_timezone(&Local),
                &event.title,
            )),
        ),
        None => (
            Row {
                status: if complete {
                    STATUS_NONE
                } else {
                    STATUS_PENDING
                }
                .to_string(),
                matched_by: None,
                event: None,
                meet_code,
                applied_title: None,
            },
            matching::default_title(&facts.source, facts.recording.start.with_timezone(&Local)),
        ),
    };
    finish(
        pool,
        meeting_id,
        row,
        &facts.title,
        existing.applied_title,
        wanted_title.filter(|_| retitle),
    )
    .await
}

/// The user picked an event on the meeting page.
pub async fn manual(
    pool: &SqlitePool,
    meeting_id: &str,
    event: &Event,
) -> Result<Option<Outcome>, String> {
    let existing = store::get(pool, meeting_id)
        .await
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let Some(facts) = facts(pool, meeting_id, existing.meet_code.clone()).await? else {
        return Ok(None);
    };
    let retitle = may_retitle(&facts.title, existing.applied_title.as_deref());
    let row = Row {
        status: STATUS_MATCHED.to_string(),
        matched_by: Some(MatchedBy::Manual.as_str().to_string()),
        event: Some(stored(event)),
        meet_code: existing.meet_code,
        applied_title: None,
    };
    finish(
        pool,
        meeting_id,
        row,
        &facts.title,
        existing.applied_title,
        retitle
            .then(|| matching::titled(facts.recording.start.with_timezone(&Local), &event.title)),
    )
    .await
}

/// The user removed the event from the meeting. The title is left alone.
pub async fn clear(pool: &SqlitePool, meeting_id: &str) -> Result<(), String> {
    let existing = store::get(pool, meeting_id)
        .await
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let row = Row {
        status: STATUS_CLEARED.to_string(),
        meet_code: existing.meet_code,
        ..Default::default()
    };
    store::save(pool, meeting_id, &row)
        .await
        .map_err(|e| e.to_string())
}

async fn finish(
    pool: &SqlitePool,
    meeting_id: &str,
    mut row: Row,
    current_title: &str,
    previously_applied: Option<String>,
    wanted_title: Option<String>,
) -> Result<Option<Outcome>, String> {
    let new_title = match &wanted_title {
        Some(wanted) => set_title(pool, meeting_id, current_title, wanted).await,
        None => None,
    };
    // Remember which title is ours, so a later, better match may replace it.
    row.applied_title = match (&new_title, &wanted_title) {
        (Some(title), _) => Some(title.clone()),
        (None, Some(wanted)) if wanted.trim() == current_title.trim() => {
            Some(wanted.trim().to_string())
        }
        _ => previously_applied.filter(|applied| applied == current_title.trim()),
    };
    store::save(pool, meeting_id, &row)
        .await
        .map_err(|e| e.to_string())?;
    Ok(Some(Outcome {
        status: row.status,
        new_title,
    }))
}

/// Whether the AI summary may rename the meeting (upstream does this after
/// every summary). Not when the title came from the calendar.
pub async fn ai_may_rename(pool: &SqlitePool, meeting_id: &str) -> bool {
    match store::get(pool, meeting_id).await {
        Ok(Some(row)) if row.status == STATUS_MATCHED => {
            let current: Option<(String,)> =
                sqlx::query_as("SELECT title FROM meetings WHERE id = ?")
                    .bind(meeting_id)
                    .fetch_optional(pool)
                    .await
                    .unwrap_or(None);
            match (current, row.applied_title) {
                (Some((title,)), Some(applied)) => title.trim() != applied,
                _ => true,
            }
        }
        _ => true,
    }
}

/// The title the AI summary may give the meeting, or `None` to keep the
/// current one. Upstream renames after every summary; here a calendar title
/// is kept, and any other recording keeps its "ddmmyy hh:mm" prefix.
pub async fn ai_title(pool: &SqlitePool, meeting_id: &str, ai_name: &str) -> Option<String> {
    let Ok(Some(mut row)) = store::get(pool, meeting_id).await else {
        // Not a recording this feature has seen (imports, older meetings).
        return Some(ai_name.to_string());
    };
    if !ai_may_rename(pool, meeting_id).await {
        return None;
    }
    let facts = facts(pool, meeting_id, None).await.ok()??;
    let title = matching::titled(
        facts.recording.start.with_timezone(&Local),
        matching::without_prefix(ai_name),
    );
    // Ours to replace if a calendar match turns up later.
    row.applied_title = Some(title.clone());
    if let Err(e) = store::save(pool, meeting_id, &row).await {
        log::warn!(
            "Could not remember the title of meeting {}: {}",
            meeting_id,
            e
        );
    }
    Some(title)
}

/// Text given to the AI summary so it knows who was there and what the
/// meeting was for (decision D6).
pub fn summary_context(event: &Event) -> String {
    let mut text = String::from("Calendar details for this meeting (from the user's calendar; use them for names and context, do not invent anything beyond the transcript):\n");
    text.push_str(&format!("- Calendar title: {}\n", event.title));
    if let Some(organiser) = &event.organiser {
        text.push_str(&format!("- Organiser: {}\n", organiser.display()));
    }
    if !event.attendees.is_empty() {
        let names: Vec<String> = event
            .attendees
            .iter()
            .map(|p| p.display())
            .filter(|s| !s.is_empty())
            .collect();
        text.push_str(&format!("- Invited: {}\n", names.join("; ")));
    }
    if let Some(agenda) = event.trimmed_description() {
        text.push_str(&format!("- Agenda / description:\n{}\n", agenda));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fork::calendar::model::Person;
    use crate::fork::export::store::test_support::{insert_meeting, insert_segment, pool};
    use chrono::{DateTime, Duration};

    fn event(id: &str, title: &str, start: DateTime<Utc>, links: &[&str]) -> Event {
        Event {
            id: id.into(),
            account: "me@example.com".into(),
            title: title.into(),
            start,
            end: start + Duration::minutes(30),
            all_day: false,
            declined: false,
            cancelled: false,
            description: Some("Discuss roadmap".into()),
            organiser: Some(Person {
                name: Some("Ed Biden".into()),
                email: Some("ed@example.com".into()),
            }),
            attendees: vec![Person {
                name: None,
                email: Some("amy@example.com".into()),
            }],
            links: links.iter().map(|l| l.to_string()).collect(),
        }
    }

    /// "ddmmyy hh:mm name" for a recording that started at 14:00 UTC on 3 Dec 2026.
    fn dated(name: &str) -> String {
        let start: DateTime<Utc> = "2026-12-03T14:00:00Z".parse().unwrap();
        matching::titled(start.with_timezone(&Local), name)
    }

    async fn title(pool: &SqlitePool, id: &str) -> String {
        sqlx::query_as::<_, (String,)>("SELECT title FROM meetings WHERE id = ?")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap()
            .0
    }

    /// A meeting saved at 14:30 UTC with a 30-minute transcript: recorded 14:00-14:30.
    async fn meeting(pool: &SqlitePool, id: &str, name: &str) -> DateTime<Utc> {
        insert_meeting(pool, id, name, "2026-12-03T14:30:00Z", None).await;
        insert_segment(pool, id, 0, "hello", Some(0.0), Some(1800.0)).await;
        "2026-12-03T14:00:00Z".parse().unwrap()
    }

    #[test]
    fn app_made_titles_are_told_from_typed_ones() {
        for made_up in [
            "Meeting 03_12_26_14_05_09",
            "Meeting 2026-12-03_14-05-09",
            "New Meeting",
            "",
            "New Call",
        ] {
            assert!(is_default_title(made_up), "{}", made_up);
        }
        for typed in [
            "Meeting with Ed",
            "Roadmap",
            "Meeting",
            "Meeting notes 2026",
        ] {
            assert!(!is_default_title(typed), "{}", typed);
        }
    }

    #[tokio::test]
    async fn a_match_names_the_meeting_and_is_remembered() {
        let pool = pool().await;
        let start = meeting(&pool, "m1", "Meeting 03_12_26_14_00_00").await;
        let events = vec![event("e1", "Weekly sync", start, &["https://zoom.us/j/1"])];
        let outcome = automatic(&pool, "m1", &events, true, None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            outcome,
            Outcome {
                status: STATUS_MATCHED.into(),
                new_title: Some(dated("Weekly sync"))
            }
        );
        assert_eq!(title(&pool, "m1").await, dated("Weekly sync"));
        let row = store::get(&pool, "m1").await.unwrap().unwrap();
        assert_eq!(row.matched_by.as_deref(), Some("call_link"));
        assert_eq!(
            row.event.unwrap().organiser.unwrap().display(),
            "Ed Biden <ed@example.com>"
        );
        assert!(
            !ai_may_rename(&pool, "m1").await,
            "the calendar title is kept when a summary is generated"
        );
        assert_eq!(ai_title(&pool, "m1", "AI name").await, None);
    }

    #[tokio::test]
    async fn a_title_the_user_typed_is_never_replaced() {
        let pool = pool().await;
        let start = meeting(&pool, "m1", "Chat with Ed").await;
        let outcome = automatic(
            &pool,
            "m1",
            &[event("e1", "Weekly sync", start, &[])],
            true,
            None,
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(outcome.new_title, None);
        assert_eq!(title(&pool, "m1").await, "Chat with Ed");
        assert_eq!(
            store::get(&pool, "m1").await.unwrap().unwrap().status,
            STATUS_MATCHED,
            "the event is still attached"
        );
        assert!(ai_may_rename(&pool, "m1").await);
    }

    #[tokio::test]
    async fn no_match_gives_auto_recorded_calls_a_default_title() {
        let pool = pool().await;
        meeting(&pool, "m1", "Meeting 03_12_26_14_00_00").await;
        crate::fork::export::store::set_facts(
            &pool,
            "m1",
            &crate::fork::export::store::Facts {
                source: Some("slack-huddle".into()),
                auto_recorded: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let outcome = automatic(&pool, "m1", &[], true, None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(outcome.status, STATUS_NONE);
        assert_eq!(outcome.new_title, Some(dated("Recording")));
        assert!(
            ai_may_rename(&pool, "m1").await,
            "a made-up title may still be improved by the summary"
        );

        // A manual recording with no match gets the same kind of title.
        meeting(&pool, "m2", "Meeting 03_12_26_14_00_00").await;
        let outcome = automatic(&pool, "m2", &[], true, None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            outcome,
            Outcome {
                status: STATUS_NONE.into(),
                new_title: Some(dated("Recording"))
            }
        );

        // The summary may improve the name but the date stays in front.
        assert_eq!(
            ai_title(&pool, "m2", "Roadmap planning").await,
            Some(dated("Roadmap planning"))
        );
        assert_eq!(
            ai_title(&pool, "m2", &dated("Roadmap planning")).await,
            Some(dated("Roadmap planning"))
        );
        // A meeting this feature has never seen keeps upstream behaviour.
        assert_eq!(
            ai_title(&pool, "unknown", "Roadmap").await.as_deref(),
            Some("Roadmap")
        );
    }

    #[tokio::test]
    async fn an_unreachable_calendar_leaves_the_meeting_pending_and_a_later_match_renames_it() {
        let pool = pool().await;
        let start = meeting(&pool, "m1", "Meeting 03_12_26_14_00_00").await;
        crate::fork::export::store::set_facts(
            &pool,
            "m1",
            &crate::fork::export::store::Facts {
                source: Some("google-meet".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let first = automatic(&pool, "m1", &[], false, Some("abc-defg-hij".into()))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first.status, STATUS_PENDING);
        assert_eq!(first.new_title, Some(dated("Recording")));
        assert_eq!(store::pending_ids(&pool).await.unwrap(), vec!["m1"]);

        // Later the calendar is reachable; the remembered Meet code finds the event.
        let events = vec![
            event("other", "Focus time", start, &[]),
            event(
                "meet",
                "Design review",
                start + Duration::minutes(5),
                &["https://meet.google.com/abc-defg-hij"],
            ),
        ];
        let second = automatic(&pool, "m1", &events, true, None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            second,
            Outcome {
                status: STATUS_MATCHED.into(),
                new_title: Some(dated("Design review"))
            }
        );
        assert_eq!(
            store::get(&pool, "m1")
                .await
                .unwrap()
                .unwrap()
                .matched_by
                .as_deref(),
            Some("meet_code")
        );
        assert!(store::pending_ids(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_user_can_pick_another_event_or_clear_it() {
        let pool = pool().await;
        let start = meeting(&pool, "m1", "Meeting 03_12_26_14_00_00").await;
        let events = vec![event("e1", "Weekly sync", start, &[])];
        automatic(&pool, "m1", &events, true, None).await.unwrap();
        let picked = manual(&pool, "m1", &event("e2", "Budget review", start, &[]))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            picked.new_title,
            Some(dated("Budget review")),
            "our own title may be replaced"
        );
        assert_eq!(
            store::get(&pool, "m1")
                .await
                .unwrap()
                .unwrap()
                .matched_by
                .as_deref(),
            Some("manual")
        );

        clear(&pool, "m1").await.unwrap();
        assert_eq!(
            title(&pool, "m1").await,
            dated("Budget review"),
            "clearing leaves the title alone"
        );
        let again = automatic(&pool, "m1", &events, true, None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            again,
            Outcome {
                status: STATUS_CLEARED.into(),
                new_title: None
            },
            "a cleared meeting is not matched again"
        );
        assert!(store::get(&pool, "m1")
            .await
            .unwrap()
            .unwrap()
            .event
            .is_none());
        assert!(ai_may_rename(&pool, "m1").await);
    }

    #[tokio::test]
    async fn an_unknown_meeting_is_ignored() {
        let pool = pool().await;
        assert_eq!(
            automatic(&pool, "nope", &[], true, None).await.unwrap(),
            None
        );
    }

    #[test]
    fn the_summary_is_told_who_was_invited_and_the_agenda() {
        let start: DateTime<Utc> = "2026-12-03T14:00:00Z".parse().unwrap();
        let text = summary_context(&event("e1", "Weekly sync", start, &[]));
        assert!(text.contains("Calendar title: Weekly sync"));
        assert!(text.contains("Organiser: Ed Biden <ed@example.com>"));
        assert!(text.contains("Invited: amy@example.com"));
        assert!(text.contains("Discuss roadmap"));
    }
}
