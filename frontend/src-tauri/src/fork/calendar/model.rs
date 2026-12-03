//! FORK: a calendar event as the rest of the app sees it (F3).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub name: Option<String>,
    pub email: Option<String>,
}

impl Person {
    /// "Name <email>", or whichever part is known.
    pub fn display(&self) -> String {
        match (&self.name, &self.email) {
            (Some(name), Some(email)) => format!("{} <{}>", name, email),
            (Some(name), None) => name.clone(),
            (None, Some(email)) => email.clone(),
            (None, None) => String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    /// Email address of the connected account this event came from.
    pub account: String,
    pub title: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub all_day: bool,
    /// I declined this event.
    pub declined: bool,
    pub cancelled: bool,
    pub description: Option<String>,
    pub organiser: Option<Person>,
    pub attendees: Vec<Person>,
    /// Every link found on the event (conference link, location, description).
    pub links: Vec<String>,
}

/// Longest agenda text kept with a meeting.
pub const MAX_DESCRIPTION_CHARS: usize = 2000;

impl Event {
    /// The link to join the call, if the event has one.
    pub fn conference_url(&self) -> Option<&str> {
        self.links
            .iter()
            .map(String::as_str)
            .find(|link| is_call_link(link))
    }

    /// The agenda, trimmed to [`MAX_DESCRIPTION_CHARS`].
    pub fn trimmed_description(&self) -> Option<String> {
        let text = self.description.as_deref()?.trim();
        if text.is_empty() {
            return None;
        }
        Some(text.chars().take(MAX_DESCRIPTION_CHARS).collect())
    }

    /// `#norecord` anywhere in the title or description.
    pub fn no_record(&self) -> bool {
        let tagged = |text: &str| text.to_ascii_lowercase().contains("#norecord");
        tagged(&self.title) || self.description.as_deref().map(tagged).unwrap_or(false)
    }
}

/// A Zoom, Google Meet or Slack call link.
pub fn is_call_link(link: &str) -> bool {
    let lower = link.to_ascii_lowercase();
    lower.contains("meet.google.com/")
        || lower.contains("zoom.us/j/")
        || lower.contains("zoom.us/w/")
        || lower.contains("zoom.us/my/")
        || lower.contains("zoom.us/wc/")
        || lower.contains("slack.com/huddle")
        || (lower.contains("app.slack.com/") && lower.contains("huddle"))
}

/// Pulls `http(s)://` links out of free text (location, description, HTML).
pub fn links_in(text: &str) -> Vec<String> {
    let mut links = Vec::new();
    let mut rest = text;
    while let Some(index) = rest.find("http") {
        let candidate = &rest[index..];
        if candidate.starts_with("https://") || candidate.starts_with("http://") {
            let end = candidate
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']')
                })
                .unwrap_or(candidate.len());
            let link = candidate[..end].trim_end_matches(['.', ',', ';']);
            if link.len() > "https://".len() && !links.iter().any(|known| known == link) {
                links.push(link.to_string());
            }
            rest = &candidate[end..];
        } else {
            rest = &candidate[4..];
        }
    }
    links
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_found_in_text_and_html() {
        assert_eq!(
            links_in("Join: https://zoom.us/j/123?pwd=abc. Or <a href=\"https://meet.google.com/abc-defg-hij\">Meet</a> (https://example.com/x), http oddity"),
            vec!["https://zoom.us/j/123?pwd=abc", "https://meet.google.com/abc-defg-hij", "https://example.com/x"]
        );
        assert!(links_in("no links here").is_empty());
    }

    #[test]
    fn call_links_are_recognised() {
        for link in [
            "https://meet.google.com/abc-defg-hij",
            "https://us02web.zoom.us/j/8123456789?pwd=x",
            "https://app.zoom.us/wc/8123456789/join",
            "https://app.slack.com/huddle/T012/C034",
            "https://acme.slack.com/huddle/abc",
        ] {
            assert!(is_call_link(link), "{}", link);
        }
        assert!(!is_call_link("https://docs.google.com/document/d/1"));
        assert!(!is_call_link("https://zoom.us/pricing"));
    }

    fn event(title: &str, description: Option<&str>) -> Event {
        Event {
            id: "e".into(),
            account: "me@example.com".into(),
            title: title.into(),
            start: Utc::now(),
            end: Utc::now(),
            all_day: false,
            declined: false,
            cancelled: false,
            description: description.map(str::to_string),
            organiser: None,
            attendees: vec![],
            links: vec![],
        }
    }

    #[test]
    fn norecord_is_found_in_title_or_description_in_any_case() {
        assert!(event("1:1 #norecord", None).no_record());
        assert!(event("1:1", Some("Private.\n#NoRecord please")).no_record());
        assert!(!event("1:1", Some("record this")).no_record());
    }

    #[test]
    fn the_agenda_is_trimmed_to_2000_characters() {
        let long = "é".repeat(2500);
        assert_eq!(
            event("x", Some(&long))
                .trimmed_description()
                .unwrap()
                .chars()
                .count(),
            2000
        );
        assert_eq!(event("x", Some("  \n ")).trimmed_description(), None);
        assert_eq!(event("x", None).trimmed_description(), None);
    }

    #[test]
    fn people_are_shown_with_whatever_is_known() {
        let p = |n: Option<&str>, e: Option<&str>| {
            Person {
                name: n.map(Into::into),
                email: e.map(Into::into),
            }
            .display()
        };
        assert_eq!(p(Some("Ed"), Some("ed@example.com")), "Ed <ed@example.com>");
        assert_eq!(p(None, Some("ed@example.com")), "ed@example.com");
        assert_eq!(p(Some("Ed"), None), "Ed");
    }
}
