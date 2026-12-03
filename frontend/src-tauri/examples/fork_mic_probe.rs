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

        let chrome_active = using_input
            .iter()
            .any(|b| b.starts_with("com.google.Chrome"));
        let meet_tabs = if chrome_active {
            meet_tabs()
        } else {
            BTreeSet::new()
        };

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
                    say("  Chrome Meet tabs: none found".to_string());
                } else {
                    say(format!(
                        "  Chrome Meet tabs: {}",
                        current.1.iter().cloned().collect::<Vec<_>>().join(", ")
                    ));
                }
            }
            previous = Some(current);
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

/// Meet call addresses open in Chrome. Other tabs are never printed.
#[cfg(target_os = "macos")]
fn meet_tabs() -> std::collections::BTreeSet<String> {
    let script = r#"tell application "Google Chrome" to get URL of tabs of windows"#;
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
        .split(',')
        .map(str::trim)
        .filter_map(|url| {
            let rest = url.strip_prefix("https://meet.google.com/")?;
            let code: String = rest
                .chars()
                .take_while(|c| c.is_ascii_lowercase() || *c == '-')
                .collect();
            let parts: Vec<&str> = code.split('-').collect();
            let looks_like_call = parts.len() == 3
                && parts[0].len() == 3
                && parts[1].len() == 4
                && parts[2].len() == 3;
            looks_like_call.then(|| format!("meet.google.com/{}", code))
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("This probe only runs on macOS.");
}
