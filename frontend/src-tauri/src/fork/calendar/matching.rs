//! FORK: decides which calendar event a recording belongs to (F3). Pure
//! logic: given the events and the facts about the recording, pick one.

use chrono::{DateTime, Duration, Local, Utc};

use super::model::{is_call_link, Event};

/// How far from the recording start an event with a call link may be.
const LINK_WINDOW_MINUTES: i64 = 10;
/// Joining a few minutes early still counts as "overlapping the start".
const EARLY_JOIN_MINUTES: i64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchedBy {
    /// The event's link carries the Meet code seen in Chrome.
    MeetCode,
    /// The event has a call link and sits around the recording start.
    CallLink,
    /// The event overlaps the recording start.
    Overlap,
    /// Picked by hand on the meeting page.
    Manual,
}

impl MatchedBy {
    pub fn as_str(self) -> &'static str {
        match self {
            MatchedBy::MeetCode => "meet_code",
            MatchedBy::CallLink => "call_link",
            MatchedBy::Overlap => "overlap",
            MatchedBy::Manual => "manual",
        }
    }
}

/// What is known about the recording.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub start: DateTime<Utc>,
    /// `None` while the call is still going on.
    pub end: Option<DateTime<Utc>>,
    /// The Google Meet code seen in Chrome, if any.
    pub meet_code: Option<String>,
}

fn usable(event: &Event) -> bool {
    !event.all_day && !event.declined && !event.cancelled && event.end > event.start
}

fn has_meet_code(event: &Event, code: &str) -> bool {
    let wanted = format!("meet.google.com/{}", code.to_ascii_lowercase());
    event
        .links
        .iter()
        .any(|link| link.to_ascii_lowercase().contains(&wanted))
}

fn intersects(event: &Event, from: DateTime<Utc>, to: DateTime<Utc>) -> bool {
    event.start <= to && event.end >= from
}

/// Best of several candidates: largest overlap with the recording, then the
/// start time closest to the recording start, then the event ID (stable).
fn best<'a>(candidates: Vec<&'a Event>, recording: &Recording) -> Option<&'a Event> {
    let rec_end = recording
        .end
        .unwrap_or(recording.start)
        .max(recording.start);
    candidates.into_iter().min_by_key(|event| {
        let overlap = (event.end.min(rec_end) - event.start.max(recording.start))
            .num_seconds()
            .max(0);
        let distance = (event.start - recording.start).num_seconds().abs();
        (-overlap, distance, event.id.clone())
    })
}

/// The event this recording belongs to, and which rule found it.
pub fn find<'a>(events: &'a [Event], recording: &Recording) -> Option<(&'a Event, MatchedBy)> {
    let usable: Vec<&Event> = events.iter().filter(|event| usable(event)).collect();
    let start = recording.start;
    let rec_end = recording.end.unwrap_or(start).max(start);

    // 1. Google Meet: the code from the Chrome tab. Kept to the same day so a
    //    weekly series resolves to today's occurrence.
    if let Some(code) = recording
        .meet_code
        .as_deref()
        .filter(|code| !code.is_empty())
    {
        let day = Duration::hours(12);
        let candidates: Vec<&Event> = usable
            .iter()
            .copied()
            .filter(|event| {
                has_meet_code(event, code) && intersects(event, start - day, rec_end + day)
            })
            .collect();
        if let Some(event) = best(candidates, recording) {
            return Some((event, MatchedBy::MeetCode));
        }
    }

    // 2. An event with a call link around the recording start.
    let window = Duration::minutes(LINK_WINDOW_MINUTES);
    let candidates: Vec<&Event> = usable
        .iter()
        .copied()
        .filter(|event| {
            event.links.iter().any(|link| is_call_link(link))
                && intersects(event, start - window, start + window)
        })
        .collect();
    if let Some(event) = best(candidates, recording) {
        return Some((event, MatchedBy::CallLink));
    }

    // 3. Any event overlapping the recording start.
    let early = Duration::minutes(EARLY_JOIN_MINUTES);
    let candidates: Vec<&Event> = usable
        .iter()
        .copied()
        .filter(|event| event.start <= start + early && event.end > start)
        .collect();
    best(candidates, recording).map(|event| (event, MatchedBy::Overlap))
}

/// Every recording is titled "ddmmyy hh:mm Name" (decision P3-5), using the
/// local time the recording started.
pub fn titled(start: DateTime<Local>, name: &str) -> String {
    format!("{} {}", start.format("%d%m%y %H:%M"), name.trim())
}

/// Removes the "ddmmyy hh:mm " prefix, if the title has one.
pub fn without_prefix(title: &str) -> &str {
    let bytes = title.as_bytes();
    let shape = |i: usize, c: u8| match i {
        0..=5 | 7 | 8 | 10 | 11 => c.is_ascii_digit(),
        6 | 12 => c == b' ',
        9 => c == b':',
        _ => true,
    };
    if bytes.len() > 13 && bytes[..13].iter().enumerate().all(|(i, c)| shape(i, *c)) {
        &title[13..]
    } else {
        title
    }
}

/// Name used when no calendar event gives one.
pub const DEFAULT_NAME: &str = "Recording";

/// Title for a recording with no calendar match: "031226 14:05 Recording".
/// `None` for imported files, which keep their own title.
pub fn default_title(source: &str, start: DateTime<Local>) -> Option<String> {
    if source == "import" {
        return None;
    }
    Some(titled(start, DEFAULT_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(hour: u32, minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 3, hour, minute, 0).unwrap()
    }

    fn event(id: &str, start: DateTime<Utc>, minutes: i64, links: &[&str]) -> Event {
        Event {
            id: id.into(),
            account: "me@example.com".into(),
            title: format!("Event {}", id),
            start,
            end: start + Duration::minutes(minutes),
            all_day: false,
            declined: false,
            cancelled: false,
            description: None,
            organiser: None,
            attendees: vec![],
            links: links.iter().map(|l| l.to_string()).collect(),
            attachments: vec![],
        }
    }

    fn recording(start: DateTime<Utc>, minutes: i64, meet_code: Option<&str>) -> Recording {
        Recording {
            start,
            end: Some(start + Duration::minutes(minutes)),
            meet_code: meet_code.map(Into::into),
        }
    }

    fn found(events: &[Event], recording: &Recording) -> Option<(String, MatchedBy)> {
        find(events, recording).map(|(event, by)| (event.id.clone(), by))
    }

    #[test]
    fn the_meet_code_wins_over_everything_else() {
        let events = vec![
            event("overlap", at(14, 0), 60, &[]),
            event("zoom", at(14, 0), 30, &["https://zoom.us/j/1"]),
            event(
                "meet",
                at(14, 30),
                30,
                &["https://meet.google.com/ABC-defg-hij"],
            ),
        ];
        assert_eq!(
            found(&events, &recording(at(14, 1), 25, Some("abc-defg-hij"))),
            Some(("meet".into(), MatchedBy::MeetCode))
        );
    }

    #[test]
    fn a_recurring_meet_link_resolves_to_todays_occurrence() {
        let last_week = event(
            "old",
            at(14, 0) - Duration::days(7),
            30,
            &["https://meet.google.com/abc-defg-hij"],
        );
        let today = event(
            "today",
            at(14, 0),
            30,
            &["https://meet.google.com/abc-defg-hij"],
        );
        assert_eq!(
            found(
                &[last_week.clone(), today],
                &recording(at(14, 2), 20, Some("abc-defg-hij"))
            ),
            Some(("today".into(), MatchedBy::MeetCode))
        );
        // Only last week's occurrence known: the code does not match it.
        assert_eq!(
            found(
                &[last_week],
                &recording(at(14, 2), 20, Some("abc-defg-hij"))
            ),
            None
        );
    }

    #[test]
    fn a_call_link_within_ten_minutes_beats_a_plain_overlap() {
        let events = vec![
            event("focus", at(13, 0), 180, &[]),
            event("zoom", at(14, 5), 30, &["https://us02web.zoom.us/j/99"]),
        ];
        assert_eq!(
            found(&events, &recording(at(13, 58), 40, None)),
            Some(("zoom".into(), MatchedBy::CallLink))
        );
        // Eleven minutes before the event: the link rule no longer applies.
        assert_eq!(
            found(&events, &recording(at(13, 49), 5, None)),
            Some(("focus".into(), MatchedBy::Overlap))
        );
    }

    #[test]
    fn the_largest_overlap_is_chosen() {
        let events = vec![
            event("ending", at(13, 30), 35, &["https://zoom.us/j/1"]),
            event("starting", at(14, 0), 60, &["https://zoom.us/j/2"]),
        ];
        assert_eq!(
            found(&events, &recording(at(14, 1), 50, None)),
            Some(("starting".into(), MatchedBy::CallLink))
        );
        let plain = vec![
            event("a", at(13, 0), 70, &[]),
            event("b", at(14, 0), 60, &[]),
        ];
        assert_eq!(
            found(&plain, &recording(at(14, 2), 45, None)),
            Some(("b".into(), MatchedBy::Overlap))
        );
    }

    #[test]
    fn joining_a_few_minutes_early_still_matches() {
        let events = vec![event("standup", at(9, 0), 15, &[])];
        assert_eq!(
            found(&events, &recording(at(8, 56), 20, None)),
            Some(("standup".into(), MatchedBy::Overlap))
        );
        assert_eq!(found(&events, &recording(at(8, 50), 5, None)), None);
        // Starting after the event has ended does not match.
        assert_eq!(found(&events, &recording(at(9, 15), 5, None)), None);
    }

    #[test]
    fn declined_all_day_and_cancelled_events_are_ignored() {
        let mut declined = event(
            "declined",
            at(14, 0),
            60,
            &["https://meet.google.com/abc-defg-hij"],
        );
        declined.declined = true;
        let mut all_day = event("all-day", at(0, 0), 24 * 60, &[]);
        all_day.all_day = true;
        let mut cancelled = event("cancelled", at(14, 0), 60, &["https://zoom.us/j/1"]);
        cancelled.cancelled = true;
        assert_eq!(
            found(
                &[declined, all_day, cancelled],
                &recording(at(14, 0), 30, Some("abc-defg-hij"))
            ),
            None
        );
    }

    #[test]
    fn a_call_still_in_progress_can_be_matched() {
        let events = vec![event("zoom", at(14, 0), 30, &["https://zoom.us/j/1"])];
        let live = Recording {
            start: at(14, 0),
            end: None,
            meet_code: None,
        };
        assert_eq!(
            found(&events, &live),
            Some(("zoom".into(), MatchedBy::CallLink))
        );
    }

    #[test]
    fn titles_carry_the_date_and_time_first() {
        let start = Local.with_ymd_and_hms(2026, 12, 3, 14, 5, 0).unwrap();
        assert_eq!(titled(start, " Weekly sync "), "031226 14:05 Weekly sync");
        for source in [
            "slack-huddle",
            "zoom",
            "google-meet",
            "other-call",
            "manual",
        ] {
            assert_eq!(
                default_title(source, start).as_deref(),
                Some("031226 14:05 Recording"),
                "{}",
                source
            );
        }
        assert_eq!(default_title("import", start), None);
    }

    #[test]
    fn the_date_prefix_can_be_taken_off_again() {
        assert_eq!(without_prefix("031226 14:05 Weekly sync"), "Weekly sync");
        assert_eq!(without_prefix("031226 14:05 Recording"), "Recording");
        for other in [
            "Weekly sync",
            "031226 1405 Weekly sync",
            "2026-12-03 14:05 x",
            "031226 14:05 ",
            "031226 14:05",
            "",
        ] {
            assert_eq!(without_prefix(other), other);
        }
    }
}
