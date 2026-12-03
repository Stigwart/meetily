//! FORK: re-transcribing a recording whose audio has "me" on the left channel
//! and "them" on the right, keeping the labels. Called from
//! `audio/retranscription.rs`.

use anyhow::{anyhow, Result};
use tauri::{AppHandle, Emitter, Manager, Runtime};

use super::live::{self, deinterleave};
use super::{store, EVENT_CHANGED, MIC, SYSTEM};
use crate::audio::audio_processing::resample_audio;
use crate::audio::common::split_segment_at_silence;
use crate::audio::decoder::DecodedAudio;
use crate::audio::vad::{get_speech_chunks, SpeechSegment};
use crate::state::AppState;

const WHISPER_RATE: u32 = 16000;
/// Same limit as the upstream re-transcription loop (25 seconds at 16 kHz).
const MAX_SEGMENT_SAMPLES: usize = 25 * 16000;

/// The two sides of a recording, each 16 kHz mono.
pub struct Channels {
    mic: Vec<f32>,
    system: Vec<f32>,
}

/// If this meeting's audio is a left/right recording, takes the two channels
/// out and hands back an empty file so the mixed-down path has nothing to do.
pub async fn take_channels<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    decoded: DecodedAudio,
) -> (DecodedAudio, Option<Channels>) {
    let split = match app.try_state::<AppState>() {
        Some(state) => store::is_split(state.db_manager.pool(), meeting_id).await,
        None => false,
    };
    if !split || decoded.channels != 2 || !live::current().enabled {
        return (decoded, None);
    }
    let rate = decoded.sample_rate;
    let samples = decoded.samples;
    let converted = tokio::task::spawn_blocking(move || {
        let (left, right) = deinterleave(&samples);
        // No loudness normalising: a silent side must stay silent.
        Channels {
            mic: resample_audio(&left, rate, WHISPER_RATE),
            system: resample_audio(&right, rate, WHISPER_RATE),
        }
    })
    .await;
    match converted {
        Ok(channels) => (
            DecodedAudio {
                samples: Vec::new(),
                sample_rate: rate,
                channels: 1,
                duration_seconds: decoded.duration_seconds,
            },
            Some(channels),
        ),
        Err(e) => {
            // The samples are gone with the failed task; the caller reports
            // "no speech" rather than transcribing nothing silently.
            log::error!("Speaker labels: could not separate the channels: {}", e);
            (
                DecodedAudio {
                    samples: Vec::new(),
                    sample_rate: rate,
                    channels: 1,
                    duration_seconds: decoded.duration_seconds,
                },
                None,
            )
        }
    }
}

fn split_long(segments: Vec<SpeechSegment>) -> Vec<SpeechSegment> {
    segments
        .into_iter()
        .flat_map(|segment| {
            if segment.samples.len() > MAX_SEGMENT_SAMPLES {
                split_segment_at_silence(&segment, MAX_SEGMENT_SAMPLES)
            } else {
                vec![segment]
            }
        })
        .collect()
}

/// For a left/right recording: the speech on each side, microphone first.
/// Returns the segments and how many of them are the microphone's. For any
/// other recording, returns the upstream segments untouched.
pub async fn segments(
    channels: Option<Channels>,
    upstream: Vec<SpeechSegment>,
    redemption_time_ms: u32,
) -> Result<(Vec<SpeechSegment>, Option<usize>)> {
    let Some(channels) = channels else {
        return Ok((upstream, None));
    };
    tokio::task::spawn_blocking(move || {
        let mut all = split_long(
            get_speech_chunks(&channels.mic, redemption_time_ms)
                .map_err(|e| anyhow!("VAD failed on the microphone channel: {}", e))?,
        );
        let mic_count = all.len();
        all.extend(split_long(
            get_speech_chunks(&channels.system, redemption_time_ms)
                .map_err(|e| anyhow!("VAD failed on the system audio channel: {}", e))?,
        ));
        Ok((all, Some(mic_count)))
    })
    .await
    .map_err(|e| anyhow!("VAD task panicked: {}", e))?
}

/// Who said segment number `index` (see [`segments`]).
pub fn speaker_at(mic_count: Option<usize>, index: usize) -> Option<&'static str> {
    mic_count.map(|count| if index < count { MIC } else { SYSTEM })
}

/// Stores the labels of the freshly written transcript lines and removes echo.
pub async fn label<R: Runtime>(
    app: &AppHandle<R>,
    meeting_id: &str,
    ids: Vec<String>,
    speakers: &[Option<&'static str>],
) {
    let labels: Vec<(String, &'static str)> = ids
        .into_iter()
        .zip(speakers.iter())
        .filter_map(|(id, speaker)| Some((id, (*speaker)?)))
        .collect();
    if labels.is_empty() {
        return;
    }
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let pool = state.db_manager.pool();
    if let Err(e) = store::label_ids(pool, &labels).await {
        log::error!(
            "Speaker labels: could not label meeting {}: {}",
            meeting_id,
            e
        );
        return;
    }
    match store::remove_echoes(pool, meeting_id).await {
        Ok(0) => {}
        Ok(n) => log::info!(
            "Speaker labels: removed {} echoed line(s) from meeting {}",
            n,
            meeting_id
        ),
        Err(e) => log::error!(
            "Speaker labels: echo check failed for meeting {}: {}",
            meeting_id,
            e
        ),
    }
    let _ = app.emit(EVENT_CHANGED, meeting_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn microphone_segments_come_first() {
        assert_eq!(speaker_at(None, 0), None);
        assert_eq!(speaker_at(Some(2), 0), Some(MIC));
        assert_eq!(speaker_at(Some(2), 1), Some(MIC));
        assert_eq!(speaker_at(Some(2), 2), Some(SYSTEM));
        assert_eq!(speaker_at(Some(0), 0), Some(SYSTEM));
    }
}
