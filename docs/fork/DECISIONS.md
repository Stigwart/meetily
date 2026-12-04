# Decisions

Decisions made by Stuart Davis for this fork. See `SPEC.md` section 4 for the options that were on the table.

## Decided 3 December 2026

| # | Decision | Answer | What it means |
|---|---|---|---|
| D1 | App name and identity | New name and bundle ID. Name: **Meetnote**, bundle ID `com.stigwart.meetnote` | Runs separately from the official Meetily app and does not use its name or logo. Name chosen by Stuart (see N4). Remaining references to Meetily are removed as each feature area is built. |
| D2 | Import existing meetings | **Yes** | One-time import on first launch from `~/Library/Application Support/com.meetily.ai` (database, settings, notification settings, custom templates and downloaded AI models). Recordings are not copied or moved (see N2). The original folders are left untouched. |
| D3 | Code signing | **(b) Free self-signed certificate** in the login Keychain | Permissions should persist between updates (to be validated in Phase 7). First launch needs right-click → Open. No notarisation. |
| D4 | How releases are built | **(a) Release script on Stuart's Mac** | `scripts/release.sh` builds, signs and publishes to GitHub Releases. Signing keys never leave the Mac. |
| D5 | Calendar source | **(b) Google Calendar API directly** | Needs a Google Cloud project, an OAuth client and a one-time Google sign-in in the app (read-only calendar scope). Tokens are stored in the macOS Keychain. Set-up steps will be documented in `USER-GUIDE.md`. |
| D6 | What a calendar match does | **(C)** Names the meeting, adds attendees and agenda to the notes and export, and gives them to the AI summary as context | If a cloud AI model is selected for summaries, attendee names, emails and the agenda are sent to that provider. With a local model nothing leaves the Mac. |
| D7 | Google Meet browsers | **Chrome only** | Meet calls in other browsers are not auto-detected. |
| D8 | Notion export | **Left out of v1** – local folder export only | The Notion parts of F1 are not built. |
| D9 | Audio retention default | **Delete after 30 days** | Applies to the app's internal audio only. Transcripts, summaries and exported files are never deleted automatically. |

## Phase 0 decisions (3 December 2026)

| # | Decision | Answer | What it means |
|---|---|---|---|
| N1 | Usage analytics (upstream: opt-in PostHog, sent to the upstream owner's account) | **(a) Remove completely** | The PostHog library and project key are removed, no analytics client is ever created, and the consent switch is gone from Settings and About. |
| N2 | Recordings folder | **(a) Keep existing recordings where they are; new recordings go to `~/Movies/Meetnote`; make the folder configurable** | Old meetings keep pointing at `~/Movies/meetily-recordings`. Settings → Recording has "Change…" and "Use default" buttons. |
| N3 | API keys stored unencrypted in the database (upstream design) | **(a) Accept for now** | The import copies them as they are. Moving them to the macOS Keychain is a possible later improvement. |
| N4 | App name | **Meetnote** | Replaces the placeholder name "Earshot". |

## New decisions and findings

| Date | Item | Outcome |
|---|---|---|
| 3 Dec 2026 | Toolchain: the upstream build needs the full Xcode app (the `cidre` audio library runs `xcodebuild`), not only the Command Line Tools. Upstream's build guide does not mention this. | Stuart installed Xcode 27.2. To be added to `UPSTREAM-SYNC.md` and `RELEASING.md`. |
| 3 Dec 2026 | Toolchain: `pnpm tauri:dev` fails unless the `llama-helper` sidecar has been built and copied into `frontend/src-tauri/binaries/` first. Upstream only does this in CI. | `scripts/fork/dev.sh` builds it when missing and then starts the app. |
| 3 Dec 2026 | In-app updater pointed at upstream's releases and signing key. | Disabled in Phase 0 (plugin not loaded, no update checks). Re-enabled with the fork's own key and release feed in Phase 7. |
| 3 Dec 2026 | Upstream's `pnpm lint` is not set up (ESLint is not installed and `next lint` asks to be configured), and the frontend tests need `bun`, which is not installed. | Open: decide whether to add ESLint and bun as dev tools. Until then the frontend gate is the TypeScript typecheck and a production build. |
| 3 Dec 2026 | Upstream test `audio::incremental_saver::tests::test_checkpoint_creation` fails unless `ffmpeg` is on the PATH. | Not a fork regression. Passes when the bundled FFmpeg is put on the PATH. |
| 3 Dec 2026 | Phase 0 bug: the recordings-folder "Change…" setting was saved but the recorder still used the default folder (upstream never read the setting). | Fixed in Phase 1 (`fork/recordings.rs`). |
| 3 Dec 2026 | In dev mode, recordings were saved without an audio file because FFmpeg was not found next to the dev binary. | `scripts/fork/dev.sh` now links the bundled FFmpeg into place. Packaged builds already bundle it. |
| 3 Dec 2026 | N5: upstream fell back to downloading FFmpeg from a third-party website at run time if the bundled copy was missing, ran it, and added `~/.local/bin` to the shell profiles. | **Stuart: remove the silent download; instead tell the user the library is missing and offer a "Download again" button.** The automatic download and the `ffmpeg-sidecar` dependency are gone. A missing FFmpeg shows a notice at launch and when audio could not be saved. The button downloads from the same address the build bundles FFmpeg from (upstream's GitHub releases), accepts the file only if its SHA-256 equals the bundled copy's (recorded at build time), and stores it in the app data folder (`bin/ffmpeg`). No shell profiles are touched. Could be moved to the fork's own releases in Phase 7. |

## Phase 1 defaults awaiting confirmation

Stuart approved the Phase 1 plan without answering these two; the non-destructive option was built and can be changed.

| # | Question | Built as |
|---|---|---|
| P2 | Dark mode for the new settings screens | Light only, matching the rest of the app (the app has no dark mode). |
| P4 | Deleting a meeting in the app | Exported files are left alone; `meetings.jsonl` gets a line with `"deleted": true`. |

## Phase 2 decisions (3 December 2026)

| # | Decision | Answer | What it means |
|---|---|---|---|
| P2-1 | How "Cancel" (start countdown) and "Keep recording" (stop countdown) are offered. The app's notifications cannot show buttons on macOS. | **Menu bar only** | The countdown is shown in the menu bar and the Cancel / Keep recording actions are items in the menu-bar menu. Notifications are informational only. |
| - | `#norecord` calendar rule (part of F2 in the spec) | Built in Phase 3 | It needs the calendar feature. |
| P2-2 | What triggers auto-record. The spec lists Zoom, Google Meet and Slack as separate detectors; Stuart uses Zoom and Slack in Chrome, where they cannot be told apart from other microphone use without reading Chrome's tabs. | **(c) Both**: any app using the microphone starts a recording, except apps on an ignore list; Chrome's call tabs are read only to label the meeting | Works for any calling app. Dictation tools are ignored by default (list editable in Settings → Auto-record). The spec's per-app switches are replaced by the ignore list. Reading Chrome's tabs needs the macOS Automation permission; without it calls are still recorded, labelled "Google Chrome". Only Meet, Zoom and Slack tabs are read, and only while Chrome is using the microphone. |
| P2-3 | Should a recording started by hand stop automatically when a call during it ends? | **(c) A switch**, off by default | Settings → Auto-record → "Also stop recordings I started myself when the call ends". Off: manual recordings run until stopped by hand. On: they stop after the call's usual wait and countdown; Keep recording still works. A manual recording with no call is never stopped. |
| - | Timing sliders | Both run 0–20 seconds in 1-second steps (Stuart) | A wait under about 5 seconds can flash the stop countdown when moving from the Meet preview into the call. |
| P2-4 | During a call the Meetnote menu-bar icon could disappear: on a notched screen macOS hides the left-most icons when the bar is full, and its own green camera indicator takes room. | **No change** (Stuart) | Fix is to hold ⌘ and drag the Meetnote icon to the right end of the menu bar. To go in `USER-GUIDE.md`. |
| - | Muting in the call app does not mute Meetnote | Finding (Stuart, phase 2 test) | Meetnote records the microphone directly, so words spoken while muted in Meet/Zoom/Slack are still recorded and transcribed. Use Pause Recording in the menu-bar menu to keep something out. To go in `USER-GUIDE.md`. |
| - | Google Meet "ready to join" preview screen uses the microphone | **OK to start recording there** (Stuart) | No attempt is made to wait until the call is joined. |
| - | Muting in Meet and Zoom (in Chrome) | Finding: neither releases the microphone | Muting never stops a recording. |
| - | Command-line tools that use the microphone (no app identifier) | Not detected | Only real apps trigger auto-record. |

## Phase 3 decisions (3 December 2026)

| # | Decision | Answer | What it means |
|---|---|---|---|
| P3-1 | Where the Google client ID and secret are kept | **(a) Pasted into Settings → Calendar, stored in the Keychain** | Nothing sensitive in the code, the repository or release downloads. |
| P3-2 | Which calendars are matched | **(a) Main calendar only, but for several Google accounts** (e.g. personal + work) | Each connected account is signed in separately; the main calendar of every account is searched. |
| P3-3 | `#norecord` when the calendar cannot be reached | **(b) Do not auto-record; notify** | `#norecord` is always honoured. A network or sign-in problem means that call is not auto-recorded and Stuart is told so he can start by hand. Applies only when at least one calendar account is connected. |
| P3-4 | Google sign-in mode | **(b) "In production", unverified** | Stays signed in; a one-time "Google hasn't verified this app" screen. A Workspace administrator may block unverified apps for a work account. |
| P3-5 | Meeting titles | **`ddmmyy hh:mm Title`** for every recording (Stuart) | The date and time are the local start of the recording. The name is the calendar event's title, or "Recording" when there is no event (also without any calendar connected). Replaces the spec's "<App> call HH:mm". A title typed by hand is never replaced. The AI summary cannot replace a calendar title; for a "Recording" it may supply a better name, which keeps the date prefix. Imported files keep their own title. Export folder names (`YYYY-MM-DD HHmm - Title`) leave the prefix out so the date is not repeated. Existing meetings are not renamed. |
| - | Upstream renames a meeting to the AI summary's heading after every summary, including titles typed by hand | Finding | Stopped for calendar titles only (see P3-5). Hand-typed titles are still overwritten by upstream; open question for Stuart. |
| P3-6 | What the summariser sees and shows (Stuart, after testing) | **All meeting details go to the AI, and every summary carries a "Meeting details" section** | The AI is given the date, time, length, how it was recorded, calendar title, organiser, invited people, call link, names of attached files and the agenda, plus the transcript and the "context for AI summary" box. Meetnote itself then inserts a "Meeting details" section under the summary's title, so it appears with every template and every AI model. Attached files are listed by name and link only; their contents are not read (that would need Google Drive access). Agendas are converted from Google's HTML to plain text. Section labels are in English even when the summary is translated. |
| - | "Notes" | Finding | The app has no separate notes feature in use (upstream's notes table is empty and unused). The "Add context for AI summary" box on the meeting page is what reaches the summariser. |

## Phase 4 decisions (3 December 2026)

| # | Decision | Answer | What it means |
|---|---|---|---|
| P4-1 | Vocabulary correction pairs and past meetings | **(b) New recordings, plus an "Apply to past meetings" button** | The button changes stored transcripts; the database is backed up first. |
| P4-2 | Where custom templates are stored | **(b) In Meetnote's main data folder** | One small edit to upstream's template loader. |
| P4-3 | "Meeting details" section with custom templates | **(a) Always** | Same for every template. |
| - | Parakeet and vocabulary | Finding | Parakeet (the engine Stuart uses) cannot take a vocabulary. With Parakeet the vocabulary only drives correction pairs and summary spelling. Whisper gets the terms as its initial prompt. |
| - | Attendee names and Whisper | Finding | A meeting is matched to its calendar event after the recording ends, so during a live Whisper recording only the global terms are used. Attendee names and companies are used for re-transcription and for summaries. |

### One folder per meeting (Stuart's change to F1, 3 December 2026)

Stuart: after every meeting the transcript and the right summary are created in the background and saved to the output folder; all meeting content lives in that one place; nothing stays in `~/Movies`.

```
<output folder>/<ddmmyy hhmm Title>/
    raw/            audio.mp4, metadata.json, transcripts.json, meeting.json
    transcript.md
    summary.md
```

| # | Decision | Answer | What it means |
|---|---|---|---|
| S1 | How recordings reach the folder | **(a) Record locally, then move** | Recording goes to a working folder inside Meetnote's data and is moved when finished. If the output folder is unavailable the meeting waits and is moved later. Recording never depends on a cloud drive. |
| S2 | Folder name | **(a) `ddmmyy hhmm Title`** | No colon (unsafe in folder names). Does not sort by date in Finder; accepted. |
| S3 | When the title changes | **(a) The folder is renamed** | Links held by other tools break on rename; `meetings.jsonl` always has the current path. Replaces Phase 1's "folder name never changes". |
| S4 | Deleting a meeting in the app | **(a) Its folder goes to the Trash** | Replaces Phase 1 default P4. |
| S5 | Existing meetings and the Movies folders | **(a) Move into the new layout** | Stuart sees the result before anything in `~/Movies` is removed. |
| S6 | Auto-summary for very short recordings | **Skip under 20 seconds** | Originally 1 minute; lowered by Stuart on 3 Dec 2026 during Phase 6 testing. |
| - | Consequences | | The "separate folders per file type" and "export audio" options and the recordings-folder setting (N2) are removed; audio always lives in `raw/`. Audio retention (D9) must be re-decided in Phase 5 because there is now one copy of the audio. |

## Phase 5 decisions (search and audio clean-up)

| # | Decision | Answer | What it means |
|---|---|---|---|
| P5-1 | Audio clean-up default (replaces D9) | **(b) Delete after 30 days** | There is now one copy of the audio (in the meeting's `raw/` folder), so this removes the only copy. Nothing is removed until Stuart has seen the space preview in Settings and started the clean-up. "Never" is available. |
| P5-2 | Where removed audio goes | **(a) The Trash** | Recoverable until the Trash is emptied; space is freed then. |
| P5-3 | Search shortcut and placement | **(a) Cmd+K opens a search panel** | The sidebar search box opens the same panel. Cmd+F is left free. |

## Phase 6 decisions ("Me vs Them" speaker labels)

| # | Decision | Answer | What it means |
|---|---|---|---|
| P6-1 | Echo when using laptop speakers | **(a) Text matching only, for now** | A "Me" line that closely matches an overlapping "Them" line is dropped. macOS echo cancellation on the microphone is not added (it needs a different microphone capture); revisit if speaker tests are poor. |
| P6-4 | Speaking over laptop speakers (revisits P6-1) | **(a) Echo cancellation inside the app** | A real-recording test lost a "Me" line: the microphone heard the speakers and the user at once, the transcriber garbled it, and the text filter removed it. The system audio is now subtracted from the microphone signal before transcription, live and in re-transcription. macOS's own voice processing was not used (second microphone path, changes the saved voice, live only). The text filter stays as a backstop. |
| P6-2 | Default | **(a) On** | New recordings are labelled; a switch falls back to the mixed mode. |
| P6-3 | Audio file and re-transcription | **(b) Separate left/right channels** | Left = microphone ("Me"), right = system audio ("Them"). Labels survive re-transcription; files are about twice the size and sound one-sided in other players. Older and imported single-channel recordings stay unlabelled. |

## UX review decisions (before Phase 7)

Scope set by Stuart: no functional changes. Existing screens are rearranged, relabelled and restyled only.

| # | Decision | Answer | What it means |
|---|---|---|---|
| UX-1 | What you see on launch | **(a) A meetings list as the main screen** | The launch screen lists meetings with the record button on it. The recording view appears only while recording. |
| UX-2 | "Home" | **(a) Removed** | The app name or logo returns to the launch screen. |
| UX-3 | "Send Feedback" | **(a) Hidden** | It was built for the Meetily team and is not wired up for this fork. |
| UX-4 | Settings layout | **(a) Vertical grouped list** | Sections down the left of Settings instead of ten tabs across the top. |
| UX-5 | Sidebar | **Fixed icon rail; rename and delete in both places (option C)** (Stuart, 4 Dec 2026) | The expanded sidebar only repeated the Meetings page, so it and the show/hide control are removed. The rail holds, top to bottom: Start recording, Meetings, Search, Upload, Settings. Rename and Delete, which existed only on the expanded sidebar's rows, are now on each row of the Meetings page (on hover) and at the top of the meeting page. Removed with it: the sidebar's own title filter, the logo button and the upstream seasonal-logo download (`doodle.rs`, the asset protocol and its Cargo feature), the unused Send Feedback link and two unused components. The version number is shown in Settings → About only. |

## Phase 7 decisions (signing, updater, release)

Stuart asked for Claude's recommendations to be used for all four.

| # | Decision | Answer | What it means |
|---|---|---|---|
| P7-1 | Icon | **(a) Claude proposes three designs, Stuart picks** | A simple, distinct icon replaces Meetily's logo and the pencil mascot. |
| P7-2 | First release version | **(a) 1.0.0** | A clean break from Meetily's 0.5.0 numbering. The upstream version it is based on is recorded in `UPSTREAM-SYNC.md`. |
| P7-3 | Test releases on GitHub | **(b) Marked "pre-release"** | The two test builds used to prove the updater are pre-releases; 1.0.0 is the first normal release. |
| P7-4 | Dark mode | **(b) Light-only for v1** | The spec asks for light and dark; the app is light-only today. Recorded as a known gap rather than restyling every screen in this phase. |
| P7-5 | App name | **Notewright** (Stuart, 4 Dec 2026) | "Meetnote" turned out to be an existing product name. Renamed before the first release: app name, bundle ID `com.stigwart.notewright`, signing certificate "Notewright Signing", Keychain items and docs. Earlier entries in this file and in `SPEC.md` still say Meetnote. On first launch Notewright copies over any Meetnote data and calendar sign-in; the old folder is left in place. Quick web searches found no product called Notewright; this was not a trademark check. |
| P7-6 | Keychain prompts after an update | **A: one combined entry** (Stuart, 4 Dec 2026) | After the 0.9.0 → 0.9.1 update test macOS asked for the login password three times, once per calendar Keychain entry. For an app not signed with an Apple-issued certificate the Keychain appears to tie "Always Allow" to the exact build, so every update asks again. All calendar secrets now live in one entry (`calendar-secrets`), read once per launch: one prompt per update. Removing the prompt entirely needs an Apple Developer ID (US$99 a year), not taken for now. Storing secrets in a file was rejected. |
