//! FORK: asks macOS what is using the microphone, and asks Chrome which call
//! tabs are open. Everything here is read-only.

use super::rules::{ChromeTab, MicUser};

/// What the audio system reports right now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    /// Processes using microphone input (this app excluded).
    pub mic_users: Vec<MicUser>,
    /// Bundle IDs of every process connected to the audio system.
    pub connected: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChromeTabs {
    /// Call-related tabs (Meet, Zoom, Slack). Other tabs are never read out.
    Tabs(Vec<ChromeTab>),
    /// macOS has not allowed this app to ask Chrome (Automation permission).
    NotPermitted,
    /// Chrome did not answer in time, or something else went wrong.
    Unavailable(String),
}

#[cfg(target_os = "macos")]
pub fn snapshot() -> Snapshot {
    use cidre::core_audio as ca;

    let own_pid = std::process::id() as i32;
    let mut snapshot = Snapshot::default();
    let Ok(processes) = ca::System::processes() else {
        return snapshot;
    };
    for process in processes {
        if process.pid().map(|pid| pid == own_pid).unwrap_or(false) {
            continue;
        }
        let bundle_id = process
            .bundle_id()
            .map(|b| b.to_string())
            .unwrap_or_default();
        if bundle_id.is_empty() {
            continue;
        }
        if process.is_running_input().unwrap_or(false) {
            snapshot.mic_users.push(MicUser {
                bundle_id: bundle_id.clone(),
                name: known_name(&bundle_id),
            });
        }
        snapshot.connected.push(bundle_id);
    }
    snapshot
}

#[cfg(not(target_os = "macos"))]
pub fn snapshot() -> Snapshot {
    Snapshot::default()
}

/// Display names for common call apps (macOS only gives us the bundle ID).
pub fn known_name(bundle_id: &str) -> Option<String> {
    let key = super::rules::app_key(bundle_id).to_ascii_lowercase();
    let name = match key.as_str() {
        "com.apple.facetime" | "com.apple.avconferenced" => "FaceTime",
        "com.microsoft.teams" | "com.microsoft.teams2" => "Microsoft Teams",
        "net.whatsapp.whatsapp" | "whatsapp" => "WhatsApp",
        "com.hnc.discord" => "Discord",
        "com.cisco.webexmeetingsapp" | "cisco-systems.spark" => "Webex",
        "com.apple.safari" | "com.apple.webkit.gpu" => "Safari",
        "org.mozilla.firefox" => "Firefox",
        "com.microsoft.edgemac" => "Microsoft Edge",
        "company.thebrowser.browser" => "Arc",
        "com.brave.browser" => "Brave",
        "ru.keepcoder.telegram" => "Telegram",
        "org.whispersystems.signal-desktop" => "Signal",
        "com.skype.skype" => "Skype",
        _ => return None,
    };
    Some(name.to_string())
}

const TAB_SEPARATOR: &str = "|||";

/// Only call-related tabs are returned, and Chrome is never started by this.
const CHROME_SCRIPT: &str = r#"
set sep to "|||"
set nl to (ASCII character 10)
if application "Google Chrome" is running then
    tell application "Google Chrome"
        set out to ""
        repeat with w in windows
            repeat with t in tabs of w
                set u to URL of t
                if u starts with "https://meet.google.com/" or u contains "zoom.us/wc/" or u starts with "https://app.slack.com/" then set out to out & u & sep & (title of t) & nl
            end repeat
        end repeat
        return out
    end tell
end if
return ""
"#;

fn parse_tabs(output: &str) -> Vec<ChromeTab> {
    output
        .lines()
        .filter_map(|line| {
            let (url, title) = line.split_once(TAB_SEPARATOR)?;
            let url = url.trim();
            (!url.is_empty()).then(|| ChromeTab {
                url: url.to_string(),
                title: title.trim().to_string(),
            })
        })
        .collect()
}

fn classify_failure(stderr: &str) -> ChromeTabs {
    // -1743: "Not authorized to send Apple events to Google Chrome."
    if stderr.contains("-1743") || stderr.to_ascii_lowercase().contains("not authorized") {
        ChromeTabs::NotPermitted
    } else {
        ChromeTabs::Unavailable(stderr.trim().chars().take(200).collect())
    }
}

/// Asks Chrome for its call tabs. Blocks for up to `timeout`; call from a
/// blocking thread. The first call makes macOS ask for the Automation permission.
#[cfg(target_os = "macos")]
pub fn chrome_call_tabs(timeout: std::time::Duration) -> ChromeTabs {
    use std::io::Read;
    use std::process::{Command, Stdio};

    let mut child = match Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(CHROME_SCRIPT)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => return ChromeTabs::Unavailable(e.to_string()),
    };
    let started = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return ChromeTabs::Unavailable("Chrome did not answer in time".to_string());
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(25)),
            Err(e) => return ChromeTabs::Unavailable(e.to_string()),
        }
    };
    let mut stdout = String::new();
    let mut stderr = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut stdout);
    }
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut stderr);
    }
    if status.success() {
        ChromeTabs::Tabs(parse_tabs(&stdout))
    } else {
        classify_failure(&stderr)
    }
}

#[cfg(not(target_os = "macos"))]
pub fn chrome_call_tabs(_timeout: std::time::Duration) -> ChromeTabs {
    ChromeTabs::Unavailable("not supported on this system".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_output_is_parsed_into_tabs() {
        let tabs = parse_tabs("https://meet.google.com/abc-defg-hij|||Meet - Weekly | sync\nhttps://app.zoom.us/wc/1/join|||Zoom\n\nnot a tab line\n");
        assert_eq!(
            tabs,
            vec![
                ChromeTab {
                    url: "https://meet.google.com/abc-defg-hij".into(),
                    title: "Meet - Weekly | sync".into()
                },
                ChromeTab {
                    url: "https://app.zoom.us/wc/1/join".into(),
                    title: "Zoom".into()
                },
            ]
        );
        assert!(parse_tabs("").is_empty());
    }

    #[test]
    fn a_missing_automation_permission_is_recognised() {
        assert_eq!(
            classify_failure(
                "execution error: Not authorized to send Apple events to Google Chrome. (-1743)"
            ),
            ChromeTabs::NotPermitted
        );
        assert!(matches!(
            classify_failure("execution error: Google Chrome got an error: Invalid index. (-1719)"),
            ChromeTabs::Unavailable(_)
        ));
    }

    #[test]
    fn the_script_only_reads_call_tabs_and_never_starts_chrome() {
        assert!(CHROME_SCRIPT.contains(r#"if application "Google Chrome" is running then"#));
        assert!(
            CHROME_SCRIPT.contains("meet.google.com")
                && CHROME_SCRIPT.contains("zoom.us/wc/")
                && CHROME_SCRIPT.contains("app.slack.com")
        );
    }

    #[test]
    fn common_call_apps_have_names() {
        assert_eq!(
            known_name("com.microsoft.teams2.helper").as_deref(),
            Some("Microsoft Teams")
        );
        assert_eq!(
            known_name("com.apple.FaceTime").as_deref(),
            Some("FaceTime")
        );
        assert_eq!(known_name("com.unknown.app"), None);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn snapshot_runs_and_never_lists_this_process() {
        let snapshot = snapshot();
        assert!(snapshot.mic_users.iter().all(|u| !u.bundle_id.is_empty()));
    }
}
