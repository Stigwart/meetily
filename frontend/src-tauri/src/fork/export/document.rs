//! FORK: the data that goes into an export, and how it is rendered.
//! Pure functions only - no I/O - so the format is easy to test.

use std::path::PathBuf;

use chrono::{DateTime, FixedOffset};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::EXPORT_VERSION;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Segment {
    pub start_s: Option<f64>,
    pub end_s: Option<f64>,
    pub speaker: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attendee {
    pub name: Option<String>,
    pub email: Option<String>,
}

/// Calendar event matched to the meeting (filled in by F3; `None` until then).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalendarInfo {
    pub event_id: Option<String>,
    pub title: Option<String>,
    pub organiser: Option<String>,
    pub attendees: Vec<Attendee>,
    pub conference_url: Option<String>,
    /// Agenda / description (max 2,000 characters). In `meeting.json` only.
    pub description: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SummaryStatus {
    Generated,
    /// Still being generated when the export was written.
    Pending,
    Failed,
    /// Never generated (auto-summary off, or not requested yet).
    Missing,
}

impl SummaryStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            SummaryStatus::Generated => "generated",
            SummaryStatus::Pending => "pending",
            SummaryStatus::Failed => "failed",
            SummaryStatus::Missing => "missing",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MeetingDoc {
    pub meeting_id: String,
    pub title: String,
    /// Recording start in local time (with its UTC offset).
    pub start: DateTime<FixedOffset>,
    pub end: Option<DateTime<FixedOffset>>,
    pub duration_seconds: Option<f64>,
    /// zoom | google-meet | slack-huddle | manual | import
    pub source: String,
    pub auto_recorded: bool,
    pub calendar: Option<CalendarInfo>,
    pub template: Option<String>,
    pub summary_model: Option<String>,
    pub language: Option<String>,
    pub app_version: String,
    pub updated: DateTime<FixedOffset>,
    pub summary_status: SummaryStatus,
    /// Summary body without a title heading.
    pub summary_markdown: Option<String>,
    pub segments: Vec<Segment>,
    /// The app's own audio file for this meeting, if it exists.
    pub audio_source: Option<PathBuf>,
    /// The folder the recording's own files are in right now, if it exists.
    pub recording_dir: Option<PathBuf>,
}

/// Names of the sibling files as they should appear inside each exported file
/// (relative paths where possible). `None` means that file is not exported.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileRefs {
    pub summary: Option<String>,
    pub transcript: Option<String>,
    pub audio: Option<String>,
}

impl MeetingDoc {
    pub fn duration_minutes(&self) -> Option<i64> {
        self.duration_seconds.map(|s| (s / 60.0).round() as i64)
    }
}

fn ts(t: &DateTime<FixedOffset>) -> String {
    t.format("%Y-%m-%dT%H:%M:%S%:z").to_string()
}

/// A YAML double-quoted scalar. JSON string escaping is valid YAML.
fn yq(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

fn yq_opt(s: Option<&str>) -> String {
    s.map(yq).unwrap_or_else(|| "null".to_string())
}

/// YAML front matter shared by `summary.md` and `transcript.md`.
/// `kind` is `meeting-summary` or `meeting-transcript`.
pub fn front_matter(doc: &MeetingDoc, kind: &str, refs: &FileRefs) -> String {
    let mut y = String::from("---\n");
    y.push_str(&format!("type: {}\n", kind));
    y.push_str(&format!("meeting_id: {}\n", yq(&doc.meeting_id)));
    y.push_str(&format!("title: {}\n", yq(&doc.title)));
    y.push_str(&format!("start: {}\n", ts(&doc.start)));
    y.push_str(&format!(
        "end: {}\n",
        doc.end.as_ref().map(ts).unwrap_or_else(|| "null".into())
    ));
    y.push_str(&format!(
        "duration_minutes: {}\n",
        doc.duration_minutes()
            .map(|m| m.to_string())
            .unwrap_or_else(|| "null".into())
    ));
    y.push_str(&format!("source: {}\n", doc.source));
    y.push_str(&format!("auto_recorded: {}\n", doc.auto_recorded));
    match &doc.calendar {
        None => y.push_str("calendar: null\n"),
        Some(c) => {
            y.push_str("calendar:\n");
            y.push_str(&format!("  event_id: {}\n", yq_opt(c.event_id.as_deref())));
            y.push_str(&format!("  title: {}\n", yq_opt(c.title.as_deref())));
            y.push_str(&format!(
                "  organiser: {}\n",
                yq_opt(c.organiser.as_deref())
            ));
            if c.attendees.is_empty() {
                y.push_str("  attendees: []\n");
            } else {
                y.push_str("  attendees:\n");
                for a in &c.attendees {
                    y.push_str(&format!("    - name: {}\n", yq_opt(a.name.as_deref())));
                    y.push_str(&format!("      email: {}\n", yq_opt(a.email.as_deref())));
                }
            }
            y.push_str(&format!(
                "  conference_url: {}\n",
                yq_opt(c.conference_url.as_deref())
            ));
        }
    }
    y.push_str(&format!("template: {}\n", yq_opt(doc.template.as_deref())));
    y.push_str(&format!(
        "summary_model: {}\n",
        yq_opt(doc.summary_model.as_deref())
    ));
    y.push_str(&format!(
        "summary_status: {}\n",
        doc.summary_status.as_str()
    ));
    y.push_str(&format!(
        "summary_file: {}\n",
        yq_opt(refs.summary.as_deref())
    ));
    y.push_str(&format!(
        "transcript_file: {}\n",
        yq_opt(refs.transcript.as_deref())
    ));
    y.push_str(&format!("language: {}\n", yq_opt(doc.language.as_deref())));
    y.push_str(&format!("app_version: {}\n", yq(&doc.app_version)));
    y.push_str(&format!("updated: {}\n", ts(&doc.updated)));
    y.push_str("---\n");
    y
}

/// `summary.md`, or `None` when there is no summary to write.
pub fn summary_md(doc: &MeetingDoc, refs: &FileRefs) -> Option<String> {
    let body = doc.summary_markdown.as_deref()?.trim();
    if body.is_empty() {
        return None;
    }
    Some(format!(
        "{}\n# {}\n\n{}\n",
        front_matter(doc, "meeting-summary", refs),
        heading_text(&doc.title),
        body
    ))
}

pub fn transcript_md(doc: &MeetingDoc, refs: &FileRefs) -> String {
    let mut out = format!(
        "{}\n# {}\n",
        front_matter(doc, "meeting-transcript", refs),
        heading_text(&doc.title)
    );
    for segment in &doc.segments {
        let text = one_line(&segment.text);
        if text.is_empty() {
            continue;
        }
        out.push_str(&format!(
            "\n[{}] **{}:** {}\n",
            clock(segment.start_s),
            segment.speaker,
            text
        ));
    }
    out
}

/// `meeting.json`: everything in the front matter plus the segments, the
/// summary text and the audio file name. Fields are only ever added.
pub fn meeting_json(doc: &MeetingDoc, refs: &FileRefs) -> Value {
    json!({
        "export_version": EXPORT_VERSION,
        "type": "meeting",
        "meeting_id": doc.meeting_id,
        "title": doc.title,
        "start": ts(&doc.start),
        "end": doc.end.as_ref().map(ts),
        "duration_minutes": doc.duration_minutes(),
        "duration_seconds": doc.duration_seconds,
        "source": doc.source,
        "auto_recorded": doc.auto_recorded,
        "calendar": doc.calendar,
        "template": doc.template,
        "summary_model": doc.summary_model,
        "summary_status": doc.summary_status.as_str(),
        "summary_file": refs.summary,
        "transcript_file": refs.transcript,
        "audio_file": refs.audio,
        "language": doc.language,
        "app_version": doc.app_version,
        "updated": ts(&doc.updated),
        "summary_markdown": doc.summary_markdown,
        "segments": doc.segments,
    })
}

/// `[HH:MM:SS]` offset from the start of the recording.
pub fn clock(seconds: Option<f64>) -> String {
    match seconds {
        Some(s) if s.is_finite() && s >= 0.0 => {
            let total = s.floor() as u64;
            format!(
                "{:02}:{:02}:{:02}",
                total / 3600,
                (total % 3600) / 60,
                total % 60
            )
        }
        _ => "--:--:--".to_string(),
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn heading_text(title: &str) -> String {
    let title = one_line(title);
    if title.is_empty() {
        "Untitled meeting".to_string()
    } else {
        title
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    pub fn time(s: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(s).unwrap()
    }

    pub fn sample_doc() -> MeetingDoc {
        MeetingDoc {
            meeting_id: "meeting-1234".into(),
            title: "Hustle Badger weekly sync".into(),
            start: time("2026-12-03T14:05:00+00:00"),
            end: Some(time("2026-12-03T14:52:10+00:00")),
            duration_seconds: Some(2830.0),
            source: "manual".into(),
            auto_recorded: false,
            calendar: None,
            template: Some("standard_meeting".into()),
            summary_model: Some("ollama:llama3.1".into()),
            language: Some("en".into()),
            app_version: "0.5.0".into(),
            updated: time("2026-12-03T15:01:00+00:00"),
            summary_status: SummaryStatus::Generated,
            summary_markdown: Some("## Decisions\n- Ship on Friday".into()),
            segments: vec![
                Segment {
                    start_s: Some(192.4),
                    end_s: Some(199.0),
                    speaker: "Speaker".into(),
                    text: "Hello  there,\nhow are you?".into(),
                },
                Segment {
                    start_s: Some(3725.0),
                    end_s: None,
                    speaker: "Speaker".into(),
                    text: "Over an hour in.".into(),
                },
                Segment {
                    start_s: None,
                    end_s: None,
                    speaker: "Speaker".into(),
                    text: "  ".into(),
                },
            ],
            audio_source: None,
            recording_dir: None,
        }
    }

    pub fn sample_refs() -> FileRefs {
        FileRefs {
            summary: Some("summary.md".into()),
            transcript: Some("transcript.md".into()),
            audio: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::*;
    use super::*;

    #[test]
    fn summary_file_matches_the_spec_layout() {
        let out = summary_md(&sample_doc(), &sample_refs()).unwrap();
        assert_eq!(
            out,
            r#"---
type: meeting-summary
meeting_id: "meeting-1234"
title: "Hustle Badger weekly sync"
start: 2026-12-03T14:05:00+00:00
end: 2026-12-03T14:52:10+00:00
duration_minutes: 47
source: manual
auto_recorded: false
calendar: null
template: "standard_meeting"
summary_model: "ollama:llama3.1"
summary_status: generated
summary_file: "summary.md"
transcript_file: "transcript.md"
language: "en"
app_version: "0.5.0"
updated: 2026-12-03T15:01:00+00:00
---

# Hustle Badger weekly sync

## Decisions
- Ship on Friday
"#
        );
    }

    #[test]
    fn transcript_has_one_line_per_segment_with_clock_and_speaker() {
        let out = transcript_md(&sample_doc(), &sample_refs());
        assert!(out.starts_with("---\ntype: meeting-transcript\n"));
        let body = out.split("---\n").nth(2).unwrap();
        assert_eq!(
            body,
            "\n# Hustle Badger weekly sync\n\n[00:03:12] **Speaker:** Hello there, how are you?\n\n[01:02:05] **Speaker:** Over an hour in.\n"
        );
    }

    #[test]
    fn titles_with_quotes_colons_and_newlines_stay_valid_yaml() {
        let mut doc = sample_doc();
        doc.title = "Q4: \"plan\" \\ review\nline two #tag".into();
        let fm = front_matter(&doc, "meeting-summary", &sample_refs());
        assert!(
            fm.contains(r#"title: "Q4: \"plan\" \\ review\nline two #tag""#),
            "{}",
            fm
        );
        assert_eq!(fm.lines().filter(|l| l.starts_with("title:")).count(), 1);
        let md = summary_md(&doc, &sample_refs()).unwrap();
        assert!(md.contains("\n# Q4: \"plan\" \\ review line two #tag\n"));
    }

    #[test]
    fn calendar_block_renders_attendees() {
        let mut doc = sample_doc();
        doc.calendar = Some(CalendarInfo {
            event_id: Some("evt_1".into()),
            title: Some("Weekly sync".into()),
            organiser: Some("Ed Biden <ed@example.com>".into()),
            attendees: vec![Attendee {
                name: Some("Ed Biden".into()),
                email: Some("ed@example.com".into()),
            }],
            conference_url: Some("https://meet.google.com/abc-defg-hij".into()),
            description: None,
        });
        let fm = front_matter(&doc, "meeting-summary", &sample_refs());
        assert!(fm.contains(
            "calendar:\n  event_id: \"evt_1\"\n  title: \"Weekly sync\"\n  organiser: \"Ed Biden <ed@example.com>\"\n  attendees:\n    - name: \"Ed Biden\"\n      email: \"ed@example.com\"\n  conference_url: \"https://meet.google.com/abc-defg-hij\"\n"
        ), "{}", fm);
    }

    #[test]
    fn missing_summary_writes_no_summary_file_and_is_marked_in_metadata() {
        let mut doc = sample_doc();
        doc.summary_markdown = None;
        doc.summary_status = SummaryStatus::Missing;
        doc.end = None;
        doc.duration_seconds = None;
        let refs = FileRefs {
            summary: None,
            transcript: Some("transcript.md".into()),
            audio: None,
        };
        assert_eq!(summary_md(&doc, &refs), None);
        let fm = front_matter(&doc, "meeting-transcript", &refs);
        assert!(fm.contains("summary_status: missing\nsummary_file: null\n"));
        assert!(fm.contains("end: null\nduration_minutes: null\n"));
        let json = meeting_json(&doc, &refs);
        assert_eq!(json["summary_status"], "missing");
        assert!(json["summary_markdown"].is_null() && json["summary_file"].is_null());
    }

    #[test]
    fn meeting_json_has_front_matter_fields_segments_and_version() {
        let mut refs = sample_refs();
        refs.audio = Some("audio.mp4".into());
        let json = meeting_json(&sample_doc(), &refs);
        assert_eq!(json["export_version"], 1);
        assert_eq!(json["meeting_id"], "meeting-1234");
        assert_eq!(json["start"], "2026-12-03T14:05:00+00:00");
        assert_eq!(json["duration_minutes"], 47);
        assert_eq!(json["audio_file"], "audio.mp4");
        assert_eq!(json["summary_markdown"], "## Decisions\n- Ship on Friday");
        assert_eq!(json["segments"].as_array().unwrap().len(), 3);
        assert_eq!(
            json["segments"][0],
            serde_json::json!({"start_s": 192.4, "end_s": 199.0, "speaker": "Speaker", "text": "Hello  there,\nhow are you?"})
        );
        for key in [
            "title",
            "end",
            "source",
            "auto_recorded",
            "calendar",
            "template",
            "summary_model",
            "transcript_file",
            "language",
            "app_version",
            "updated",
        ] {
            assert!(json.get(key).is_some(), "missing {}", key);
        }
    }

    #[test]
    fn clock_formats_and_handles_bad_values() {
        assert_eq!(clock(Some(0.0)), "00:00:00");
        assert_eq!(clock(Some(59.99)), "00:00:59");
        assert_eq!(clock(Some(36000.0)), "10:00:00");
        assert_eq!(clock(None), "--:--:--");
        assert_eq!(clock(Some(-1.0)), "--:--:--");
        assert_eq!(clock(Some(f64::NAN)), "--:--:--");
    }
}
