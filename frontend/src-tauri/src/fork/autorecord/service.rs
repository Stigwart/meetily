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
    })
});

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
            "To skip this call, choose Cancel in the Meetnote menu-bar menu.",
        ),
        Some(Status::RecordingAuto { app: name }) => {
            let body = if settings.compliance_reminder {
                "Remember to tell the other participants that the call is being recorded."
            } else {
                "Stop any time from the Meetnote menu-bar menu."
            };
            notify(app, &format!("Recording {} call", name), body);
        }
        Some(Status::StoppingIn { seconds, .. }) => notify(
            app,
            &format!("Stopping recording in {}s", seconds),
            "To carry on, choose Keep recording in the Meetnote menu-bar menu.",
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

    let (actions, report, kind_changed) = {
        let mut shared = shared();
        let call = rules::detect(
            &snapshot.mic_users,
            shared.chrome_tabs.as_deref(),
            &settings.ignored_apps,
        );
        let now = STARTED.elapsed();
        let tick = Tick {
            now,
            call,
            running_apps: rules::connected_apps(&snapshot.connected, &settings.ignored_apps),
            recording,
        };
        let mut config = Config::new(settings.start_countdown_secs, settings.stop_grace_secs);
        config.stop_manual_after_call = settings.stop_manual_after_call;
        let actions = shared.machine.tick(&tick, &config);
        let report = Report {
            enabled: true,
            status: Some(shared.machine.status(now)),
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
                    &format!("The {} call is not being recorded. Open Meetnote to see why, or start recording by hand.", call.label),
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
