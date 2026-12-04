//! FORK: puts a meeting's files into its own folder (`<root>/<ddmmyy hhmm
//! Title>/`), safely. Every file is written as `.<name>.tmp` and renamed into
//! place, so tools watching the folder never see half-written files.

use std::io::Write;
use std::path::{Component, Path, PathBuf};

use serde_json::{json, Value};

use super::document::{self, FileRefs, MeetingDoc};
use super::naming;
use super::settings::ExportSettings;

pub const INDEX_FILE: &str = "meetings.jsonl";

#[derive(Debug, Clone, PartialEq)]
pub enum ExportError {
    /// A destination folder is missing or cannot be written to (unplugged
    /// drive, cloud drive not mounted, no permission). Queue and retry.
    Unavailable(String),
    /// Anything else. Not retried automatically until the next launch.
    Failed(String),
}

impl std::fmt::Display for ExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExportError::Unavailable(m) | ExportError::Failed(m) => write!(f, "{}", m),
        }
    }
}

/// Sub-folder of a meeting folder holding the recording's own files.
pub const RAW_DIR: &str = "raw";

#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub base_name: String,
    /// The meeting's own folder.
    pub meeting_dir: PathBuf,
    /// `<meeting folder>/raw`: audio, the app's recording files, `meeting.json`.
    pub raw_dir: PathBuf,
    pub summary: Option<PathBuf>,
    pub transcript: Option<PathBuf>,
    pub metadata: Option<PathBuf>,
    pub audio: Option<PathBuf>,
    /// The line appended to `meetings.jsonl`.
    pub index_line: Value,
}

/// Where a meeting's files are before this export.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Existing {
    /// The meeting's folder from its last export, if it had one. Renamed when
    /// the title has changed since.
    pub previous_dir: Option<PathBuf>,
    /// Notewright's working folder. A recording inside it is moved into the
    /// meeting folder; a recording anywhere else (older versions' folders) is
    /// copied and the original is left alone.
    pub working_dir: Option<PathBuf>,
}

/// The folder one meeting lives in: `<root>/[<year>/[<month>/]]<base name>`.
pub fn meeting_dir(doc: &MeetingDoc, settings: &ExportSettings, base_name: &str) -> PathBuf {
    settings
        .root_path()
        .join(naming::structure_subdir(
            settings.structure,
            doc.start.naive_local(),
        ))
        .join(base_name)
}

/// A destination folder is usable if it exists, or if its parent exists and it
/// can be created. Requiring the parent stops us from silently re-creating a
/// whole path on the internal disk when a drive or cloud mount is missing.
fn ensure_destination(dir: &Path, label: &str) -> Result<(), ExportError> {
    if dir.is_dir() {
        return Ok(());
    }
    if dir.exists() {
        return Err(ExportError::Unavailable(format!(
            "{} is not a folder: {}",
            label,
            dir.display()
        )));
    }
    let parent_ok = dir.parent().map(Path::is_dir).unwrap_or(false);
    if !parent_ok {
        return Err(ExportError::Unavailable(format!(
            "{} is not available: {}",
            label,
            dir.display()
        )));
    }
    std::fs::create_dir(dir).map_err(|e| {
        ExportError::Unavailable(format!(
            "{} could not be created: {} ({})",
            label,
            dir.display(),
            e
        ))
    })
}

/// Checks that the meetings folder can be used.
pub fn check_destinations(settings: &ExportSettings) -> Result<(), ExportError> {
    ensure_destination(&settings.root_path(), "The meetings folder")
}

fn io_unavailable(what: &Path, e: std::io::Error) -> ExportError {
    ExportError::Unavailable(format!("Could not write {}: {}", what.display(), e))
}

/// Picks the folder name for a meeting: the plain name, or ` (2)`, ` (3)`...
/// if another meeting already uses it. A folder already holding this same
/// meeting is reused.
pub fn choose_base_name(
    doc: &MeetingDoc,
    settings: &ExportSettings,
    previous_dir: Option<&Path>,
) -> String {
    let base = naming::base_name(doc.start.naive_local(), &doc.title);
    for attempt in 1..=999 {
        let candidate = naming::with_suffix(&base, attempt);
        let dir = meeting_dir(doc, settings, &candidate);
        let ours = previous_dir == Some(dir.as_path())
            || metadata_belongs_to(&dir.join(RAW_DIR).join("meeting.json"), &doc.meeting_id)
            || metadata_belongs_to(&dir.join("meeting.json"), &doc.meeting_id);
        if !dir.exists() || ours {
            return candidate;
        }
    }
    format!("{} ({})", base, doc.meeting_id)
}

fn metadata_belongs_to(metadata: &Path, meeting_id: &str) -> bool {
    std::fs::read_to_string(metadata)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|v| {
            v.get("meeting_id")
                .and_then(Value::as_str)
                .map(|id| id == meeting_id)
        })
        .unwrap_or(false)
}

/// Path of `to` as it should be written inside a file living in `from_dir`.
pub fn relative_ref(from_dir: &Path, to: &Path) -> String {
    let from: Vec<Component> = from_dir.components().collect();
    let target: Vec<Component> = to.components().collect();
    let common = from.iter().zip(&target).take_while(|(a, b)| a == b).count();
    // Only the root in common: an absolute path is clearer than a long ../ chain.
    if common <= 1 && from.len() > 1 {
        return to.to_string_lossy().to_string();
    }
    let mut out = PathBuf::new();
    for _ in common..from.len() {
        out.push("..");
    }
    for part in &target[common..] {
        out.push(part.as_os_str());
    }
    out.to_string_lossy().to_string()
}

fn same_size(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.len() == b.len(),
        _ => false,
    }
}

fn tmp_name(dest: &Path) -> PathBuf {
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    dest.with_file_name(format!(".{}.tmp", name))
}

/// Writes `bytes` to `dest` via a hidden temporary file in the same folder,
/// so tools watching the folder never see a half-written file.
fn write_file_atomically(dest: &Path, bytes: &[u8]) -> Result<(), ExportError> {
    let tmp = tmp_name(dest);
    std::fs::write(&tmp, bytes).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_unavailable(dest, e)
    })?;
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_unavailable(dest, e)
    })
}

fn copy_file_atomically(source: &Path, dest: &Path) -> Result<(), ExportError> {
    let tmp = tmp_name(dest);
    std::fs::copy(source, &tmp).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_unavailable(dest, e)
    })?;
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_unavailable(dest, e)
    })
}

/// Moves one file. A plain rename when both are on the same disk; otherwise
/// copy, check the size, then remove the original.
fn move_file(source: &Path, dest: &Path) -> Result<(), ExportError> {
    if std::fs::rename(source, dest).is_ok() {
        return Ok(());
    }
    copy_file_atomically(source, dest)?;
    if !same_size(source, dest) {
        return Err(ExportError::Unavailable(format!(
            "Could not move {}: the copy is incomplete",
            source.display()
        )));
    }
    std::fs::remove_file(source).map_err(|e| io_unavailable(source, e))
}

fn move_dir(source: &Path, dest: &Path) -> Result<(), ExportError> {
    if std::fs::rename(source, dest).is_ok() {
        return Ok(());
    }
    std::fs::create_dir_all(dest).map_err(|e| io_unavailable(dest, e))?;
    for entry in std::fs::read_dir(source).map_err(|e| io_unavailable(source, e))? {
        let entry = entry.map_err(|e| io_unavailable(source, e))?;
        let to = dest.join(entry.file_name());
        if entry.path().is_dir() {
            move_dir(&entry.path(), &to)?;
        } else {
            move_file(&entry.path(), &to)?;
        }
    }
    std::fs::remove_dir(source).map_err(|e| io_unavailable(source, e))
}

/// True if the recording in `source` belongs to Notewright's current layout and
/// should be moved rather than copied.
fn should_move(source: &Path, working_dir: Option<&Path>) -> bool {
    working_dir.map(|w| source.starts_with(w)).unwrap_or(false)
        || source.file_name().map(|n| n == RAW_DIR).unwrap_or(false)
}

/// Brings the recording's own files (audio, `metadata.json`,
/// `transcripts.json`...) into `raw`.
fn transfer_recording(source: &Path, raw: &Path, moving: bool) -> Result<(), ExportError> {
    if source == raw || !source.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(source).map_err(|e| io_unavailable(source, e))? {
        let entry = entry.map_err(|e| io_unavailable(source, e))?;
        let from = entry.path();
        let to = raw.join(entry.file_name());
        if entry.file_name().to_string_lossy().ends_with(".tmp") {
            continue;
        }
        match (moving, from.is_dir()) {
            (true, true) => move_dir(&from, &to)?,
            (true, false) => move_file(&from, &to)?,
            (false, true) => {}
            (false, false) => {
                if !same_size(&from, &to) {
                    copy_file_atomically(&from, &to)?;
                }
            }
        }
    }
    if moving {
        let _ = std::fs::remove_dir(source);
        // A recording that came out of another meeting folder (the meetings
        // folder was changed): clear what is left of the old folder.
        if let Some(old) = source.parent().filter(|_| should_move(source, None)) {
            if Some(old) != raw.parent() {
                let _ = std::fs::remove_file(old.join("summary.md"));
                let _ = std::fs::remove_file(old.join("transcript.md"));
                let _ = std::fs::remove_dir(old);
            }
        }
    }
    Ok(())
}

/// The recording's audio file inside `raw`: any `audio.*`.
pub(crate) fn find_audio(raw: &Path) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(raw)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.file_stem().map(|s| s == "audio").unwrap_or(false))
        .collect();
    candidates.sort();
    candidates.into_iter().next()
}

/// Puts one meeting into its folder and returns what is there.
///
/// ```text
/// <root>/<ddmmyy hhmm Title>/
///     raw/            audio.mp4, metadata.json, transcripts.json, meeting.json
///     transcript.md
///     summary.md
/// ```
///
/// Does not touch `meetings.jsonl`; call [`append_index`] with the result.
pub fn write_export(
    doc: &MeetingDoc,
    settings: &ExportSettings,
    base_name: &str,
    existing: &Existing,
) -> Result<Written, ExportError> {
    check_destinations(settings)?;
    let root = settings.root_path();
    let dir = meeting_dir(doc, settings, base_name);
    let raw = dir.join(RAW_DIR);
    let parent = dir.parent().map(Path::to_path_buf).unwrap_or_default();
    std::fs::create_dir_all(&parent).map_err(|e| io_unavailable(&parent, e))?;

    // The title changed since the last export: the folder follows it.
    let mut recording_dir = doc.recording_dir.clone();
    if let Some(previous) = existing.previous_dir.as_deref() {
        if previous != dir && previous.is_dir() && !dir.exists() {
            std::fs::rename(previous, &dir).map_err(|e| io_unavailable(&dir, e))?;
            recording_dir = recording_dir.map(|r| match r.strip_prefix(previous) {
                Ok(rest) => dir.join(rest),
                Err(_) => r,
            });
        }
    }
    if !dir.is_dir() {
        std::fs::create_dir(&dir).map_err(|e| io_unavailable(&dir, e))?;
    }
    if !raw.is_dir() {
        std::fs::create_dir(&raw).map_err(|e| io_unavailable(&raw, e))?;
    }
    if let Some(source) = recording_dir.as_deref() {
        let moving = should_move(source, existing.working_dir.as_deref());
        transfer_recording(source, &raw, moving)?;
    }

    let summary = dir.join("summary.md");
    let transcript = dir.join("transcript.md");
    let metadata = raw.join("meeting.json");
    let audio = find_audio(&raw);

    let has_summary = doc
        .summary_markdown
        .as_deref()
        .map(|m| !m.trim().is_empty())
        .unwrap_or(false);
    // A file that is not (re)written this time may still exist from an earlier
    // export; keep pointing at it rather than reporting it as absent.
    let want_summary = settings.export_summary && has_summary;
    let want_transcript = settings.export_transcript;
    let want_metadata = settings.export_metadata;
    let summary_path = (want_summary || summary.is_file()).then(|| summary.clone());
    let transcript_path = (want_transcript || transcript.is_file()).then(|| transcript.clone());
    let metadata_path = (want_metadata || metadata.is_file()).then(|| metadata.clone());

    let refs_for = |from_dir: &Path| FileRefs {
        summary: summary_path.as_deref().map(|p| relative_ref(from_dir, p)),
        transcript: transcript_path
            .as_deref()
            .map(|p| relative_ref(from_dir, p)),
        audio: audio.as_deref().map(|p| relative_ref(from_dir, p)),
    };

    if want_summary {
        if let Some(text) = document::summary_md(doc, &refs_for(&dir)) {
            write_file_atomically(&summary, text.as_bytes())?;
        }
    }
    if want_transcript {
        let text = document::transcript_md(doc, &refs_for(&dir));
        write_file_atomically(&transcript, text.as_bytes())?;
    }
    if want_metadata {
        let value = document::meeting_json(doc, &refs_for(&raw));
        let mut text = serde_json::to_string_pretty(&value)
            .map_err(|e| ExportError::Failed(format!("Could not build meeting.json: {}", e)))?;
        text.push('\n');
        write_file_atomically(&metadata, text.as_bytes())?;
        // Older versions kept meeting.json next to the summary.
        let old = dir.join("meeting.json");
        if metadata_belongs_to(&old, &doc.meeting_id) {
            let _ = std::fs::remove_file(old);
        }
    }

    let rel = |p: Option<&Path>| -> Value {
        match p {
            Some(p) => json!(relative_to_root(&root, p)),
            None => Value::Null,
        }
    };
    let index_line = json!({
        "id": doc.meeting_id,
        "title": doc.title,
        "start": doc.start.format("%Y-%m-%dT%H:%M:%S%:z").to_string(),
        "end": doc.end.map(|e| e.format("%Y-%m-%dT%H:%M:%S%:z").to_string()),
        "source": doc.source,
        "summary_status": doc.summary_status.as_str(),
        "paths": {
            "dir": rel(Some(&dir)),
            "raw": rel(Some(&raw)),
            "summary": rel(summary_path.as_deref()),
            "transcript": rel(transcript_path.as_deref()),
            "metadata": rel(metadata_path.as_deref()),
            "audio": rel(audio.as_deref()),
        },
        "updated": doc.updated.format("%Y-%m-%dT%H:%M:%S%:z").to_string(),
    });

    Ok(Written {
        base_name: base_name.to_string(),
        meeting_dir: dir,
        raw_dir: raw,
        summary: summary_path,
        transcript: transcript_path,
        metadata: metadata_path,
        audio,
        index_line,
    })
}

/// Paths inside the export root are stored relative to it, so the index stays
/// valid if the whole folder is moved; anything outside is stored in full.
fn relative_to_root(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| path.to_string_lossy().to_string())
}

/// Appends one line to `<root>/meetings.jsonl`. Readers take the latest line
/// per `id`.
pub fn append_index(root: &Path, line: &Value) -> Result<(), ExportError> {
    let path = root.join(INDEX_FILE);
    let mut text = serde_json::to_string(line)
        .map_err(|e| ExportError::Failed(format!("Could not build index line: {}", e)))?;
    text.push('\n');
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|e| io_unavailable(&path, e))?;
    // One write call, so concurrent readers never see a partial line.
    file.write_all(text.as_bytes())
        .map_err(|e| io_unavailable(&path, e))
}

#[cfg(test)]
mod tests {
    use super::super::document::test_support::*;
    use super::super::document::SummaryStatus;
    use super::super::settings::FolderStructure;
    use super::*;

    fn settings(root: &Path) -> ExportSettings {
        ExportSettings {
            root: root.to_string_lossy().to_string(),
            ..Default::default()
        }
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        out.sort();
        out
    }

    fn export(doc: &MeetingDoc, s: &ExportSettings, base: &str) -> Written {
        write_export(doc, s, base, &Existing::default()).unwrap()
    }

    /// A finished recording as the recorder leaves it.
    fn recording(parent: &Path, name: &str) -> PathBuf {
        let dir = parent.join(name);
        std::fs::create_dir_all(dir.join(".checkpoints")).unwrap();
        std::fs::write(dir.join("audio.mp4"), b"fake audio bytes").unwrap();
        std::fs::write(dir.join("metadata.json"), b"{}").unwrap();
        std::fs::write(dir.join("transcripts.json"), b"[]").unwrap();
        dir
    }

    const BASE: &str = "031226 1405 Hustle Badger weekly sync";

    #[test]
    fn a_meeting_gets_one_folder_with_raw_inside_and_no_temp_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let s = settings(&root);
        let doc = sample_doc();

        let base = choose_base_name(&doc, &s, None);
        assert_eq!(base, BASE);
        let written = export(&doc, &s, &base);

        assert_eq!(written.meeting_dir, root.join(BASE));
        assert_eq!(written.raw_dir, root.join(BASE).join("raw"));
        assert_eq!(names(&root), vec![BASE]);
        assert_eq!(
            names(&root.join(BASE)),
            vec!["raw", "summary.md", "transcript.md"]
        );
        assert_eq!(names(&written.raw_dir), vec!["meeting.json"]);
        let summary = std::fs::read_to_string(root.join(BASE).join("summary.md")).unwrap();
        assert!(summary.contains("transcript_file: \"transcript.md\""));
        let json: Value =
            serde_json::from_str(&std::fs::read_to_string(written.metadata.unwrap()).unwrap())
                .unwrap();
        assert_eq!(json["meeting_id"], "meeting-1234");
        assert_eq!(json["audio_file"], Value::Null);
        assert_eq!(json["summary_file"], "../summary.md");
        assert_eq!(written.index_line["paths"]["dir"], BASE);
        assert_eq!(
            written.index_line["paths"]["summary"],
            format!("{}/summary.md", BASE)
        );
        assert_eq!(
            written.index_line["paths"]["metadata"],
            format!("{}/raw/meeting.json", BASE)
        );
    }

    #[test]
    fn a_new_recording_is_moved_out_of_the_working_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let working = tmp.path().join("working");
        let source = recording(&working, "Meeting 1");
        let mut s = settings(&root);
        s.structure = FolderStructure::YearMonth;
        let mut doc = sample_doc();
        doc.recording_dir = Some(source.clone());
        let existing = Existing {
            previous_dir: None,
            working_dir: Some(working.clone()),
        };

        let written = write_export(&doc, &s, BASE, &existing).unwrap();

        let dir = root.join("2026").join("12").join(BASE);
        assert_eq!(written.meeting_dir, dir);
        assert_eq!(
            names(&dir.join("raw")),
            vec![
                ".checkpoints",
                "audio.mp4",
                "meeting.json",
                "metadata.json",
                "transcripts.json"
            ]
        );
        assert_eq!(
            std::fs::read(dir.join("raw").join("audio.mp4")).unwrap(),
            b"fake audio bytes"
        );
        assert!(!source.exists(), "nothing is left in the working folder");
        assert_eq!(written.audio, Some(dir.join("raw").join("audio.mp4")));
        assert_eq!(
            written.index_line["paths"]["audio"],
            format!("2026/12/{}/raw/audio.mp4", BASE)
        );
        let json: Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("raw").join("meeting.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(json["audio_file"], "audio.mp4");
    }

    #[test]
    fn a_recording_from_an_older_version_is_copied_and_the_original_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let movies = tmp.path().join("Movies").join("Notewright");
        let source = recording(&movies, "Meeting 03_12_26");
        let mut doc = sample_doc();
        doc.recording_dir = Some(source.clone());
        let existing = Existing {
            previous_dir: None,
            working_dir: Some(tmp.path().join("working")),
        };

        let written = write_export(&doc, &settings(&root), BASE, &existing).unwrap();

        assert_eq!(
            names(&written.raw_dir),
            vec![
                "audio.mp4",
                "meeting.json",
                "metadata.json",
                "transcripts.json"
            ]
        );
        assert_eq!(
            std::fs::read(source.join("audio.mp4")).unwrap(),
            b"fake audio bytes",
            "the original is left alone"
        );
        // Doing it again changes nothing.
        write_export(&doc, &settings(&root), BASE, &existing).unwrap();
        assert_eq!(names(&written.raw_dir).len(), 4);
    }

    #[test]
    fn a_changed_title_renames_the_folder_and_keeps_everything_in_it() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let working = tmp.path().join("working");
        let s = settings(&root);
        let mut doc = sample_doc();
        doc.recording_dir = Some(recording(&working, "Meeting 1"));
        let mut existing = Existing {
            previous_dir: None,
            working_dir: Some(working),
        };
        let first = write_export(&doc, &s, BASE, &existing).unwrap();
        // A file another tool put in the folder must survive.
        std::fs::write(first.meeting_dir.join("my-notes.txt"), "mine").unwrap();

        doc.title = "Renamed meeting".into();
        doc.summary_markdown = Some("New summary".into());
        doc.recording_dir = Some(first.raw_dir.clone());
        existing.previous_dir = Some(first.meeting_dir.clone());
        let name = choose_base_name(&doc, &s, existing.previous_dir.as_deref());
        assert_eq!(name, "031226 1405 Renamed meeting");
        let written = write_export(&doc, &s, &name, &existing).unwrap();

        assert_eq!(names(&root), vec![name.clone()], "one folder, renamed");
        let dir = root.join(&name);
        assert_eq!(
            names(&dir),
            vec!["my-notes.txt", "raw", "summary.md", "transcript.md"]
        );
        assert!(dir.join("raw").join("audio.mp4").is_file());
        let summary = std::fs::read_to_string(dir.join("summary.md")).unwrap();
        assert!(summary.contains("title: \"Renamed meeting\""));
        assert!(summary.contains("# Renamed meeting\n\nNew summary\n"));
        assert!(!summary.contains("Ship on Friday"));
        assert_eq!(written.index_line["title"], "Renamed meeting");
        assert_eq!(written.index_line["paths"]["dir"], name);
    }

    #[test]
    fn an_export_from_an_older_version_is_brought_into_the_new_layout() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let old = root.join("2026-12-03 1405 - Hustle Badger weekly sync");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("meeting.json"), r#"{"meeting_id":"meeting-1234"}"#).unwrap();
        std::fs::write(old.join("transcript.md"), "old").unwrap();
        let movies = tmp.path().join("Movies");
        let mut doc = sample_doc();
        doc.recording_dir = Some(recording(&movies, "Meeting 03_12_26"));
        let existing = Existing {
            previous_dir: Some(old.clone()),
            working_dir: Some(tmp.path().join("working")),
        };
        let s = settings(&root);

        let name = choose_base_name(&doc, &s, existing.previous_dir.as_deref());
        let written = write_export(&doc, &s, &name, &existing).unwrap();

        assert_eq!(names(&root), vec![BASE]);
        assert_eq!(
            names(&written.meeting_dir),
            vec!["raw", "summary.md", "transcript.md"]
        );
        assert!(written.raw_dir.join("audio.mp4").is_file());
        assert!(written.raw_dir.join("meeting.json").is_file());
        assert!(movies.join("Meeting 03_12_26").join("audio.mp4").is_file());
    }

    #[test]
    fn missing_summary_writes_the_transcript_and_gains_the_summary_later() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let mut doc = sample_doc();
        doc.summary_markdown = None;
        doc.summary_status = SummaryStatus::Missing;

        let written = export(&doc, &settings(&root), BASE);

        assert_eq!(names(&root.join(BASE)), vec!["raw", "transcript.md"]);
        assert_eq!(written.summary, None);
        assert_eq!(written.index_line["summary_status"], "missing");
        assert_eq!(written.index_line["paths"]["summary"], Value::Null);

        doc.summary_markdown = Some("Late summary".into());
        doc.summary_status = SummaryStatus::Generated;
        let written = export(&doc, &settings(&root), BASE);
        assert_eq!(
            names(&root.join(BASE)),
            vec!["raw", "summary.md", "transcript.md"]
        );
        assert_eq!(written.index_line["summary_status"], "generated");
    }

    #[test]
    fn unticked_file_types_are_not_written() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let mut s = settings(&root);
        s.export_transcript = false;
        s.export_metadata = false;
        let written = export(&sample_doc(), &s, BASE);
        assert_eq!(names(&root.join(BASE)), vec!["raw", "summary.md"]);
        assert_eq!((written.transcript, written.metadata), (None, None));
        let summary = std::fs::read_to_string(root.join(BASE).join("summary.md")).unwrap();
        assert!(summary.contains("transcript_file: null"));
    }

    #[test]
    fn a_name_taken_by_another_meeting_gets_a_suffix_but_the_same_meeting_reuses_it() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let s = settings(&root);
        let doc = sample_doc();
        export(&doc, &s, &choose_base_name(&doc, &s, None));

        let mut other = sample_doc();
        other.meeting_id = "meeting-other".into();
        assert_eq!(choose_base_name(&other, &s, None), format!("{} (2)", BASE));
        assert_eq!(
            choose_base_name(&doc, &s, None),
            BASE,
            "same meeting id reuses its folder"
        );

        // A foreign folder with no meeting.json also counts as taken...
        let third = root.join(format!("{} (2)", BASE));
        std::fs::create_dir_all(&third).unwrap();
        assert_eq!(choose_base_name(&other, &s, None), format!("{} (3)", BASE));
        // ...unless it is the folder this meeting was in last time.
        assert_eq!(
            choose_base_name(&other, &s, Some(&third)),
            format!("{} (2)", BASE)
        );
    }

    #[test]
    fn missing_drive_is_unavailable_and_nothing_is_created_or_moved() {
        let tmp = tempfile::tempdir().unwrap();
        // Parent ("Volumes/Unplugged") does not exist, like an unplugged drive.
        let root = tmp
            .path()
            .join("Volumes")
            .join("Unplugged")
            .join("Meetings");
        let working = tmp.path().join("working");
        let mut doc = sample_doc();
        doc.recording_dir = Some(recording(&working, "Meeting 1"));
        let existing = Existing {
            previous_dir: None,
            working_dir: Some(working.clone()),
        };
        let err = write_export(&doc, &settings(&root), BASE, &existing).unwrap_err();
        assert!(matches!(err, ExportError::Unavailable(_)), "{:?}", err);
        assert!(!tmp.path().join("Volumes").exists(), "no phantom folders");
        assert!(working.join("Meeting 1").join("audio.mp4").is_file());
    }

    #[test]
    fn root_is_created_when_only_the_last_folder_is_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        assert!(!root.exists());
        export(&sample_doc(), &settings(&root), BASE);
        assert!(root.join(BASE).is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn read_only_folder_is_unavailable_and_leaves_no_partial_files() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        std::fs::create_dir(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o555)).unwrap();

        let err =
            write_export(&sample_doc(), &settings(&root), BASE, &Existing::default()).unwrap_err();
        let listing = names(&root);
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).unwrap();

        assert!(matches!(err, ExportError::Unavailable(_)), "{:?}", err);
        assert_eq!(listing, Vec::<String>::new());
    }

    #[test]
    fn index_appends_one_json_line_per_export() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let s = settings(&root);
        let mut doc = sample_doc();
        let first = export(&doc, &s, BASE);
        append_index(&root, &first.index_line).unwrap();
        doc.title = "Renamed".into();
        doc.updated = time("2026-12-03T16:00:00+00:00");
        let second = export(&doc, &s, BASE);
        append_index(&root, &second.index_line).unwrap();

        let text = std::fs::read_to_string(root.join(INDEX_FILE)).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert!(text.ends_with('\n'));
        assert_eq!(lines[0]["id"], lines[1]["id"]);
        assert_eq!(lines[0]["title"], "Hustle Badger weekly sync");
        assert_eq!(lines[1]["title"], "Renamed");
        assert!(lines[1]["updated"].as_str().unwrap() > lines[0]["updated"].as_str().unwrap());
        for key in ["id", "title", "start", "end", "source", "paths", "updated"] {
            assert!(lines[0].get(key).is_some(), "missing {}", key);
        }
    }

    #[test]
    fn relative_refs() {
        assert_eq!(
            relative_ref(Path::new("/r/m"), Path::new("/r/m/transcript.md")),
            "transcript.md"
        );
        assert_eq!(
            relative_ref(Path::new("/r/a"), Path::new("/r/b/t.md")),
            "../b/t.md"
        );
        assert_eq!(
            relative_ref(Path::new("/Volumes/A/x"), Path::new("/Users/me/t.md")),
            "/Users/me/t.md"
        );
    }
}
