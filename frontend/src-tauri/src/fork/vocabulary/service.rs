//! FORK: where the vocabulary is used: Whisper's initial prompt, corrections
//! to stored transcripts, and the spelling reference for the summary model.

use std::path::PathBuf;
use std::sync::RwLock;

use serde::Serialize;
use sqlx::SqlitePool;
use tauri::{AppHandle, Manager, Runtime};

use super::correct::Corrector;
use super::settings::{self, Vocabulary};
use crate::state::AppState;

/// The saved vocabulary, for code that has no app handle (the engines).
static CURRENT: RwLock<Option<Vocabulary>> = RwLock::new(None);
/// Extra terms for the meeting being re-transcribed right now (its attendees).
static MEETING_TERMS: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// Whisper only reads the last ~224 tokens of its prompt.
const MAX_PROMPT_CHARS: usize = 600;
/// Email domains that say nothing about someone's company.
const PERSONAL_DOMAINS: [&str; 14] = [
    "gmail",
    "googlemail",
    "outlook",
    "hotmail",
    "live",
    "msn",
    "yahoo",
    "icloud",
    "me",
    "mac",
    "proton",
    "protonmail",
    "aol",
    "hey",
];

pub fn init<R: Runtime>(app: &AppHandle<R>) {
    remember(settings::load(app));
}

pub fn remember(vocabulary: Vocabulary) {
    if let Ok(mut current) = CURRENT.write() {
        *current = Some(vocabulary);
    }
}

pub fn current() -> Vocabulary {
    CURRENT
        .read()
        .ok()
        .and_then(|v| v.clone())
        .unwrap_or_default()
}

fn squashed(term: &str) -> String {
    term.chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
        .to_lowercase()
}

/// The user's terms followed by the meeting's own, without repeats. A term
/// the user wrote wins over the same word from the calendar ("Hustle Badger"
/// over "Hustlebadger").
pub fn merged(global: &[String], meeting: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for term in global.iter().chain(meeting) {
        let term = term.trim();
        if !term.is_empty() && !out.iter().any(|t| squashed(t) == squashed(term)) {
            out.push(term.to_string());
        }
    }
    out
}

/// "anna@hustlebadger.com" -> "Hustlebadger". `None` for personal addresses.
pub fn company_from_email(email: &str) -> Option<String> {
    let domain = email.trim().rsplit_once('@')?.1.to_lowercase();
    let labels: Vec<&str> = domain.split('.').filter(|l| !l.is_empty()).collect();
    if labels.len() < 2 {
        return None;
    }
    // "co.uk", "com.au"... : the name is one label further left.
    let second_level = ["co", "com", "org", "net", "ac", "gov"];
    let name = if labels.len() >= 3 && second_level.contains(&labels[labels.len() - 2]) {
        labels[labels.len() - 3]
    } else {
        labels[labels.len() - 2]
    };
    if name.len() < 2 || PERSONAL_DOMAINS.contains(&name) {
        return None;
    }
    let mut chars = name.chars();
    let first = chars.next()?;
    Some(first.to_uppercase().collect::<String>() + chars.as_str())
}

/// Names of the people invited to the meeting and their companies, from the
/// calendar event matched to it (F3).
pub async fn meeting_terms(pool: &SqlitePool, meeting_id: &str) -> Vec<String> {
    let event = match crate::fork::calendar::store::get(pool, meeting_id).await {
        Ok(Some(row)) => row.event,
        _ => None,
    };
    let Some(event) = event else {
        return Vec::new();
    };
    let mut terms = Vec::new();
    for person in event.organiser.iter().chain(event.attendees.iter()) {
        if let Some(name) = person.name.as_deref().map(str::trim) {
            // Calendars often put the email address in the name field.
            if !name.is_empty() && !name.contains('@') {
                terms.push(name.to_string());
            }
        }
        if let Some(company) = person.email.as_deref().and_then(company_from_email) {
            terms.push(company);
        }
    }
    merged(&[], &terms)
}

fn prompt_from(terms: &[String]) -> Option<String> {
    if terms.is_empty() {
        return None;
    }
    let mut prompt = String::from("Glossary: ");
    for (index, term) in terms.iter().enumerate() {
        let piece = if index == 0 {
            term.clone()
        } else {
            format!(", {}", term)
        };
        if prompt.chars().count() + piece.chars().count() > MAX_PROMPT_CHARS {
            break;
        }
        prompt.push_str(&piece);
    }
    prompt.push('.');
    Some(prompt)
}

/// The initial prompt for Whisper: the vocabulary as a glossary.
pub fn whisper_prompt() -> Option<String> {
    let meeting = MEETING_TERMS.read().map(|t| t.clone()).unwrap_or_default();
    prompt_from(&merged(&current().terms, &meeting))
}

/// While this is alive, Whisper also gets the given meeting's own terms.
pub struct MeetingTermsGuard;

impl Drop for MeetingTermsGuard {
    fn drop(&mut self) {
        if let Ok(mut terms) = MEETING_TERMS.write() {
            terms.clear();
        }
    }
}

/// Call when a re-transcription of `meeting_id` starts; keep the result until
/// it ends.
pub async fn for_retranscription(pool: &SqlitePool, meeting_id: &str) -> MeetingTermsGuard {
    let found = meeting_terms(pool, meeting_id).await;
    if let Ok(mut terms) = MEETING_TERMS.write() {
        *terms = found;
    }
    MeetingTermsGuard
}

/// Text added to the summary prompt so the model spells names correctly.
pub async fn summary_reference(pool: &SqlitePool, meeting_id: &str) -> Option<String> {
    let terms = merged(&current().terms, &meeting_terms(pool, meeting_id).await);
    if terms.is_empty() {
        return None;
    }
    Some(format!(
        "Spelling reference: if any of these names or terms come up, spell them exactly like this, \
         even where the transcript spells them differently. Do not mention this list.\n{}",
        terms
            .iter()
            .map(|t| format!("- {}", t))
            .collect::<Vec<_>>()
            .join("\n")
    ))
}

/// Applies the correction pairs to one meeting's stored transcript. Returns
/// how many replacements were made.
pub async fn correct_meeting(
    pool: &SqlitePool,
    vocabulary: &Vocabulary,
    meeting_id: &str,
) -> Result<usize, String> {
    let Some(corrector) = Corrector::new(&vocabulary.corrections) else {
        return Ok(0);
    };
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT id, transcript FROM transcripts WHERE meeting_id = ?")
            .bind(meeting_id)
            .fetch_all(pool)
            .await
            .map_err(|e| format!("Could not read the transcript: {}", e))?;
    let mut total = 0;
    let mut tx = pool.begin().await.map_err(|e| e.to_string())?;
    for (id, text) in rows {
        let (corrected, count) = corrector.apply(&text);
        if count > 0 {
            sqlx::query("UPDATE transcripts SET transcript = ? WHERE id = ?")
                .bind(&corrected)
                .bind(&id)
                .execute(&mut *tx)
                .await
                .map_err(|e| format!("Could not update the transcript: {}", e))?;
            total += count;
        }
    }
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(total)
}

fn pool<R: Runtime>(app: &AppHandle<R>) -> Option<SqlitePool> {
    app.try_state::<AppState>()
        .map(|state| state.db_manager.pool().clone())
}

/// A meeting's transcript was just written (recording saved, audio imported,
/// re-transcribed): apply the correction pairs to it.
pub async fn transcript_written<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    let Some(pool) = pool(app) else { return };
    match correct_meeting(&pool, &current(), meeting_id).await {
        Ok(0) => {}
        Ok(n) => log::info!("Vocabulary: {} correction(s) in meeting {}", n, meeting_id),
        Err(e) => log::error!(
            "Vocabulary: could not correct meeting {}: {}",
            meeting_id,
            e
        ),
    }
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ApplyReport {
    pub meetings_changed: usize,
    pub corrections: usize,
    /// The database copy made before anything was changed.
    pub backup: String,
}

async fn backup<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    let data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let dir = data.join("backups");
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Could not create the backups folder: {}", e))?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let dest = dir.join(format!(
        "meeting_minutes-before-vocabulary-{}.sqlite",
        stamp
    ));
    crate::fork::sqlite_snapshot::snapshot(&data.join(crate::fork::legacy_import::DB_FILE), &dest)
        .await?;
    Ok(dest)
}

/// "Apply to past meetings": backs the database up, then applies the
/// correction pairs to every stored transcript and updates the changed
/// meetings' files. Summaries are not regenerated.
pub async fn apply_to_past<R: Runtime>(app: &AppHandle<R>) -> Result<ApplyReport, String> {
    let pool = pool(app).ok_or("The database is not ready yet.")?;
    let vocabulary = settings::load(app);
    if vocabulary.corrections.is_empty() {
        return Err("Add at least one “heard as → correct spelling” pair first.".to_string());
    }
    let backup = backup(app).await?;
    let ids = crate::fork::export::store::all_meeting_ids(&pool)
        .await
        .map_err(|e| e.to_string())?;
    let mut report = ApplyReport {
        backup: backup.to_string_lossy().to_string(),
        ..Default::default()
    };
    for id in ids {
        let count = correct_meeting(&pool, &vocabulary, &id).await?;
        if count > 0 {
            report.meetings_changed += 1;
            report.corrections += count;
            crate::fork::export::hooks::meeting_edited(app, &id);
        }
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::super::settings::Correction;
    use super::{company_from_email, correct_meeting, meeting_terms, merged, prompt_from};
    use super::{Vocabulary, MAX_PROMPT_CHARS};
    use crate::fork::export::store::test_support::*;

    #[test]
    fn companies_come_from_work_email_domains_only() {
        assert_eq!(
            company_from_email("anna@hustlebadger.com").as_deref(),
            Some("Hustlebadger")
        );
        assert_eq!(
            company_from_email("bob@mail.neurally.co.uk").as_deref(),
            Some("Neurally")
        );
        assert_eq!(company_from_email("me@gmail.com"), None);
        assert_eq!(company_from_email("me@yahoo.co.uk"), None);
        assert_eq!(company_from_email("not an email"), None);
        assert_eq!(company_from_email("x@localhost"), None);
    }

    #[test]
    fn the_users_spelling_wins_and_nothing_is_repeated() {
        let global = vec!["Hustle Badger".to_string(), "Claude".to_string()];
        let meeting = vec![
            "Hustlebadger".to_string(),
            "Anna Lee".to_string(),
            "claude".to_string(),
            " ".to_string(),
        ];
        assert_eq!(
            merged(&global, &meeting),
            vec!["Hustle Badger", "Claude", "Anna Lee"]
        );
    }

    #[test]
    fn the_whisper_prompt_is_a_short_glossary() {
        assert_eq!(prompt_from(&[]), None);
        assert_eq!(
            prompt_from(&["Neurally".to_string(), "Hustle Badger".to_string()]).as_deref(),
            Some("Glossary: Neurally, Hustle Badger.")
        );
        let many: Vec<String> = (0..500).map(|i| format!("Term{}", i)).collect();
        let prompt = prompt_from(&many).unwrap();
        assert!(
            prompt.chars().count() <= MAX_PROMPT_CHARS + 1,
            "{}",
            prompt.len()
        );
        assert!(prompt.ends_with('.'));
    }

    #[tokio::test]
    async fn stored_transcripts_are_corrected_once() {
        let pool = pool().await;
        insert_meeting(&pool, "m1", "A", "2026-12-03T14:35:00+00:00", None).await;
        insert_segment(&pool, "m1", 1, "we met neuraly today", Some(0.0), Some(5.0)).await;
        insert_segment(&pool, "m1", 2, "nothing to fix", Some(5.0), Some(9.0)).await;
        let vocabulary = Vocabulary {
            terms: vec![],
            corrections: vec![Correction {
                heard: "neuraly".into(),
                correct: "Neurally".into(),
            }],
        };

        assert_eq!(correct_meeting(&pool, &vocabulary, "m1").await, Ok(1));
        let texts: Vec<(String,)> = sqlx::query_as(
            "SELECT transcript FROM transcripts WHERE meeting_id = 'm1' ORDER BY rowid",
        )
        .fetch_all(&pool)
        .await
        .unwrap();
        assert_eq!(texts[0].0, "we met Neurally today");
        assert_eq!(texts[1].0, "nothing to fix");
        assert_eq!(
            correct_meeting(&pool, &vocabulary, "m1").await,
            Ok(0),
            "running it again changes nothing"
        );
        assert_eq!(
            correct_meeting(&pool, &Vocabulary::default(), "m1").await,
            Ok(0)
        );
    }

    #[tokio::test]
    async fn a_meeting_without_a_calendar_event_has_no_terms_of_its_own() {
        let pool = pool().await;
        insert_meeting(&pool, "m1", "A", "2026-12-03T14:35:00+00:00", None).await;
        assert!(meeting_terms(&pool, "m1").await.is_empty());
    }
}
