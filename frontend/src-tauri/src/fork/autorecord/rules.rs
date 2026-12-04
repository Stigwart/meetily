//! FORK: decides, from what macOS reports, whether a call is in progress.
//! Pure logic so it can be tested with made-up process lists.
//!
//! Decision P2-2 (c): any app using the microphone counts as a call unless it
//! is on the ignore list (dictation tools and the like). When Chrome is the
//! app and its tabs can be read, the call is labelled Google Meet / Zoom /
//! Slack and the Meet code is captured.

use serde::Serialize;

/// This app. Always ignored: it uses the microphone itself while recording.
pub const OWN_BUNDLE_ID: &str = "com.stigwart.notewright";

pub const SOURCE_ZOOM: &str = "zoom";
pub const SOURCE_MEET: &str = "google-meet";
pub const SOURCE_SLACK: &str = "slack-huddle";
/// A call in an app we have no special label for.
pub const SOURCE_OTHER: &str = "other-call";

const CHROME: &str = "com.google.Chrome";
const ZOOM_APP: &str = "us.zoom.xos";
const SLACK_APP: &str = "com.tinyspeck.slackmacgap";

/// Apps that use the microphone but are not calls. Shown in Settings, where
/// more can be added. An entry also covers the app's helper processes.
pub fn default_ignored_apps() -> Vec<String> {
    [
        "com.apple.CoreSpeech",
        "com.apple.SpeechRecognitionCore",
        "com.apple.speech",
        "com.apple.Siri",
        "com.apple.siri",
        "com.apple.assistantd",
        "com.apple.corespeechd",
        "com.apple.VoiceMemos",
        "com.apple.VoiceOver",
        "com.apple.accessibility",
        "com.apple.controlcenter",
        "com.pais.handy",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// One process using microphone input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MicUser {
    pub bundle_id: String,
    /// The app's display name, when macOS knows it.
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChromeTab {
    pub url: String,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Call {
    /// Bundle ID of the app (helpers folded into their app), e.g. `com.google.Chrome`.
    pub app_key: String,
    /// Name shown to the user: "Google Meet", "Zoom", "FaceTime"...
    pub label: String,
    /// Value for the export's `source` field.
    pub source: String,
    /// `abc-defg-hij` for Google Meet, used to match a calendar event.
    pub meet_code: Option<String>,
}

impl Call {
    /// True if this call has a specific label rather than just an app name.
    pub fn is_specific(&self) -> bool {
        self.source != SOURCE_OTHER
    }
}

/// `com.google.Chrome.helper.renderer` -> `com.google.Chrome`.
pub fn app_key(bundle_id: &str) -> String {
    let lower = bundle_id.to_ascii_lowercase();
    match lower.find(".helper") {
        Some(index) => bundle_id[..index].to_string(),
        None => bundle_id.to_string(),
    }
}

/// True if `bundle_id` is `entry` itself or something inside it
/// (`entry.helper`, `entry.xpc.foo`), but not a different app that merely
/// starts with the same letters.
fn covered_by(bundle_id: &str, entry: &str) -> bool {
    let (bundle, entry) = (
        bundle_id.to_ascii_lowercase(),
        entry.trim().to_ascii_lowercase(),
    );
    if entry.is_empty() {
        return false;
    }
    bundle == entry
        || bundle
            .strip_prefix(&entry)
            .map(|rest| rest.starts_with('.'))
            .unwrap_or(false)
}

pub fn is_ignored(bundle_id: &str, ignored_apps: &[String]) -> bool {
    bundle_id.trim().is_empty()
        || covered_by(bundle_id, OWN_BUNDLE_ID)
        || ignored_apps
            .iter()
            .any(|entry| covered_by(bundle_id, entry))
}

/// Extracts the call code from a Google Meet call address
/// (`https://meet.google.com/abc-defg-hij?...`). The Meet home page, the
/// "new meeting" page and other pages give `None`.
pub fn meet_code(url: &str) -> Option<String> {
    let rest = url.trim().strip_prefix("https://meet.google.com/")?;
    let code: &str = rest.split(['?', '#', '/']).next().unwrap_or("");
    let parts: Vec<&str> = code.split('-').collect();
    let shape_ok =
        parts.len() == 3 && parts[0].len() == 3 && parts[1].len() == 4 && parts[2].len() == 3;
    let letters_ok = code.chars().all(|c| c.is_ascii_lowercase() || c == '-');
    (shape_ok && letters_ok).then(|| code.to_string())
}

fn host_and_path(url: &str) -> Option<(&str, &str)> {
    let rest = url.trim().strip_prefix("https://")?;
    let rest = rest.split(['?', '#']).next().unwrap_or("");
    Some(rest.split_once('/').unwrap_or((rest, "")))
}

/// A Zoom call running in the browser (`app.zoom.us/wc/...`, `<company>.zoom.us/wc/...`).
fn is_zoom_call_tab(url: &str) -> bool {
    host_and_path(url)
        .map(|(host, path)| {
            (host == "zoom.us" || host.ends_with(".zoom.us")) && path.starts_with("wc/")
        })
        .unwrap_or(false)
}

/// Slack in the browser. Slack is usually open all day, so this is only used
/// as a label when no Meet or Zoom call tab explains Chrome's microphone use.
fn is_slack_tab(url: &str) -> bool {
    host_and_path(url)
        .map(|(host, _)| host == "app.slack.com")
        .unwrap_or(false)
}

fn label_for_chrome(tabs: &[ChromeTab]) -> Option<(String, &'static str, Option<String>)> {
    if let Some(code) = tabs.iter().find_map(|tab| meet_code(&tab.url)) {
        return Some(("Google Meet".to_string(), SOURCE_MEET, Some(code)));
    }
    if tabs.iter().any(|tab| is_zoom_call_tab(&tab.url)) {
        return Some(("Zoom".to_string(), SOURCE_ZOOM, None));
    }
    if tabs.iter().any(|tab| is_slack_tab(&tab.url)) {
        return Some(("Slack".to_string(), SOURCE_SLACK, None));
    }
    None
}

fn fallback_name(app_key: &str) -> String {
    let last = app_key.rsplit('.').next().unwrap_or(app_key);
    let mut chars = last.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => "Call".to_string(),
    }
}

/// The call in progress, if any.
///
/// * `mic_users`: every process currently using microphone input.
/// * `chrome_tabs`: Chrome's open tabs if they could be read (`None` if the
///   permission is missing or Chrome did not answer). Only used for labelling.
///
/// With several apps on the microphone, one with a specific label wins, then
/// the first in the list.
pub fn detect(
    mic_users: &[MicUser],
    chrome_tabs: Option<&[ChromeTab]>,
    ignored_apps: &[String],
) -> Option<Call> {
    let mut calls: Vec<Call> = Vec::new();
    for user in mic_users {
        if is_ignored(&user.bundle_id, ignored_apps) {
            continue;
        }
        let key = app_key(&user.bundle_id);
        if calls.iter().any(|call| call.app_key == key) {
            continue;
        }
        let (label, source, code) = if covered_by(&key, CHROME) {
            chrome_tabs
                .and_then(label_for_chrome)
                .unwrap_or_else(|| ("Google Chrome".to_string(), SOURCE_OTHER, None))
        } else if covered_by(&key, ZOOM_APP) {
            ("Zoom".to_string(), SOURCE_ZOOM, None)
        } else if covered_by(&key, SLACK_APP) {
            ("Slack".to_string(), SOURCE_SLACK, None)
        } else {
            let name = user.name.clone().filter(|n| !n.trim().is_empty());
            (
                name.unwrap_or_else(|| fallback_name(&key)),
                SOURCE_OTHER,
                None,
            )
        };
        calls.push(Call {
            app_key: key,
            label,
            source: source.to_string(),
            meet_code: code,
        });
    }
    let specific = calls.iter().position(Call::is_specific);
    specific
        .map(|i| calls.swap_remove(i))
        .or_else(|| calls.into_iter().next())
}

/// App keys of processes connected to the audio system, minus ignored ones.
/// Used to notice that a call app has quit.
pub fn connected_apps(bundle_ids: &[String], ignored_apps: &[String]) -> Vec<String> {
    let mut keys: Vec<String> = bundle_ids
        .iter()
        .filter(|bundle| !is_ignored(bundle, ignored_apps))
        .map(|bundle| app_key(bundle))
        .collect();
    keys.sort();
    keys.dedup();
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    fn users(list: &[&str]) -> Vec<MicUser> {
        list.iter()
            .map(|s| MicUser {
                bundle_id: s.to_string(),
                name: None,
            })
            .collect()
    }

    fn tabs(list: &[&str]) -> Vec<ChromeTab> {
        list.iter()
            .map(|s| ChromeTab {
                url: s.to_string(),
                title: String::new(),
            })
            .collect()
    }

    fn detect_default(mic: &[&str], chrome: Option<&[&str]>) -> Option<Call> {
        let chrome = chrome.map(tabs);
        detect(&users(mic), chrome.as_deref(), &default_ignored_apps())
    }

    #[test]
    fn what_stuarts_mac_reported_during_dictation_is_not_a_call() {
        // Seen in the probe on 3 Dec 2026.
        assert_eq!(detect_default(&["com.apple.CoreSpeech"], None), None);
        assert_eq!(
            detect_default(&["com.apple.CoreSpeech", "com.pais.handy"], None),
            None
        );
        assert_eq!(detect_default(&[], None), None);
    }

    #[test]
    fn this_app_and_processes_without_a_bundle_id_are_ignored() {
        assert_eq!(
            detect_default(&["com.stigwart.notewright", "", "  "], None),
            None
        );
        assert_eq!(
            detect(&users(&["com.stigwart.notewright"]), None, &[]),
            None,
            "even with an empty ignore list"
        );
    }

    #[test]
    fn chrome_calls_are_labelled_from_their_tab() {
        let chrome = ["com.apple.CoreSpeech", "com.google.Chrome.helper"];
        let meet = detect_default(
            &chrome,
            Some(&[
                "https://mail.google.com/",
                "https://meet.google.com/rpn-rkeh-fma?authuser=0",
            ]),
        )
        .unwrap();
        assert_eq!(
            meet,
            Call {
                app_key: "com.google.Chrome".into(),
                label: "Google Meet".into(),
                source: "google-meet".into(),
                meet_code: Some("rpn-rkeh-fma".into())
            }
        );
        let zoom = detect_default(
            &chrome,
            Some(&[
                "https://app.slack.com/client/T1/C1",
                "https://app.zoom.us/wc/123456789/join",
            ]),
        )
        .unwrap();
        assert_eq!(
            (zoom.label.as_str(), zoom.source.as_str(), zoom.meet_code),
            ("Zoom", "zoom", None)
        );
        let slack = detect_default(
            &chrome,
            Some(&["https://app.slack.com/client/T1/C1", "https://example.com/"]),
        )
        .unwrap();
        assert_eq!(
            (slack.label.as_str(), slack.source.as_str()),
            ("Slack", "slack-huddle")
        );
    }

    #[test]
    fn chrome_still_records_when_tabs_cannot_be_read_or_no_call_tab_is_open() {
        let chrome = ["com.google.Chrome.helper"];
        for tabs in [
            None,
            Some(
                &[
                    "https://example.com/",
                    "https://meet.google.com/landing",
                    "https://zoom.us/pricing",
                ][..],
            ),
        ] {
            let call = detect_default(&chrome, tabs).unwrap();
            assert_eq!(
                (call.label.as_str(), call.source.as_str()),
                ("Google Chrome", "other-call")
            );
            assert_eq!(call.app_key, "com.google.Chrome");
        }
    }

    #[test]
    fn desktop_apps_are_detected_and_named() {
        let zoom = detect_default(&["us.zoom.xos"], None).unwrap();
        assert_eq!(
            (zoom.label.as_str(), zoom.source.as_str()),
            ("Zoom", "zoom")
        );
        let slack = detect_default(&["com.tinyspeck.slackmacgap.helper"], None).unwrap();
        assert_eq!(
            (
                slack.label.as_str(),
                slack.source.as_str(),
                slack.app_key.as_str()
            ),
            ("Slack", "slack-huddle", "com.tinyspeck.slackmacgap")
        );
        let teams = detect_default(&["com.microsoft.teams2.helper"], None).unwrap();
        assert_eq!(
            (
                teams.label.as_str(),
                teams.source.as_str(),
                teams.app_key.as_str()
            ),
            ("Teams2", "other-call", "com.microsoft.teams2")
        );
        let named = detect(
            &[MicUser {
                bundle_id: "com.apple.FaceTime".into(),
                name: Some("FaceTime".into()),
            }],
            None,
            &default_ignored_apps(),
        )
        .unwrap();
        assert_eq!(named.label, "FaceTime");
    }

    #[test]
    fn a_specific_call_wins_over_an_unlabelled_app() {
        let call = detect_default(&["com.some.recorder", "us.zoom.xos"], None).unwrap();
        assert_eq!(call.source, "zoom");
    }

    #[test]
    fn the_ignore_list_is_editable_and_exact() {
        let mut ignored = default_ignored_apps();
        assert!(detect(&users(&["com.superwhisper.app"]), None, &ignored).is_some());
        ignored.push(" com.superwhisper.app ".to_string());
        assert_eq!(
            detect(
                &users(&["com.superwhisper.app", "com.superwhisper.app.helper"]),
                None,
                &ignored
            ),
            None
        );
        // Similar-looking apps are not swallowed by an entry.
        assert!(detect(&users(&["com.superwhisper.application"]), None, &ignored).is_some());
        assert!(!is_ignored("com.google.Chrome", &ignored));
        ignored.push(String::new());
        assert!(
            !is_ignored("com.google.Chrome", &ignored),
            "an empty entry ignores nothing"
        );
    }

    #[test]
    fn meet_codes_are_read_only_from_call_addresses() {
        assert_eq!(
            meet_code("https://meet.google.com/abc-defg-hij").as_deref(),
            Some("abc-defg-hij")
        );
        assert_eq!(
            meet_code(" https://meet.google.com/abc-defg-hij#x ").as_deref(),
            Some("abc-defg-hij")
        );
        for not_a_call in [
            "https://meet.google.com/",
            "https://meet.google.com/new",
            "https://meet.google.com/home",
            "https://meet.google.com/abc-defg",
            "https://meet.google.com/ABC-DEFG-HIJ",
            "https://meet.google.com/abcd-efg-hij",
            "https://evil.example/https://meet.google.com/abc-defg-hij",
            "https://meet.google.com.evil.example/abc-defg-hij",
            "http://meet.google.com/abc-defg-hij",
        ] {
            assert_eq!(meet_code(not_a_call), None, "{}", not_a_call);
        }
    }

    #[test]
    fn zoom_browser_calls_are_recognised_by_address() {
        assert!(is_zoom_call_tab(
            "https://app.zoom.us/wc/123/join?pwd=secret"
        ));
        assert!(is_zoom_call_tab("https://acme.zoom.us/wc/join/123"));
        assert!(!is_zoom_call_tab("https://app.zoom.us/wc"));
        assert!(!is_zoom_call_tab("https://zoom.us/test"));
        assert!(!is_zoom_call_tab("https://notzoom.us/wc/1"));
        assert!(!is_zoom_call_tab("https://zoom.us.evil.example/wc/1"));
    }

    #[test]
    fn connected_apps_fold_helpers_and_drop_ignored() {
        let bundles: Vec<String> = [
            "com.google.Chrome",
            "com.google.Chrome.helper",
            "com.apple.CoreSpeech",
            "us.zoom.xos",
            "",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            connected_apps(&bundles, &default_ignored_apps()),
            vec!["com.google.Chrome", "us.zoom.xos"]
        );
    }
}
