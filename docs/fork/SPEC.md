# Meetily fork – product and build spec

Owner: Stuart Davis (GitHub: Stigwart)
Date: 3 December 2026
Status: v1, decisions D1–D9 made, ready to build
Upstream: https://github.com/Zackriya-Solutions/meetily (Community Edition, MIT licence)

---

## 1. Goal

A personal, production-quality build of Meetily for macOS that:

1. Starts and stops recording by itself when I join or leave a Zoom call, a Google Meet call (in Chrome) or a Slack huddle.
2. Links each recording to the matching calendar event.
3. Saves transcripts, summaries and metadata as clean files in folders **I choose**, in a format other AI workflows can pick up automatically.
4. Adds custom summary templates, custom vocabulary, full-text search, "Me vs Them" speaker labels and automatic clean-up of old audio.
5. Installs like a normal Mac app, keeps its permissions between updates and updates itself from my own GitHub releases.

Everything stays local by default. Nothing leaves the Mac unless I turn on a cloud AI model or the Notion export.

## 2. Out of scope (v1)

- Full speaker identification (naming each person on a call)
- Chat or questions across meetings inside the app (handled by my AI tools reading the exported files)
- Sync between devices, mobile apps, Windows or Linux builds
- Browsers other than Google Chrome for Google Meet detection (unless trivial, see decision D7)
- Sending changes back to the upstream project

## 3. Glossary

- **Upstream**: the official Meetily repository.
- **Fork**: my copy at github.com/Stigwart/meetily.
- **Call app**: Zoom, Google Meet in Chrome, or Slack (huddles).
- **Export**: the files the app writes to my chosen folders after a meeting.
- **Meeting**: one recording session in the app, with its transcript, summary and metadata.

## 4. Open decisions – Claude Code must ask Stuart before building

Present each one with short pros and cons and wait for an answer. Do not pick on Stuart's behalf. Record the answers in `docs/fork/DECISIONS.md`.

| # | Decision | Options |
|---|---|---|
| D1 | App name and identity | (a) New name and bundle ID, e.g. "Meetily Plus" / `com.stigwart.meetily`: runs separately from the official app, avoids clashing with Meetily's branding, needs a one-time data import. (b) Keep `com.meetily.ai`: shares existing data, but the official app must be removed and the two would overwrite each other. |
| D2 | Import existing meetings from the official app | Yes (one-time import on first launch, from `~/Library/Application Support/com.meetily.ai`) / No. Only relevant if D1 = (a). |
| D3 | Code signing | (a) Apple Developer Program ($99/yr): Developer ID signing and notarisation, no Gatekeeper warnings, most robust. (b) A free self-signed certificate in my Keychain: permissions persist between updates; first launch needs right-click → Open. (c) Ad-hoc signing: simplest, but macOS may ask for permissions again after every update. |
| D4 | How releases are built | (a) Built on my Mac with a release script that publishes to GitHub Releases. (b) GitHub Actions on a macOS runner (free for public repos; signing secrets stored in GitHub). |
| D5 | Calendar source | (a) Apple's built-in calendar access (EventKit), reading whatever the Mac Calendar app shows (I add my Google account there): simple, local, one permission. (b) Google Calendar API directly: no dependence on Calendar.app sync, but needs a Google Cloud project and OAuth sign-in. |
| D6 | What a calendar match does | (A) Names the meeting. (B) A plus attendees and agenda in the notes and export. (C) B plus attendees and agenda given to the AI summary as context. |
| D7 | Google Meet browsers | Chrome only / Chrome plus other Chromium browsers (Arc, Brave, Edge) if the same detection works / plus Safari. |
| D8 | Notion export | Include in v1 / leave out and rely on folder export only. |
| D9 | Audio retention default | Keep forever / delete after 30 days / delete after 90 days. |

### Decisions made (3 December 2026)

Full detail in `DECISIONS.md`. Where the rest of this spec says "per Dn" or "if Dn", these answers apply.

| # | Answer |
|---|---|
| D1 | (a) New name and bundle ID: **Earshot** / `com.stigwart.earshot` (name chosen by Claude Code at Stuart's request; not "Meetily") |
| D2 | Yes, import existing data |
| D3 | (b) Free self-signed certificate |
| D4 | (a) Release script on my Mac |
| D5 | (b) Google Calendar API directly |
| D6 | (C) Title, attendees and agenda in notes and export, and given to the AI summary |
| D7 | Chrome only |
| D8 | Leave out; local folder export only |
| D9 | Delete after 30 days |

## 5. Feature specs

### F1. Save locations and export (highest priority)

**Purpose:** every finished meeting lands as files in folders I choose, so other AI workflows (Claude Code, Notion sync, my knowledge vault, scripts) can pick them up without me doing anything.

**Settings → Storage & Export**
- **Export folder (root)**: chosen with the native macOS folder picker. Default: `~/Documents/Meetings`.
- **Separate folders per file type** (optional): different folders for summaries, transcripts and audio. When it's off, everything for a meeting goes into one folder per meeting.
- **Folder structure** (when using one root): flat / by year (`2026/`) / by year and month (`2026/12/`).
- **Files to export** (checkboxes): summary (Markdown), transcript (Markdown), metadata (JSON), audio (copy of the recording, off by default).
- **Export trigger**: when the summary has been generated (default). If summary generation fails or is turned off, export the transcript and metadata anyway after it's finalised, and mark the summary as missing in the metadata.
- **Re-export on edit**: when I edit the title or summary, or regenerate the summary, the exported files update (on by default).
- **Run after export** (optional, advanced): a shell command run after each export, with environment variables `MEETING_DIR`, `MEETING_JSON`, `MEETING_ID`, `MEETING_TITLE`. Output and errors go to the app log. Off by default.
- **Export all past meetings** button: a one-off backfill, with progress shown.
- **Open export folder** button.
- Must work with folders inside Google Drive for desktop (`~/Library/CloudStorage/GoogleDrive-*/…`), iCloud Drive and Dropbox. Test the Google Drive case explicitly.
- If the folder is missing or can't be written to (e.g. a drive is unplugged), show a clear notification, queue the export and retry on the next launch and when the folder comes back. Never lose data.

**Folder and file naming**
- Meeting folder: `YYYY-MM-DD HHmm - <Title>` (local time; illegal characters such as `/ : \ * ? " < > |` removed; maximum 80 characters for the title part).
- With separate folders per type, files are named `YYYY-MM-DD HHmm - <Title> - summary.md`, `… - transcript.md`, `… - meeting.json`, `… - audio.<ext>`.
- Names stay the same after the first export (a later title change updates the content and front matter, not the folder name), so links and other workflows don't break. The `meeting_id` is the stable key.

**Writing safely**
- Write each meeting to a temporary folder (`.<name>.tmp`) in the same location, then rename it into place, so tools watching the folder never see half-written files.
- Every meeting is also appended as one line to `<root>/meetings.jsonl` (id, title, start, end, source, paths, updated). Re-exports add a new line with a later `updated` value; readers take the latest line per id.

**summary.md format**
```markdown
---
type: meeting-summary
meeting_id: "<uuid>"
title: "Hustle Badger weekly sync"
start: 2026-12-03T14:05:00+00:00
end: 2026-12-03T14:52:10+00:00
duration_minutes: 47
source: zoom            # zoom | google-meet | slack-huddle | manual | import
auto_recorded: true
calendar:
  event_id: "<id or null>"
  title: "<calendar title>"
  organiser: "Name <email>"
  attendees:
    - name: "Ed Biden"
      email: "ed@example.com"
  conference_url: "https://meet.google.com/abc-defg-hij"
template: "standard_meeting"
summary_model: "ollama:llama3.1"   # whatever was used
transcript_file: "transcript.md"   # relative path
language: "en"
app_version: "x.y.z"
updated: 2026-12-03T15:01:00+00:00
---

# Hustle Badger weekly sync

<summary content from the template>
```

**transcript.md format**
- The same front matter with `type: meeting-transcript`.
- One line per segment: `[00:03:12] **Me:** text…` / `[00:03:20] **Them:** text…`. Before F8 ships, and for imported audio, use `**Speaker:**`.

**meeting.json format** (for machines)
- Everything in the front matter, plus `segments: [{start_s, end_s, speaker, text}]`, `summary_markdown`, `audio_file` (if exported), `export_version: 1`.
- Document the schema in `docs/fork/EXPORT-FORMAT.md` and keep it backwards compatible (add fields, never rename them).

**Notion export** (only if D8 = include)
- Settings: Notion internal integration token (stored in the macOS Keychain, never in plain files or logs), target database ID, a "Test connection" button.
- Creates one page per meeting. Properties: Title, Date, Duration, Source, Attendees (text), Meeting ID, Export path. Page body: the summary, with the transcript in a toggle block.
- Respects Notion's API limits (100 blocks per request, 2,000 characters per text block). Chunk the content and retry on rate limiting.
- Update the same page on re-export (store the Notion page ID against the meeting).

### F2. Auto-record on calls

**Detection (macOS)**
- Use CoreAudio's per-process objects (`kAudioHardwarePropertyProcessObjectList`, with per-process "is running input" and bundle ID properties; check the minimum macOS version) to see **which app** is using microphone input. This matters because Meetily keeps the mic busy while recording, so "mic in use" alone can't tell when a call ends.
- **Zoom:** a Zoom process (`us.zoom.xos` or its helpers) is using input.
- **Slack huddle:** a Slack process (`com.tinyspeck.slackmacgap` or its helpers) is using input.
- **Google Meet:** a Chrome process is using input **and** a Chrome tab is open on `meet.google.com/<xxx-xxxx-xxx>`. Read the tabs with AppleScript (this needs the Automation permission for Chrome), or a better method if one exists. Ignore any other Chrome mic use. Also capture the Meet code for calendar matching (F3).
- Ignore all other apps (dictation tools, Voice Memos, etc.).
- Check that muting in each call app does **not** release the mic. If it does, the stop rules must handle it (see grace period).
- Detection polling: at most once per second, with negligible CPU (<1% average). Use CoreAudio property listeners instead of polling if that's reliable.

**Behaviour**
- Starts only if no recording is already running. A manual recording is never interrupted or duplicated.
- **Start**: a notification "Recording <app> call in 5s – Cancel" (countdown shown in the menu-bar item too). Cancel means don't record this call.
- **Stop**: when the call app has stopped using input for a grace period (default 20s, adjustable 10–120s), or the call app quits. Show a notification "Stopping recording in 10s – Keep recording". Choosing keep recording carries on until the next end signal, or until I stop manually.
- Start and stop use the same internal code as the menu-bar Start/Stop actions (see `frontend/src-tauri/src/tray.rs`), so saving, transcription, summary and export run exactly as for a manual recording.
- If the main window opening when recording starts is unavoidable, make it optional (setting: "Show window when auto-recording starts", default off).
- The menu-bar icon shows a clear state: idle / watching / recording (auto) / recording (manual).
- If a calendar event for the call contains `#norecord` (in the title or description), skip auto-recording that call (requires F3).

**Settings → Auto-record**
- Master switch (default off), per-app switches (Zoom, Google Meet, Slack huddles), start countdown (0–10s), stop grace period, show-window option.
- A first-run permissions checklist that shows the status of Microphone, Screen & System Audio Recording, Automation (Chrome) and Notifications, each with a button that opens the right System Settings pane.

**Optional compliance reminder:** when auto-recording starts, an optional notification reminding me to tell participants (off by default). Reuse the existing ComplianceNotification component if suitable.

### F3. Calendar context

- Source per D5. Read-only access.
- **Matching**, tried in order:
  1. Google Meet: an event whose conference link contains the Meet code from the Chrome tab.
  2. An event with a Zoom/Meet/Slack link that overlaps the recording start (±10 minutes), choosing the largest overlap.
  3. Any non-all-day event overlapping the start, choosing the largest overlap.
  4. No match: title defaults to `<App> call HH:mm` (e.g. "Slack huddle 14:05").
- Ignore events I've declined, and all-day events.
- On a match, apply D6: set the title (unless I've already renamed it), store the event ID, attendees, organiser and conference URL, and (for B/C) the agenda/description trimmed to 2,000 characters.
- Let me change the matched event from the meeting page (a picker of today's events) or clear it.
- Matching also applies to manual recordings.

### F4. Custom summary templates

- The Rust side already loads built-in templates and custom templates from the user data folder (`frontend/src-tauri/src/summary/template_commands.rs`, `templates/README.md`). Build the UI on top of that.
- **Settings → Templates**: list built-in templates (read-only, can duplicate) and custom ones (create, edit, duplicate, delete, import/export a JSON file).
- The editor has a name, a description and sections (title, instruction, format: paragraph/list/string), with validation using the existing validate command, and a preview that runs the template on a chosen past meeting.
- Default template setting, plus per-call-app defaults (e.g. Slack huddles → a short template).
- Choose or change the template per meeting and regenerate the summary, which re-exports (F1).
- Ship these starter custom templates: "Client discovery call", "1:1", "Interview", "Workshop / training session".

### F5. Custom vocabulary

- **Settings → Vocabulary**: a list of terms (names, companies, jargon), plus optional "heard as → correct spelling" pairs (e.g. "neuraly → Neurally").
- When F3 matches a meeting, add attendees' names and company names from email domains to that meeting's vocabulary automatically.
- Apply it to transcription where the engine supports it (Whisper: initial prompt; check what Parakeet supports and report back). Always also apply the correction pairs after transcription, using whole-word, case-aware replacement.
- Give the vocabulary to the summary model as a spelling reference.
- Seed it with: Neurally, Hustle Badger, Claude, Anthropic, Linear, Notion.

### F6. Full-text search

- Use SQLite FTS5 over titles, transcripts, summaries and attendees, kept in sync on insert, update and delete, with a migration that indexes existing meetings.
- Search box in the sidebar (Cmd+K or Cmd+F): results show the meeting title, date and a highlighted snippet. Clicking a result opens the meeting at the matching transcript line.
- Filters: date range, source (Zoom/Meet/Slack/manual/import), has summary.
- Fast: under 200ms on 1,000 meetings.

### F7. Audio retention

- **Settings → Storage**: delete recordings after N days (per D9), with a "Never" option. Transcripts, summaries and exported text files are **never** deleted automatically.
- Applies to the app's internal audio only. Exported audio copies are mine and are left alone. Say so in the UI.
- Runs at launch and once a day. Shows how much space will be freed before the first run, and logs what was deleted.
- A meeting with deleted audio still opens normally; the player shows "Audio deleted after N days".

### F8. "Me vs Them" speaker labels

- Find out how the recorder currently mixes microphone and system audio before transcription (see `frontend/src-tauri/src/audio/`). Change it to keep the two streams separate for transcription (they can still be mixed for the saved audio file).
- Transcribe each stream with timestamps. Mic → "Me", system audio → "Them". Merge them in time order.
- **Echo handling:** without headphones, call audio leaks into the mic and would create duplicate "Me" lines. Mitigate by (1) using macOS voice processing / echo cancellation on mic capture if available, and (2) dropping "Me" segments that closely match an overlapping "Them" segment (text similarity above a threshold). Test with both headphones and laptop speakers.
- Live transcript and final transcript both show labels. Exports use them (F1).
- Settings: my display name (default "Me", e.g. "Stuart"), on/off switch (fall back to the mixed mode if off).
- Check that CPU and memory use stay acceptable with two transcription streams on Apple Silicon, and report the numbers.

## 6. Production-ready requirements

**Install and update**
- A signed `.dmg` per D3, with an app name and icon per D1 (a simple, distinct icon, not Meetily's logo).
- Auto-updater pointed at `github.com/Stigwart/meetily` releases, with **my own** updater signing key. The private key is stored outside the repo (Keychain or a password manager) and is never committed. Document where it is kept.
- Permissions persist across updates (validate per D3).
- A release script (`scripts/release.sh` or a GitHub Actions workflow per D4) that bumps the version, builds, signs, notarises (if D3 = a), creates the GitHub Release and updates the updater manifest.

**Quality**
- No regressions: existing recording, transcription, summary, import and settings flows still work.
- Database changes only add things (new tables or columns with defaults), with migrations that are safe on an existing database. Back up the database before the first migration.
- Every new feature handles errors visibly (toast or notification) and logs details. No silent failures, and no panics or crashes on missing permissions, unplugged drives, a calendar that can't be reached or Notion being down.
- Rust: `cargo fmt`, `cargo clippy` clean on new code, unit tests for the detection rules (with mocked process lists), calendar matching, file naming, export writing, vocabulary corrections, retention selection, and segment merge and echo de-duplication.
- Frontend: typecheck and lint clean, all settings persisted and restored.
- Light and dark mode, keyboard-accessible settings, consistent with the existing UI style.
- Logs written to the existing log folder. Secrets never logged.

**Maintainability**
- Put new code in new modules where possible (e.g. `src-tauri/src/fork/` or per-feature folders) and keep edits to upstream files small and commented with `// FORK:` so future upstream merges are easy.
- Keep the upstream MIT licence and copyright notice; add `NOTICE.md` saying this is a modified fork.
- Docs in `docs/fork/`: `SPEC.md` (this file), `DECISIONS.md`, `EXPORT-FORMAT.md`, `USER-GUIDE.md` (plain English, with screenshots where useful), `UPSTREAM-SYNC.md` (how to pull in official updates and rebuild, step by step for a non-coder), `RELEASING.md`, `CHANGELOG.md`.

## 7. Delivery plan

Each phase is its own branch and pull request into `main` on my fork. Claude Code merges only after I confirm the test checklist for that phase.

| Phase | Content | Done when |
|---|---|---|
| 0 | Toolchain check, fork, clone, `upstream` remote, decisions D1–D9, unchanged upstream builds and runs in dev mode, rename and identity (D1), import (D2) | The renamed app runs in dev mode with my data |
| 1 | F1 export and save locations (+ Notion if D8) | A manual recording exports correctly to a Google Drive folder |
| 2 | F2 auto-record | Zoom test call, Meet call and Slack huddle each auto-start and auto-stop; dictation doesn't trigger it |
| 3 | F3 calendar context | Meetings get correct titles and attendees; `#norecord` works |
| 4 | F4 templates + F5 vocabulary | Custom template used end to end; names spelt correctly |
| 5 | F6 search + F7 retention | Search finds a phrase in an old meeting; retention dry-run correct |
| 6 | F8 Me vs Them | Labels correct with headphones and with speakers |
| 7 | Signing, updater, release script, icon, docs, full regression pass | I install the `.dmg` and update to a second test release in place, with permissions kept |

## 8. Test checklist (final acceptance)

1. Fresh install from the `.dmg`; the onboarding permissions checklist gets every permission granted.
2. Join zoom.us/test → recording starts after the countdown → leave → stops after the grace period → summary generated → files appear in the export folder (Google Drive) with correct front matter.
3. Same for Google Meet in Chrome (calendar event matched by Meet code) and a Slack huddle.
4. Mute and unmute for 60s during a call → recording doesn't stop.
5. Use a dictation app with no call running → nothing records.
6. Start a manual recording, then join a call → no second recording.
7. Cancel during the start countdown → no recording; "Keep recording" during the stop countdown works.
8. An event containing `#norecord` → not auto-recorded.
9. Edit a title and regenerate a summary with a custom template → export updates in place, folder name unchanged, `meetings.jsonl` has a new line.
10. Point the export folder at an unplugged drive → clear warning, export queued, delivered when the drive returns.
11. Vocabulary corrections appear in transcript and summary.
12. Search finds a phrase from an older meeting and jumps to it.
13. Retention dry run lists the right files; the real run deletes only internal audio.
14. Me vs Them labels are right with headphones and acceptable with laptop speakers.
15. Install update v+1 from GitHub Releases through the in-app updater → data and permissions kept.
16. Run the "Run after export" command test (e.g. append `$MEETING_DIR` to a log file).
