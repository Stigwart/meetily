//! FORK: the calendar feature's moving parts - connected accounts, fetching
//! events, matching saved meetings, retrying, and the `#norecord` check.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{DateTime, Duration as ChronoDuration, Local, TimeZone, Utc};
use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_store::StoreExt;

use super::apply;
use super::google::{self, ClientCredentials, GoogleError};
use super::keychain;
use super::matching::{self, Recording};
use super::model::Event;
use super::store::{self, STATUS_CLEARED, STATUS_MATCHED, STATUS_NONE};
use crate::state::AppState;

/// Frontend event: a meeting's calendar details (and maybe its title) changed.
pub const EVENT_UPDATED: &str = "fork-calendar-updated";

const STORE_FILE: &str = "calendar_settings.json";
const STORE_KEY: &str = "accounts";
/// Events are fetched this far either side of a recording.
const FETCH_MARGIN_HOURS: i64 = 12;
const RETRY_EVERY: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub email: String,
    /// Google no longer accepts the saved sign-in.
    #[serde(default)]
    pub needs_sign_in: bool,
}

/// Secrets read from the Keychain are kept in memory so macOS asks at most
/// once per launch. Access tokens last about an hour.
#[derive(Default)]
struct Cache {
    client: Option<ClientCredentials>,
    refresh_tokens: HashMap<String, String>,
    access_tokens: HashMap<String, (String, Instant)>,
}

static CACHE: Lazy<Mutex<Cache>> = Lazy::new(|| Mutex::new(Cache::default()));
/// One meeting is matched at a time, so the summary can wait for it.
static MATCH_LOCK: Lazy<tokio::sync::Mutex<()>> = Lazy::new(|| tokio::sync::Mutex::new(()));

fn cache() -> std::sync::MutexGuard<'static, Cache> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

fn pool<R: Runtime>(app: &AppHandle<R>) -> Option<SqlitePool> {
    app.try_state::<AppState>()
        .map(|state| state.db_manager.pool().clone())
}

fn notify<R: Runtime>(app: &AppHandle<R>, title: &str, body: &str) {
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        log::warn!("Could not show calendar notification: {}", e);
    }
}

pub fn accounts<R: Runtime>(app: &AppHandle<R>) -> Vec<Account> {
    app.store(STORE_FILE)
        .ok()
        .and_then(|store| store.get(STORE_KEY))
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

fn save_accounts<R: Runtime>(app: &AppHandle<R>, accounts: &[Account]) -> Result<(), String> {
    let store = app.store(STORE_FILE).map_err(|e| e.to_string())?;
    store.set(
        STORE_KEY,
        serde_json::to_value(accounts).map_err(|e| e.to_string())?,
    );
    store.save().map_err(|e| e.to_string())
}

fn set_needs_sign_in<R: Runtime>(app: &AppHandle<R>, email: &str, needs: bool) -> bool {
    let mut list = accounts(app);
    let mut changed = false;
    for account in list
        .iter_mut()
        .filter(|a| a.email.eq_ignore_ascii_case(email))
    {
        changed |= account.needs_sign_in != needs;
        account.needs_sign_in = needs;
    }
    if changed {
        let _ = save_accounts(app, &list);
    }
    changed
}

async fn keychain_get(key: String) -> Result<Option<String>, String> {
    tokio::task::spawn_blocking(move || keychain::get(&key))
        .await
        .map_err(|e| e.to_string())?
}

/// The Google client ID and secret pasted into Settings, if any.
pub async fn client() -> Result<Option<ClientCredentials>, String> {
    if let Some(client) = cache().client.clone() {
        return Ok(Some(client));
    }
    let Some(json) = keychain_get(keychain::KEY_CLIENT.to_string()).await? else {
        return Ok(None);
    };
    let client: ClientCredentials = serde_json::from_str(&json).map_err(|_| {
        "The saved Google client details are damaged; enter them again.".to_string()
    })?;
    cache().client = Some(client.clone());
    Ok(Some(client))
}

pub async fn set_client(client_id: &str, client_secret: &str) -> Result<(), String> {
    let client = ClientCredentials {
        client_id: client_id.trim().to_string(),
        client_secret: client_secret.trim().to_string(),
    };
    if !client.client_id.ends_with(".apps.googleusercontent.com") {
        return Err("That does not look like a Google client ID (it should end with .apps.googleusercontent.com).".to_string());
    }
    if client.client_secret.is_empty() {
        return Err("The client secret is empty.".to_string());
    }
    let json = serde_json::to_string(&client).map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || keychain::set(keychain::KEY_CLIENT, &json))
        .await
        .map_err(|e| e.to_string())??;
    let mut cache = cache();
    cache.client = Some(client);
    cache.access_tokens.clear();
    Ok(())
}

/// Signs in to one more Google account (opens the browser).
pub async fn connect<R: Runtime>(app: &AppHandle<R>) -> Result<Account, String> {
    let client = client()
        .await?
        .ok_or("Enter the Google client ID and secret first.")?;
    let signed_in = google::sign_in(&client).await?;
    let email = signed_in.email.clone();
    let key = keychain::account_key(&email);
    let token = signed_in.refresh_token.clone();
    tokio::task::spawn_blocking(move || keychain::set(&key, &token))
        .await
        .map_err(|e| e.to_string())??;
    {
        let mut cache = cache();
        cache
            .refresh_tokens
            .insert(email.to_ascii_lowercase(), signed_in.refresh_token);
        cache.access_tokens.remove(&email.to_ascii_lowercase());
    }
    let mut list = accounts(app);
    list.retain(|a| !a.email.eq_ignore_ascii_case(&email));
    let account = Account {
        email: email.clone(),
        needs_sign_in: false,
    };
    list.push(account.clone());
    save_accounts(app, &list)?;
    log::info!("Calendar: account connected ({} in total)", list.len());
    retry_pending(app);
    Ok(account)
}

pub async fn disconnect<R: Runtime>(app: &AppHandle<R>, email: &str) -> Result<(), String> {
    let key = keychain::account_key(email);
    tokio::task::spawn_blocking(move || keychain::delete(&key))
        .await
        .map_err(|e| e.to_string())??;
    {
        let mut cache = cache();
        cache.refresh_tokens.remove(&email.to_ascii_lowercase());
        cache.access_tokens.remove(&email.to_ascii_lowercase());
    }
    let mut list = accounts(app);
    list.retain(|a| !a.email.eq_ignore_ascii_case(email));
    save_accounts(app, &list)
}

async fn token_for(client: &ClientCredentials, email: &str) -> Result<String, GoogleError> {
    let key = email.to_ascii_lowercase();
    if let Some((token, expires)) = cache().access_tokens.get(&key).cloned() {
        if Instant::now() < expires {
            return Ok(token);
        }
    }
    let cached = cache().refresh_tokens.get(&key).cloned();
    let refresh = match cached {
        Some(token) => token,
        None => {
            let token = keychain_get(keychain::account_key(email))
                .await
                .map_err(GoogleError::Other)?
                .ok_or(GoogleError::SignInExpired)?;
            cache().refresh_tokens.insert(key.clone(), token.clone());
            token
        }
    };
    let (token, lifetime) = google::access_token(client, &refresh).await?;
    let expires = Instant::now() + lifetime.saturating_sub(Duration::from_secs(60));
    cache().access_tokens.insert(key, (token.clone(), expires));
    Ok(token)
}

/// Events from every connected account.
#[derive(Debug, Default)]
pub struct Fetched {
    pub events: Vec<Event>,
    /// Number of connected accounts.
    pub accounts: usize,
    /// Accounts that could not be read, with the reason.
    pub failures: Vec<(String, String)>,
}

impl Fetched {
    pub fn complete(&self) -> bool {
        self.failures.is_empty()
    }
}

pub async fn fetch<R: Runtime>(
    app: &AppHandle<R>,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Fetched {
    let list = accounts(app);
    let mut fetched = Fetched {
        accounts: list.len(),
        ..Default::default()
    };
    if list.is_empty() {
        return fetched;
    }
    let client = match client().await {
        Ok(Some(client)) => client,
        Ok(None) => {
            fetched.failures = list
                .iter()
                .map(|a| {
                    (
                        a.email.clone(),
                        "the Google client details are missing".to_string(),
                    )
                })
                .collect();
            return fetched;
        }
        Err(e) => {
            fetched.failures = list.iter().map(|a| (a.email.clone(), e.clone())).collect();
            return fetched;
        }
    };
    for account in &list {
        let result = match token_for(&client, &account.email).await {
            Ok(token) => google::events(&token, &account.email, from, to).await,
            Err(e) => Err(e),
        };
        match result {
            Ok(events) => {
                set_needs_sign_in(app, &account.email, false);
                fetched.events.extend(events);
            }
            Err(error) => {
                if error == GoogleError::SignInExpired {
                    cache()
                        .access_tokens
                        .remove(&account.email.to_ascii_lowercase());
                    if set_needs_sign_in(app, &account.email, true) {
                        notify(
                            app,
                            "Google Calendar needs you to sign in again",
                            &format!(
                                "Open Notewright → Settings → Calendar and reconnect {}.",
                                account.email
                            ),
                        );
                    }
                }
                log::warn!("Calendar: could not read an account: {}", error);
                fetched
                    .failures
                    .push((account.email.clone(), error.to_string()));
            }
        }
    }
    fetched
}

fn announce<R: Runtime>(app: &AppHandle<R>, meeting_id: &str, new_title: Option<&str>) {
    let _ = app.emit(
        EVENT_UPDATED,
        serde_json::json!({ "meeting_id": meeting_id, "title": new_title }),
    );
    // Exported files carry the title, attendees and agenda.
    crate::fork::export::hooks::meeting_edited(app, meeting_id);
}

/// Finds the calendar event for a saved meeting. With `force` a meeting that
/// was already looked at is matched again (never one the user cleared).
pub async fn match_meeting<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    meet_code: Option<String>,
    force: bool,
) {
    let _guard = MATCH_LOCK.lock().await;
    let Some(pool) = pool(app) else { return };
    match store::get(&pool, meeting_id).await {
        Ok(Some(row)) if row.status == STATUS_CLEARED => return,
        Ok(Some(row)) if !force && (row.status == STATUS_MATCHED || row.status == STATUS_NONE) => {
            return
        }
        _ => {}
    }
    let facts = match apply::facts(&pool, meeting_id, meet_code.clone()).await {
        Ok(Some(facts)) => facts,
        Ok(None) => return,
        Err(e) => {
            log::error!("Calendar: could not read meeting {}: {}", meeting_id, e);
            return;
        }
    };
    let margin = ChronoDuration::hours(FETCH_MARGIN_HOURS);
    let end = facts.recording.end.unwrap_or(facts.recording.start);
    let fetched = fetch(app, facts.recording.start - margin, end + margin).await;
    match apply::automatic(
        &pool,
        meeting_id,
        &fetched.events,
        fetched.complete(),
        meet_code,
    )
    .await
    {
        Ok(Some(outcome)) => {
            log::info!("Calendar: meeting {} -> {}", meeting_id, outcome.status);
            announce(app, meeting_id, outcome.new_title.as_deref());
        }
        Ok(None) => {}
        Err(e) => log::error!("Calendar: could not match meeting {}: {}", meeting_id, e),
    }
}

/// A meeting was deleted: forget its calendar details.
pub fn meeting_deleted<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) {
    let app = app.clone();
    let meeting_id = meeting_id.to_string();
    tauri::async_runtime::spawn(async move {
        let Some(pool) = pool(&app) else { return };
        if let Err(e) = store::delete(&pool, &meeting_id).await {
            log::warn!("Calendar: could not forget meeting {}: {}", meeting_id, e);
        }
    });
}

/// Tries again for meetings saved while the calendar could not be reached.
pub fn retry_pending<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if accounts(&app).is_empty() {
            return;
        }
        let Some(pool) = pool(&app) else { return };
        for meeting_id in store::pending_ids(&pool).await.unwrap_or_default() {
            match_meeting(&app, &meeting_id, None, true).await;
        }
    });
}

pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        loop {
            retry_pending(&app);
            tokio::time::sleep(RETRY_EVERY).await;
        }
    });
}

/// Meeting facts for the AI summary of this meeting (decision D6). Waits for
/// a match that is still in progress.
pub async fn summary_context(pool: &SqlitePool, meeting_id: &str) -> Option<String> {
    let _guard = tokio::time::timeout(Duration::from_secs(20), MATCH_LOCK.lock())
        .await
        .ok();
    super::details::load(pool, meeting_id)
        .await
        .map(|details| super::details::llm_context(&details))
}

/// Adds the "Meeting details" section to a freshly generated summary.
pub async fn with_details(pool: &SqlitePool, meeting_id: &str, markdown: &str) -> String {
    match super::details::load(pool, meeting_id).await {
        Some(details) => {
            super::details::insert_section(markdown, &super::details::markdown_section(&details))
        }
        None => markdown.to_string(),
    }
}

/// Events on the day of the meeting, for the picker on the meeting page.
pub async fn events_for_day<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
) -> Result<Vec<Event>, String> {
    let pool = pool(app).ok_or("The database is not ready")?;
    let facts = apply::facts(&pool, meeting_id, None)
        .await?
        .ok_or("Meeting not found")?;
    if accounts(app).is_empty() {
        return Err(
            "No Google Calendar is connected. Connect one in Settings → Calendar.".to_string(),
        );
    }
    let day = facts.recording.start.with_timezone(&Local).date_naive();
    let midnight = day
        .and_hms_opt(0, 0, 0)
        .and_then(|naive| Local.from_local_datetime(&naive).earliest())
        .ok_or("Could not work out the day")?;
    let from = midnight.with_timezone(&Utc);
    let fetched = fetch(app, from, from + ChronoDuration::hours(24)).await;
    if fetched.events.is_empty() && !fetched.complete() {
        return Err(format!(
            "Could not read the calendar: {}",
            fetched.failures[0].1
        ));
    }
    let mut events: Vec<Event> = fetched
        .events
        .into_iter()
        .filter(|e| !e.all_day && !e.cancelled)
        .collect();
    events.sort_by_key(|e| e.start);
    Ok(events)
}

pub async fn pick_event<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    event: &Event,
) -> Result<(), String> {
    let _guard = MATCH_LOCK.lock().await;
    let pool = pool(app).ok_or("The database is not ready")?;
    let outcome = apply::manual(&pool, meeting_id, event)
        .await?
        .ok_or("Meeting not found")?;
    announce(app, meeting_id, outcome.new_title.as_deref());
    Ok(())
}

pub async fn clear_event<R: Runtime>(app: &AppHandle<R>, meeting_id: &str) -> Result<(), String> {
    let _guard = MATCH_LOCK.lock().await;
    let pool = pool(app).ok_or("The database is not ready")?;
    apply::clear(&pool, meeting_id).await?;
    announce(app, meeting_id, None);
    Ok(())
}

/// May auto-record start for the call that is beginning now?
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Allowed,
    /// The matching event is tagged `#norecord`.
    NoRecord {
        event_title: String,
    },
    /// The calendar could not be read (decision P3-3: do not record).
    Unreachable {
        reason: String,
    },
}

/// Pure part of the `#norecord` check.
pub fn verdict(
    events: &[Event],
    complete: bool,
    failure: Option<&str>,
    now: DateTime<Utc>,
    meet_code: Option<String>,
) -> Verdict {
    let recording = Recording {
        start: now,
        end: None,
        meet_code,
    };
    match matching::find(events, &recording) {
        Some((event, _)) if event.no_record() => Verdict::NoRecord {
            event_title: event.title.clone(),
        },
        // A readable calendar already names this call's event: good enough.
        Some(_) => Verdict::Allowed,
        None if complete => Verdict::Allowed,
        None => Verdict::Unreachable {
            reason: failure
                .unwrap_or("the calendar could not be read")
                .to_string(),
        },
    }
}

pub async fn call_verdict<R: Runtime>(app: &AppHandle<R>, meet_code: Option<String>) -> Verdict {
    if accounts(app).is_empty() {
        return Verdict::Allowed;
    }
    let now = Utc::now();
    let fetched = fetch(
        app,
        now - ChronoDuration::hours(FETCH_MARGIN_HOURS),
        now + ChronoDuration::hours(FETCH_MARGIN_HOURS),
    )
    .await;
    verdict(
        &fetched.events,
        fetched.complete(),
        fetched.failures.first().map(|f| f.1.as_str()),
        now,
        meet_code,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as D;

    fn event(
        title: &str,
        start: DateTime<Utc>,
        description: Option<&str>,
        links: &[&str],
    ) -> Event {
        Event {
            id: title.into(),
            account: "me@example.com".into(),
            title: title.into(),
            start,
            end: start + D::minutes(30),
            all_day: false,
            declined: false,
            cancelled: false,
            description: description.map(Into::into),
            organiser: None,
            attendees: vec![],
            links: links.iter().map(|l| l.to_string()).collect(),
            attachments: vec![],
        }
    }

    #[test]
    fn norecord_on_the_matching_event_blocks_auto_record() {
        let now: DateTime<Utc> = "2026-12-03T14:00:00Z".parse().unwrap();
        let private = event(
            "1:1 with Ed",
            now,
            Some("#norecord"),
            &["https://meet.google.com/abc-defg-hij"],
        );
        let normal = event("Weekly sync", now, None, &["https://zoom.us/j/1"]);
        assert_eq!(
            verdict(
                &[private.clone()],
                true,
                None,
                now,
                Some("abc-defg-hij".into())
            ),
            Verdict::NoRecord {
                event_title: "1:1 with Ed".into()
            }
        );
        assert_eq!(
            verdict(&[normal.clone()], true, None, now, None),
            Verdict::Allowed
        );
        assert_eq!(
            verdict(&[], true, None, now, None),
            Verdict::Allowed,
            "no event at all: record"
        );
        // A #norecord event later in the day does not block this call.
        let later = event("Private #norecord", now + D::hours(3), None, &[]);
        assert_eq!(
            verdict(&[normal, later], true, None, now, None),
            Verdict::Allowed
        );
    }

    #[test]
    fn an_unreachable_calendar_blocks_auto_record() {
        let now: DateTime<Utc> = "2026-12-03T14:00:00Z".parse().unwrap();
        assert_eq!(
            verdict(&[], false, Some("no network"), now, None),
            Verdict::Unreachable {
                reason: "no network".into()
            }
        );
        // One account failed, but the other already shows this call's event.
        let seen = event("Weekly sync", now, None, &["https://zoom.us/j/1"]);
        assert_eq!(
            verdict(&[seen], false, Some("no network"), now, None),
            Verdict::Allowed
        );
        let tagged = event("Private #NoRecord", now, None, &[]);
        assert!(matches!(
            verdict(&[tagged], false, Some("no network"), now, None),
            Verdict::NoRecord { .. }
        ));
    }
}
