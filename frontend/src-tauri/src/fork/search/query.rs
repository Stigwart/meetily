//! FORK: turning what the user typed into a safe FTS5 query, and finding the
//! transcript line a result should open at. Pure functions only.

/// One thing to look for: a word, or a quoted phrase.
#[derive(Debug, Clone, PartialEq)]
pub struct Term {
    pub text: String,
    /// The last word being typed also matches longer words ("bud" -> "budget").
    pub prefix: bool,
}

/// Splits the search box text into terms. Text inside double quotes is one
/// phrase. Terms with no letters or digits are dropped.
pub fn parse(input: &str) -> Vec<Term> {
    let mut terms: Vec<Term> = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut last_was_quoted = false;
    let push = |text: &mut String, was_quoted: bool, terms: &mut Vec<Term>| {
        let cleaned = text.trim().to_string();
        text.clear();
        if cleaned.chars().any(char::is_alphanumeric) {
            terms.push(Term {
                text: cleaned,
                prefix: false,
            });
            return was_quoted;
        }
        false
    };
    for c in input.chars() {
        match c {
            '"' | '\u{201C}' | '\u{201D}' => {
                last_was_quoted = push(&mut current, quoted, &mut terms);
                quoted = !quoted;
            }
            c if c.is_whitespace() && !quoted => {
                if !current.is_empty() {
                    last_was_quoted = push(&mut current, false, &mut terms);
                }
            }
            c => current.push(c),
        }
    }
    let typing = !current.is_empty() && !quoted;
    if !current.is_empty() {
        last_was_quoted = push(&mut current, quoted, &mut terms);
    }
    // Still typing the last word: let it match the start of longer words.
    if typing && !last_was_quoted {
        if let Some(last) = terms.last_mut() {
            last.prefix = true;
        }
    }
    terms
}

/// The FTS5 MATCH expression: every term must appear somewhere in the meeting.
/// `None` when there is nothing to search for.
pub fn fts_expression(terms: &[Term]) -> Option<String> {
    if terms.is_empty() {
        return None;
    }
    Some(
        terms
            .iter()
            .map(|t| {
                // Inside FTS5 double quotes only a double quote needs escaping,
                // and `parse` never leaves one in a term.
                let quoted = format!("\"{}\"", t.text.replace('"', " "));
                if t.prefix {
                    format!("{}*", quoted)
                } else {
                    quoted
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    )
}

/// Index of the transcript line that best matches: the one containing the most
/// terms, earliest first. `None` if no line contains any of them.
pub fn best_line(lines: &[String], terms: &[Term]) -> Option<usize> {
    let wanted: Vec<String> = terms.iter().map(|t| t.text.to_lowercase()).collect();
    let mut best: Option<(usize, usize)> = None;
    for (i, line) in lines.iter().enumerate() {
        let lower = line.to_lowercase();
        let score = wanted.iter().filter(|w| lower.contains(w.as_str())).count();
        if score > 0 && best.map_or(true, |(_, s)| score > s) {
            best = Some((i, score));
        }
    }
    best.map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(input: &str) -> Vec<(String, bool)> {
        parse(input)
            .into_iter()
            .map(|t| (t.text, t.prefix))
            .collect()
    }

    #[test]
    fn words_and_phrases_are_split_and_the_last_word_is_a_prefix() {
        assert_eq!(
            texts("pricing bud"),
            vec![("pricing".into(), false), ("bud".into(), true)]
        );
        assert_eq!(
            texts("\"hustle badger\" anna "),
            vec![("hustle badger".into(), false), ("anna".into(), false)]
        );
        assert_eq!(
            texts("\"exact phrase\""),
            vec![("exact phrase".into(), false)]
        );
        assert_eq!(
            texts("\"unfinished phr"),
            vec![("unfinished phr".into(), false)]
        );
        assert_eq!(texts("  "), vec![]);
        assert_eq!(texts("--- * ()"), vec![]);
    }

    #[test]
    fn the_fts_expression_cannot_be_broken_by_punctuation() {
        assert_eq!(fts_expression(&parse("")), None);
        assert_eq!(
            fts_expression(&parse("anna@x.com NEAR( bud")).as_deref(),
            Some("\"anna@x.com\" \"NEAR(\" \"bud\"*")
        );
        assert_eq!(
            fts_expression(&parse("\"q3 plan\" OR")).as_deref(),
            Some("\"q3 plan\" \"OR\"*")
        );
    }

    #[test]
    fn the_best_line_has_the_most_terms_and_comes_first() {
        let lines: Vec<String> = [
            "hello there",
            "the Budget is tight",
            "budget and pricing",
            "pricing budget",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(best_line(&lines, &parse("budget ")), Some(1));
        assert_eq!(best_line(&lines, &parse("budget pricing ")), Some(2));
        assert_eq!(best_line(&lines, &parse("zebra ")), None);
    }
}
