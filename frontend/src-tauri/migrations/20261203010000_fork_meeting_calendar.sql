-- FORK: calendar event matched to each meeting (F3).
CREATE TABLE IF NOT EXISTS fork_meeting_calendar (
    meeting_id    TEXT PRIMARY KEY,
    -- pending (calendar could not be reached yet) | matched | none | cleared (by the user)
    status        TEXT NOT NULL,
    -- meet_code | call_link | overlap | manual
    matched_by    TEXT,
    -- The matched event (JSON), with the description trimmed to 2,000 characters.
    event_json    TEXT,
    -- Google Meet code seen in Chrome when the recording started.
    meet_code     TEXT,
    -- The title this feature gave the meeting; a later match may replace it.
    applied_title TEXT,
    updated_at    TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_fork_meeting_calendar_status ON fork_meeting_calendar (status);
