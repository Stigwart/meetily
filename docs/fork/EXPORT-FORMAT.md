# Export format (version 1)

What Meetnote writes into the export folder (Settings → Storage & Export). Other tools can rely on this. Fields are only ever added; an incompatible change would raise `export_version` in `meeting.json`.

## Layout

One folder per meeting (default):

```
<export folder>/
  meetings.jsonl
  2026-12-03 1435 - Weekly sync/
    summary.md
    transcript.md
    meeting.json
    audio.mp4          (only if "Audio" is ticked)
```

With **Folder structure** set to "By year" or "By year and month", the meeting folder sits inside `2026/` or `2026/12/`.

With **Separate folders per file type** on, there are no meeting folders. Files carry the full name instead:

```
<summaries folder>/2026-12-03 1435 - Weekly sync - summary.md
<transcripts folder>/2026-12-03 1435 - Weekly sync - transcript.md
<audio folder>/2026-12-03 1435 - Weekly sync - audio.mp4
<export folder>/2026-12-03 1435 - Weekly sync - meeting.json
<export folder>/meetings.jsonl
```

A folder left empty in Settings means "same as the export folder".

## Names

- `YYYY-MM-DD HHmm - <Title>`, using the meeting's local start time.
- Removed from the title: `/ : \ * ? " < > |` and control characters. Runs of spaces become one space. No leading dot, no trailing dot or space. At most 80 characters. An empty title becomes `Untitled meeting`.
- If another meeting already has the name, ` (2)`, ` (3)`… is added.
- The name is fixed at the first export. Renaming the meeting later changes the contents (title in the front matter and heading), never the folder or file names. Use `meeting_id` as the stable key.

## When files are written

- When a summary finishes generating.
- If no summary is running two minutes after the meeting is saved (or summary generation fails, or runs for more than 30 minutes), the transcript and metadata are exported without `summary.md` and `summary_status` says why.
- Again, in place, when the title or summary is edited, the summary is regenerated, or the meeting is re-transcribed (if "Re-export on edit" is on).
- Files are written to a hidden temporary name (`.<name>.tmp`) and renamed into place, so a watcher never sees a half-written file.
- If the export folder is unavailable the export is queued and delivered when the folder returns, and at the next launch.
- Deleting a meeting in Meetnote leaves its exported files alone and adds a line with `"deleted": true` to `meetings.jsonl`.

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

The time is the offset from the start of the recording (`--:--:--` if unknown). The speaker is `Speaker` until the Me/Them feature arrives, then `Me` or `Them`.

## `meeting.json`

Everything in the front matter, plus:

| Field | Meaning |
|---|---|
| `export_version` | `1` |
| `type` | `"meeting"` |
| `duration_seconds` | number or null |
| `audio_file` | path relative to this file, or null |
| `summary_markdown` | the summary text, or null |
| `segments` | array of `{ "start_s", "end_s", "speaker", "text" }` |

## `meetings.jsonl`

One JSON object per line, appended on every export. Readers should take the **last** line for each `id`.

```json
{"id":"meeting-6f1c…","title":"Weekly sync","start":"2026-12-03T14:35:00+00:00","end":"2026-12-03T15:05:10+00:00","source":"manual","summary_status":"generated","paths":{"dir":"2026-12-03 1435 - Weekly sync","summary":"2026-12-03 1435 - Weekly sync/summary.md","transcript":"2026-12-03 1435 - Weekly sync/transcript.md","metadata":"2026-12-03 1435 - Weekly sync/meeting.json","audio":null},"updated":"2026-12-03T15:06:02+00:00"}
```

Paths inside the export folder are relative to it; paths outside it (separate folders elsewhere) are absolute. A deleted meeting gets a final line with `"deleted": true`.

## Run after export

If switched on, the command runs through `/bin/sh -c` after each successful export with these environment variables:

| Variable | Value |
|---|---|
| `MEETING_DIR` | the meeting's folder (the export folder when separate folders are used) |
| `MEETING_JSON` | full path of `meeting.json` (empty if metadata is not exported) |
| `MEETING_ID` | the meeting id |
| `MEETING_TITLE` | the current title |

Output, errors and the exit code go to the app log. The command is stopped after 120 seconds.
