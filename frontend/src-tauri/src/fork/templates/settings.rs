//! FORK: template choices (Settings -> Templates), stored with the Tauri store.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;

const STORE_FILE: &str = "template_settings.json";
const STORE_KEY: &str = "settings";

/// Upstream's general-purpose template.
pub const FALLBACK_TEMPLATE: &str = "standard_meeting";
/// The kinds of meeting a default template can be set for.
pub const SOURCES: [&str; 5] = ["google-meet", "zoom", "slack-huddle", "manual", "import"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TemplateSettings {
    /// Summarise every finished meeting in the background.
    pub auto_summary: bool,
    /// Template used when the kind of meeting has no template of its own.
    pub default_template: String,
    /// Template per kind of meeting (`google-meet`, `zoom`...). Missing or
    /// empty means "use the default".
    pub per_source: BTreeMap<String, String>,
}

impl Default for TemplateSettings {
    fn default() -> Self {
        Self {
            auto_summary: true,
            default_template: FALLBACK_TEMPLATE.to_string(),
            per_source: BTreeMap::new(),
        }
    }
}

impl TemplateSettings {
    /// The template for a meeting of the given kind. `exists` says whether a
    /// template id can still be loaded; deleted templates fall back.
    pub fn template_for(&self, source: &str, exists: impl Fn(&str) -> bool) -> String {
        let chosen = self
            .per_source
            .get(source)
            .map(|id| id.trim())
            .filter(|id| !id.is_empty() && exists(id));
        if let Some(id) = chosen {
            return id.to_string();
        }
        let default = self.default_template.trim();
        if !default.is_empty() && exists(default) {
            default.to_string()
        } else {
            FALLBACK_TEMPLATE.to_string()
        }
    }

    pub fn cleaned(mut self) -> Self {
        self.default_template = self.default_template.trim().to_string();
        if self.default_template.is_empty() {
            self.default_template = FALLBACK_TEMPLATE.to_string();
        }
        self.per_source = self
            .per_source
            .into_iter()
            .map(|(source, id)| (source, id.trim().to_string()))
            .filter(|(source, id)| SOURCES.contains(&source.as_str()) && !id.is_empty())
            .collect();
        self
    }
}

pub fn load<R: Runtime>(app: &AppHandle<R>) -> TemplateSettings {
    let Ok(store) = app.store(STORE_FILE) else {
        return TemplateSettings::default();
    };
    store
        .get(STORE_KEY)
        .and_then(|value| serde_json::from_value::<TemplateSettings>(value).ok())
        .unwrap_or_default()
        .cleaned()
}

pub fn save<R: Runtime>(app: &AppHandle<R>, settings: &TemplateSettings) -> Result<(), String> {
    let store = app
        .store(STORE_FILE)
        .map_err(|e| format!("Could not open template settings: {}", e))?;
    let value = serde_json::to_value(settings.clone().cleaned()).map_err(|e| e.to_string())?;
    store.set(STORE_KEY, value);
    store
        .save()
        .map_err(|e| format!("Could not save template settings: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_summarise_automatically_with_the_standard_template() {
        let s = TemplateSettings::default();
        assert!(s.auto_summary);
        assert_eq!(s.template_for("zoom", |_| true), "standard_meeting");
    }

    #[test]
    fn the_kind_of_meeting_wins_then_the_default_then_the_fallback() {
        let s: TemplateSettings = serde_json::from_str(
            r#"{"default_template":"one_to_one","per_source":{"zoom":"client_discovery","manual":" ","fax":"x"}}"#,
        )
        .unwrap();
        let s = s.cleaned();
        assert!(s.auto_summary, "missing fields fall back to defaults");
        assert_eq!(s.per_source.len(), 1, "blank and unknown kinds are dropped");
        assert_eq!(s.template_for("zoom", |_| true), "client_discovery");
        assert_eq!(s.template_for("manual", |_| true), "one_to_one");
        // A deleted template is never used.
        assert_eq!(
            s.template_for("zoom", |id| id != "client_discovery"),
            "one_to_one"
        );
        assert_eq!(s.template_for("zoom", |_| false), "standard_meeting");
    }
}
