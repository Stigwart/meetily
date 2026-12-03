//! FORK: state for the recording in progress - whether it is being split into
//! "me" and "them", and which transcript line came from which side.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, RwLock};

use tauri::{AppHandle, Runtime};

use super::echo::{self, Line};
use super::settings::{self, SpeakerSettings};
use super::{MIC, SYSTEM};
use crate::audio::recording_state::DeviceType;

static SETTINGS: RwLock<Option<SpeakerSettings>> = RwLock::new(None);
/// The recording in progress is transcribed (and saved) as two streams.
static SPLIT: AtomicBool = AtomicBool::new(false);
/// Every line heard in the recording in progress.
static HEARD: Mutex<Vec<Heard>> = Mutex::new(Vec::new());

#[derive(Debug, Clone, PartialEq)]
pub struct Heard {
    pub speaker: &'static str,
    pub start: f64,
    pub end: f64,
    pub text: String,
}

pub fn init<R: Runtime>(app: &AppHandle<R>) {
    remember(settings::load(app));
}

pub fn remember(new: SpeakerSettings) {
    if let Ok(mut guard) = SETTINGS.write() {
        *guard = Some(new.cleaned());
    }
}

pub fn current() -> SpeakerSettings {
    SETTINGS
        .read()
        .ok()
        .and_then(|guard| guard.clone())
        .unwrap_or_default()
}

/// The label for a stored speaker value: the user's name, "Them", or "Speaker"
/// for lines from before this feature (or with it switched off).
pub fn label(raw: Option<&str>) -> String {
    match raw.map(str::trim) {
        Some(MIC) => current().my_name,
        Some(SYSTEM) => "Them".to_string(),
        _ => "Speaker".to_string(),
    }
}

/// A recording is starting. Returns whether it will be split.
pub fn begin_recording() -> bool {
    let split = current().enabled;
    SPLIT.store(split, Ordering::SeqCst);
    if let Ok(mut heard) = HEARD.lock() {
        heard.clear();
    }
    split
}

pub fn split_active() -> bool {
    SPLIT.load(Ordering::SeqCst)
}

/// Which side a piece of speech came from, or `None` when not splitting.
pub fn speaker_for(device: &DeviceType) -> Option<&'static str> {
    if !split_active() {
        return None;
    }
    Some(match device {
        DeviceType::Microphone => MIC,
        DeviceType::System => SYSTEM,
    })
}

fn line(heard: &Heard) -> Line {
    Line {
        me: heard.speaker == MIC,
        start: heard.start,
        end: heard.end,
        text: heard.text.clone(),
    }
}

/// A line was transcribed. Returns `false` if it should not be shown: it is
/// the microphone picking up what "they" just said. (When the microphone's
/// copy is transcribed first it is shown, and removed when the meeting is saved.)
pub fn heard(speaker: Option<&'static str>, start: f64, end: f64, text: &str) -> bool {
    let Some(speaker) = speaker else { return true };
    let new = Heard {
        speaker,
        start,
        end,
        text: text.to_string(),
    };
    let Ok(mut all) = HEARD.lock() else {
        return true;
    };
    if speaker == MIC {
        let theirs: Vec<Line> = all
            .iter()
            .filter(|h| h.speaker == SYSTEM)
            .map(line)
            .collect();
        if echo::is_echo(&line(&new), theirs.iter()) {
            return false;
        }
    }
    all.push(new);
    true
}

/// Takes everything heard in the recording that just finished.
pub fn take_heard() -> Vec<Heard> {
    HEARD
        .lock()
        .map(|mut heard| std::mem::take(&mut *heard))
        .unwrap_or_default()
}

/// Left = microphone, right = system audio, sample by sample.
pub fn interleave(mic: &[f32], system: &[f32]) -> Vec<f32> {
    let frames = mic.len().max(system.len());
    let mut out = Vec::with_capacity(frames * 2);
    for i in 0..frames {
        out.push(mic.get(i).copied().unwrap_or(0.0));
        out.push(system.get(i).copied().unwrap_or(0.0));
    }
    out
}

/// The opposite of [`interleave`].
pub fn deinterleave(stereo: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut left = Vec::with_capacity(stereo.len() / 2 + 1);
    let mut right = Vec::with_capacity(stereo.len() / 2 + 1);
    for frame in stereo.chunks(2) {
        left.push(frame[0]);
        right.push(frame.get(1).copied().unwrap_or(0.0));
    }
    (left, right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channels_survive_a_round_trip() {
        let stereo = interleave(&[1.0, 2.0, 3.0], &[-1.0, -2.0]);
        assert_eq!(stereo, vec![1.0, -1.0, 2.0, -2.0, 3.0, 0.0]);
        assert_eq!(
            deinterleave(&stereo),
            (vec![1.0, 2.0, 3.0], vec![-1.0, -2.0, 0.0])
        );
        assert_eq!(deinterleave(&[]), (vec![], vec![]));
    }

    // One test for everything that touches the shared recording state, so
    // parallel tests cannot interfere with each other.
    #[test]
    fn a_recording_is_split_labelled_and_echo_is_dropped() {
        remember(SpeakerSettings {
            enabled: false,
            my_name: "Stuart".into(),
        });
        assert!(!begin_recording());
        assert_eq!(speaker_for(&DeviceType::Microphone), None);
        assert!(heard(None, 0.0, 1.0, "mixed mode records nothing"));
        assert!(take_heard().is_empty());

        remember(SpeakerSettings {
            enabled: true,
            my_name: "Stuart".into(),
        });
        assert!(begin_recording());
        assert_eq!(speaker_for(&DeviceType::Microphone), Some(MIC));
        assert_eq!(speaker_for(&DeviceType::System), Some(SYSTEM));
        assert_eq!(label(Some("mic")), "Stuart");
        assert_eq!(label(Some("system")), "Them");
        assert_eq!(label(None), "Speaker");

        assert!(heard(
            Some(SYSTEM),
            10.0,
            14.0,
            "The launch is planned for the third week of March."
        ));
        assert!(
            !heard(
                Some(MIC),
                10.3,
                14.2,
                "the launch is planned for the third week of march"
            ),
            "echo of what they said"
        );
        assert!(heard(
            Some(MIC),
            15.0,
            17.0,
            "Great, I will tell the team today."
        ));
        let all = take_heard();
        assert_eq!(all.len(), 2);
        assert_eq!(all[1].speaker, MIC);
        assert!(take_heard().is_empty(), "taken once");

        assert!(begin_recording());
        assert!(take_heard().is_empty(), "a new recording starts clean");
        remember(SpeakerSettings::default());
        SPLIT.store(false, Ordering::SeqCst);
    }
}
