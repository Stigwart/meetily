# Changelog

What Notewright adds to or changes in Meetily. Based on Meetily 0.5.0 (upstream commit `2166bc6`).

## Unreleased

**Interface**
- The sidebar is a fixed strip of five buttons: Start recording, Meetings, Search, Upload and Settings. The expanded sidebar and its show/hide button are gone; the meeting list is the Meetings page.
- Rename and Delete moved to the Meetings page (point at a row) and to the top of each meeting's page.
- The seasonal logo download inherited from Meetily is removed.

## 1.0.0

**Identity**
- New name, icon and bundle ID (`com.stigwart.notewright`), so it runs alongside the official Meetily app.
- Called Meetnote during development. On first launch Notewright copies over any Meetnote data; the old folder is left in place.
- One-time import of meetings, settings and models from Meetily.
- Usage analytics removed. The silent FFmpeg download was replaced by a notice with a checked "Download again" button.

**Meetings as files (F1)**
- Every meeting lives in its own folder (`ddmmyy hhmm Title`) inside a folder you choose, with `summary.md`, `transcript.md` and a `raw` folder holding the audio and data files.
- `meetings.jsonl` index, optional "run after export" command, and queuing when the folder is unavailable.

**Auto-record (F2)**
- Recording starts when an app begins using the microphone and stops after the call ends, with countdowns and Cancel / Keep recording in the menu bar. Dictation tools are ignored.

**Calendar (F3)**
- Google Calendar matching names the meeting and gives the title, attendees and agenda to the notes and the AI summary. `#norecord` in an event stops auto-recording.
- The calendar sign-in is one Keychain entry, so macOS asks for your password once after an update, not once per secret.

**Templates and vocabulary (F4, F5)**
- Custom summary templates.
- A vocabulary of names and terms, with "heard → correct" pairs that can also be applied to past meetings.

**Search and audio clean-up (F6, F7)**
- ⌘K search across titles, attendees, summaries and transcripts, jumping to the matching line.
- Optional removal of old audio (to the Trash) after a number of days, started only after a preview.

**Me vs Them (F8)**
- The microphone and the system audio are transcribed separately and labelled. The audio file keeps you on the left channel and everyone else on the right.
- Echo cancellation so the labels hold up on laptop speakers.

**Interface**
- A meetings launch screen, a compact sidebar grouped by day, clearer button labels and Settings grouped down the left.

**Releases**
- Signed with a self-signed certificate so permissions survive updates; in-app updates from this repository's releases with the fork's own key.

**Known gaps**
- Light mode only.
- Truly simultaneous speech is not transcribed perfectly.
- "Copy transcript" has no speaker names; imported or older single-channel recordings are not labelled.
- A title typed by hand can still be replaced by the AI summary's heading (upstream behaviour), except when it came from the calendar.
