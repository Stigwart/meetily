//! FORK: the auto-record background task. Once a second it looks at the
//! microphone, feeds the decision logic (`machine`) and carries out what it
//! decides: start, stop, menu-bar state, notifications.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use once_cell::sync::Lazy;
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_notification::NotificationExt;

use super::detector::{self, ChromeTabs};
use super::machine::{Action, Config, Machine, Status, Tick};
use super::rules::{self, Call, ChromeTab};
use super::settings::{self, AutoRecordSettings};

/// Frontend event carrying [`Report`] whenever the state changes.
pub const EVENT_STATUS: &str = "fork-autorecord-status";

const TICK: Duration = Duration::from_secs(1);
const CHROME_TIMEOUT: Duration = Duration::from_secs(3);
/// How often Chrome is asked for its tabs while it is using the microphone.
const CHROME_REFRESH: Duration = Duration::from_secs(5);
/// How often to ask again after macOS said this app may not ask Chrome.
const CHROME_RETRY_DENIED: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AutomationState {
    /// Chrome has not been asked yet (it has not used the microphone).
    Unknown,
    Granted,
    Denied,
}

/// What the UI and the menu bar show.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub enabled: bool,
    /// `None` while auto-record is off.
    pub status: Option<Status>,
    pub chrome_automation: AutomationState,
}

struct Shared {
    machine: Machine,
    report: Report,
    chrome_tabs: Option<Vec<ChromeTab>>,
    chrome_asked_at: Option<Instant>,
    chrome_automation: AutomationState,
    gate: Option<Gate>,
}

static STARTED: Lazy<Instant> = Lazy::new(Instant::now);
static SHARED: Lazy<Mutex<Shared>> = Lazy::new(|| {
    Mutex::new(Shared {
        machine: Machine::new(),
        report: Report {
            enabled: false,
            status: None,
            chrome_automation: AutomationState::Unknown,
        },
        chrome_tabs: None,
        chrome_asked_at: None,
        chrome_automation: AutomationState::Unknown,
        gate: None,
    })
});

/// The calendar's say on the call in progress (F3 `#norecord`). While it is
/// being asked, or if the answer is "do not record", the call is hidden from
/// the decision logic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GateState {
    Checking,
    Allowed,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Gate {
    app_key: String,
    label: String,
    state: GateState,
    absent_since: Option<Duration>,
}

#[derive(Debug, PartialEq, Eq)]
enum GateStep {
    /// Let the decision logic see the call (or the lack of one).
    Pass,
    /// Hide the call for now.
    Hold,
    /// Hide the call and ask the calendar about it.
    Check,
}

/// A call's verdict is forgotten once its app has been off the microphone this long.
const GATE_FORGET: Duration = Duration::from_secs(30);

fn gate_step(
    gate: &mut Option<Gate>,
    call: Option<&Call>,
    now: Duration,
    calendar_connected: bool,
) -> GateStep {
    if !calendar_connected {
        *gate = None;
        return GateStep::Pass;
    }
    match call {
        None => {
            if let Some(current) = gate {
                let since = *current.absent_since.get_or_insert(now);
                if now.saturating_sub(since) >= GATE_FORGET {
                    *gate = None;
                }
            }
            GateStep::Pass
        }
        Some(call) => match gate {
            Some(current) if current.app_key == call.app_key => {
                current.absent_since = None;
                if call.is_specific() {
                    current.label = call.label.clone();
                }
                match current.state {
                    GateState::Allowed => GateStep::Pass,
                    GateState::Checking | GateState::Blocked => GateStep::Hold,
                }
            }
            _ => {
                *gate = Some(Gate {
                    app_key: call.app_key.clone(),
                    label: call.label.clone(),
                    state: GateState::Checking,
                    absent_since: None,
                });
                GateStep::Check
            }
        },
    }
}

/// Asks the calendar whether this call may be recorded, and stores the answer.
fn check_calendar<R: Runtime>(app: &AppHandle<R>, call: Call) {
    use crate::fork::calendar::service::{call_verdict, Verdict};

    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let verdict = tokio::time::timeout(
            Duration::from_secs(25),
            call_verdict(&app, call.meet_code.clone()),
        )
        .await
        .unwrap_or(Verdict::Unreachable {
            reason: "the calendar did not answer in time".to_string(),
        });
        let state = if verdict == Verdict::Allowed {
            GateState::Allowed
        } else {
            GateState::Blocked
        };
        {
            let mut shared = shared();
            match shared.gate.as_mut() {
                Some(gate) if gate.app_key == call.app_key && gate.state == GateState::Checking => {
                    gate.state = state
                }
                // The call ended or changed while the calendar was being asked.
                _ => return,
            }
        }
        match verdict {
            Verdict::Allowed => {}
            Verdict::NoRecord { event_title } => {
                log::info!("Auto-record: call skipped, its calendar event is tagged #norecord");
                notify(
                    &app,
                    "Not recording this call",
                    &format!("“{}” is marked #norecord in your calendar.", event_title),
                );
            }
            Verdict::Unreachable { reason } => {
                log::warn!(
                    "Auto-record: call skipped, calendar unreachable: {}",
                    reason
                );
                notify(
                    &app,
                    "Auto-record skipped this call",
                    &format!("Notewright could not check your calendar for #norecord ({}). Start recording from the menu bar if you want this call recorded.", reason),
                );
            }
        }
    });
}

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn report() -> Report {
    shared().report.clone()
}

/// The call behind the auto-recording that is running or has just ended.
/// Taken once, when the meeting is saved, to label it.
pub fn take_recorded_call() -> Option<Call> {
    shared().machine.take_recorded_call()
}

/// Text shown next to the menu-bar icon.
pub fn tray_title(report: &Report) -> Option<String> {
    match report.status.as_ref()? {
        Status::Watching | Status::Skipping { .. } => Some("○".to_string()),
        Status::StartingIn { seconds, .. } => Some(format!("Rec in {}s", seconds)),
        Status::Starting { .. } => Some("Starting…".to_string()),
        Status::RecordingAuto { .. } | Status::RecordingKept { .. } => Some("● Auto".to_string()),
        Status::StoppingIn { seconds, .. } => Some(format!("Stop in {}s", seconds)),
        Status::Stopping => Some("Stopping…".to_string()),
        Status::RecordingManual => Some("●".to_string()),
    }
}

/// An extra line for the menu-bar menu: `(item id, text)`. No id = not clickable.
pub type MenuLine = (Option<&'static str>, String);

pub const MENU_CANCEL: &str = "fork_autorecord_cancel";
pub const MENU_KEEP: &str = "fork_autorecord_keep";

/// Lines added to the top of the menu-bar menu.
pub fn tray_lines(report: &Report) -> Vec<MenuLine> {
    let Some(status) = &report.status else {
        return Vec::new();
    };
    match status {
        Status::Watching => vec![(None, "Auto-record: watching for calls".to_string())],
        Status::StartingIn { app, .. } => vec![
            (None, format!("Auto-record: {} call detected", app)),
            (
                Some(MENU_CANCEL),
                "Cancel – don't record this call".to_string(),
            ),
        ],
        Status::Starting { app } => vec![(None, format!("Auto-record: starting ({})", app))],
        Status::RecordingAuto { app } => {
            vec![(None, format!("Auto-record: recording {} call", app))]
        }
        Status::RecordingKept { app } => {
            vec![(
                None,
                format!("Auto-record: keeping {} recording going", app),
            )]
        }
        Status::StoppingIn { app, .. } => vec![
            (None, format!("Auto-record: {} call ended, stopping", app)),
            (Some(MENU_KEEP), "Keep recording".to_string()),
        ],
        Status::Stopping => vec![(None, "Auto-record: stopping".to_string())],
        Status::RecordingManual => {
            vec![(None, "Auto-record: paused (manual recording)".to_string())]
        }
        Status::Skipping { app } => vec![(
            None,
            format!("Auto-record: not recording this {} call", app),
        )],
    }
}

/// Ignores the countdown seconds, so the menu is only rebuilt on real changes.
fn kind(report: &Report) -> String {
    match &report.status {
        None => "off".to_string(),
        Some(Status::StartingIn { app, .. }) => format!("starting_in:{}", app),
        Some(Status::StoppingIn { app, .. }) => format!("stopping_in:{}", app),
        Some(other) => format!("{:?}", other),
    }
}

fn notify<R: Runtime>(app: &AppHandle<R>, title: &str, body: &str) {
    if let Err(e) = app.notification().builder().title(title).body(body).show() {
        log::warn!("Could not show auto-record notification: {}", e);
    }
}

/// "Cancel" in the menu bar during the start countdown.
pub fn cancel_start<R: Runtime>(app: &AppHandle<R>) -> bool {
    let done = shared().machine.cancel_start();
    if done {
        log::info!("Auto-record: start cancelled by the user");
        refresh(app);
    }
    done
}

/// "Keep recording" in the menu bar during the stop countdown.
pub fn keep_recording<R: Runtime>(app: &AppHandle<R>) -> bool {
    let done = shared().machine.keep_recording();
    if done {
        log::info!("Auto-record: user chose to keep recording");
        refresh(app);
    }
    done
}

/// Re-publishes the current state right after a user action.
fn refresh<R: Runtime>(app: &AppHandle<R>) {
    let report = {
        let mut shared = shared();
        let status = shared.machine.status(STARTED.elapsed());
        shared.report.status = shared.report.enabled.then_some(status);
        shared.report.clone()
    };
    publish(app, &report, true);
}

fn publish<R: Runtime>(app: &AppHandle<R>, report: &Report, kind_changed: bool) {
    if let Some(tray) = app.tray_by_id("main-tray") {
        // An empty title clears the text; `None` leaves the old text on macOS.
        let _ = tray.set_title(Some(tray_title(report).unwrap_or_default()));
    }
    if kind_changed {
        crate::tray::update_tray_menu(app);
    }
    let _ = app.emit(EVENT_STATUS, report.clone());
}

fn announce<R: Runtime>(app: &AppHandle<R>, report: &Report, settings: &AutoRecordSettings) {
    match &report.status {
        Some(Status::StartingIn { app: name, seconds }) => notify(
            app,
            &format!("Recording {} call in {}s", name, seconds),
            "To skip this call, choose Cancel in the Notewright menu-bar menu.",
        ),
        Some(Status::RecordingAuto { app: name }) => {
            let body = if settings.compliance_reminder {
                "Remember to tell the other participants that the call is being recorded."
            } else {
                "Stop any time from the Notewright menu-bar menu."
            };
            notify(app, &format!("Recording {} call", name), body);
        }
        Some(Status::StoppingIn { seconds, .. }) => notify(
            app,
            &format!("Stopping recording in {}s", seconds),
            "To carry on, choose Keep recording in the Notewright menu-bar menu.",
        ),
        _ => {}
    }
}

/// Starts a recording the same way the menu-bar "Start Recording" item does
/// (through the main window's own start code), without showing the window
/// unless the user asked for that.
fn start_recording<R: Runtime>(app: &AppHandle<R>, call: &Call, settings: &AutoRecordSettings) {
    log::info!("Auto-record: starting recording for a {} call", call.label);
    if settings.show_window_on_start {
        crate::tray::focus_main_window(app);
    }
    match app.get_webview_window("main") {
        Some(window) => {
            if let Err(e) = window
                .eval("sessionStorage.setItem('autoStartRecording', 'true'); window.location.assign('/');")
            {
                log::error!("Auto-record: could not ask the window to start recording: {}", e);
            }
        }
        None => log::error!("Auto-record: main window not found, cannot start recording"),
    }
}

/// Stops the recording the same way the menu-bar "Stop Recording" item does.
async fn stop_recording<R: Runtime>(app: &AppHandle<R>) {
    use crate::audio::recording_commands::{self, RecordingArgs, StopOutcome};

    log::info!("Auto-record: stopping recording");
    let save_path = app
        .path()
        .app_data_dir()
        .map(|dir| {
            let stamp = chrono::Local::now().format("%Y-%m-%dT%H-%M-%S");
            dir.join(format!("recording-{}.wav", stamp))
                .to_string_lossy()
                .to_string()
        })
        .unwrap_or_default();
    match recording_commands::stop_recording(app.clone(), RecordingArgs { save_path }).await {
        Ok(StopOutcome::Stopped) => {
            // The frontend saves the meeting, exactly as after a manual stop.
            if let Err(e) = app.emit("recording-stop-complete", true) {
                log::error!("Auto-record: could not announce the stop: {}", e);
            }
        }
        Ok(_) => {}
        Err(e) => log::error!("Auto-record: failed to stop recording: {}", e),
    }
    crate::tray::update_tray_menu(app);
}

/// Decides whether Chrome should be asked for its tabs now.
fn chrome_query_due(asked_at: Option<Instant>, automation: AutomationState, now: Instant) -> bool {
    let wait = if automation == AutomationState::Denied {
        CHROME_RETRY_DENIED
    } else {
        CHROME_REFRESH
    };
    asked_at.map_or(true, |at| now.duration_since(at) >= wait)
}

async fn tick<R: Runtime>(app: &AppHandle<R>) {
    let settings = settings::load(app);
    if !settings.enabled {
        let changed = {
            let mut shared = shared();
            let was_enabled = shared.report.enabled;
            if was_enabled {
                shared.machine.reset();
                shared.report = Report {
                    enabled: false,
                    status: None,
                    chrome_automation: shared.chrome_automation,
                };
            }
            was_enabled
        };
        if changed {
            log::info!("Auto-record switched off");
            publish(app, &report(), true);
        }
        return;
    }

    let recording = crate::audio::recording_commands::is_recording().await;
    let snapshot = tokio::task::spawn_blocking(detector::snapshot)
        .await
        .unwrap_or_default();

    // Chrome's tabs are only read while Chrome itself is on the microphone.
    let chrome_on_mic = snapshot.mic_users.iter().any(|user| {
        rules::app_key(&user.bundle_id) == "com.google.Chrome"
            && !rules::is_ignored(&user.bundle_id, &settings.ignored_apps)
    });
    let ask_chrome = {
        let mut shared = shared();
        if !chrome_on_mic {
            shared.chrome_tabs = None;
            false
        } else if chrome_query_due(
            shared.chrome_asked_at,
            shared.chrome_automation,
            Instant::now(),
        ) {
            shared.chrome_asked_at = Some(Instant::now());
            true
        } else {
            false
        }
    };
    if ask_chrome {
        let answer = tokio::task::spawn_blocking(|| detector::chrome_call_tabs(CHROME_TIMEOUT))
            .await
            .unwrap_or_else(|e| ChromeTabs::Unavailable(e.to_string()));
        let mut shared = shared();
        match answer {
            ChromeTabs::Tabs(tabs) => {
                shared.chrome_tabs = Some(tabs);
                shared.chrome_automation = AutomationState::Granted;
            }
            ChromeTabs::NotPermitted => {
                shared.chrome_tabs = None;
                shared.chrome_automation = AutomationState::Denied;
            }
            // Keep the last known tabs through a hiccup.
            ChromeTabs::Unavailable(reason) => {
                log::debug!("Auto-record: Chrome tabs unavailable: {}", reason)
            }
        }
    }

    let calendar_connected = !crate::fork::calendar::service::accounts(app).is_empty();
    let mut to_check: Option<Call> = None;
    let (actions, report, kind_changed) = {
        let mut shared = shared();
        let seen = rules::detect(
            &snapshot.mic_users,
            shared.chrome_tabs.as_deref(),
            &settings.ignored_apps,
        );
        let now = STARTED.elapsed();
        // F3: a call is only acted on once the calendar has had its say.
        let call = match gate_step(&mut shared.gate, seen.as_ref(), now, calendar_connected) {
            GateStep::Pass => seen,
            GateStep::Hold => None,
            GateStep::Check => {
                to_check = seen;
                None
            }
        };
        let tick = Tick {
            now,
            call,
            running_apps: rules::connected_apps(&snapshot.connected, &settings.ignored_apps),
            recording,
        };
        let mut config = Config::new(settings.start_countdown_secs, settings.stop_grace_secs);
        config.stop_manual_after_call = settings.stop_manual_after_call;
        let actions = shared.machine.tick(&tick, &config);
        let mut status = shared.machine.status(now);
        if let (Status::Watching, Some(gate)) = (&status, &shared.gate) {
            if gate.state == GateState::Blocked && gate.absent_since.is_none() {
                status = Status::Skipping {
                    app: gate.label.clone(),
                };
            }
        }
        let report = Report {
            enabled: true,
            status: Some(status),
            chrome_automation: shared.chrome_automation,
        };
        if report == shared.report {
            (actions, None, false)
        } else {
            let kind_changed = kind(&report) != kind(&shared.report);
            shared.report = report.clone();
            (actions, Some(report), kind_changed)
        }
    };

    if let Some(call) = to_check {
        check_calendar(app, call);
    }
    for action in actions {
        match action {
            Action::Start(call) => start_recording(app, &call, &settings),
            Action::Stop => stop_recording(app).await,
            Action::StartFailed(call) => {
                log::error!(
                    "Auto-record: the recording for the {} call did not start",
                    call.label
                );
                notify(
                    app,
                    "Auto-record could not start",
                    &format!("The {} call is not being recorded. Open Notewright to see why, or start recording by hand.", call.label),
                );
            }
        }
    }
    if let Some(report) = report {
        if kind_changed {
            log::info!("Auto-record state: {}", kind(&report));
            announce(app, &report, &settings);
        }
        publish(app, &report, kind_changed);
    }
}

/// Starts the background task. Does nothing visible while auto-record is off.
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    Lazy::force(&STARTED);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        loop {
            tick(&app).await;
            tokio::time::sleep(TICK).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(status: Status) -> Report {
        Report {
            enabled: true,
            status: Some(status),
            chrome_automation: AutomationState::Unknown,
        }
    }

    fn call(app_key: &str, label: &str) -> Call {
        Call {
            app_key: app_key.into(),
            label: label.into(),
            source: "zoom".into(),
            meet_code: None,
        }
    }

    #[test]
    fn without_a_calendar_calls_pass_straight_through() {
        let mut gate = None;
        assert_eq!(
            gate_step(
                &mut gate,
                Some(&call("us.zoom.xos", "Zoom")),
                Duration::from_secs(1),
                false
            ),
            GateStep::Pass
        );
        assert_eq!(gate, None);
    }

    #[test]
    fn a_new_call_waits_for_the_calendar_and_the_answer_lasts_for_the_call() {
        let zoom = call("us.zoom.xos", "Zoom");
        let secs = Duration::from_secs;
        let mut gate = None;
        assert_eq!(
            gate_step(&mut gate, Some(&zoom), secs(1), true),
            GateStep::Check
        );
        assert_eq!(
            gate_step(&mut gate, Some(&zoom), secs(2), true),
            GateStep::Hold,
            "asked once, not every second"
        );
        gate.as_mut().unwrap().state = GateState::Allowed;
        assert_eq!(
            gate_step(&mut gate, Some(&zoom), secs(3), true),
            GateStep::Pass
        );
        // A short gap (joining from the preview screen) keeps the answer.
        assert_eq!(gate_step(&mut gate, None, secs(4), true), GateStep::Pass);
        assert_eq!(
            gate_step(&mut gate, Some(&zoom), secs(8), true),
            GateStep::Pass
        );
        // After the call has been gone for a while, the next call is asked about again.
        assert_eq!(gate_step(&mut gate, None, secs(10), true), GateStep::Pass);
        assert_eq!(gate_step(&mut gate, None, secs(41), true), GateStep::Pass);
        assert_eq!(gate, None);
        assert_eq!(
            gate_step(&mut gate, Some(&zoom), secs(42), true),
            GateStep::Check
        );
    }

    #[test]
    fn a_blocked_call_stays_hidden_but_another_apps_call_is_asked_about() {
        let secs = Duration::from_secs;
        let mut gate = None;
        gate_step(
            &mut gate,
            Some(&call("com.google.Chrome", "Google Chrome")),
            secs(1),
            true,
        );
        gate.as_mut().unwrap().state = GateState::Blocked;
        let meet = Call {
            app_key: "com.google.Chrome".into(),
            label: "Google Meet".into(),
            source: "google-meet".into(),
            meet_code: None,
        };
        for second in 2..200 {
            assert_eq!(
                gate_step(&mut gate, Some(&meet), secs(second), true),
                GateStep::Hold
            );
        }
        assert_eq!(
            gate.as_ref().unwrap().label,
            "Google Meet",
            "the better label is shown"
        );
        assert_eq!(
            gate_step(
                &mut gate,
                Some(&call("us.zoom.xos", "Zoom")),
                secs(200),
                true
            ),
            GateStep::Check
        );
    }

    #[test]
    fn menu_bar_shows_each_state() {
        let off = Report {
            enabled: false,
            status: None,
            chrome_automation: AutomationState::Unknown,
        };
        assert_eq!(tray_title(&off), None);
        assert!(tray_lines(&off).is_empty());
        assert_eq!(tray_title(&report(Status::Watching)).as_deref(), Some("○"));
        assert_eq!(
            tray_title(&report(Status::StartingIn {
                app: "Zoom".into(),
                seconds: 4
            }))
            .as_deref(),
            Some("Rec in 4s")
        );
        assert_eq!(
            tray_title(&report(Status::RecordingAuto { app: "Zoom".into() })).as_deref(),
            Some("● Auto")
        );
        assert_eq!(
            tray_title(&report(Status::RecordingManual)).as_deref(),
            Some("●")
        );
        assert_eq!(
            tray_title(&report(Status::StoppingIn {
                app: "Zoom".into(),
                seconds: 9
            }))
            .as_deref(),
            Some("Stop in 9s")
        );
    }

    #[test]
    fn cancel_and_keep_recording_are_offered_only_during_their_countdowns() {
        let ids = |status: Status| -> Vec<&'static str> {
            tray_lines(&report(status))
                .into_iter()
                .filter_map(|(id, _)| id)
                .collect()
        };
        assert_eq!(
            ids(Status::StartingIn {
                app: "Zoom".into(),
                seconds: 5
            }),
            vec![MENU_CANCEL]
        );
        assert_eq!(
            ids(Status::StoppingIn {
                app: "Zoom".into(),
                seconds: 5
            }),
            vec![MENU_KEEP]
        );
        for status in [
            Status::Watching,
            Status::RecordingAuto { app: "Zoom".into() },
            Status::RecordingManual,
            Status::Stopping,
            Status::Skipping { app: "Zoom".into() },
        ] {
            assert!(ids(status).is_empty());
        }
    }

    #[test]
    fn the_menu_is_not_rebuilt_for_every_countdown_second() {
        let a = report(Status::StartingIn {
            app: "Zoom".into(),
            seconds: 5,
        });
        let b = report(Status::StartingIn {
            app: "Zoom".into(),
            seconds: 4,
        });
        assert_ne!(a, b);
        assert_eq!(kind(&a), kind(&b));
        assert_ne!(kind(&a), kind(&report(Status::Watching)));
    }

    #[test]
    fn chrome_is_asked_every_few_seconds_and_rarely_once_denied() {
        let now = Instant::now();
        assert!(chrome_query_due(None, AutomationState::Unknown, now));
        let just_asked = Some(now - Duration::from_secs(2));
        assert!(!chrome_query_due(just_asked, AutomationState::Granted, now));
        let a_while_ago = Some(now - Duration::from_secs(6));
        assert!(chrome_query_due(a_while_ago, AutomationState::Granted, now));
        assert!(!chrome_query_due(a_while_ago, AutomationState::Denied, now));
        assert!(chrome_query_due(
            Some(now - Duration::from_secs(61)),
            AutomationState::Denied,
            now
        ));
    }
}
