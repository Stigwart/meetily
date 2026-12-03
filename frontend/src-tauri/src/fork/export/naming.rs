//! FORK: folder and file names for exports.

use std::path::PathBuf;

use chrono::{Datelike, NaiveDateTime};

use super::settings::FolderStructure;

/// Longest title part of a name, in characters.
pub const MAX_TITLE_CHARS: usize = 80;
const ILLEGAL: [char; 9] = ['/', ':', '\\', '*', '?', '"', '<', '>', '|'];

/// Makes a title safe to use in a file or folder name on macOS, Windows and
/// cloud drives: illegal and control characters removed, whitespace collapsed,
/// no leading dot, no trailing dot or space, at most [`MAX_TITLE_CHARS`].
pub fn sanitize_title(title: &str) -> String {
    let cleaned: String = title
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !ILLEGAL.contains(c) && !c.is_control())
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let truncated: String = collapsed
        .trim_start_matches('.')
        .chars()
        .take(MAX_TITLE_CHARS)
        .collect();
    let trimmed = truncated.trim().trim_end_matches(['.', ' ']).trim();
    if trimmed.is_empty() {
        "Untitled meeting".to_string()
    } else {
        trimmed.to_string()
    }
}

/// `YYYY-MM-DD HHmm - <Title>` from the meeting's local start time.
pub fn base_name(local_start: NaiveDateTime, title: &str) -> String {
    // The app's titles start with "ddmmyy hh:mm"; the folder name already
    // carries the date, so it is not repeated.
    format!(
        "{} - {}",
        local_start.format("%Y-%m-%d %H%M"),
        sanitize_title(crate::fork::calendar::matching::without_prefix(title))
    )
}

/// Adds ` (2)`, ` (3)`... for a name that is already taken by another meeting.
pub fn with_suffix(base: &str, attempt: u32) -> String {
    if attempt <= 1 {
        base.to_string()
    } else {
        format!("{} ({})", base, attempt)
    }
}

/// Sub-folder under the export root: nothing, `2026/` or `2026/12/`.
pub fn structure_subdir(structure: FolderStructure, local_start: NaiveDateTime) -> PathBuf {
    match structure {
        FolderStructure::Flat => PathBuf::new(),
        FolderStructure::Year => PathBuf::from(format!("{:04}", local_start.year())),
        FolderStructure::YearMonth => PathBuf::from(format!("{:04}", local_start.year()))
            .join(format!("{:02}", local_start.month())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn at(y: i32, m: u32, d: u32, h: u32, min: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, min, 0)
            .unwrap()
    }

    #[test]
    fn illegal_characters_are_removed() {
        assert_eq!(
            sanitize_title(r#"Q4: plan / review \ "draft" <v2> | a*b? ok"#),
            "Q4 plan review draft v2 ab ok"
        );
    }

    #[test]
    fn whitespace_control_characters_and_edges_are_cleaned() {
        assert_eq!(
            sanitize_title("  Weekly\tsync \n notes  "),
            "Weekly sync notes"
        );
        assert_eq!(sanitize_title("..hidden"), "hidden");
        assert_eq!(sanitize_title("Ends with dots... "), "Ends with dots");
        assert_eq!(sanitize_title("a\u{0000}b\u{0007}c"), "abc");
    }

    #[test]
    fn empty_or_all_illegal_titles_get_a_placeholder() {
        assert_eq!(sanitize_title(""), "Untitled meeting");
        assert_eq!(sanitize_title(" ///::: "), "Untitled meeting");
        assert_eq!(sanitize_title("..."), "Untitled meeting");
    }

    #[test]
    fn long_titles_are_cut_to_80_characters_without_splitting_unicode() {
        let long = "é".repeat(200);
        let out = sanitize_title(&long);
        assert_eq!(out.chars().count(), 80);
        let spaced = format!("{} tail", "x".repeat(79));
        assert_eq!(
            sanitize_title(&spaced),
            "x".repeat(79),
            "no trailing space after the cut"
        );
    }

    #[test]
    fn unicode_and_emoji_titles_are_kept() {
        assert_eq!(
            sanitize_title("Café ☕ Über-sync 日本"),
            "Café ☕ Über-sync 日本"
        );
    }

    #[test]
    fn base_name_uses_local_date_and_24h_time() {
        assert_eq!(
            base_name(at(2026, 12, 3, 14, 5), "Hustle Badger weekly sync"),
            "2026-12-03 1405 - Hustle Badger weekly sync"
        );
        // The app's own "ddmmyy hh:mm" title prefix is not repeated.
        assert_eq!(
            base_name(at(2026, 12, 3, 14, 5), "031226 14:05 Weekly sync"),
            "2026-12-03 1405 - Weekly sync"
        );
        assert_eq!(
            base_name(at(2026, 1, 9, 9, 0), "1:1"),
            "2026-01-09 0900 - 11"
        );
    }

    #[test]
    fn suffixes_start_at_two() {
        assert_eq!(with_suffix("a", 1), "a");
        assert_eq!(with_suffix("a", 2), "a (2)");
    }

    #[test]
    fn structure_subdirs() {
        let t = at(2026, 3, 7, 10, 0);
        assert_eq!(structure_subdir(FolderStructure::Flat, t), PathBuf::new());
        assert_eq!(
            structure_subdir(FolderStructure::Year, t),
            PathBuf::from("2026")
        );
        assert_eq!(
            structure_subdir(FolderStructure::YearMonth, t),
            PathBuf::from("2026/03")
        );
    }
}
