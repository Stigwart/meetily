//! FORK: spotting echo. Without headphones the call's audio leaks into the
//! microphone, so what "they" said is heard a second time as "me". A "me"
//! line is an echo when most of its words appear, in the same order, in what
//! "they" said at the same moment. Pure functions only.

/// How much of the "me" line must be found in the overlapping "them" text.
const ECHO_SHARE: f64 = 0.6;
/// Shorter lines ("Yeah.", "Okay, thanks.") are never treated as echo: both
/// people really do say them at the same time.
const MIN_WORDS: usize = 3;
/// "Them" lines this close to the "me" line (seconds) count as the same moment.
const SLACK_SECONDS: f64 = 1.5;

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub me: bool,
    pub start: f64,
    pub end: f64,
    pub text: String,
}

pub fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '\'')
        .map(|w| w.trim_matches('\'').to_lowercase())
        .filter(|w| !w.is_empty())
        .collect()
}

/// Length of the longest run of words that appears in both, in order (not
/// necessarily next to each other).
fn common_in_order(a: &[String], b: &[String]) -> usize {
    let mut previous = vec![0usize; b.len() + 1];
    for x in a {
        let mut current = vec![0usize; b.len() + 1];
        for (j, y) in b.iter().enumerate() {
            current[j + 1] = if x == y {
                previous[j] + 1
            } else {
                current[j].max(previous[j + 1])
            };
        }
        previous = current;
    }
    previous[b.len()]
}

/// The share of `me`'s words that also appear, in order, in `them`.
pub fn share_found(me: &[String], them: &[String]) -> f64 {
    if me.is_empty() {
        return 0.0;
    }
    common_in_order(me, them) as f64 / me.len() as f64
}

fn same_moment(me: &Line, them: &Line) -> bool {
    them.start <= me.end + SLACK_SECONDS && them.end >= me.start - SLACK_SECONDS
}

/// Whether this "me" line is an echo of what "they" said at the same moment.
pub fn is_echo<'a>(me: &Line, them: impl Iterator<Item = &'a Line>) -> bool {
    let mine = words(&me.text);
    if mine.len() < MIN_WORDS {
        return false;
    }
    let mut nearby: Vec<&Line> = them.filter(|t| !t.me && same_moment(me, t)).collect();
    nearby.sort_by(|a, b| a.start.total_cmp(&b.start));
    let theirs: Vec<String> = nearby.iter().flat_map(|t| words(&t.text)).collect();
    share_found(&mine, &theirs) >= ECHO_SHARE
}

/// Indexes of the "me" lines that are echoes.
pub fn echoes(lines: &[Line]) -> Vec<usize> {
    lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.me && is_echo(line, lines.iter()))
        .map(|(i, _)| i)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me(start: f64, end: f64, text: &str) -> Line {
        Line {
            me: true,
            start,
            end,
            text: text.into(),
        }
    }

    fn them(start: f64, end: f64, text: &str) -> Line {
        Line {
            me: false,
            start,
            end,
            text: text.into(),
        }
    }

    #[test]
    fn an_echo_is_the_same_words_at_the_same_moment() {
        let lines = vec![
            them(
                10.0,
                14.0,
                "So the launch is planned for the third week of March.",
            ),
            me(
                10.4,
                14.3,
                "so the launch is planned for the third week of march",
            ),
            me(15.0, 17.0, "That works for me, I will tell the team."),
        ];
        assert_eq!(echoes(&lines), vec![1]);
    }

    #[test]
    fn a_garbled_or_partial_echo_is_still_caught() {
        let lines = vec![
            them(10.0, 13.0, "We should move the budget review"),
            them(13.2, 16.0, "to Thursday afternoon if that suits everyone."),
            // Heard quietly through the speakers: words missing and one wrong.
            me(11.0, 15.5, "move the budget review to Thursday after noon"),
        ];
        assert_eq!(echoes(&lines), vec![2]);
    }

    #[test]
    fn my_own_words_are_kept() {
        let lines = vec![
            them(
                10.0,
                14.0,
                "So the launch is planned for the third week of March.",
            ),
            // Same moment, different words: I was talking over them.
            me(11.0, 13.0, "Sorry, can you say that date again please?"),
            // Same words, but a minute later: I am quoting them.
            me(
                70.0,
                74.0,
                "So the launch is planned for the third week of March.",
            ),
            // Short agreement at the same moment.
            me(13.5, 14.0, "Okay, thanks."),
            them(13.6, 14.1, "Okay, thanks."),
        ];
        assert!(echoes(&lines).is_empty());
    }

    #[test]
    fn their_lines_are_never_removed() {
        let lines = vec![
            me(10.0, 14.0, "the quick brown fox jumps over the lazy dog"),
            them(10.2, 14.1, "the quick brown fox jumps over the lazy dog"),
        ];
        // The copy on "my" side goes; theirs stays.
        assert_eq!(echoes(&lines), vec![0]);
    }

    #[test]
    fn words_ignore_case_and_punctuation() {
        assert_eq!(
            words("Hello, WORLD! It's 3pm."),
            vec!["hello", "world", "it's", "3pm"]
        );
        assert_eq!(share_found(&words("a b c d"), &words("x a b y d")), 0.75);
        assert_eq!(share_found(&[], &words("a")), 0.0);
    }
}
