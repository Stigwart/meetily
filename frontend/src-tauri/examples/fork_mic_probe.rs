//! FORK: read-only probe used while designing auto-record (F2).
//!
//! Once a second it asks macOS which processes are using microphone input and
//! prints a line whenever that changes. While Chrome is using the microphone
//! it also asks Chrome for open Google Meet tabs. Nothing is recorded.
//!
//! Run with `scripts/fork/mic-probe.sh`. Output also goes to `target/mic-probe.log`.

#[cfg(target_os = "macos")]
fn main() {
    use std::collections::BTreeSet;
    use std::io::Write;

    if std::env::args().any(|a| a == "--tabs-once") {
        println!("{:?}", meet_tabs());
        return;
    }
    let log_path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "mic-probe.log".to_string());
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .expect("could not open log file");
    let mut say = |line: String| {
        let stamped = format!("{} {}", chrono::Local::now().format("%H:%M:%S"), line);
        println!("{}", stamped);
        let _ = writeln!(log, "{}", stamped);
    };

    say("--- probe started (Ctrl+C to stop) ---".to_string());
    let mut previous: Option<(BTreeSet<String>, BTreeSet<String>)> = None;
    loop {
        let mut using_input = BTreeSet::new();
        match cidre::core_audio::System::processes() {
            Ok(processes) => {
                for process in processes {
                    if !process.is_running_input().unwrap_or(false) {
                        continue;
                    }
                    let bundle = process
                        .bundle_id()
                        .map(|b| b.to_string())
                        .unwrap_or_else(|_| "(no bundle id)".to_string());
                    let pid = process
                        .pid()
                        .map(|p| p.to_string())
                        .unwrap_or_else(|_| "?".to_string());
                    let _ = pid; // pids change between runs; the bundle id is what matters
                    using_input.insert(bundle);
                }
            }
            Err(e) => say(format!("could not list audio processes: {:?}", e)),
        }

        // Asked every second (not only while Chrome uses the microphone) so we
        // can see what the Meet tab looks like while muted and after leaving.
        let chrome_active = true;
        let meet_tabs = meet_tabs();
        let current = (using_input, meet_tabs);
        if previous.as_ref() != Some(&current) {
            if current.0.is_empty() {
                say("microphone in use by: nobody".to_string());
            } else {
                say(format!(
                    "microphone in use by: {}",
                    current.0.iter().cloned().collect::<Vec<_>>().join(", ")
                ));
            }
            if chrome_active {
                if current.1.is_empty() {
                    say("  Chrome call tabs: none".to_string());
                } else {
                    say(format!(
                        "  Chrome call tabs: {}",
                        current.1.iter().cloned().collect::<Vec<_>>().join(", ")
                    ));
                }
            }
            previous = Some(current);
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

/// Google Meet tabs open in Chrome, as "address | tab title". Other tabs are
/// never printed, and Chrome is not started if it is not running.
#[cfg(target_os = "macos")]
fn meet_tabs() -> std::collections::BTreeSet<String> {
    let script = r#"
set sep to "|||"
set nl to (ASCII character 10)
if application "Google Chrome" is running then
    tell application "Google Chrome"
        set out to ""
        repeat with w in windows
            repeat with t in tabs of w
                set u to URL of t
                if u starts with "https://meet.google.com/" or u contains "zoom.us/" or u contains "slack.com/" then set out to out & u & sep & (title of t) & nl
            end repeat
        end repeat
        return out
    end tell
end if
return ""
"#;
    let output = match std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(script)
        .output()
    {
        Ok(output) => output,
        Err(e) => return [format!("(could not ask Chrome: {})", e)].into(),
    };
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return [format!("(Chrome did not answer: {})", error)].into();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let (url, title) = line.split_once("|||")?;
            // Drop everything after "?" (Zoom puts passwords there).
            let address = url
                .strip_prefix("https://")?
                .split(['?', '#'])
                .next()
                .unwrap_or("");
            Some(format!("{} | {}", address, title.trim()))
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("This probe only runs on macOS.");
}
