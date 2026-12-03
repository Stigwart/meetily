//! FORK: the vocabulary (Settings -> Vocabulary), stored with the Tauri store.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;

const STORE_FILE: &str = "vocabulary.json";
const STORE_KEY: &str = "vocabulary";

/// Terms a new installation starts with.
pub const SEED_TERMS: [&str; 6] = [
    "Neurally",
    "Hustle Badger",
    "Claude",
    "Anthropic",
    "Linear",
    "Notion",
];

/// "When the transcript says `heard`, it should say `correct`."
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Correction {
    pub heard: String,
    pub correct: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Vocabulary {
    /// Names, companies and jargon, spelt the way they should appear.
    pub terms: Vec<String>,
    pub corrections: Vec<Correction>,
}

impl Default for Vocabulary {
    fn default() -> Self {
        Self {
            terms: SEED_TERMS.iter().map(|t| t.to_string()).collect(),
            corrections: Vec::new(),
        }
    }
}

fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Vocabulary {
    /// Trims everything, drops blanks and duplicates (ignoring case), and
    /// drops pairs that would change nothing.
    pub fn cleaned(self) -> Self {
        let mut terms: Vec<String> = Vec::new();
        for term in self.terms.iter().map(|t| tidy(t)) {
            if !term.is_empty()
                && !terms
                    .iter()
                    .any(|t| t.to_lowercase() == term.to_lowercase())
            {
                terms.push(term);
            }
        }
        let mut corrections: Vec<Correction> = Vec::new();
        for pair in self.corrections {
            let pair = Correction {
                heard: tidy(&pair.heard),
                correct: tidy(&pair.correct),
            };
            let pointless =
                pair.heard.is_empty() || pair.correct.is_empty() || pair.heard == pair.correct;
            let duplicate = corrections
                .iter()
                .any(|c| c.heard.to_lowercase() == pair.heard.to_lowercase());
            if !pointless && !duplicate {
                corrections.push(pair);
            }
        }
        Self { terms, corrections }
    }
}

pub fn load<R: Runtime>(app: &AppHandle<R>) -> Vocabulary {
    let Ok(store) = app.store(STORE_FILE) else {
        return Vocabulary::default();
    };
    store
        .get(STORE_KEY)
        .and_then(|value| serde_json::from_value::<Vocabulary>(value).ok())
        .unwrap_or_default()
        .cleaned()
}

pub fn save<R: Runtime>(app: &AppHandle<R>, vocabulary: &Vocabulary) -> Result<(), String> {
    let store = app
        .store(STORE_FILE)
        .map_err(|e| format!("Could not open the vocabulary: {}", e))?;
    let value = serde_json::to_value(vocabulary.clone().cleaned()).map_err(|e| e.to_string())?;
    store.set(STORE_KEY, value);
    store
        .save()
        .map_err(|e| format!("Could not save the vocabulary: {}", e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_vocabulary_has_the_seed_terms_and_no_pairs() {
        let v = Vocabulary::default();
        assert_eq!(
            v.terms,
            vec![
                "Neurally",
                "Hustle Badger",
                "Claude",
                "Anthropic",
                "Linear",
                "Notion"
            ]
        );
        assert!(v.corrections.is_empty());
    }

    #[test]
    fn cleaning_drops_blanks_duplicates_and_pointless_pairs() {
        let v: Vocabulary = serde_json::from_str(
            r#"{"terms":[" Hustle   Badger ","hustle badger","","Claude"],
                "corrections":[{"heard":" neuraly ","correct":"Neurally"},
                               {"heard":"Neuraly","correct":"X"},
                               {"heard":"same","correct":"same"},
                               {"heard":"","correct":"Y"},
                               {"heard":"anthropic","correct":"Anthropic"}]}"#,
        )
        .unwrap();
        let v = v.cleaned();
        assert_eq!(v.terms, vec!["Hustle Badger", "Claude"]);
        assert_eq!(
            v.corrections,
            vec![
                Correction {
                    heard: "neuraly".into(),
                    correct: "Neurally".into()
                },
                Correction {
                    heard: "anthropic".into(),
                    correct: "Anthropic".into()
                },
            ],
            "a pair that only fixes capitals is kept"
        );
    }
}
