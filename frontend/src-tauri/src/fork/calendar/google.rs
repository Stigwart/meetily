//! FORK: talks to Google - sign-in (OAuth for desktop apps, with PKCE and a
//! one-time local address) and read-only calendar requests. Tokens are never
//! logged.

use std::time::Duration;

use base64::Engine;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::model::{links_in, Attachment, Event, Person};

const AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const USERINFO_URL: &str = "https://openidconnect.googleapis.com/v1/userinfo";
const EVENTS_URL: &str = "https://www.googleapis.com/calendar/v3/calendars/primary/events";
/// Read-only access to events, plus the account's email address.
const SCOPES: &str = "https://www.googleapis.com/auth/calendar.events.readonly email";
const HTTP_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the sign-in page may stay open in the browser.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

/// The "Desktop app" OAuth client created in Google Cloud (decision P3-1).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClientCredentials {
    pub client_id: String,
    pub client_secret: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GoogleError {
    /// Google no longer accepts the saved sign-in; the user must sign in again.
    SignInExpired,
    /// Network problem, timeout, or an unexpected answer.
    Other(String),
}

impl std::fmt::Display for GoogleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GoogleError::SignInExpired => write!(f, "the Google sign-in has expired"),
            GoogleError::Other(reason) => write!(f, "{}", reason),
        }
    }
}

fn http() -> Result<reqwest::Client, GoogleError> {
    reqwest::Client::builder()
        .timeout(HTTP_TIMEOUT)
        .build()
        .map_err(|e| GoogleError::Other(e.to_string()))
}

fn random_token(bytes: usize) -> String {
    use rand::RngCore;
    let mut buffer = vec![0u8; bytes];
    rand::thread_rng().fill_bytes(&mut buffer);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(buffer)
}

fn challenge_for(verifier: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn auth_url(client_id: &str, redirect_uri: &str, challenge: &str, state: &str) -> String {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("response_type", "code")
        .append_pair("scope", SCOPES)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", state)
        // Both are needed for Google to hand out a long-lived sign-in.
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent select_account")
        .finish();
    format!("{}?{}", AUTH_URL, query)
}

/// Reads the answer Google sends back to the local address:
/// `GET /?code=...&state=... HTTP/1.1`.
fn parse_callback(request_line: &str, expected_state: &str) -> Result<String, String> {
    let path = request_line
        .split_whitespace()
        .nth(1)
        .ok_or("Unexpected answer from the browser")?;
    let query = path.split_once('?').map(|(_, q)| q).unwrap_or("");
    let mut code = None;
    let mut state = None;
    let mut error = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "code" => code = Some(value.to_string()),
            "state" => state = Some(value.to_string()),
            "error" => error = Some(value.to_string()),
            _ => {}
        }
    }
    if let Some(error) = error {
        return Err(if error == "access_denied" {
            "Sign-in was cancelled".to_string()
        } else {
            format!("Google refused the sign-in ({})", error)
        });
    }
    if state.as_deref() != Some(expected_state) {
        return Err("The sign-in answer did not match this request".to_string());
    }
    code.filter(|code| !code.is_empty())
        .ok_or_else(|| "Google sent no sign-in code".to_string())
}

const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Notewright</title><body style=\"font-family:-apple-system,sans-serif;text-align:center;margin-top:20vh\"><h2>MESSAGE</h2><p>You can close this tab and go back to Notewright.</p>";

/// Waits for the browser to come back to the local address. Blocking.
fn wait_for_callback(
    listener: std::net::TcpListener,
    expected_state: String,
) -> Result<String, String> {
    use std::io::{BufRead, BufReader, Write};

    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let started = std::time::Instant::now();
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let mut line = String::new();
                let _ = BufReader::new(&stream).read_line(&mut line);
                // Browsers also ask for /favicon.ico; only the real answer counts.
                if !line.contains("code=") && !line.contains("error=") {
                    let _ = stream.write_all(
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    );
                    continue;
                }
                let result = parse_callback(&line, &expected_state);
                let message = if result.is_ok() {
                    "Google Calendar is connected"
                } else {
                    "Sign-in did not complete"
                };
                let body = DONE_PAGE.replace("MESSAGE", message);
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    )
                    .as_bytes(),
                );
                return result;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if started.elapsed() >= SIGN_IN_TIMEOUT {
                    return Err("Sign-in timed out. Please try again.".to_string());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: Option<String>,
    refresh_token: Option<String>,
    expires_in: Option<u64>,
    error: Option<String>,
    error_description: Option<String>,
}

async fn token_request(form: &[(&str, &str)]) -> Result<TokenResponse, GoogleError> {
    let response = http()?
        .post(TOKEN_URL)
        .form(form)
        .send()
        .await
        .map_err(|e| GoogleError::Other(format!("Could not reach Google: {}", e.without_url())))?;
    let parsed: TokenResponse = response.json().await.map_err(|e| {
        GoogleError::Other(format!(
            "Unexpected answer from Google: {}",
            e.without_url()
        ))
    })?;
    match parsed.error.as_deref() {
        None => Ok(parsed),
        Some("invalid_grant") => Err(GoogleError::SignInExpired),
        Some("invalid_client") | Some("unauthorized_client") => Err(GoogleError::Other(
            "Google did not accept the client ID or secret. Check them in Settings → Calendar."
                .to_string(),
        )),
        Some(other) => Err(GoogleError::Other(format!(
            "Google refused the request ({}{})",
            other,
            parsed
                .error_description
                .as_deref()
                .map(|d| format!(": {}", d))
                .unwrap_or_default()
        ))),
    }
}

/// A finished sign-in.
pub struct SignedIn {
    pub email: String,
    pub refresh_token: String,
}

/// Opens Google's sign-in page in the browser and waits for the result.
pub async fn sign_in(client: &ClientCredentials) -> Result<SignedIn, String> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| format!("Could not start the sign-in: {}", e))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect_uri = format!("http://127.0.0.1:{}", port);
    let verifier = random_token(48);
    let state = random_token(16);
    let url = auth_url(
        &client.client_id,
        &redirect_uri,
        &challenge_for(&verifier),
        &state,
    );
    open::that(&url).map_err(|e| format!("Could not open the browser: {}", e))?;

    let code = tokio::task::spawn_blocking(move || wait_for_callback(listener, state))
        .await
        .map_err(|e| e.to_string())??;

    let tokens = token_request(&[
        ("client_id", client.client_id.as_str()),
        ("client_secret", client.client_secret.as_str()),
        ("code", code.as_str()),
        ("code_verifier", verifier.as_str()),
        ("grant_type", "authorization_code"),
        ("redirect_uri", redirect_uri.as_str()),
    ])
    .await
    .map_err(|e| e.to_string())?;
    let access_token = tokens.access_token.ok_or("Google sent no access token")?;
    let refresh_token = tokens
        .refresh_token
        .ok_or("Google did not grant long-term access. Remove Notewright at myaccount.google.com/permissions and try again.")?;

    let info: Value = http()
        .map_err(|e| e.to_string())?
        .get(USERINFO_URL)
        .bearer_auth(&access_token)
        .send()
        .await
        .map_err(|e| format!("Could not reach Google: {}", e.without_url()))?
        .json()
        .await
        .map_err(|e| format!("Unexpected answer from Google: {}", e.without_url()))?;
    let email = info
        .get("email")
        .and_then(Value::as_str)
        .filter(|email| !email.is_empty())
        .ok_or("Google did not say which account signed in")?
        .to_string();
    Ok(SignedIn {
        email,
        refresh_token,
    })
}

/// A short-lived access token and how long it lasts.
pub async fn access_token(
    client: &ClientCredentials,
    refresh_token: &str,
) -> Result<(String, Duration), GoogleError> {
    let tokens = token_request(&[
        ("client_id", client.client_id.as_str()),
        ("client_secret", client.client_secret.as_str()),
        ("refresh_token", refresh_token),
        ("grant_type", "refresh_token"),
    ])
    .await?;
    let token = tokens
        .access_token
        .ok_or_else(|| GoogleError::Other("Google sent no access token".to_string()))?;
    Ok((
        token,
        Duration::from_secs(tokens.expires_in.unwrap_or(3600)),
    ))
}

/// Events on the account's main calendar between two times.
pub async fn events(
    access_token: &str,
    account: &str,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Result<Vec<Event>, GoogleError> {
    let response = http()?
        .get(EVENTS_URL)
        .bearer_auth(access_token)
        .query(&[
            ("timeMin", from.to_rfc3339()),
            ("timeMax", to.to_rfc3339()),
            ("singleEvents", "true".to_string()),
            ("orderBy", "startTime".to_string()),
            ("maxResults", "250".to_string()),
        ])
        .send()
        .await
        .map_err(|e| {
            GoogleError::Other(format!(
                "Could not reach Google Calendar: {}",
                e.without_url()
            ))
        })?;
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(GoogleError::SignInExpired);
    }
    if !status.is_success() {
        return Err(GoogleError::Other(format!(
            "Google Calendar answered with error {}",
            status.as_u16()
        )));
    }
    let body: Value = response.json().await.map_err(|e| {
        GoogleError::Other(format!(
            "Unexpected answer from Google Calendar: {}",
            e.without_url()
        ))
    })?;
    Ok(parse_events(&body, account))
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn person(value: &Value) -> Person {
    Person {
        name: text(value, "displayName"),
        email: text(value, "email"),
    }
}

/// `{ "dateTime": ... }` for timed events, `{ "date": ... }` for all-day ones.
fn time(value: Option<&Value>) -> Option<(DateTime<Utc>, bool)> {
    let value = value?;
    if let Some(stamp) = value.get("dateTime").and_then(Value::as_str) {
        return DateTime::parse_from_rfc3339(stamp)
            .ok()
            .map(|t| (t.with_timezone(&Utc), false));
    }
    let date = NaiveDate::parse_from_str(value.get("date")?.as_str()?, "%Y-%m-%d").ok()?;
    Some((date.and_hms_opt(0, 0, 0)?.and_utc(), true))
}

fn parse_event(item: &Value, account: &str) -> Option<Event> {
    // Working-location and out-of-office entries are not meetings.
    if matches!(
        item.get("eventType").and_then(Value::as_str),
        Some("workingLocation") | Some("outOfOffice")
    ) {
        return None;
    }
    let id = text(item, "id")?;
    let (start, all_day) = time(item.get("start"))?;
    let (end, _) = time(item.get("end"))?;
    let attendees: Vec<&Value> = item
        .get("attendees")
        .and_then(Value::as_array)
        .map(|a| a.iter().collect())
        .unwrap_or_default();
    let declined = attendees.iter().any(|a| {
        a.get("self").and_then(Value::as_bool).unwrap_or(false)
            && a.get("responseStatus").and_then(Value::as_str) == Some("declined")
    });

    let mut links: Vec<String> = Vec::new();
    let mut add = |link: String| {
        if !links.contains(&link) {
            links.push(link);
        }
    };
    if let Some(link) = text(item, "hangoutLink") {
        add(link);
    }
    if let Some(points) = item
        .pointer("/conferenceData/entryPoints")
        .and_then(Value::as_array)
    {
        for point in points {
            if let Some(link) = text(point, "uri").filter(|uri| uri.starts_with("http")) {
                add(link);
            }
        }
    }
    let description = text(item, "description");
    for source in [text(item, "location"), description.clone()]
        .into_iter()
        .flatten()
    {
        for link in links_in(&source) {
            add(link);
        }
    }

    Some(Event {
        id,
        account: account.to_string(),
        title: text(item, "summary").unwrap_or_else(|| "(No title)".to_string()),
        start,
        end,
        all_day,
        declined,
        cancelled: item.get("status").and_then(Value::as_str) == Some("cancelled"),
        description,
        organiser: item
            .get("organizer")
            .map(person)
            .filter(|p| p.name.is_some() || p.email.is_some()),
        attendees: attendees
            .iter()
            // Rooms and other resources are not people.
            .filter(|a| !a.get("resource").and_then(Value::as_bool).unwrap_or(false))
            .map(|a| person(a))
            .filter(|p| p.name.is_some() || p.email.is_some())
            .collect(),
        links,
        attachments: item
            .get("attachments")
            .and_then(Value::as_array)
            .map(|files| {
                files
                    .iter()
                    .filter_map(|file| {
                        let url = text(file, "fileUrl")?;
                        Some(Attachment {
                            title: text(file, "title").unwrap_or_else(|| url.clone()),
                            url,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
    })
}

/// Turns Google's `events.list` answer into events. Entries that cannot be
/// read are skipped.
pub fn parse_events(body: &Value, account: &str) -> Vec<Event> {
    body.get("items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| parse_event(item, account))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_sign_in_address_asks_for_read_only_access_with_pkce() {
        let url = auth_url(
            "id-123.apps.googleusercontent.com",
            "http://127.0.0.1:5123",
            "CHALLENGE",
            "STATE",
        );
        assert!(url.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"));
        for part in [
            "client_id=id-123.apps.googleusercontent.com",
            "redirect_uri=http%3A%2F%2F127.0.0.1%3A5123",
            "calendar.events.readonly",
            "code_challenge=CHALLENGE",
            "code_challenge_method=S256",
            "state=STATE",
            "access_type=offline",
        ] {
            assert!(url.contains(part), "{} missing from {}", part, url);
        }
        assert!(
            !url.contains("auth%2Fcalendar+") && !url.contains("auth%2Fcalendar&"),
            "no write access is requested"
        );
    }

    #[test]
    fn pkce_challenge_matches_the_published_example() {
        // RFC 7636, appendix B.
        assert_eq!(
            challenge_for("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
        assert_ne!(random_token(32), random_token(32));
    }

    #[test]
    fn the_browser_answer_is_checked() {
        assert_eq!(
            parse_callback("GET /?state=S&code=4%2FabC HTTP/1.1", "S").unwrap(),
            "4/abC"
        );
        assert!(parse_callback("GET /?state=OTHER&code=x HTTP/1.1", "S")
            .unwrap_err()
            .contains("did not match"));
        assert_eq!(
            parse_callback("GET /?error=access_denied&state=S HTTP/1.1", "S").unwrap_err(),
            "Sign-in was cancelled"
        );
        assert!(parse_callback("GET /?state=S HTTP/1.1", "S").is_err());
        assert!(parse_callback("", "S").is_err());
    }

    #[test]
    fn google_events_are_read() {
        let body = json!({ "items": [
            {
                "id": "evt1", "status": "confirmed", "summary": "Weekly sync",
                "description": "Agenda: <a href=\"https://docs.google.com/document/d/1\">doc</a>",
                "location": "https://us02web.zoom.us/j/123",
                "start": { "dateTime": "2026-12-03T14:00:00+01:00" },
                "end": { "dateTime": "2026-12-03T14:30:00+01:00" },
                "hangoutLink": "https://meet.google.com/abc-defg-hij",
                "attachments": [ { "title": "Q4 plan", "fileUrl": "https://docs.google.com/document/d/9", "mimeType": "application/vnd.google-apps.document" } ],
                "conferenceData": { "entryPoints": [
                    { "entryPointType": "video", "uri": "https://meet.google.com/abc-defg-hij" },
                    { "entryPointType": "phone", "uri": "tel:+1-555-0100" }
                ]},
                "organizer": { "email": "ed@example.com", "displayName": "Ed Biden" },
                "attendees": [
                    { "email": "me@example.com", "self": true, "responseStatus": "accepted" },
                    { "email": "ed@example.com", "displayName": "Ed Biden", "responseStatus": "accepted" },
                    { "email": "room@resource.calendar.google.com", "displayName": "Room 4", "resource": true }
                ]
            },
            { "id": "evt2", "summary": "Holiday", "start": { "date": "2026-12-03" }, "end": { "date": "2026-12-04" } },
            { "id": "evt3", "summary": "Declined", "start": { "dateTime": "2026-12-03T15:00:00Z" }, "end": { "dateTime": "2026-12-03T16:00:00Z" },
              "attendees": [ { "email": "me@example.com", "self": true, "responseStatus": "declined" } ] },
            { "id": "evt4", "eventType": "workingLocation", "start": { "date": "2026-12-03" }, "end": { "date": "2026-12-04" } },
            { "id": "evt5", "status": "cancelled", "start": { "dateTime": "2026-12-03T17:00:00Z" }, "end": { "dateTime": "2026-12-03T18:00:00Z" } },
            { "summary": "no id" }
        ]});
        let events = parse_events(&body, "me@example.com");
        assert_eq!(
            events.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
            vec!["evt1", "evt2", "evt3", "evt5"]
        );
        let first = &events[0];
        assert_eq!(first.title, "Weekly sync");
        assert_eq!(first.start.to_rfc3339(), "2026-12-03T13:00:00+00:00");
        assert!(!first.all_day && !first.declined && !first.cancelled);
        assert_eq!(
            first.organiser.as_ref().unwrap().display(),
            "Ed Biden <ed@example.com>"
        );
        assert_eq!(first.attendees.len(), 2, "the room is not an attendee");
        assert_eq!(
            first.links,
            vec![
                "https://meet.google.com/abc-defg-hij",
                "https://us02web.zoom.us/j/123",
                "https://docs.google.com/document/d/1"
            ]
        );
        assert_eq!(
            first.conference_url(),
            Some("https://meet.google.com/abc-defg-hij")
        );
        assert_eq!(
            first.attachments,
            vec![Attachment {
                title: "Q4 plan".into(),
                url: "https://docs.google.com/document/d/9".into()
            }]
        );
        assert!(events[1].all_day);
        assert!(events[2].declined);
        assert!(events[3].cancelled);
        assert_eq!(events[3].title, "(No title)");
        assert!(parse_events(&json!({}), "me@example.com").is_empty());
    }
}
