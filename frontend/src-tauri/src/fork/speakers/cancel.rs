//! FORK: echo cancellation (decision P6-4). Without headphones the microphone
//! hears the speakers as well as the user. The system audio is the exact
//! signal the speakers played, so it can be subtracted from the microphone
//! signal before transcription. Uses the WebRTC canceller (AEC3) via `sonora`.

use sonora::config::{EchoCanceller, EchoCanceller3Config};
use sonora::{AudioProcessing, Config, StreamConfig};

/// How much more leftover echo the suppressor tolerates than WebRTC's default
/// before it starts cutting into the microphone signal. Chosen on two real
/// recordings of talking over laptop speakers: at 1 the user's sentences were
/// lost, at 16 and above the speakers' words came back.
const GENTLER: f32 = 6.0;

/// Removes the system audio from the microphone signal, 10 ms at a time.
pub struct Canceller {
    processor: AudioProcessing,
    frame: usize,
    mic: Vec<f32>,
    system: Vec<f32>,
    scratch: Vec<f32>,
}

impl Canceller {
    /// `sample_rate` must be 16000, 32000 or 48000 (what the canceller supports).
    pub fn new(sample_rate: u32) -> Option<Self> {
        if !matches!(sample_rate, 16000 | 32000 | 48000) {
            log::warn!("Speaker labels: no echo cancellation at {} Hz", sample_rate);
            return None;
        }
        let stream = StreamConfig::new(sample_rate as _, 1);
        let frame = stream.num_frames();
        // The stock settings also thin out the user's own voice while they talk
        // over the speakers; the transcriber then drops their words. Asking
        // the second, "suppressor" stage to act only when the leftover echo is
        // clearly louder than the user keeps their voice whole.
        let mut tuning = EchoCanceller3Config::default();
        for stage in [
            &mut tuning.suppressor.normal_tuning,
            &mut tuning.suppressor.nearend_tuning,
        ] {
            for mask in [&mut stage.mask_lf, &mut stage.mask_hf] {
                mask.enr_transparent *= GENTLER;
                mask.enr_suppress *= GENTLER;
            }
        }
        let processor = AudioProcessing::builder()
            .config(Config {
                echo_canceller: Some(EchoCanceller::default()),
                ..Default::default()
            })
            .echo_canceller3_config(tuning)
            .capture_config(stream)
            .render_config(stream)
            .build();
        Some(Self {
            processor,
            frame,
            mic: Vec::new(),
            system: Vec::new(),
            scratch: vec![0.0; frame],
        })
    }

    /// Feeds the same stretch of time from both sides and returns the cleaned
    /// microphone signal. Audio that does not fill a whole 10 ms frame waits
    /// for the next call, so the output can be shorter than the input.
    pub fn process(&mut self, mic: &[f32], system: &[f32]) -> Vec<f32> {
        self.mic.extend_from_slice(mic);
        self.system.extend_from_slice(system);
        let frames = self.mic.len().min(self.system.len()) / self.frame;
        let mut cleaned = Vec::with_capacity(frames * self.frame);
        for index in 0..frames {
            let range = index * self.frame..(index + 1) * self.frame;
            let played = &self.system[range.clone()];
            let heard = &self.mic[range];
            let ok = self
                .processor
                .process_render_f32(&[played], &mut [&mut self.scratch[..]])
                .is_ok()
                && self
                    .processor
                    .process_capture_f32(&[heard], &mut [&mut self.scratch[..]])
                    .is_ok();
            // If the canceller refuses a frame, pass the microphone through.
            cleaned.extend_from_slice(if ok { &self.scratch } else { heard });
        }
        self.mic.drain(..frames * self.frame);
        self.system.drain(..frames * self.frame);
        cleaned
    }

    /// Cleans a whole recording at once; the result is as long as `mic`.
    pub fn clean_all(sample_rate: u32, mic: &[f32], system: &[f32]) -> Vec<f32> {
        let Some(mut canceller) = Self::new(sample_rate) else {
            return mic.to_vec();
        };
        let frame = canceller.frame;
        let padded = mic.len().div_ceil(frame) * frame;
        let mut left = mic.to_vec();
        left.resize(padded, 0.0);
        let mut right = system.to_vec();
        right.resize(padded, 0.0);
        let mut cleaned = canceller.process(&left, &right);
        cleaned.truncate(mic.len());
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise(len: usize, mut seed: u32) -> Vec<f32> {
        (0..len)
            .map(|_| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.4
            })
            .collect()
    }

    fn power(samples: &[f32]) -> f32 {
        samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32
    }

    #[test]
    fn speaker_sound_is_removed_from_the_microphone() {
        let rate = 16000;
        let system = noise(rate * 6, 7);
        // The microphone hears the speakers 5 ms late and quieter.
        let mut mic = vec![0.0; system.len()];
        for i in 80..system.len() {
            mic[i] = system[i - 80] * 0.5;
        }
        let cleaned = Canceller::clean_all(rate as u32, &mic, &system);
        assert_eq!(cleaned.len(), mic.len());
        let tail = rate * 4..rate * 6;
        assert!(
            power(&cleaned[tail.clone()]) < power(&mic[tail]) / 100.0,
            "the echo should be at least 20 dB quieter once the canceller has settled"
        );
    }

    /// The live pipeline runs at 48 kHz and hands over 50 ms at a time.
    #[test]
    fn it_works_at_the_live_rate_in_live_sized_pieces() {
        let rate = 48000;
        let system = noise(rate * 6, 11);
        let mut mic = vec![0.0; system.len()];
        for i in 240..system.len() {
            mic[i] = system[i - 240] * 0.5;
        }
        let mut canceller = Canceller::new(rate as u32).unwrap();
        let mut cleaned = Vec::new();
        for (heard, played) in mic.chunks(2400).zip(system.chunks(2400)) {
            let piece = canceller.process(heard, played);
            assert_eq!(piece.len(), heard.len());
            cleaned.extend(piece);
        }
        let tail = rate * 4..rate * 6;
        assert!(power(&cleaned[tail.clone()]) < power(&mic[tail]) / 100.0);
    }

    #[test]
    fn a_silent_system_side_leaves_the_microphone_alone() {
        let rate = 16000;
        let mic = noise(rate * 2, 3);
        let cleaned = Canceller::clean_all(rate as u32, &mic, &vec![0.0; mic.len()]);
        let tail = rate..rate * 2;
        let ratio = power(&cleaned[tail.clone()]) / power(&mic[tail]);
        assert!(ratio > 0.5 && ratio < 2.0, "ratio was {}", ratio);
    }

    #[test]
    fn odd_sized_pieces_come_out_whole() {
        let mut canceller = Canceller::new(16000).unwrap();
        let mut out = 0;
        for _ in 0..10 {
            out += canceller.process(&[0.0; 250], &[0.0; 250]).len();
        }
        assert_eq!(out, 2400, "2500 samples in, 15 whole frames out");
        assert!(Canceller::new(44100).is_none());
    }
}
