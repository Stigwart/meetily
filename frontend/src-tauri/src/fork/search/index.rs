//! FORK: keeping the search index up to date, and searching it.

use chrono::{Local, NaiveDate, SecondsFormat, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;

use super::query::{self, Term};
use crate::fork::export::document::MeetingDoc;
use crate::fork::export::gather;
use crate::fork::templates::preview;

/// Private-use characters wrapped around matched words in snippets. The
/// window turns them into highlights; they can never appear in real text.
pub const MARK_START: &str = "\u{E000}";
pub const MARK_END: &str = "\u{E001}";

/// Most results returned for one search.
pub const LIMIT: i64 = 50;

fn utc_text(t: chrono::DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn attendees_text(doc: &MeetingDoc) -> String {
    let Some(calendar) = &doc.calendar else {
        return String::new();
    };
    let mut parts: Vec<String> = Vec::new();
    parts.extend(calendar.title.clone());
    parts.extend(calendar.organiser.clone());
    for attendee in &calendar.attendees {
        parts.extend(attendee.name.clone());
        parts.extend(attendee.email.clone());
    }
    parts.join("\n")
}

async fn remove(pool: &SqlitePool, meeting_id: &str) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM fork_search WHERE rowid IN (SELECT id FROM fork_search_docs WHERE meeting_id = ?)")
        .bind(meeting_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM fork_search_docs WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}

/// Rebuilds one meeting's searchable document (or removes it if the meeting
/// is gone).
pub async fn index_meeting(pool: &SqlitePool, meeting_id: &str) -> Result<(), String> {
    if preview::is_preview(meeting_id) {
        return remove(pool, meeting_id).await.map_err(|e| e.to_string());
    }
    let Some((doc, _)) = gather::load(pool, meeting_id).await? else {
        return remove(pool, meeting_id).await.map_err(|e| e.to_string());
    };
    let transcript = doc
        .segments
        .iter()
        .map(|s| s.text.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    let summary = doc.summary_markdown.clone().unwrap_or_default();

    let write = async {
        let mut tx = pool.begin().await?;
        sqlx::query(
            "INSERT INTO fork_search_docs (meeting_id, started_at, source, has_summary) VALUES (?, ?, ?, ?)
             ON CONFLICT(meeting_id) DO UPDATE SET
                started_at = excluded.started_at, source = excluded.source, has_summary = excluded.has_summary",
        )
        .bind(meeting_id)
        .bind(utc_text(doc.start.with_timezone(&Utc)))
        .bind(&doc.source)
        .bind(!summary.trim().is_empty())
        .execute(&mut *tx)
        .await?;
        let (id,): (i64,) = sqlx::query_as("SELECT id FROM fork_search_docs WHERE meeting_id = ?")
            .bind(meeting_id)
            .fetch_one(&mut *tx)
            .await?;
        sqlx::query("DELETE FROM fork_search WHERE rowid = ?")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO fork_search (rowid, title, attendees, summary, transcript) VALUES (?, ?, ?, ?, ?)")
            .bind(id)
            .bind(&doc.title)
            .bind(attendees_text(&doc))
            .bind(&summary)
            .bind(&transcript)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    };
    write.await.map_err(|e: sqlx::Error| e.to_string())
}

/// Rebuilds the documents of every meeting flagged as changed. Returns how
/// many were rebuilt. Cheap when nothing changed.
pub async fn sync(pool: &SqlitePool) -> Result<usize, String> {
    let ids: Vec<(String,)> = sqlx::query_as("SELECT meeting_id FROM fork_search_dirty")
        .fetch_all(pool)
        .await
        .map_err(|e| e.to_string())?;
    let mut done = 0;
    for (id,) in ids {
        // Clear the flag first: a change made while we index flags it again.
        sqlx::query("DELETE FROM fork_search_dirty WHERE meeting_id = ?")
            .bind(&id)
            .execute(pool)
            .await
            .map_err(|e| e.to_string())?;
        match index_meeting(pool, &id).await {
            Ok(()) => done += 1,
            Err(e) => {
                log::error!("Search: could not index meeting {}: {}", id, e);
                let _ =
                    sqlx::query("INSERT OR IGNORE INTO fork_search_dirty (meeting_id) VALUES (?)")
                        .bind(&id)
                        .execute(pool)
                        .await;
                return Err(e);
            }
        }
    }
    Ok(done)
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Filters {
    /// First day to include, `YYYY-MM-DD` in the Mac's time zone.
    pub from: Option<String>,
    /// Last day to include, `YYYY-MM-DD` in the Mac's time zone.
    pub to: Option<String>,
    /// zoom | google-meet | slack-huddle | manual | import
    pub source: Option<String>,
    /// `true`: only meetings with a summary. `false`: only those without.
    pub has_summary: Option<bool>,
}

impl Filters {
    pub fn is_empty(&self) -> bool {
        let blank = |s: &Option<String>| s.as_deref().map_or(true, |s| s.trim().is_empty());
        blank(&self.from) && blank(&self.to) && blank(&self.source) && self.has_summary.is_none()
    }
}

/// Midnight at the start of a local day (plus `add_days`), as UTC text.
fn day_start_utc(day: &str, add_days: i64) -> Option<String> {
    let date = NaiveDate::parse_from_str(day.trim(), "%Y-%m-%d").ok()?;
    let date = date.checked_add_signed(chrono::Duration::days(add_days))?;
    let local = Local
        .from_local_datetime(&date.and_hms_opt(0, 0, 0)?)
        .earliest()?;
    Some(utc_text(local.with_timezone(&Utc)))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Hit {
    pub meeting_id: String,
    /// The title, with matched words wrapped in the highlight markers.
    pub title: String,
    /// Recording start (UTC, RFC 3339).
    pub started_at: String,
    pub source: String,
    pub has_summary: bool,
    /// transcript | summary | attendees | title - where the snippet is from.
    pub found_in: String,
    /// Text around the match, with the highlight markers. Empty for a title match.
    pub snippet: String,
    /// The transcript line to open at, when the match is in the transcript.
    pub transcript_id: Option<String>,
    pub transcript_seconds: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct Found {
    pub hits: Vec<Hit>,
    /// There were more than [`LIMIT`] matches.
    pub more: bool,
}

type Row = (String, String, String, String, bool, String, String, String);

async fn locate_line(
    pool: &SqlitePool,
    meeting_id: &str,
    terms: &[Term],
) -> Result<Option<(String, Option<f64>)>, sqlx::Error> {
    let rows: Vec<(String, String, Option<f64>)> = sqlx::query_as(
        "SELECT id, transcript, audio_start_time FROM transcripts
         WHERE meeting_id = ? ORDER BY (audio_start_time IS NULL), audio_start_time, rowid",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await?;
    let lines: Vec<String> = rows.iter().map(|r| r.1.clone()).collect();
    Ok(query::best_line(&lines, terms).map(|i| (rows[i].0.clone(), rows[i].2)))
}

/// Searches every meeting. With no search text, lists the meetings that pass
/// the filters, newest first.
pub async fn search(pool: &SqlitePool, text: &str, filters: &Filters) -> Result<Found, String> {
    let terms = query::parse(text);
    let expression = query::fts_expression(&terms);
    if expression.is_none() && filters.is_empty() {
        return Ok(Found::default());
    }

    let mut conditions: Vec<&str> = Vec::new();
    let from = filters.from.as_deref().and_then(|d| day_start_utc(d, 0));
    let to = filters.to.as_deref().and_then(|d| day_start_utc(d, 1));
    let source = filters
        .source
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if expression.is_some() {
        conditions.push("fork_search MATCH ?");
    }
    if from.is_some() {
        conditions.push("d.started_at >= ?");
    }
    if to.is_some() {
        conditions.push("d.started_at < ?");
    }
    if source.is_some() {
        conditions.push("d.source = ?");
    }
    if filters.has_summary.is_some() {
        conditions.push("d.has_summary = ?");
    }
    // Pick the best meetings first, then build snippets for those only -
    // snippets are the expensive part.
    let sql = if expression.is_some() {
        format!(
            "WITH top AS (
                SELECT fork_search.rowid AS id, bm25(fork_search, 10.0, 5.0, 3.0, 1.0) AS score
                FROM fork_search JOIN fork_search_docs d ON d.id = fork_search.rowid
                WHERE {conditions}
                ORDER BY score, d.started_at DESC
                LIMIT {limit}
             )
             SELECT d.meeting_id,
                    highlight(fork_search, 0, '{s}', '{e}'),
                    d.started_at, d.source, d.has_summary,
                    snippet(fork_search, 3, '{s}', '{e}', '…', 24),
                    snippet(fork_search, 2, '{s}', '{e}', '…', 24),
                    snippet(fork_search, 1, '{s}', '{e}', '…', 24)
             FROM top
             JOIN fork_search ON fork_search.rowid = top.id
             JOIN fork_search_docs d ON d.id = top.id
             WHERE fork_search MATCH ?
             ORDER BY top.score, d.started_at DESC",
            s = MARK_START,
            e = MARK_END,
            conditions = conditions.join(" AND "),
            limit = LIMIT + 1,
        )
    } else {
        format!(
            "SELECT d.meeting_id, fork_search.title, d.started_at, d.source, d.has_summary, '', '', ''
             FROM fork_search JOIN fork_search_docs d ON d.id = fork_search.rowid
             WHERE {conditions}
             ORDER BY d.started_at DESC
             LIMIT {limit}",
            conditions = conditions.join(" AND "),
            limit = LIMIT + 1,
        )
    };
    let mut q = sqlx::query_as::<_, Row>(&sql);
    if let Some(expression) = &expression {
        q = q.bind(expression);
    }
    if let Some(from) = &from {
        q = q.bind(from);
    }
    if let Some(to) = &to {
        q = q.bind(to);
    }
    if let Some(source) = source {
        q = q.bind(source);
    }
    if let Some(has_summary) = filters.has_summary {
        q = q.bind(has_summary);
    }
    if let Some(expression) = &expression {
        q = q.bind(expression);
    }
    let mut rows = q.fetch_all(pool).await.map_err(|e| e.to_string())?;
    let more = rows.len() as i64 > LIMIT;
    rows.truncate(LIMIT as usize);

    let mut hits = Vec::with_capacity(rows.len());
    for (meeting_id, title, started_at, source, has_summary, transcript, summary, attendees) in rows
    {
        let matched = |s: &str| s.contains(MARK_START);
        let (found_in, snippet) = if matched(&transcript) {
            ("transcript", transcript)
        } else if matched(&summary) {
            ("summary", summary)
        } else if matched(&attendees) {
            ("attendees", attendees)
        } else {
            ("title", String::new())
        };
        let line = if found_in == "transcript" {
            locate_line(pool, &meeting_id, &terms)
                .await
                .map_err(|e| e.to_string())?
        } else {
            None
        };
        hits.push(Hit {
            meeting_id,
            title,
            started_at,
            source,
            has_summary,
            found_in: found_in.to_string(),
            snippet: snippet.split_whitespace().collect::<Vec<_>>().join(" "),
            transcript_id: line.as_ref().map(|l| l.0.clone()),
            transcript_seconds: line.and_then(|l| l.1),
        });
    }
    Ok(Found { hits, more })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fork::export::store::test_support::*;

    fn plain(s: &str) -> String {
        s.replace(MARK_START, "[").replace(MARK_END, "]")
    }

    async fn library() -> SqlitePool {
        let pool = pool().await;
        insert_meeting(
            &pool,
            "m1",
            "Pricing review",
            "2026-11-01T10:30:00+00:00",
            None,
        )
        .await;
        insert_segment(&pool, "m1", 1, "Welcome everyone", Some(0.0), Some(4.0)).await;
        insert_segment(
            &pool,
            "m1",
            2,
            "The budget for Q3 is tight",
            Some(4.0),
            Some(9.0),
        )
        .await;
        insert_meeting(
            &pool,
            "m2",
            "Café catch-up",
            "2026-12-01T09:00:00+00:00",
            None,
        )
        .await;
        insert_segment(
            &pool,
            "m2",
            1,
            "We talked about hiring",
            Some(0.0),
            Some(5.0),
        )
        .await;
        insert_summary(
            &pool,
            "m2",
            "completed",
            Some(r#"{"markdown":"Agreed the budget for hiring two engineers."}"#),
        )
        .await;
        pool
    }

    #[tokio::test]
    async fn existing_and_new_meetings_are_indexed_and_found() {
        let pool = library().await;
        assert_eq!(sync(&pool).await, Ok(2));
        // Indexing a meeting for the first time stores its start time and
        // source, which flags it once more.
        assert_eq!(sync(&pool).await, Ok(2));
        assert_eq!(sync(&pool).await, Ok(0), "nothing changed, nothing to do");

        let found = search(&pool, "budget ", &Filters::default()).await.unwrap();
        assert_eq!(found.hits.len(), 2);
        let m1 = found.hits.iter().find(|h| h.meeting_id == "m1").unwrap();
        assert_eq!(m1.found_in, "transcript");
        assert_eq!(
            plain(&m1.snippet),
            "Welcome everyone The [budget] for Q3 is tight"
        );
        assert_eq!(m1.transcript_id.as_deref(), Some("transcript-m1-2"));
        assert_eq!(m1.transcript_seconds, Some(4.0));
        let m2 = found.hits.iter().find(|h| h.meeting_id == "m2").unwrap();
        assert_eq!(m2.found_in, "summary");
        assert!(m2.has_summary && !m1.has_summary);
        assert_eq!(m2.transcript_id, None);
    }

    #[tokio::test]
    async fn titles_prefixes_accents_and_words_in_different_places_match() {
        let pool = library().await;
        sync(&pool).await.unwrap();
        let ids = |found: Found| -> Vec<String> {
            found.hits.into_iter().map(|h| h.meeting_id).collect()
        };
        let none = Filters::default();

        let found = search(&pool, "pric", &none).await.unwrap();
        assert_eq!(plain(&found.hits[0].title), "[Pricing] review");
        assert_eq!(found.hits[0].found_in, "title");
        assert_eq!(
            ids(search(&pool, "cafe ", &none).await.unwrap()),
            vec!["m2"]
        );
        // One word in the title, the other in the transcript.
        assert_eq!(
            ids(search(&pool, "pricing budget", &none).await.unwrap()),
            vec!["m1"]
        );
        assert_eq!(
            ids(search(&pool, "\"budget for hiring\"", &none).await.unwrap()),
            vec!["m2"]
        );
        assert!(ids(search(&pool, "\"hiring budget\"", &none).await.unwrap()).is_empty());
        assert!(ids(search(&pool, "NEAR( * \"", &none).await.unwrap()).is_empty());
        assert!(ids(search(&pool, "", &none).await.unwrap()).is_empty());
    }

    #[tokio::test]
    async fn edits_and_deletions_reach_the_index() {
        let pool = library().await;
        sync(&pool).await.unwrap();
        let count = |pool: SqlitePool, text: &'static str| async move {
            sync(&pool).await.unwrap();
            search(&pool, text, &Filters::default())
                .await
                .unwrap()
                .hits
                .len()
        };

        sqlx::query("UPDATE transcripts SET transcript = 'The forecast is tight' WHERE id = 'transcript-m1-2'")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("UPDATE meetings SET title = 'Zebra planning' WHERE id = 'm1'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(count(pool.clone(), "forecast ").await, 1);
        assert_eq!(count(pool.clone(), "zebra ").await, 1);
        assert_eq!(
            count(pool.clone(), "budget ").await,
            1,
            "only the summary of m2 now"
        );

        sqlx::query("DELETE FROM summary_processes WHERE meeting_id = 'm2'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(count(pool.clone(), "budget ").await, 0);

        sqlx::query("DELETE FROM meetings WHERE id = 'm1'")
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(count(pool.clone(), "zebra ").await, 0);
        let docs: (i64,) = sqlx::query_as("SELECT COUNT(*) FROM fork_search_docs")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(docs.0, 1);
    }

    #[tokio::test]
    async fn filters_narrow_the_results_and_work_without_search_text() {
        let pool = library().await;
        sync(&pool).await.unwrap();
        let ids = |found: Found| -> Vec<String> {
            found.hits.into_iter().map(|h| h.meeting_id).collect()
        };

        let with_summary = Filters {
            has_summary: Some(true),
            ..Default::default()
        };
        assert_eq!(
            ids(search(&pool, "budget ", &with_summary).await.unwrap()),
            vec!["m2"]
        );
        assert_eq!(
            ids(search(&pool, "", &with_summary).await.unwrap()),
            vec!["m2"]
        );

        let november = Filters {
            from: Some("2026-10-20".into()),
            to: Some("2026-11-15".into()),
            ..Default::default()
        };
        assert_eq!(ids(search(&pool, "", &november).await.unwrap()), vec!["m1"]);

        let manual = Filters {
            source: Some("manual".into()),
            ..Default::default()
        };
        assert_eq!(
            ids(search(&pool, "", &manual).await.unwrap()),
            vec!["m2", "m1"],
            "newest first"
        );
        let zoom = Filters {
            source: Some("zoom".into()),
            ..Default::default()
        };
        assert!(ids(search(&pool, "budget ", &zoom).await.unwrap()).is_empty());
    }

    #[tokio::test]
    async fn template_preview_meetings_are_never_searchable() {
        let pool = library().await;
        insert_meeting(
            &pool,
            "fork-preview-x",
            "Budget preview",
            "2026-12-02T09:00:00+00:00",
            None,
        )
        .await;
        sync(&pool).await.unwrap();
        let found = search(&pool, "preview ", &Filters::default())
            .await
            .unwrap();
        assert!(found.hits.is_empty());
    }

    /// Speed check for the spec's "under 200ms on 1,000 meetings". Slow to set
    /// up, so run it on request:
    /// `cargo test --lib search_is_fast -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn search_is_fast_on_a_thousand_meetings() {
        use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
        let dir = tempfile::tempdir().unwrap();
        let options = SqliteConnectOptions::new()
            .filename(dir.path().join("speed.sqlite"))
            .create_if_missing(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .unwrap();
        sqlx::migrate!("./migrations").run(&pool).await.unwrap();

        const WORDS: [&str; 24] = [
            "budget", "pricing", "roadmap", "customer", "launch", "hiring", "design", "review",
            "quarter", "revenue", "feature", "deadline", "the", "we", "and", "to", "of", "that",
            "is", "for", "plan", "team", "next", "week",
        ];
        let mut seed: u64 = 42;
        let mut next = move || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        // 1,000 meetings x 300 lines x 12 words: about 30 minutes of talk each.
        let mut tx = pool.begin().await.unwrap();
        for m in 0..1000 {
            let id = format!("m{}", m);
            let day = chrono::Utc::now() - chrono::Duration::days(m as i64 % 700);
            sqlx::query(
                "INSERT INTO meetings (id, title, created_at, updated_at) VALUES (?, ?, ?, ?)",
            )
            .bind(&id)
            .bind(format!("Meeting {} {}", m, WORDS[next() % 12]))
            .bind(day.to_rfc3339())
            .bind(day.to_rfc3339())
            .execute(&mut *tx)
            .await
            .unwrap();
            for n in 0..300 {
                let mut line = String::new();
                for _ in 0..12 {
                    line.push_str(WORDS[next() % WORDS.len()]);
                    line.push(' ');
                }
                if m == 777 && n == 150 {
                    line.push_str("the xylophone contract");
                }
                sqlx::query(
                    "INSERT INTO transcripts (id, meeting_id, transcript, timestamp, audio_start_time, audio_end_time)
                     VALUES (?, ?, ?, '12:00:00', ?, ?)",
                )
                .bind(format!("{}-{}", id, n))
                .bind(&id)
                .bind(&line)
                .bind(n as f64 * 6.0)
                .bind(n as f64 * 6.0 + 6.0)
                .execute(&mut *tx)
                .await
                .unwrap();
            }
        }
        tx.commit().await.unwrap();

        let started = std::time::Instant::now();
        assert_eq!(sync(&pool).await, Ok(1000));
        println!("indexing 1,000 meetings: {:?}", started.elapsed());
        sync(&pool).await.unwrap();

        let mut slowest = std::time::Duration::ZERO;
        for text in [
            "xylophone",
            "budget pricing",
            "the",
            "\"budget for\"",
            "road",
            "meeting 500 ",
        ] {
            let started = std::time::Instant::now();
            let found = search(&pool, text, &Filters::default()).await.unwrap();
            let took = started.elapsed();
            slowest = slowest.max(took);
            println!(
                "{:>18}: {:>3} hits{} in {:?}",
                text,
                found.hits.len(),
                if found.more { "+" } else { "" },
                took
            );
        }
        let started = std::time::Instant::now();
        assert_eq!(sync(&pool).await, Ok(0));
        println!("check for changes before a search: {:?}", started.elapsed());
        assert!(
            slowest.as_millis() < 200,
            "slowest search took {:?}",
            slowest
        );
    }
}
