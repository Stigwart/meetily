# Bringing in Meetily's updates

Notewright is built on Meetily. When Meetily releases improvements you can merge them in. This is occasional work (a few times a year is plenty) and is best done with Claude Code.

**Based on:** Meetily 0.5.0, upstream commit `2166bc6`. Update this line after each sync.

## The short version

Open Claude Code in this folder and say:

> Merge the latest upstream Meetily into a new branch, fix any conflicts keeping the fork's behaviour, run the checks, build a test app and tell me what changed.

Then test the app and, if it is fine, ask for the pull request to be merged.

## What happens, step by step

1. **Fetch upstream.**

   ```bash
   git fetch upstream
   ```

2. **Start a branch from main.**

   ```bash
   git checkout main && git pull && git checkout -b upstream-sync
   ```

3. **Merge.**

   ```bash
   git merge upstream/main
   ```

4. **Fix conflicts.** They can only occur in Meetily's own files that the fork edited. Every such edit is marked `// FORK` with a reason, so it is clear what to keep. Code in `frontend/src-tauri/src/fork/` and files named `Fork…` never conflict.
5. **Check these by hand**, because upstream may have changed them:
   - `frontend/src-tauri/tauri.conf.json`: the name, bundle ID, updater address and public key must stay Notewright's.
   - `frontend/src-tauri/src/lib.rs`: the fork's commands and start-up calls are still registered.
   - Analytics and the automatic FFmpeg download have not come back.
   - New database migrations from upstream sit alongside the fork's.
6. **Run the checks** from `frontend/src-tauri`: `cargo test --lib` and `cargo clippy --lib`; from `frontend`: `npx tsc --noEmit`.
7. **Build and test** with `scripts/release.sh X.Y.Z --build-only`, then run through the checklist in `SPEC.md` section 8.
8. **Merge the branch** and make a release (see `RELEASING.md`).

## Tools needed

The full Xcode app (not only the Command Line Tools), Rust, pnpm 9.15.9 and the GitHub CLI.
