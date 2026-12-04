# Meeting folder format (version 1)

What Notewright writes into the meetings folder (Settings → Storage & Export). Other tools can rely on this. Fields are only ever added; an incompatible change would raise `export_version` in `meeting.json`.

## Layout

Every meeting lives in one folder. This is the only copy: the app plays audio and re-transcribes from `raw/`.

```
<meetings folder>/
  meetings.jsonl
  031226 1435 Weekly sync/
    summary.md
    transcript.md
    raw/
      audio.mp4          the recording (moved to the Trash by the audio clean-up, if switched on); with Me vs Them on: left channel = microphone, right = system audio
      metadata.json      the recorder's own data
      transcripts.json   the recorder's own data
      meeting.json       everything about the meeting, for scripts (below)
```

With **Folder structure** set to "By year" or "By year and month", the meeting folder sits inside `2026/` or `2026/12/`.

## Names

- `ddmmyy hhmm <Title>`, using the meeting's local start time. This is the meeting's title in the app without the colon.
- Removed from the title: `/ : \ * ? " < > |` and control characters. Runs of spaces become one space. No leading dot, no trailing dot or space. At most 80 characters. An empty title becomes `Untitled meeting`.
- If another meeting already has the name, ` (2)`, ` (3)`… is added.
- **The folder is renamed when the meeting's title changes** (calendar match, AI title, or an edit). Use `meeting_id` as the stable key and take the current path from the last line for that id in `meetings.jsonl`.

## When files are written

- While recording, files are written to a working folder inside Notewright's own data (`recordings/`), never to the meetings folder.
- When the recording ends (after the calendar match), the meeting folder is created: the recording moves into `raw/` and `transcript.md` and `raw/meeting.json` are written. `summary_status` is `pending` or `missing`.
- When the background summary finishes, `summary.md` is added and the other files are updated.
- Again when the title or summary is edited, the summary is regenerated, or the meeting is re-transcribed (if "Update files on edit" is on).
- Files are written to a hidden temporary name (`.<name>.tmp`) and renamed into place, so a watcher never sees a half-written file.
- If the meetings folder is unavailable the meeting waits in the working folder and is moved when the folder returns, and at the next launch.
- Deleting a meeting in Notewright moves its folder to the Trash and adds a line with `"deleted": true` to `meetings.jsonl`.
- Meetings made by versions before this layout are brought into it at launch. Their old recording folders are copied, not removed.

## Front matter (`summary.md` and `transcript.md`)

```yaml
---
type: meeting-summary            # or meeting-transcript
meeting_id: "meeting-6f1c…"
title: "Weekly sync"
start: 2026-12-03T14:35:00+00:00  # local time with UTC offset
end: 2026-12-03T15:05:10+00:00    # or null
duration_minutes: 30              # or null
source: manual                    # manual | import (auto-recording sources are added in a later phase)
auto_recorded: false
calendar: null                    # or, when a calendar event is matched: event_id, title, organiser, attendees[name,email], conference_url (meeting.json also has description: the agenda, max 2,000 characters)
template: "standard_meeting"      # or null
summary_model: "ollama:llama3.1"  # provider:model, or null
summary_status: generated         # generated | pending | failed | missing
summary_file: "summary.md"        # path relative to this file, or null
transcript_file: "transcript.md"  # path relative to this file, or null
language: "en"                    # or null
app_version: "0.5.0"
updated: 2026-12-03T15:06:02+00:00
---
```

`summary.md` then has `# <Title>` and the summary as Markdown. `transcript.md` has `# <Title>` and one paragraph per segment:

```
[00:00:12] **Speaker:** Text of the segment.
```

The time is the offset from the start of the recording (`--:--:--` if unknown). The speaker is your display name (default `Me`) for microphone lines and `Them` for the call's audio. It is `Speaker` for meetings recorded before this feature, with it switched off, or imported.

## `meeting.json`

Everything in the front matter, plus:

| Field | Meaning |
|---|---|
| `export_version` | `1` |
| `type` | `"meeting"` |
| `duration_seconds` | number or null |
| `audio_file` | path relative to this file (`audio.mp4`), or null |
| `summary_file`, `transcript_file` | relative to this file, so `../summary.md` and `../transcript.md` |
| `summary_markdown` | the summary text, or null |
| `segments` | array of `{ "start_s", "end_s", "speaker", "text" }` |

## `meetings.jsonl`

One JSON object per line, appended every time a meeting folder is written or updated. Readers should take the **last** line for each `id`.

```json
{"id":"meeting-6f1c…","title":"031226 14:35 Weekly sync","start":"2026-12-03T14:35:00+00:00","end":"2026-12-03T15:05:10+00:00","source":"manual","summary_status":"generated","paths":{"dir":"031226 1435 Weekly sync","raw":"031226 1435 Weekly sync/raw","summary":"031226 1435 Weekly sync/summary.md","transcript":"031226 1435 Weekly sync/transcript.md","metadata":"031226 1435 Weekly sync/raw/meeting.json","audio":"031226 1435 Weekly sync/raw/audio.mp4"},"updated":"2026-12-03T15:06:02+00:00"}
```

Paths are relative to the meetings folder. A deleted meeting gets a final line with `"deleted": true`.

## Run after a meeting is saved

If switched on, the command runs through `/bin/sh -c` each time a meeting folder is written or updated, with these environment variables:

| Variable | Value |
|---|---|
| `MEETING_DIR` | the meeting's folder |
| `MEETING_JSON` | full path of `raw/meeting.json` (empty if metadata is not written) |
| `MEETING_ID` | the meeting id |
| `MEETING_TITLE` | the current title |

Output, errors and the exit code go to the app log. The command is stopped after 120 seconds.
