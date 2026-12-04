//! FORK: speaker labels in the database.

use std::collections::HashMap;

use sqlx::SqlitePool;

use super::echo::{self, Line};
use super::live::Heard;
use super::MIC;

/// A stored line and the line heard live are the same line when they start
/// within this many seconds of each other.
const SAME_START: f64 = 0.02;

type StoredLine = (String, Option<f64>, Option<f64>, String, Option<String>);

async fn lines(pool: &SqlitePool, meeting_id: &str) -> Result<Vec<StoredLine>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, audio_start_time, audio_end_time, transcript, speaker FROM transcripts
         WHERE meeting_id = ? ORDER BY (audio_start_time IS NULL), audio_start_time, rowid",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await
}

/// Labels a just-saved recording's lines with who said them, using what was
/// heard live. Returns how many lines were labelled.
pub async fn label_from_heard(
    pool: &SqlitePool,
    meeting_id: &str,
    heard: &[Heard],
) -> Result<usize, sqlx::Error> {
    if heard.is_empty() {
        return Ok(0);
    }
    let mut used = vec![false; heard.len()];
    let mut labelled = 0;
    for (id, start, _, text, _) in lines(pool, meeting_id).await? {
        let Some(start) = start else { continue };
        // Both sides can start a line at the same instant, so prefer the one
        // with the same words.
        let candidates = |same_text: bool| {
            heard.iter().enumerate().position(|(i, h)| {
                !used[i]
                    && (h.start - start).abs() <= SAME_START
                    && (!same_text || h.text.trim() == text.trim())
            })
        };
        let Some(found) = candidates(true).or_else(|| candidates(false)) else {
            continue;
        };
        used[found] = true;
        sqlx::query("UPDATE transcripts SET speaker = ? WHERE id = ?")
            .bind(heard[found].speaker)
            .bind(&id)
            .execute(pool)
            .await?;
        labelled += 1;
    }
    Ok(labelled)
}

/// Sets the speaker of specific lines (after re-transcription).
pub async fn label_ids(
    pool: &SqlitePool,
    labels: &[(String, &'static str)],
) -> Result<(), sqlx::Error> {
    for (id, speaker) in labels {
        sqlx::query("UPDATE transcripts SET speaker = ? WHERE id = ?")
            .bind(speaker)
            .bind(id)
            .execute(pool)
            .await?;
    }
    Ok(())
}

/// Deletes "me" lines that are the microphone picking up what "they" said.
/// Returns how many were removed.
pub async fn remove_echoes(pool: &SqlitePool, meeting_id: &str) -> Result<usize, sqlx::Error> {
    let stored = lines(pool, meeting_id).await?;
    let labelled: Vec<(&String, Line)> = stored
        .iter()
        .filter_map(|(id, start, end, text, speaker)| {
            let speaker = speaker.as_deref()?;
            let start = (*start)?;
            Some((
                id,
                Line {
                    me: speaker == MIC,
                    start,
                    end: end.unwrap_or(start),
                    text: text.clone(),
                },
            ))
        })
        .collect();
    let just_lines: Vec<Line> = labelled.iter().map(|(_, line)| line.clone()).collect();
    let echoes = echo::echoes(&just_lines);
    for index in &echoes {
        sqlx::query("DELETE FROM transcripts WHERE id = ?")
            .bind(labelled[*index].0)
            .execute(pool)
            .await?;
    }
    Ok(echoes.len())
}

/// Records that the meeting's audio file has "me" left and "them" right.
pub async fn mark_split(pool: &SqlitePool, meeting_id: &str) -> Result<(), sqlx::Error> {
    crate::fork::export::store::ensure(pool, meeting_id).await?;
    sqlx::query("UPDATE fork_meeting_meta SET split_channels = 1 WHERE meeting_id = ?")
        .bind(meeting_id)
        .execute(pool)
        .await
        .map(|_| ())
}

pub async fn is_split(pool: &SqlitePool, meeting_id: &str) -> bool {
    sqlx::query_as::<_, (i64,)>("SELECT split_channels FROM fork_meeting_meta WHERE meeting_id = ?")
        .bind(meeting_id)
        .fetch_optional(pool)
        .await
        .ok()
        .flatten()
        .map(|(split,)| split != 0)
        .unwrap_or(false)
}

/// Transcript line id -> `mic` | `system`, for the lines that have a speaker.
pub async fn labels(
    pool: &SqlitePool,
    meeting_id: &str,
) -> Result<HashMap<String, String>, sqlx::Error> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, speaker FROM transcripts WHERE meeting_id = ? AND speaker IS NOT NULL AND speaker != ''",
    )
    .bind(meeting_id)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fork::export::store::test_support::*;
    use crate::fork::speakers::SYSTEM;

    fn heard(speaker: &'static str, start: f64, end: f64, text: &str) -> Heard {
        Heard {
            speaker,
            start,
            end,
            text: text.into(),
        }
    }

    #[tokio::test]
    async fn a_saved_recording_gets_its_labels_and_loses_its_echo() {
        let pool = pool().await;
        insert_meeting(&pool, "m1", "Call", "2026-12-03T14:35:00+00:00", None).await;
        // Saved in the order the lines were transcribed, not the order heard.
        insert_segment(
            &pool,
            "m1",
            1,
            "the launch is planned for the third week of march",
            Some(10.3),
            Some(14.2),
        )
        .await;
        insert_segment(
            &pool,
            "m1",
            2,
            "The launch is planned for the third week of March.",
            Some(10.0),
            Some(14.0),
        )
        .await;
        insert_segment(
            &pool,
            "m1",
            3,
            "Great, I will tell the team today.",
            Some(15.0),
            Some(17.0),
        )
        .await;
        insert_segment(&pool, "m1", 4, "Both started here.", Some(20.0), Some(21.0)).await;
        insert_segment(
            &pool,
            "m1",
            5,
            "At the same instant.",
            Some(20.0),
            Some(21.5),
        )
        .await;
        let live = vec![
            heard(
                MIC,
                10.3,
                14.2,
                "the launch is planned for the third week of march",
            ),
            heard(
                SYSTEM,
                10.0,
                14.0,
                "The launch is planned for the third week of March.",
            ),
            heard(MIC, 15.0, 17.0, "Great, I will tell the team today."),
            heard(SYSTEM, 20.0, 21.5, "At the same instant."),
            heard(MIC, 20.0, 21.0, "Both started here."),
        ];

        assert_eq!(label_from_heard(&pool, "m1", &live).await.unwrap(), 5);
        let all = labels(&pool, "m1").await.unwrap();
        assert_eq!(all["transcript-m1-2"], "system");
        assert_eq!(all["transcript-m1-3"], "mic");
        assert_eq!(all["transcript-m1-4"], "mic");
        assert_eq!(all["transcript-m1-5"], "system");

        assert_eq!(remove_echoes(&pool, "m1").await.unwrap(), 1);
        let left = labels(&pool, "m1").await.unwrap();
        assert_eq!(left.len(), 4);
        assert!(
            !left.contains_key("transcript-m1-1"),
            "the echoed copy is gone"
        );
        assert_eq!(remove_echoes(&pool, "m1").await.unwrap(), 0);
    }

    #[tokio::test]
    async fn unlabelled_meetings_are_left_alone() {
        let pool = pool().await;
        insert_meeting(&pool, "old", "Old", "2026-12-03T14:35:00+00:00", None).await;
        insert_segment(
            &pool,
            "old",
            1,
            "the same words said twice in a row",
            Some(1.0),
            Some(4.0),
        )
        .await;
        insert_segment(
            &pool,
            "old",
            2,
            "the same words said twice in a row",
            Some(1.2),
            Some(4.1),
        )
        .await;
        assert_eq!(label_from_heard(&pool, "old", &[]).await.unwrap(), 0);
        assert_eq!(remove_echoes(&pool, "old").await.unwrap(), 0);
        assert!(labels(&pool, "old").await.unwrap().is_empty());

        assert!(!is_split(&pool, "old").await);
        mark_split(&pool, "old").await.unwrap();
        assert!(is_split(&pool, "old").await);
        assert!(!is_split(&pool, "missing").await);
    }
}
