# Notewright user guide

Notewright records your meetings, writes down who said what, and produces a summary. Everything is transcribed on your Mac. Summaries use whichever AI model you choose in Settings.

## Installing

1. Open the `.dmg` file and drag **Notewright** to Applications.
2. The first time, macOS says it could not verify the file, because the app is signed with your own certificate rather than one Apple has checked. Click **Done**, open **System Settings → Privacy & Security**, scroll down to Security and click **Open Anyway**. Do the same once for the `.dmg` and once for the app.
3. Allow **Microphone** and **Screen & System Audio Recording** when asked. The second one is how Notewright hears the other people on a call.

Updates arrive inside the app. Your permissions are kept.

## Recording a meeting

**By hand.** Click the red **Start recording** button on the Meetings page or at the top of the sidebar. Click **Stop** when you finish.

**Automatically.** Switch this on in Settings → Auto-record. When a call app starts using your microphone, the menu-bar icon shows a countdown and recording begins. When the call ends, a second countdown runs and the recording stops.

- To skip a call, open the menu-bar menu and choose **Cancel – don't record this call**.
- To carry on after the call ends, choose **Keep recording**.
- Dictation tools are ignored.
- Put `#norecord` in a calendar event's title or description and that meeting is never auto-recorded.

**Muting.** Muting yourself in Zoom, Meet or Teams does not mute Notewright. It still hears your microphone. Use **Pause Recording** in the menu-bar menu (or the pause button in the app) if you want something left out.

**Menu-bar icon tip.** Hold ⌘ and drag the Notewright icon to move it along the menu bar, so it is not hidden behind the notch.

## After the meeting

Open a meeting from the Meetings page. Meetings are grouped by day.

The sidebar has five buttons: Start recording, Meetings, Search, Upload (when importing is switched on in Settings → Beta) and Settings.

- **Transcript** on the left, labelled **Me** (your microphone) and **Them** (everyone else).
- **Summary** on the right. Choose a template and language, then generate.
- **Re-transcribe** runs the transcription again, for example after adding names to your vocabulary.
- **Open folder** shows the meeting's files in Finder.
- **⌘K** searches titles, attendees, summaries and transcripts.
- **Rename** and **Delete** are at the top of a meeting's page, and on each row of the Meetings page when you point at it.

## Where your meetings are kept

Each meeting has its own folder inside the folder chosen in Settings → Storage & Export (by default `Documents/Meetings`):

```
041226 1430 Weekly catch-up/
  summary.md
  transcript.md
  raw/        audio and data files
```

The audio file has you on the left channel and everyone else on the right. See `EXPORT-FORMAT.md` for the details.

## Settings

| Group | Section | What it is for |
|---|---|---|
| Recording | Recordings | Microphone and system audio devices |
| Recording | Auto-record | Switch on, timings, and which apps count as calls |
| Meetings | Calendar | Connect Google Calendar (see `CALENDAR-SETUP.md`) |
| Meetings | Templates | Your own summary layouts |
| Meetings | Vocabulary | Names and terms, and "heard → correct" fixes |
| AI models | Transcription | The speech-to-text model |
| AI models | Summary | The AI model that writes summaries |
| Storage | Storage & Export | Meetings folder, run-after-export command, old audio clean-up |
| App | General, Beta, About | Other options, version and updates |

## Good to know

- **Calendar.** With Google Calendar connected, the meeting takes its name from the event, and the attendees and agenda are given to the summary.
- **Speakers and headphones.** Echo cancellation keeps the Me and Them labels right on laptop speakers. Headphones give the cleanest result.
- **Talking over each other.** When two people speak at exactly the same time, some words can be missed.
- **Older and imported recordings** have no Me and Them labels.
- **Old audio.** Clean-up moves audio to the Trash and only after you have seen a preview. Transcripts and summaries are kept.
- **Light mode only** in this version.
