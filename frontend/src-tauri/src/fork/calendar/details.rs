//! FORK: the facts about a meeting (when, how it was recorded, calendar
//! event) as text - for the AI summary to read, and as a "Meeting details"
//! section added to every summary whatever the template.

use chrono::{DateTime, Local};
use sqlx::SqlitePool;

use super::model::Event;
use super::store;
use crate::fork::export::gather;

pub const SECTION_HEADING: &str = "## Meeting details";

#[derive(Debug, Clone, PartialEq)]
pub struct Details {
    pub start: DateTime<Local>,
    pub end: Option<DateTime<Local>>,
    pub duration_seconds: Option<f64>,
    /// zoom | google-meet | slack-huddle | other-call | manual | import
    pub source: String,
    pub auto_recorded: bool,
    pub event: Option<Event>,
}

pub async fn load(pool: &SqlitePool, meeting_id: &str) -> Option<Details> {
    let (doc, _) = gather::load(pool, meeting_id).await.ok()??;
    let event = store::get(pool, meeting_id)
        .await
        .ok()
        .flatten()
        .and_then(|row| row.event);
    Some(Details {
        start: doc.start.with_timezone(&Local),
        end: doc.end.map(|end| end.with_timezone(&Local)),
        duration_seconds: doc.duration_seconds,
        source: doc.source,
        auto_recorded: doc.auto_recorded,
        event,
    })
}

fn source_label(source: &str) -> &str {
    match source {
        "zoom" => "Zoom",
        "google-meet" => "Google Meet",
        "slack-huddle" => "Slack huddle",
        "other-call" => "Call",
        "manual" => "Manual recording",
        "import" => "Imported audio",
        other => other,
    }
}

fn when(details: &Details) -> String {
    let mut text = details.start.format("%a %-d %b %Y, %H:%M").to_string();
    if let Some(end) = details.end {
        text.push_str(&format!("–{}", end.format("%H:%M")));
    }
    if let Some(seconds) = details.duration_seconds.filter(|s| *s >= 1.0) {
        let minutes = (seconds / 60.0).round() as i64;
        text.push_str(&if minutes < 1 {
            " (under 1 min)".to_string()
        } else {
            format!(" ({} min)", minutes)
        });
    }
    text
}

fn recorded_from(details: &Details) -> String {
    let label = source_label(&details.source);
    if details.auto_recorded {
        format!("{} (auto-recorded)", label)
    } else {
        label.to_string()
    }
}

fn people(event: &Event) -> Option<String> {
    let names: Vec<String> = event
        .attendees
        .iter()
        .map(|p| p.display())
        .filter(|s| !s.is_empty())
        .collect();
    (!names.is_empty()).then(|| names.join("; "))
}

/// The "Meeting details" section, in Markdown.
pub fn markdown_section(details: &Details) -> String {
    let mut out = format!("{}\n\n", SECTION_HEADING);
    out.push_str(&format!("- **Date:** {}\n", when(details)));
    out.push_str(&format!(
        "- **Recorded from:** {}\n",
        recorded_from(details)
    ));
    if let Some(event) = &details.event {
        out.push_str(&format!("- **Calendar event:** {}\n", event.title));
        if let Some(organiser) = &event.organiser {
            out.push_str(&format!("- **Organiser:** {}\n", organiser.display()));
        }
        if let Some(invited) = people(event) {
            out.push_str(&format!("- **Invited:** {}\n", invited));
        }
        if let Some(link) = event.conference_url() {
            out.push_str(&format!("- **Call link:** {}\n", link));
        }
        if !event.attachments.is_empty() {
            let files: Vec<String> = event
                .attachments
                .iter()
                .map(|a| format!("[{}]({})", a.title, a.url))
                .collect();
            out.push_str(&format!("- **Files:** {}\n", files.join("; ")));
        }
        if let Some(agenda) = event.trimmed_description() {
            out.push_str("\n**Agenda**\n\n");
            for line in agenda.lines() {
                out.push_str(if line.trim().is_empty() { ">\n" } else { "> " });
                if !line.trim().is_empty() {
                    out.push_str(line.trim_end());
                    out.push('\n');
                }
            }
        }
    }
    out
}

/// Puts the section right after the summary's title (or at the top),
/// replacing an earlier copy of it.
pub fn insert_section(markdown: &str, section: &str) -> String {
    let mut lines: Vec<&str> = markdown.lines().collect();
    // Drop an existing "Meeting details" section, up to the next heading.
    if let Some(start) = lines
        .iter()
        .position(|line| line.trim().eq_ignore_ascii_case(SECTION_HEADING))
    {
        let end = lines[start + 1..]
            .iter()
            .position(|line| line.starts_with("# ") || line.starts_with("## "))
            .map(|offset| start + 1 + offset)
            .unwrap_or(lines.len());
        lines.drain(start..end);
    }
    let at = lines
        .iter()
        .position(|line| line.starts_with("# "))
        .map(|index| index + 1)
        .unwrap_or(0);
    let before = lines[..at].join("\n");
    let after = lines[at..].join("\n");
    let mut out = String::new();
    if !before.trim().is_empty() {
        out.push_str(before.trim_end());
        out.push_str("\n\n");
    }
    out.push_str(section.trim_end());
    out.push('\n');
    if !after.trim().is_empty() {
        out.push('\n');
        out.push_str(after.trim_start_matches('\n'));
        out.push('\n');
    }
    out
}

/// What the AI summary is told about the meeting (decision D6).
pub fn llm_context(details: &Details) -> String {
    let mut text = String::from(
        "Facts about this meeting, from the recording and the user's calendar. Use them to get names, roles and the purpose of the meeting right. A \"Meeting details\" section listing these facts is added to the summary automatically, so do not write such a section yourself and do not invent anything beyond the transcript.\n",
    );
    text.push_str(&format!("- Date and time: {}\n", when(details)));
    text.push_str(&format!("- Recorded from: {}\n", recorded_from(details)));
    if let Some(event) = &details.event {
        text.push_str(&format!("- Calendar event title: {}\n", event.title));
        if let Some(organiser) = &event.organiser {
            text.push_str(&format!("- Organiser: {}\n", organiser.display()));
        }
        if let Some(invited) = people(event) {
            text.push_str(&format!(
                "- Invited (may not all have attended): {}\n",
                invited
            ));
        }
        if let Some(link) = event.conference_url() {
            text.push_str(&format!("- Call link: {}\n", link));
        }
        if !event.attachments.is_empty() {
            let files: Vec<&str> = event.attachments.iter().map(|a| a.title.as_str()).collect();
            text.push_str(&format!(
                "- Files attached to the event (names only): {}\n",
                files.join("; ")
            ));
        }
        if let Some(agenda) = event.trimmed_description() {
            text.push_str(&format!("- Agenda / description:\n{}\n", agenda));
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fork::calendar::model::{Attachment, Person};
    use chrono::{TimeZone, Utc};

    fn details(with_event: bool) -> Details {
        let start = Local.with_ymd_and_hms(2026, 12, 3, 14, 35, 0).unwrap();
        Details {
            start,
            end: Some(start + chrono::Duration::minutes(30)),
            duration_seconds: Some(1800.0),
            source: "google-meet".into(),
            auto_recorded: true,
            event: with_event.then(|| Event {
                id: "e1".into(),
                account: "me@example.com".into(),
                title: "Weekly sync".into(),
                start: Utc::now(),
                end: Utc::now(),
                all_day: false,
                declined: false,
                cancelled: false,
                description: Some("Roadmap<br>Budget".into()),
                organiser: Some(Person {
                    name: Some("Ed Biden".into()),
                    email: Some("ed@example.com".into()),
                }),
                attendees: vec![Person {
                    name: None,
                    email: Some("amy@example.com".into()),
                }],
                links: vec!["https://meet.google.com/abc-defg-hij".into()],
                attachments: vec![Attachment {
                    title: "Q4 plan".into(),
                    url: "https://docs.google.com/document/d/1".into(),
                }],
            }),
        }
    }

    #[test]
    fn the_section_lists_everything_known() {
        assert_eq!(
            markdown_section(&details(true)),
            "## Meeting details\n\n- **Date:** Thu 3 Dec 2026, 14:35–15:05 (30 min)\n- **Recorded from:** Google Meet (auto-recorded)\n- **Calendar event:** Weekly sync\n- **Organiser:** Ed Biden <ed@example.com>\n- **Invited:** amy@example.com\n- **Call link:** https://meet.google.com/abc-defg-hij\n- **Files:** [Q4 plan](https://docs.google.com/document/d/1)\n\n**Agenda**\n\n> Roadmap\n> Budget\n"
        );
    }

    #[test]
    fn without_a_calendar_event_the_section_still_says_when_and_how() {
        let mut d = details(false);
        d.source = "manual".into();
        d.auto_recorded = false;
        d.end = None;
        d.duration_seconds = Some(20.0);
        assert_eq!(
            markdown_section(&d),
            "## Meeting details\n\n- **Date:** Thu 3 Dec 2026, 14:35 (under 1 min)\n- **Recorded from:** Manual recording\n"
        );
    }

    #[test]
    fn the_section_goes_under_the_title_whatever_the_template() {
        let section = "## Meeting details\n\n- **Date:** x\n";
        assert_eq!(
            insert_section("# Weekly sync\n\n## Summary\n\nText\n", section),
            "# Weekly sync\n\n## Meeting details\n\n- **Date:** x\n\n## Summary\n\nText\n"
        );
        assert_eq!(
            insert_section("## Action items\n\n- a\n", section),
            "## Meeting details\n\n- **Date:** x\n\n## Action items\n\n- a\n"
        );
        assert_eq!(
            insert_section("", section),
            "## Meeting details\n\n- **Date:** x\n"
        );
    }

    #[test]
    fn an_older_copy_of_the_section_is_replaced_not_duplicated() {
        let old = "# T\n\n## Meeting details\n\n- **Date:** old\n\n**Agenda**\n\n> a\n\n## Summary\n\nText\n";
        let new = insert_section(old, "## Meeting details\n\n- **Date:** new\n");
        assert_eq!(
            new,
            "# T\n\n## Meeting details\n\n- **Date:** new\n\n## Summary\n\nText\n"
        );
        assert_eq!(
            insert_section(&new, "## Meeting details\n\n- **Date:** new\n"),
            new
        );
    }

    #[test]
    fn the_summariser_is_told_the_facts() {
        let text = llm_context(&details(true));
        for part in [
            "Date and time: Thu 3 Dec 2026, 14:35–15:05 (30 min)",
            "Recorded from: Google Meet (auto-recorded)",
            "Calendar event title: Weekly sync",
            "Organiser: Ed Biden <ed@example.com>",
            "amy@example.com",
            "Q4 plan",
            "Roadmap\nBudget",
        ] {
            assert!(text.contains(part), "{} missing from:\n{}", part, text);
        }
        assert!(llm_context(&details(false)).contains("Recorded from: Google Meet"));
    }
}
