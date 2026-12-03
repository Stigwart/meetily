//! FORK: decides, from what macOS reports, whether a supported call is in
//! progress. Pure logic so it can be tested with made-up process lists.

use serde::Serialize;

use super::settings::AutoRecordSettings;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum CallApp {
    Zoom,
    GoogleMeet,
    SlackHuddle,
}

impl CallApp {
    /// Value written to the export's `source` field.
    pub fn source(self) -> &'static str {
        match self {
            CallApp::Zoom => "zoom",
            CallApp::GoogleMeet => "google-meet",
            CallApp::SlackHuddle => "slack-huddle",
        }
    }

    /// Name shown to the user.
    pub fn label(self) -> &'static str {
        match self {
            CallApp::Zoom => "Zoom",
            CallApp::GoogleMeet => "Google Meet",
            CallApp::SlackHuddle => "Slack",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Call {
    pub app: CallApp,
    /// `abc-defg-hij` for Google Meet, used later to match a calendar event.
    pub meet_code: Option<String>,
}

const ZOOM: &str = "us.zoom.xos";
const SLACK: &str = "com.tinyspeck.slackmacgap";
const CHROME: &str = "com.google.Chrome";

/// True if `bundle_id` is the app itself or one of its helper processes
/// (`<app>.helper`, `<app>.helper.renderer`...), but not a different app that
/// merely starts with the same letters (`com.google.Chrome.canary`,
/// `us.zoom.xosfoo`).
fn belongs_to(bundle_id: &str, app: &str) -> bool {
    match bundle_id.strip_prefix(app) {
        Some("") => true,
        Some(rest) => {
            let rest = rest.to_ascii_lowercase();
            rest.starts_with(".helper")
                || rest.starts_with(".framework")
                || rest.starts_with(".app")
        }
        None => false,
    }
}

pub fn is_chrome(bundle_id: &str) -> bool {
    belongs_to(bundle_id, CHROME)
}

/// Extracts the call code from a Google Meet call address
/// (`https://meet.google.com/abc-defg-hij?...`). The Meet home page, the
/// "new meeting" page and other Google pages give `None`.
pub fn meet_code(url: &str) -> Option<String> {
    let rest = url
        .trim()
        .strip_prefix("https://meet.google.com/")
        .or_else(|| url.trim().strip_prefix("http://meet.google.com/"))?;
    let code: &str = rest.split(['?', '#', '/']).next().unwrap_or("");
    let parts: Vec<&str> = code.split('-').collect();
    let shape_ok =
        parts.len() == 3 && parts[0].len() == 3 && parts[1].len() == 4 && parts[2].len() == 3;
    let letters_ok = code.chars().all(|c| c.is_ascii_lowercase() || c == '-');
    (shape_ok && letters_ok).then(|| code.to_string())
}

/// The supported call in progress, if any.
///
/// * `input_users`: bundle IDs of every process currently using microphone input.
/// * `chrome_tab_urls`: addresses of Chrome's open tabs (only needed when
///   Chrome is using input; pass an empty list otherwise).
///
/// If several are active at once the order is Zoom, Google Meet, Slack.
pub fn detect(
    input_users: &[String],
    chrome_tab_urls: &[String],
    settings: &AutoRecordSettings,
) -> Option<Call> {
    let using = |app: &str| input_users.iter().any(|bundle| belongs_to(bundle, app));

    if settings.zoom && using(ZOOM) {
        return Some(Call {
            app: CallApp::Zoom,
            meet_code: None,
        });
    }
    if settings.google_meet && using(CHROME) {
        if let Some(code) = chrome_tab_urls.iter().find_map(|url| meet_code(url)) {
            return Some(Call {
                app: CallApp::GoogleMeet,
                meet_code: Some(code),
            });
        }
    }
    if settings.slack && using(SLACK) {
        return Some(Call {
            app: CallApp::SlackHuddle,
            meet_code: None,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_on() -> AutoRecordSettings {
        AutoRecordSettings {
            enabled: true,
            ..Default::default()
        }
    }

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn zoom_and_its_helpers_are_detected() {
        for bundle in [
            "us.zoom.xos",
            "us.zoom.xos.helper",
            "us.zoom.xos.Helper.Renderer",
        ] {
            let call = detect(&ids(&[bundle]), &[], &all_on()).unwrap();
            assert_eq!(call.app, CallApp::Zoom, "{}", bundle);
        }
    }

    #[test]
    fn slack_huddle_is_detected_through_its_helper() {
        let call = detect(&ids(&["com.tinyspeck.slackmacgap.helper"]), &[], &all_on()).unwrap();
        assert_eq!(
            call,
            Call {
                app: CallApp::SlackHuddle,
                meet_code: None
            }
        );
    }

    #[test]
    fn chrome_counts_only_with_a_meet_call_tab() {
        let chrome = ids(&["com.google.Chrome.helper"]);
        assert_eq!(detect(&chrome, &[], &all_on()), None);
        let other_tabs = ids(&[
            "https://example.com/",
            "https://meet.google.com/",
            "https://meet.google.com/new",
            "https://meet.google.com/landing",
        ]);
        assert_eq!(
            detect(&chrome, &other_tabs, &all_on()),
            None,
            "voice typing in a web page must not record"
        );
        let with_call = ids(&[
            "https://mail.google.com/",
            "https://meet.google.com/abc-defg-hij?authuser=0",
        ]);
        assert_eq!(
            detect(&chrome, &with_call, &all_on()),
            Some(Call {
                app: CallApp::GoogleMeet,
                meet_code: Some("abc-defg-hij".into())
            })
        );
        // A Meet tab without Chrome using the microphone is not a call.
        assert_eq!(detect(&[], &with_call, &all_on()), None);
    }

    #[test]
    fn other_apps_are_ignored() {
        let others = ids(&[
            "com.apple.VoiceMemos",
            "com.apple.SpeechRecognitionCore.speechrecognitiond",
            "com.superwhisper.app",
            "com.stigwart.meetnote",
            "com.google.Chrome.canary",
            "us.zoom.xosfoo",
            "com.microsoft.teams2",
            "(no bundle id)",
        ]);
        assert_eq!(
            detect(
                &others,
                &ids(&["https://meet.google.com/abc-defg-hij"]),
                &all_on()
            ),
            None
        );
    }

    #[test]
    fn per_app_switches_are_respected() {
        let everything = ids(&[
            "us.zoom.xos",
            "com.google.Chrome.helper",
            "com.tinyspeck.slackmacgap.helper",
        ]);
        let tabs = ids(&["https://meet.google.com/abc-defg-hij"]);
        assert_eq!(
            detect(&everything, &tabs, &all_on()).unwrap().app,
            CallApp::Zoom
        );
        let no_zoom = AutoRecordSettings {
            zoom: false,
            ..all_on()
        };
        assert_eq!(
            detect(&everything, &tabs, &no_zoom).unwrap().app,
            CallApp::GoogleMeet
        );
        let only_slack = AutoRecordSettings {
            zoom: false,
            google_meet: false,
            ..all_on()
        };
        assert_eq!(
            detect(&everything, &tabs, &only_slack).unwrap().app,
            CallApp::SlackHuddle
        );
        let none = AutoRecordSettings {
            zoom: false,
            google_meet: false,
            slack: false,
            ..all_on()
        };
        assert_eq!(detect(&everything, &tabs, &none), None);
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
            "https://meet.google.com/abc-defg",
            "https://meet.google.com/ABC-DEFG-HIJ",
            "https://meet.google.com/abcd-efg-hij",
            "https://evil.example/https://meet.google.com/abc-defg-hij",
            "https://meet.google.com.evil.example/abc-defg-hij",
            "https://calendar.google.com/abc-defg-hij",
        ] {
            assert_eq!(meet_code(not_a_call), None, "{}", not_a_call);
        }
    }

    #[test]
    fn sources_match_the_export_format() {
        assert_eq!(CallApp::Zoom.source(), "zoom");
        assert_eq!(CallApp::GoogleMeet.source(), "google-meet");
        assert_eq!(CallApp::SlackHuddle.source(), "slack-huddle");
    }
}
