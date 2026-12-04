//! FORK: F8 - "Me vs Them" speaker labels. The microphone and the system
//! audio are transcribed separately: microphone lines are "Me" (`mic`), system
//! audio lines are "Them" (`system`). The saved audio keeps the two apart as
//! the left and right channels (decision P6-3).

pub mod cancel;
pub mod commands;
pub mod echo;
pub mod live;
pub mod retranscribe;
pub mod settings;
pub mod store;

/// Stored in `transcripts.speaker`.
pub const MIC: &str = "mic";
pub const SYSTEM: &str = "system";

/// Sent to the windows when a meeting's speaker labels were (re)written.
pub const EVENT_CHANGED: &str = "fork-speakers-changed";
