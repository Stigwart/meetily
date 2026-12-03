//! FORK: applies "heard as -> correct spelling" pairs to text. Pure functions.
//!
//! Matching is whole-word and ignores case; the replacement keeps the
//! spelling the user gave, except that text written in capitals stays in
//! capitals and a lower-case replacement keeps a leading capital.

use std::collections::HashMap;

use regex::{Regex, RegexBuilder};

use super::settings::Correction;

pub struct Corrector {
    pattern: Regex,
    /// Lower-cased, single-spaced "heard" -> correct spelling.
    replacements: HashMap<String, String>,
}

fn key(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Applies the casing of what was heard to the correct spelling.
fn with_case(found: &str, correct: &str) -> String {
    let letters: Vec<char> = found.chars().filter(|c| c.is_alphabetic()).collect();
    let shouting = letters.len() > 1 && letters.iter().all(|c| c.is_uppercase());
    if shouting {
        return correct.to_uppercase();
    }
    let starts_upper = found
        .chars()
        .next()
        .map(char::is_uppercase)
        .unwrap_or(false);
    let mut chars = correct.chars();
    match chars.next() {
        // Only an all-lower-case spelling follows the sentence; "iPhone" stays as given.
        Some(first) if starts_upper && !correct.chars().any(char::is_uppercase) => {
            first.to_uppercase().collect::<String>() + chars.as_str()
        }
        _ => correct.to_string(),
    }
}

impl Corrector {
    /// `None` if there is nothing to correct.
    pub fn new(corrections: &[Correction]) -> Option<Self> {
        let mut pairs: Vec<(String, String)> = corrections
            .iter()
            .map(|c| (key(&c.heard), c.correct.trim().to_string()))
            .filter(|(heard, correct)| !heard.is_empty() && !correct.is_empty())
            .collect();
        if pairs.is_empty() {
            return None;
        }
        // Longest first, so "hustle badger" wins over "hustle".
        pairs.sort_by_key(|a| std::cmp::Reverse(a.0.chars().count()));
        let alternatives: Vec<String> = pairs
            .iter()
            .map(|(heard, _)| {
                heard
                    .split(' ')
                    .map(regex::escape)
                    .collect::<Vec<_>>()
                    .join(r"\s+")
            })
            .collect();
        let pattern = RegexBuilder::new(&alternatives.join("|"))
            .case_insensitive(true)
            .build()
            .ok()?;
        Some(Self {
            pattern,
            replacements: pairs.into_iter().collect(),
        })
    }

    /// Returns the corrected text and how many replacements were made.
    pub fn apply(&self, text: &str) -> (String, usize) {
        let mut out = String::with_capacity(text.len());
        let mut last = 0;
        let mut count = 0;
        for found in self.pattern.find_iter(text) {
            let before = text[..found.start()].chars().next_back();
            let after = text[found.end()..].chars().next();
            let first = found.as_str().chars().next();
            let final_char = found.as_str().chars().next_back();
            // Whole words only: "linea" must not match inside "linear".
            let inside_word = (before.is_some_and(is_word_char) && first.is_some_and(is_word_char))
                || (after.is_some_and(is_word_char) && final_char.is_some_and(is_word_char));
            let Some(correct) = self.replacements.get(&key(found.as_str())) else {
                continue;
            };
            if inside_word {
                continue;
            }
            let replacement = with_case(found.as_str(), correct);
            if replacement != found.as_str() {
                count += 1;
            }
            out.push_str(&text[last..found.start()]);
            out.push_str(&replacement);
            last = found.end();
        }
        out.push_str(&text[last..]);
        (out, count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn corrector(pairs: &[(&str, &str)]) -> Corrector {
        let corrections: Vec<Correction> = pairs
            .iter()
            .map(|(heard, correct)| Correction {
                heard: heard.to_string(),
                correct: correct.to_string(),
            })
            .collect();
        Corrector::new(&corrections).unwrap()
    }

    #[test]
    fn whole_words_are_replaced_ignoring_case() {
        let c = corrector(&[("neuraly", "Neurally")]);
        assert_eq!(
            c.apply("We use neuraly. Neuraly is good, NEURALY too."),
            (
                "We use Neurally. Neurally is good, NEURALLY too.".to_string(),
                3
            )
        );
        // Not inside other words.
        assert_eq!(c.apply("neuralyze and preneuraly").1, 0);
        // Punctuation and line ends are word boundaries.
        assert_eq!(c.apply("(neuraly)\nneuraly").0, "(Neurally)\nNeurally");
    }

    #[test]
    fn phrases_longest_match_and_special_characters_work() {
        let c = corrector(&[
            ("hustle", "Hassle"),
            ("hustle badger", "Hustle Badger"),
            ("c plus plus", "C++"),
            ("anthropic's", "Anthropic's"),
        ]);
        assert_eq!(
            c.apply("the hustle  badger team, not the hustle").0,
            "the Hustle Badger team, not the Hassle"
        );
        assert_eq!(c.apply("I write c plus plus.").0, "I write C++.");
        assert_eq!(c.apply("anthropic's model").0, "Anthropic's model");
    }

    #[test]
    fn a_lower_case_replacement_keeps_a_leading_capital() {
        let c = corrector(&[("kubernets", "kubernetes"), ("eye phone", "iPhone")]);
        assert_eq!(
            c.apply("Kubernets is hard. I like kubernets.").0,
            "Kubernetes is hard. I like kubernetes."
        );
        // Mixed-case spellings are used exactly as given.
        assert_eq!(c.apply("Eye phone and eye phone").0, "iPhone and iPhone");
    }

    #[test]
    fn already_correct_text_is_untouched_and_not_counted() {
        let c = corrector(&[("neurally", "Neurally")]);
        assert_eq!(c.apply("Neurally"), ("Neurally".to_string(), 0));
        assert_eq!(c.apply("neurally"), ("Neurally".to_string(), 1));
        assert_eq!(
            c.apply("日本語のテキスト"),
            ("日本語のテキスト".to_string(), 0)
        );
        assert!(Corrector::new(&[]).is_none());
    }
}
