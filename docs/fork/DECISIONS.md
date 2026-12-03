# Decisions

Decisions made by Stuart Davis for this fork. See `SPEC.md` section 4 for the options that were on the table.

## Decided 3 December 2026

| # | Decision | Answer | What it means |
|---|---|---|---|
| D1 | App name and identity | New name and bundle ID. Name: **Earshot**, bundle ID `com.stigwart.earshot` | Runs separately from the official Meetily app and does not use its name or logo. Stuart asked Claude Code to choose a name that avoids "Meetily"; the name can still be changed before the Phase 0 rename is merged. |
| D2 | Import existing meetings | **Yes** | One-time import on first launch from `~/Library/Application Support/com.meetily.ai` (database, recordings and downloaded models). The original folder is left untouched. |
| D3 | Code signing | **(b) Free self-signed certificate** in the login Keychain | Permissions should persist between updates (to be validated in Phase 7). First launch needs right-click → Open. No notarisation. |
| D4 | How releases are built | **(a) Release script on Stuart's Mac** | `scripts/release.sh` builds, signs and publishes to GitHub Releases. Signing keys never leave the Mac. |
| D5 | Calendar source | **(b) Google Calendar API directly** | Needs a Google Cloud project, an OAuth client and a one-time Google sign-in in the app (read-only calendar scope). Tokens are stored in the macOS Keychain. Set-up steps will be documented in `USER-GUIDE.md`. |
| D6 | What a calendar match does | **(C)** Names the meeting, adds attendees and agenda to the notes and export, and gives them to the AI summary as context | If a cloud AI model is selected for summaries, attendee names, emails and the agenda are sent to that provider. With a local model nothing leaves the Mac. |
| D7 | Google Meet browsers | **Chrome only** | Meet calls in other browsers are not auto-detected. |
| D8 | Notion export | **Left out of v1** – local folder export only | The Notion parts of F1 are not built. |
| D9 | Audio retention default | **Delete after 30 days** | Applies to the app's internal audio only. Transcripts, summaries and exported files are never deleted automatically. |

## New decisions and findings

| Date | Item | Outcome |
|---|---|---|
| 3 Dec 2026 | Toolchain: the upstream build needs the full Xcode app (the `cidre` audio library runs `xcodebuild`), not only the Command Line Tools. Upstream's build guide does not mention this. | Stuart to install Xcode from the App Store. To be added to `UPSTREAM-SYNC.md` and `RELEASING.md`. |
