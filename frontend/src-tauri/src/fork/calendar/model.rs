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
    /// Files attached to the event (name and link; the contents are not read).
    #[serde(default)]
    pub attachments: Vec<Attachment>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub title: String,
    pub url: String,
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

    /// The agenda as plain text, trimmed to [`MAX_DESCRIPTION_CHARS`].
    pub fn trimmed_description(&self) -> Option<String> {
        let text = plain_text(self.description.as_deref()?);
        if text.is_empty() {
            return None;
        }
        Some(
            text.chars()
                .take(MAX_DESCRIPTION_CHARS)
                .collect::<String>()
                .trim_end()
                .to_string(),
        )
    }

    /// `#norecord` anywhere in the title or description.
    pub fn no_record(&self) -> bool {
        let tagged = |text: &str| text.to_ascii_lowercase().contains("#norecord");
        tagged(&self.title) || self.description.as_deref().map(tagged).unwrap_or(false)
    }
}

/// Google stores descriptions as simple HTML. Turns that into plain text:
/// line breaks kept, tags dropped, common entities decoded.
pub fn plain_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else {
            // A lone "<" is ordinary text.
            out.push_str(&rest[open..]);
            rest = "";
            break;
        };
        let tag = rest[open + 1..open + close].trim().to_ascii_lowercase();
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        match name {
            "br" | "p" | "div" | "tr" | "ul" | "ol" | "h1" | "h2" | "h3" => out.push('\n'),
            "li" if !tag.starts_with('/') => out.push_str("\n- "),
            _ => {}
        }
        rest = &rest[open + close + 1..];
    }
    out.push_str(rest);
    let decoded = out
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    // Tidy: trim each line, at most one blank line in a row.
    let mut lines: Vec<&str> = Vec::new();
    for line in decoded.lines().map(str::trim) {
        if line.is_empty() && lines.last().map_or(true, |last| last.is_empty()) {
            continue;
        }
        lines.push(line);
    }
    lines.join("\n").trim().to_string()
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
            attachments: vec![],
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
    fn html_descriptions_become_plain_text() {
        assert_eq!(
            plain_text("<p>Agenda:</p><ul><li>Roadmap &amp; budget</li><li>Hiring</li></ul><br><br><br>See <a href=\"https://x.y/z\">the doc</a>&nbsp;first"),
            "Agenda:\n\n- Roadmap & budget\n- Hiring\n\nSee the doc first"
        );
        assert_eq!(plain_text("Plain\ntext, 2 < 3"), "Plain\ntext, 2 < 3");
        assert_eq!(plain_text("  "), "");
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
