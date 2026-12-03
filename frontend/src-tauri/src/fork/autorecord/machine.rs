//! FORK: the auto-record decision logic. Given, once a second, "is a call in
//! progress?" and "is a recording running?", it decides when to start and
//! stop. It has no clock and touches nothing itself, so every rule is tested
//! with made-up timelines.

use std::time::Duration;

use serde::Serialize;

use super::rules::{Call, CallApp};

#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    /// Wait between detecting a call and starting (0 = start at once).
    pub start_countdown: Duration,
    /// How long the call app must be off the microphone before stopping.
    pub stop_grace: Duration,
    /// Warning time before an automatic stop, during which "Keep recording" works.
    pub stop_countdown: Duration,
    /// Give up if the recording has not started after this long.
    pub start_timeout: Duration,
    pub stop_timeout: Duration,
}

impl Config {
    pub fn new(start_countdown_secs: u32, stop_grace_secs: u32) -> Self {
        Self {
            start_countdown: Duration::from_secs(start_countdown_secs as u64),
            stop_grace: Duration::from_secs(stop_grace_secs as u64),
            stop_countdown: Duration::from_secs(10),
            start_timeout: Duration::from_secs(45),
            stop_timeout: Duration::from_secs(180),
        }
    }
}

/// What the world looks like right now.
#[derive(Debug, Clone, PartialEq)]
pub struct Tick {
    /// Time since the watcher started.
    pub now: Duration,
    /// The supported call in progress, if any (see `rules::detect`).
    pub call: Option<Call>,
    /// Call apps that are currently running at all (even if silent).
    pub running_apps: Vec<CallApp>,
    /// Whether the app is recording (started by anyone).
    pub recording: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Start(Call),
    Stop,
    /// The recording did not start in time; tell the user.
    StartFailed(Call),
}

/// What the menu bar shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Watching,
    StartingIn {
        app: CallApp,
        seconds: u64,
    },
    Starting {
        app: CallApp,
    },
    RecordingAuto {
        app: CallApp,
    },
    /// "Keep recording" was chosen; recording continues until the call is
    /// seen again and ends again, or until stopped by hand.
    RecordingKept {
        app: CallApp,
    },
    StoppingIn {
        app: CallApp,
        seconds: u64,
    },
    Stopping,
    RecordingManual,
    /// This call is not being recorded (cancelled, or stopped by hand).
    Skipping {
        app: CallApp,
    },
}

#[derive(Debug, Clone, PartialEq)]
enum State {
    Watching,
    Countdown {
        call: Call,
        deadline: Duration,
    },
    Starting {
        call: Call,
        since: Duration,
    },
    Recording {
        call: Call,
        quiet_since: Option<Duration>,
    },
    StopCountdown {
        call: Call,
        deadline: Duration,
    },
    Kept {
        call: Call,
    },
    Stopping {
        since: Duration,
    },
    Manual,
    Skipping {
        app: CallApp,
        absent_since: Option<Duration>,
    },
}

#[derive(Debug, Clone)]
pub struct Machine {
    state: State,
    /// The call behind the current/most recent auto-recording, until the
    /// saved meeting has been labelled with it.
    recorded_call: Option<Call>,
}

impl Default for Machine {
    fn default() -> Self {
        Self::new()
    }
}

fn seconds_left(deadline: Duration, now: Duration) -> u64 {
    let left = deadline.saturating_sub(now);
    left.as_secs() + u64::from(left.subsec_nanos() > 0)
}

impl Machine {
    pub fn new() -> Self {
        Self {
            state: State::Watching,
            recorded_call: None,
        }
    }

    /// After a recording has ended: do not start again for a call that is
    /// still going on.
    fn after_recording(tick: &Tick) -> State {
        match &tick.call {
            Some(call) => State::Skipping {
                app: call.app,
                absent_since: None,
            },
            None => State::Watching,
        }
    }

    /// Advances the logic by one observation and says what to do.
    pub fn tick(&mut self, tick: &Tick, config: &Config) -> Vec<Action> {
        let mut actions = Vec::new();
        let now = tick.now;
        let next = match self.state.clone() {
            State::Watching => {
                if tick.recording {
                    self.recorded_call = None;
                    State::Manual
                } else if let Some(call) = &tick.call {
                    if config.start_countdown.is_zero() {
                        actions.push(Action::Start(call.clone()));
                        State::Starting {
                            call: call.clone(),
                            since: now,
                        }
                    } else {
                        State::Countdown {
                            call: call.clone(),
                            deadline: now + config.start_countdown,
                        }
                    }
                } else {
                    State::Watching
                }
            }
            State::Countdown { call, deadline } => {
                if tick.recording {
                    // Started by hand during the countdown: never duplicate.
                    self.recorded_call = None;
                    State::Manual
                } else if tick.call.is_none() {
                    State::Watching
                } else if now >= deadline {
                    actions.push(Action::Start(call.clone()));
                    State::Starting { call, since: now }
                } else {
                    State::Countdown { call, deadline }
                }
            }
            State::Starting { call, since } => {
                if tick.recording {
                    self.recorded_call = Some(call.clone());
                    State::Recording {
                        call,
                        quiet_since: None,
                    }
                } else if now.saturating_sub(since) >= config.start_timeout {
                    actions.push(Action::StartFailed(call.clone()));
                    State::Skipping {
                        app: call.app,
                        absent_since: None,
                    }
                } else {
                    State::Starting { call, since }
                }
            }
            State::Recording { call, quiet_since } => {
                if !tick.recording {
                    Self::after_recording(tick)
                } else if tick.call.is_some() {
                    State::Recording {
                        call,
                        quiet_since: None,
                    }
                } else {
                    let quiet_since = quiet_since.unwrap_or(now);
                    let app_quit = !tick.running_apps.contains(&call.app);
                    if app_quit || now.saturating_sub(quiet_since) >= config.stop_grace {
                        if config.stop_countdown.is_zero() {
                            actions.push(Action::Stop);
                            State::Stopping { since: now }
                        } else {
                            State::StopCountdown {
                                call,
                                deadline: now + config.stop_countdown,
                            }
                        }
                    } else {
                        State::Recording {
                            call,
                            quiet_since: Some(quiet_since),
                        }
                    }
                }
            }
            State::StopCountdown { call, deadline } => {
                if !tick.recording {
                    Self::after_recording(tick)
                } else if tick.call.is_some() {
                    // The call came back (for example after unmuting).
                    State::Recording {
                        call,
                        quiet_since: None,
                    }
                } else if now >= deadline {
                    actions.push(Action::Stop);
                    State::Stopping { since: now }
                } else {
                    State::StopCountdown { call, deadline }
                }
            }
            State::Kept { call } => {
                if !tick.recording {
                    Self::after_recording(tick)
                } else if tick.call.is_some() {
                    State::Recording {
                        call,
                        quiet_since: None,
                    }
                } else {
                    State::Kept { call }
                }
            }
            State::Stopping { since } => {
                if !tick.recording || now.saturating_sub(since) >= config.stop_timeout {
                    Self::after_recording(tick)
                } else {
                    State::Stopping { since }
                }
            }
            State::Manual => {
                if tick.recording {
                    State::Manual
                } else {
                    Self::after_recording(tick)
                }
            }
            State::Skipping { app, absent_since } => {
                if tick.recording {
                    self.recorded_call = None;
                    State::Manual
                } else {
                    match &tick.call {
                        Some(call) if call.app == app => State::Skipping {
                            app,
                            absent_since: None,
                        },
                        // A different app's call is a new call.
                        Some(_) => {
                            self.state = State::Watching;
                            return self.tick(tick, config);
                        }
                        None => {
                            let absent_since = absent_since.unwrap_or(now);
                            let app_quit = !tick.running_apps.contains(&app);
                            if app_quit || now.saturating_sub(absent_since) >= config.stop_grace {
                                State::Watching
                            } else {
                                State::Skipping {
                                    app,
                                    absent_since: Some(absent_since),
                                }
                            }
                        }
                    }
                }
            }
        };
        self.state = next;
        actions
    }

    /// "Cancel" during the start countdown: do not record this call.
    /// Returns false if there was nothing to cancel.
    pub fn cancel_start(&mut self) -> bool {
        if let State::Countdown { call, .. } = &self.state {
            self.state = State::Skipping {
                app: call.app,
                absent_since: None,
            };
            true
        } else {
            false
        }
    }

    /// "Keep recording" during the stop countdown.
    pub fn keep_recording(&mut self) -> bool {
        if let State::StopCountdown { call, .. } = &self.state {
            self.state = State::Kept { call: call.clone() };
            true
        } else {
            false
        }
    }

    /// Forget everything (auto-record switched off or settings changed). A
    /// running recording is left alone and treated as a manual one.
    pub fn reset(&mut self) {
        self.state = State::Watching;
    }

    pub fn status(&self, now: Duration) -> Status {
        match &self.state {
            State::Watching => Status::Watching,
            State::Countdown { call, deadline } => Status::StartingIn {
                app: call.app,
                seconds: seconds_left(*deadline, now),
            },
            State::Starting { call, .. } => Status::Starting { app: call.app },
            State::Recording { call, .. } => Status::RecordingAuto { app: call.app },
            State::Kept { call } => Status::RecordingKept { app: call.app },
            State::StopCountdown { call, deadline } => Status::StoppingIn {
                app: call.app,
                seconds: seconds_left(*deadline, now),
            },
            State::Stopping { .. } => Status::Stopping,
            State::Manual => Status::RecordingManual,
            State::Skipping { app, .. } => Status::Skipping { app: *app },
        }
    }

    /// The call behind the auto-recording that is running or has just ended.
    /// Taken once, when the meeting is saved, to label it.
    pub fn take_recorded_call(&mut self) -> Option<Call> {
        self.recorded_call.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zoom() -> Call {
        Call {
            app: CallApp::Zoom,
            meet_code: None,
        }
    }

    fn meet() -> Call {
        Call {
            app: CallApp::GoogleMeet,
            meet_code: Some("abc-defg-hij".into()),
        }
    }

    /// Drives a machine second by second and performs its Start/Stop actions
    /// the way the app would (recording begins/ends one second later).
    struct Sim {
        machine: Machine,
        config: Config,
        second: u64,
        recording: bool,
        starts: Vec<Call>,
        stops: u32,
        failures: u32,
        /// When false, Start actions are ignored (simulates a failed start).
        start_works: bool,
    }

    impl Sim {
        fn new() -> Self {
            Self {
                machine: Machine::new(),
                config: Config::new(5, 20),
                second: 0,
                recording: false,
                starts: Vec::new(),
                stops: 0,
                failures: 0,
                start_works: true,
            }
        }

        /// Runs `seconds` one-second ticks with this call state. `running`
        /// says whether the call apps are still open.
        fn run_with(&mut self, seconds: u64, call: Option<Call>, running: bool) {
            for _ in 0..seconds {
                self.second += 1;
                let tick = Tick {
                    now: Duration::from_secs(self.second),
                    call: call.clone(),
                    running_apps: if running {
                        vec![CallApp::Zoom, CallApp::GoogleMeet, CallApp::SlackHuddle]
                    } else {
                        vec![]
                    },
                    recording: self.recording,
                };
                for action in self.machine.tick(&tick, &self.config) {
                    match action {
                        Action::Start(call) => {
                            self.starts.push(call);
                            if self.start_works {
                                self.recording = true;
                            }
                        }
                        Action::Stop => {
                            self.stops += 1;
                            self.recording = false;
                        }
                        Action::StartFailed(_) => self.failures += 1,
                    }
                }
            }
        }

        fn run(&mut self, seconds: u64, call: Option<Call>) {
            self.run_with(seconds, call, true);
        }

        fn status(&self) -> Status {
            self.machine.status(Duration::from_secs(self.second))
        }
    }

    #[test]
    fn a_call_starts_after_the_countdown_and_stops_after_the_grace_period() {
        let mut sim = Sim::new();
        sim.run(3, None);
        assert_eq!(sim.status(), Status::Watching);

        sim.run(1, Some(zoom()));
        assert_eq!(
            sim.status(),
            Status::StartingIn {
                app: CallApp::Zoom,
                seconds: 5
            }
        );
        sim.run(3, Some(zoom()));
        assert_eq!(
            sim.status(),
            Status::StartingIn {
                app: CallApp::Zoom,
                seconds: 2
            }
        );
        assert!(
            sim.starts.is_empty(),
            "nothing starts before the countdown ends"
        );
        sim.run(3, Some(zoom()));
        assert_eq!(sim.starts, vec![zoom()]);
        assert_eq!(sim.status(), Status::RecordingAuto { app: CallApp::Zoom });

        sim.run(600, Some(zoom()));
        assert_eq!(sim.stops, 0);

        // The call ends: 20s grace, then a 10s warning, then stop.
        sim.run(19, None);
        assert_eq!(sim.status(), Status::RecordingAuto { app: CallApp::Zoom });
        sim.run(2, None);
        assert!(matches!(
            sim.status(),
            Status::StoppingIn {
                app: CallApp::Zoom,
                ..
            }
        ));
        assert_eq!(sim.stops, 0);
        sim.run(10, None);
        assert_eq!(sim.stops, 1);
        sim.run(2, None);
        assert_eq!(sim.status(), Status::Watching);
        assert_eq!(sim.starts.len(), 1);
        assert_eq!(sim.machine.take_recorded_call(), Some(zoom()));
        assert_eq!(
            sim.machine.take_recorded_call(),
            None,
            "the label is used once"
        );
    }

    #[test]
    fn muting_does_not_stop_the_recording() {
        let mut sim = Sim::new();
        sim.run(10, Some(zoom()));
        assert!(sim.recording);
        // Muted for 60s while the app keeps the microphone: nothing changes.
        sim.run(60, Some(zoom()));
        // Even if muting released the microphone for a while (under the
        // grace period), the recording carries on.
        sim.run(15, None);
        sim.run(30, Some(zoom()));
        sim.run(15, None);
        sim.run(30, Some(zoom()));
        assert_eq!(sim.stops, 0);
        assert!(sim.recording);
    }

    #[test]
    fn the_call_coming_back_during_the_stop_warning_cancels_the_stop() {
        let mut sim = Sim::new();
        sim.run(10, Some(zoom()));
        sim.run(25, None);
        assert!(matches!(sim.status(), Status::StoppingIn { .. }));
        sim.run(5, Some(zoom()));
        assert_eq!(sim.status(), Status::RecordingAuto { app: CallApp::Zoom });
        sim.run(60, Some(zoom()));
        assert_eq!(sim.stops, 0);
    }

    #[test]
    fn dictation_and_other_apps_never_record() {
        let mut sim = Sim::new();
        // rules::detect returns no call for them, so the machine only sees `None`.
        sim.run(300, None);
        assert!(sim.starts.is_empty());
        assert_eq!(sim.status(), Status::Watching);
    }

    #[test]
    fn a_manual_recording_is_never_duplicated_or_stopped() {
        let mut sim = Sim::new();
        sim.recording = true; // started by hand
        sim.run(5, None);
        assert_eq!(sim.status(), Status::RecordingManual);
        sim.run(120, Some(zoom())); // join a call
        sim.run(60, None); // leave it
        assert!(sim.starts.is_empty(), "no second recording");
        assert_eq!(
            sim.stops, 0,
            "a manual recording is never stopped automatically"
        );
        assert!(sim.recording);

        // Stopped by hand while still in a call: that call is not auto-recorded.
        sim.run(10, Some(zoom()));
        sim.recording = false;
        sim.run(60, Some(zoom()));
        assert!(sim.starts.is_empty());
        assert_eq!(sim.status(), Status::Skipping { app: CallApp::Zoom });
        // The next call is.
        sim.run(30, None);
        sim.run(10, Some(zoom()));
        assert_eq!(sim.starts.len(), 1);
    }

    #[test]
    fn starting_by_hand_during_the_countdown_wins() {
        let mut sim = Sim::new();
        sim.run(2, Some(zoom()));
        sim.recording = true;
        sim.run(30, Some(zoom()));
        assert!(sim.starts.is_empty());
        assert_eq!(sim.status(), Status::RecordingManual);
        assert_eq!(
            sim.machine.take_recorded_call(),
            None,
            "a manual recording is not labelled as a call"
        );
    }

    #[test]
    fn cancel_skips_this_call_only() {
        let mut sim = Sim::new();
        sim.run(2, Some(zoom()));
        assert!(sim.machine.cancel_start());
        sim.run(600, Some(zoom()));
        assert!(sim.starts.is_empty());
        assert_eq!(sim.status(), Status::Skipping { app: CallApp::Zoom });
        // A short microphone drop-out during the skipped call does not restart the countdown.
        sim.run(10, None);
        sim.run(60, Some(zoom()));
        assert!(sim.starts.is_empty());
        // After the call has really ended, the next call records.
        sim.run(25, None);
        assert_eq!(sim.status(), Status::Watching);
        sim.run(10, Some(zoom()));
        assert_eq!(sim.starts.len(), 1);
        assert!(
            !sim.machine.cancel_start(),
            "nothing to cancel once recording"
        );
    }

    #[test]
    fn a_different_apps_call_is_not_skipped() {
        let mut sim = Sim::new();
        sim.run(2, Some(zoom()));
        sim.machine.cancel_start();
        sim.run(5, Some(zoom()));
        sim.run(10, Some(meet()));
        assert_eq!(sim.starts, vec![meet()]);
    }

    #[test]
    fn keep_recording_carries_on_until_the_next_end_signal() {
        let mut sim = Sim::new();
        sim.run(10, Some(zoom()));
        sim.run(25, None);
        assert!(matches!(sim.status(), Status::StoppingIn { .. }));
        assert!(sim.machine.keep_recording());
        sim.run(3600, None);
        assert_eq!(
            sim.stops, 0,
            "kept: no automatic stop while nothing changes"
        );
        assert_eq!(sim.status(), Status::RecordingKept { app: CallApp::Zoom });
        // The call is seen again, then ends again: that is the next end signal.
        sim.run(30, Some(zoom()));
        assert_eq!(sim.status(), Status::RecordingAuto { app: CallApp::Zoom });
        sim.run(31, None);
        assert_eq!(sim.stops, 1);
        assert!(
            !sim.machine.keep_recording(),
            "nothing to keep when not stopping"
        );
    }

    #[test]
    fn keep_recording_then_stopping_by_hand_returns_to_watching() {
        let mut sim = Sim::new();
        sim.run(10, Some(zoom()));
        sim.run(25, None);
        sim.machine.keep_recording();
        sim.run(60, None);
        sim.recording = false;
        sim.run(2, None);
        assert_eq!(sim.status(), Status::Watching);
        assert_eq!(sim.stops, 0);
    }

    #[test]
    fn quitting_the_call_app_skips_the_grace_period() {
        let mut sim = Sim::new();
        sim.run(10, Some(zoom()));
        sim.run_with(1, None, false);
        assert!(
            matches!(sim.status(), Status::StoppingIn { .. }),
            "{:?}",
            sim.status()
        );
        sim.run_with(10, None, false);
        assert_eq!(sim.stops, 1);
    }

    #[test]
    fn a_call_that_ends_during_the_countdown_is_not_recorded() {
        let mut sim = Sim::new();
        sim.run(3, Some(zoom()));
        sim.run(10, None);
        assert!(sim.starts.is_empty());
        assert_eq!(sim.status(), Status::Watching);
    }

    #[test]
    fn zero_countdown_starts_at_once() {
        let mut sim = Sim::new();
        sim.config = Config::new(0, 20);
        sim.run(1, Some(meet()));
        assert_eq!(sim.starts, vec![meet()]);
        sim.run(1, Some(meet()));
        assert_eq!(
            sim.status(),
            Status::RecordingAuto {
                app: CallApp::GoogleMeet
            }
        );
    }

    #[test]
    fn a_start_that_never_happens_is_reported_once_and_not_retried_for_this_call() {
        let mut sim = Sim::new();
        sim.start_works = false;
        sim.run(120, Some(zoom()));
        assert_eq!(sim.starts.len(), 1);
        assert_eq!(sim.failures, 1);
        assert_eq!(sim.status(), Status::Skipping { app: CallApp::Zoom });
    }

    #[test]
    fn stopping_an_auto_recording_by_hand_does_not_restart_it() {
        let mut sim = Sim::new();
        sim.run(60, Some(zoom()));
        sim.recording = false; // Stop clicked
        sim.run(300, Some(zoom()));
        assert_eq!(sim.starts.len(), 1);
        assert_eq!(sim.stops, 0);
    }

    #[test]
    fn back_to_back_calls_are_recorded_separately() {
        let mut sim = Sim::new();
        sim.run(60, Some(zoom()));
        sim.run(35, None);
        assert_eq!(sim.stops, 1);
        sim.run(60, Some(meet()));
        assert_eq!(sim.starts, vec![zoom(), meet()]);
        assert_eq!(sim.machine.take_recorded_call(), Some(meet()));
    }

    #[test]
    fn countdown_seconds_round_up() {
        assert_eq!(
            seconds_left(Duration::from_millis(5000), Duration::from_millis(100)),
            5
        );
        assert_eq!(
            seconds_left(Duration::from_secs(5), Duration::from_secs(5)),
            0
        );
        assert_eq!(
            seconds_left(Duration::from_secs(5), Duration::from_secs(9)),
            0
        );
    }
}
