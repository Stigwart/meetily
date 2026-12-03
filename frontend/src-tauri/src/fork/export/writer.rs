//! FORK: writes an export to disk safely.
//!
//! Nothing is written directly under its final name: a meeting folder is built
//! as `.<name>.tmp` next to its destination and renamed into place, and single
//! files are written as `.<name>.tmp` and renamed. Tools watching the export
//! folder therefore never see half-written files.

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

#[derive(Debug, Clone, PartialEq)]
pub struct Written {
    pub base_name: String,
    /// The meeting's own folder, or the export root in "separate folders" mode.
    pub meeting_dir: PathBuf,
    pub summary: Option<PathBuf>,
    pub transcript: Option<PathBuf>,
    pub metadata: Option<PathBuf>,
    pub audio: Option<PathBuf>,
    /// The line appended to `meetings.jsonl`.
    pub index_line: Value,
}

/// Where each file of one meeting goes.
struct Layout {
    /// `Some` in single-folder mode.
    meeting_dir: Option<PathBuf>,
    summary: PathBuf,
    transcript: PathBuf,
    metadata: PathBuf,
    audio_dir: PathBuf,
    audio_stem: String,
}

fn layout(doc: &MeetingDoc, settings: &ExportSettings, base_name: &str) -> Layout {
    let root = settings.root_path();
    if settings.separate_folders {
        Layout {
            meeting_dir: None,
            summary: settings
                .folder_or_root(&settings.summaries_folder)
                .join(format!("{} - summary.md", base_name)),
            transcript: settings
                .folder_or_root(&settings.transcripts_folder)
                .join(format!("{} - transcript.md", base_name)),
            metadata: root.join(format!("{} - meeting.json", base_name)),
            audio_dir: settings.folder_or_root(&settings.audio_folder),
            audio_stem: format!("{} - audio", base_name),
        }
    } else {
        let dir = root
            .join(naming::structure_subdir(
                settings.structure,
                doc.start.naive_local(),
            ))
            .join(base_name);
        Layout {
            summary: dir.join("summary.md"),
            transcript: dir.join("transcript.md"),
            metadata: dir.join("meeting.json"),
            audio_dir: dir.clone(),
            audio_stem: "audio".to_string(),
            meeting_dir: Some(dir),
        }
    }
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

/// Checks every destination folder the current settings need.
pub fn check_destinations(settings: &ExportSettings) -> Result<(), ExportError> {
    ensure_destination(&settings.root_path(), "The export folder")?;
    if settings.separate_folders {
        ensure_destination(
            &settings.folder_or_root(&settings.summaries_folder),
            "The summaries folder",
        )?;
        ensure_destination(
            &settings.folder_or_root(&settings.transcripts_folder),
            "The transcripts folder",
        )?;
        if settings.export_audio {
            ensure_destination(
                &settings.folder_or_root(&settings.audio_folder),
                "The audio folder",
            )?;
        }
    }
    Ok(())
}

fn io_unavailable(what: &Path, e: std::io::Error) -> ExportError {
    ExportError::Unavailable(format!("Could not write {}: {}", what.display(), e))
}

/// Picks the name for a meeting's first export: the plain name, or ` (2)`,
/// ` (3)`... if another meeting already uses it. A name already holding this
/// same meeting (e.g. after reinstalling) is reused.
pub fn choose_base_name(doc: &MeetingDoc, settings: &ExportSettings) -> String {
    let base = naming::base_name(doc.start.naive_local(), &doc.title);
    for attempt in 1..=999 {
        let candidate = naming::with_suffix(&base, attempt);
        let l = layout(doc, settings, &candidate);
        let taken = match &l.meeting_dir {
            Some(dir) => dir.exists(),
            None => l.summary.exists() || l.transcript.exists() || l.metadata.exists(),
        };
        if !taken || metadata_belongs_to(&l.metadata, &doc.meeting_id) {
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

fn audio_extension(source: &Path) -> String {
    source
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .filter(|e| !e.is_empty())
        .unwrap_or_else(|| "mp4".to_string())
}

fn same_size(a: &Path, b: &Path) -> bool {
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.len() == b.len(),
        _ => false,
    }
}

/// Writes `bytes` to `dest` via a hidden temporary file in the same folder.
fn write_file_atomically(dest: &Path, bytes: &[u8]) -> Result<(), ExportError> {
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let tmp = dest.with_file_name(format!(".{}.tmp", name));
    std::fs::write(&tmp, bytes).map_err(|e| io_unavailable(dest, e))?;
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_unavailable(dest, e)
    })
}

fn copy_file_atomically(source: &Path, dest: &Path) -> Result<(), ExportError> {
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let tmp = dest.with_file_name(format!(".{}.tmp", name));
    std::fs::copy(source, &tmp).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_unavailable(dest, e)
    })?;
    std::fs::rename(&tmp, dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        io_unavailable(dest, e)
    })
}

/// Writes one meeting according to the settings and returns what was written.
/// Does not touch `meetings.jsonl`; call [`append_index`] with the result.
pub fn write_export(
    doc: &MeetingDoc,
    settings: &ExportSettings,
    base_name: &str,
) -> Result<Written, ExportError> {
    check_destinations(settings)?;
    let root = settings.root_path();
    let l = layout(doc, settings, base_name);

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
    let audio_source = doc
        .audio_source
        .as_deref()
        .filter(|p| settings.export_audio && p.is_file());
    let audio_dest = audio_source.map(|src| {
        l.audio_dir
            .join(format!("{}.{}", l.audio_stem, audio_extension(src)))
    });

    let summary_path = (want_summary || l.summary.is_file()).then(|| l.summary.clone());
    let transcript_path = (want_transcript || l.transcript.is_file()).then(|| l.transcript.clone());
    let metadata_path = (want_metadata || l.metadata.is_file()).then(|| l.metadata.clone());

    let refs_for = |from_dir: &Path| FileRefs {
        summary: summary_path.as_deref().map(|p| relative_ref(from_dir, p)),
        transcript: transcript_path
            .as_deref()
            .map(|p| relative_ref(from_dir, p)),
        audio: audio_dest.as_deref().map(|p| relative_ref(from_dir, p)),
    };
    let dir_of = |p: &Path| p.parent().map(Path::to_path_buf).unwrap_or_default();

    let mut files: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    if want_summary {
        if let Some(text) = document::summary_md(doc, &refs_for(&dir_of(&l.summary))) {
            files.push((l.summary.clone(), text.into_bytes()));
        }
    }
    if want_transcript {
        let text = document::transcript_md(doc, &refs_for(&dir_of(&l.transcript)));
        files.push((l.transcript.clone(), text.into_bytes()));
    }
    if want_metadata {
        let value = document::meeting_json(doc, &refs_for(&dir_of(&l.metadata)));
        let mut text = serde_json::to_string_pretty(&value)
            .map_err(|e| ExportError::Failed(format!("Could not build meeting.json: {}", e)))?;
        text.push('\n');
        files.push((l.metadata.clone(), text.into_bytes()));
    }

    match &l.meeting_dir {
        Some(final_dir) => {
            let parent = dir_of(final_dir);
            std::fs::create_dir_all(&parent).map_err(|e| io_unavailable(&parent, e))?;
            let tmp_dir = parent.join(format!(".{}.tmp", base_name));
            if tmp_dir.exists() {
                std::fs::remove_dir_all(&tmp_dir).map_err(|e| io_unavailable(&tmp_dir, e))?;
            }
            std::fs::create_dir(&tmp_dir).map_err(|e| io_unavailable(&tmp_dir, e))?;
            let staged = (|| -> Result<(), ExportError> {
                for (dest, bytes) in &files {
                    let name = dest.file_name().unwrap_or_default();
                    std::fs::write(tmp_dir.join(name), bytes)
                        .map_err(|e| io_unavailable(dest, e))?;
                }
                if let (Some(src), Some(dest)) = (audio_source, audio_dest.as_deref()) {
                    if !same_size(src, dest) {
                        let name = dest.file_name().unwrap_or_default();
                        std::fs::copy(src, tmp_dir.join(name))
                            .map_err(|e| io_unavailable(dest, e))?;
                    }
                }
                if final_dir.exists() {
                    // Re-export: replace files one by one (each rename is atomic).
                    for entry in
                        std::fs::read_dir(&tmp_dir).map_err(|e| io_unavailable(&tmp_dir, e))?
                    {
                        let entry = entry.map_err(|e| io_unavailable(&tmp_dir, e))?;
                        let dest = final_dir.join(entry.file_name());
                        std::fs::rename(entry.path(), &dest)
                            .map_err(|e| io_unavailable(&dest, e))?;
                    }
                    std::fs::remove_dir(&tmp_dir).map_err(|e| io_unavailable(&tmp_dir, e))
                } else {
                    std::fs::rename(&tmp_dir, final_dir).map_err(|e| io_unavailable(final_dir, e))
                }
            })();
            if staged.is_err() {
                let _ = std::fs::remove_dir_all(&tmp_dir);
            }
            staged?;
        }
        None => {
            for (dest, bytes) in &files {
                write_file_atomically(dest, bytes)?;
            }
            if let (Some(src), Some(dest)) = (audio_source, audio_dest.as_deref()) {
                if !same_size(src, dest) {
                    copy_file_atomically(src, dest)?;
                }
            }
        }
    }

    let rel = |p: &Option<PathBuf>| -> Value {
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
            "dir": rel(&l.meeting_dir),
            "summary": rel(&summary_path),
            "transcript": rel(&transcript_path),
            "metadata": rel(&metadata_path),
            "audio": rel(&audio_dest),
        },
        "updated": doc.updated.format("%Y-%m-%dT%H:%M:%S%:z").to_string(),
    });

    Ok(Written {
        base_name: base_name.to_string(),
        meeting_dir: l.meeting_dir.clone().unwrap_or(root),
        summary: summary_path,
        transcript: transcript_path,
        metadata: metadata_path,
        audio: audio_dest,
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

    const BASE: &str = "2026-12-03 1405 - Hustle Badger weekly sync";

    #[test]
    fn single_folder_export_writes_three_files_and_leaves_no_temp_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let s = settings(&root);
        let doc = sample_doc();

        let base = choose_base_name(&doc, &s);
        assert_eq!(base, BASE);
        let written = write_export(&doc, &s, &base).unwrap();

        assert_eq!(written.meeting_dir, root.join(BASE));
        assert_eq!(names(&root), vec![BASE]);
        assert_eq!(
            names(&root.join(BASE)),
            vec!["meeting.json", "summary.md", "transcript.md"]
        );
        let summary = std::fs::read_to_string(root.join(BASE).join("summary.md")).unwrap();
        assert!(summary.contains("transcript_file: \"transcript.md\""));
        let json: Value =
            serde_json::from_str(&std::fs::read_to_string(written.metadata.unwrap()).unwrap())
                .unwrap();
        assert_eq!(json["meeting_id"], "meeting-1234");
        assert_eq!(json["audio_file"], Value::Null);
        assert_eq!(written.index_line["paths"]["dir"], BASE);
        assert_eq!(
            written.index_line["paths"]["summary"],
            format!("{}/summary.md", BASE)
        );
    }

    #[test]
    fn year_month_structure_and_audio_copy() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let audio = tmp.path().join("audio.MP4");
        std::fs::write(&audio, b"fake audio bytes").unwrap();
        let mut s = settings(&root);
        s.structure = FolderStructure::YearMonth;
        s.export_audio = true;
        let mut doc = sample_doc();
        doc.audio_source = Some(audio.clone());

        let written = write_export(&doc, &s, BASE).unwrap();

        let dir = root.join("2026").join("12").join(BASE);
        assert_eq!(written.meeting_dir, dir);
        assert_eq!(
            names(&dir),
            vec!["audio.mp4", "meeting.json", "summary.md", "transcript.md"]
        );
        assert_eq!(
            std::fs::read(dir.join("audio.mp4")).unwrap(),
            b"fake audio bytes"
        );
        assert_eq!(
            std::fs::read(&audio).unwrap(),
            b"fake audio bytes",
            "source audio kept"
        );
        assert_eq!(
            written.index_line["paths"]["audio"],
            format!("2026/12/{}/audio.mp4", BASE)
        );
        let json: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("meeting.json")).unwrap())
                .unwrap();
        assert_eq!(json["audio_file"], "audio.mp4");
    }

    #[test]
    fn audio_is_not_copied_unless_enabled() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let audio = tmp.path().join("audio.mp4");
        std::fs::write(&audio, b"x").unwrap();
        let mut doc = sample_doc();
        doc.audio_source = Some(audio);
        let written = write_export(&doc, &settings(&root), BASE).unwrap();
        assert_eq!(written.audio, None);
        assert!(!root.join(BASE).join("audio.mp4").exists());
    }

    #[test]
    fn re_export_updates_content_in_place_and_keeps_the_folder_name() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let s = settings(&root);
        let mut doc = sample_doc();
        write_export(&doc, &s, BASE).unwrap();
        // A file another tool put in the folder must survive a re-export.
        std::fs::write(root.join(BASE).join("my-notes.txt"), "mine").unwrap();

        doc.title = "Renamed meeting".into();
        doc.summary_markdown = Some("New summary".into());
        let written = write_export(&doc, &s, BASE).unwrap();

        assert_eq!(
            names(&root),
            vec![BASE],
            "no new folder, no temp folder left"
        );
        assert_eq!(written.meeting_dir, root.join(BASE));
        let summary = std::fs::read_to_string(root.join(BASE).join("summary.md")).unwrap();
        assert!(summary.contains("title: \"Renamed meeting\""));
        assert!(summary.contains("# Renamed meeting\n\nNew summary\n"));
        assert!(!summary.contains("Ship on Friday"));
        assert_eq!(
            std::fs::read_to_string(root.join(BASE).join("my-notes.txt")).unwrap(),
            "mine"
        );
        assert_eq!(written.index_line["title"], "Renamed meeting");
    }

    #[test]
    fn missing_summary_exports_transcript_and_metadata_only() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let mut doc = sample_doc();
        doc.summary_markdown = None;
        doc.summary_status = SummaryStatus::Missing;

        let written = write_export(&doc, &settings(&root), BASE).unwrap();

        assert_eq!(
            names(&root.join(BASE)),
            vec!["meeting.json", "transcript.md"]
        );
        assert_eq!(written.summary, None);
        assert_eq!(written.index_line["summary_status"], "missing");
        assert_eq!(written.index_line["paths"]["summary"], Value::Null);

        // The summary arrives later: the same folder gains summary.md.
        doc.summary_markdown = Some("Late summary".into());
        doc.summary_status = SummaryStatus::Generated;
        let written = write_export(&doc, &settings(&root), BASE).unwrap();
        assert_eq!(
            names(&root.join(BASE)),
            vec!["meeting.json", "summary.md", "transcript.md"]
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
        let written = write_export(&sample_doc(), &s, BASE).unwrap();
        assert_eq!(names(&root.join(BASE)), vec!["summary.md"]);
        assert_eq!((written.transcript, written.metadata), (None, None));
        let summary = std::fs::read_to_string(root.join(BASE).join("summary.md")).unwrap();
        assert!(summary.contains("transcript_file: null"));
    }

    #[test]
    fn separate_folders_use_long_file_names_and_cross_references() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let summaries = tmp.path().join("Vault").join("Summaries");
        let audio_dir = tmp.path().join("Audio");
        std::fs::create_dir_all(&summaries).unwrap();
        std::fs::create_dir_all(&audio_dir).unwrap();
        let audio = tmp.path().join("audio.m4a");
        std::fs::write(&audio, b"aud").unwrap();
        let mut s = settings(&root);
        s.separate_folders = true;
        s.summaries_folder = summaries.to_string_lossy().to_string();
        s.audio_folder = audio_dir.to_string_lossy().to_string();
        s.export_audio = true;
        s.structure = FolderStructure::YearMonth; // ignored in this mode
        let mut doc = sample_doc();
        doc.audio_source = Some(audio);

        let written = write_export(&doc, &s, BASE).unwrap();

        assert_eq!(names(&summaries), vec![format!("{} - summary.md", BASE)]);
        assert_eq!(
            names(&root),
            vec![
                format!("{} - meeting.json", BASE),
                format!("{} - transcript.md", BASE)
            ]
        );
        assert_eq!(names(&audio_dir), vec![format!("{} - audio.m4a", BASE)]);
        assert_eq!(written.meeting_dir, root);
        let summary = std::fs::read_to_string(written.summary.unwrap()).unwrap();
        assert!(
            summary.contains(&format!(
                "transcript_file: \"../../Meetings/{} - transcript.md\"",
                BASE
            )),
            "{}",
            summary
        );
        assert_eq!(written.index_line["paths"]["dir"], Value::Null);
        assert_eq!(
            written.index_line["paths"]["transcript"],
            format!("{} - transcript.md", BASE)
        );
        assert_eq!(
            written.index_line["paths"]["summary"],
            summaries
                .join(format!("{} - summary.md", BASE))
                .to_string_lossy()
                .as_ref()
        );
    }

    #[test]
    fn a_name_taken_by_another_meeting_gets_a_suffix_but_the_same_meeting_reuses_it() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        let s = settings(&root);
        let doc = sample_doc();
        write_export(&doc, &s, &choose_base_name(&doc, &s)).unwrap();

        let mut other = sample_doc();
        other.meeting_id = "meeting-other".into();
        assert_eq!(choose_base_name(&other, &s), format!("{} (2)", BASE));
        assert_eq!(
            choose_base_name(&doc, &s),
            BASE,
            "same meeting id reuses its folder"
        );

        // A foreign folder with no meeting.json also counts as taken.
        std::fs::create_dir_all(root.join(format!("{} (2)", BASE))).unwrap();
        assert_eq!(choose_base_name(&other, &s), format!("{} (3)", BASE));
    }

    #[test]
    fn missing_drive_is_unavailable_and_nothing_is_created() {
        let tmp = tempfile::tempdir().unwrap();
        // Parent ("Volumes/Unplugged") does not exist, like an unplugged drive.
        let root = tmp
            .path()
            .join("Volumes")
            .join("Unplugged")
            .join("Meetings");
        let err = write_export(&sample_doc(), &settings(&root), BASE).unwrap_err();
        assert!(matches!(err, ExportError::Unavailable(_)), "{:?}", err);
        assert!(!tmp.path().join("Volumes").exists(), "no phantom folders");
    }

    #[test]
    fn root_is_created_when_only_the_last_folder_is_missing() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Meetings");
        assert!(!root.exists());
        write_export(&sample_doc(), &settings(&root), BASE).unwrap();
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

        let err = write_export(&sample_doc(), &settings(&root), BASE).unwrap_err();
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
        let first = write_export(&doc, &s, BASE).unwrap();
        append_index(&root, &first.index_line).unwrap();
        doc.title = "Renamed".into();
        doc.updated = time("2026-12-03T16:00:00+00:00");
        let second = write_export(&doc, &s, BASE).unwrap();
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
