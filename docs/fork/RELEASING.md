# Releasing Notewright

Releases are built on your Mac and published to <https://github.com/Stigwart/notewright/releases>. The app's updater reads the newest normal release from there.

## One-time set-up on a Mac

1. **Xcode.** Install the full Xcode app from the App Store and open it once. The Command Line Tools alone are not enough.
2. **Tools.** Rust, pnpm 9.15.9 and the GitHub CLI (`gh`), signed in with `gh auth login`.
3. **Signing certificate.** Run this once; macOS asks for your login password:

   ```bash
   scripts/fork/make-signing-cert.sh
   ```

   It creates "Notewright Signing" in your login Keychain. Every release must be signed with this same certificate, or macOS will ask for the app's permissions again after an update.
4. **Updater key.** Already in your login Keychain as **Notewright updater signing key (private)** (service name `notewright-updater-private-key`). It is not in this repository and must never be added to it.

## Where the keys are kept

| Key | Where | If it is lost |
|---|---|---|
| Updater signing key (private) | Login Keychain item "Notewright updater signing key (private)" | Installed copies can no longer be updated in place. Create a new key, put the new public key in `frontend/src-tauri/tauri.conf.json`, and install the next release by hand from the `.dmg`. |
| Updater public key | `frontend/src-tauri/tauri.conf.json` (`plugins.updater.pubkey`) | Not secret. |
| "Notewright Signing" certificate and key | Login Keychain | Run `make-signing-cert.sh` again. The next update will ask for permissions once more. |

**Back up both Keychain items** if you move to a new Mac: open Keychain Access, find each item, and export it (File → Export Items) to your password manager.

## Making a release

1. Make sure everything is committed and you are on `main`.
2. Add the changes to `docs/fork/CHANGELOG.md` and commit.
3. Run:

   ```bash
   scripts/release.sh 1.0.1 --notes "What changed"
   ```

4. The first time, macOS asks whether `security` may use the updater key. Click **Allow** (or **Always Allow**).
5. After about 10 minutes the script prints the release link. Installed copies offer the update the next time they check.

The script sets the version, builds, signs, checks the signature, makes the `.dmg` and the update files, commits the version change, tags it and creates the GitHub release. It stops with a plain message if something is missing.

### Other ways to run it

| Command | Use |
|---|---|
| `scripts/release.sh 1.0.1 --build-only` | Build and sign without publishing. Files go to `target/release/bundle/release-1.0.1/`. |
| `scripts/release.sh 1.0.1 --prerelease` | Publish as a pre-release. The updater ignores pre-releases. |
| `scripts/release.sh 0.9.0 --prerelease --update-from v0.9.1` | A test build that looks for its update in one specific release. Used to test the updater. |

## First install on a Mac

Open the `.dmg` and drag Notewright to Applications. macOS blocks the `.dmg` and then the app the first time, because the certificate is your own, not one Apple has checked. Each time, click **Done**, then open **System Settings → Privacy & Security**, scroll to Security and click **Open Anyway**. In-app updates are not blocked.

## Build quirks

- **llama-helper.** A build can fail in the `llama-helper` step if a folder from an earlier build is in the way. The release script moves `target/release/build/llama-helper` aside before building.
- **FFmpeg in tests.** One upstream test needs `ffmpeg` on the PATH.
- **Developing.** Use `scripts/fork/dev.sh`, which prepares `llama-helper` and FFmpeg before starting the app.
