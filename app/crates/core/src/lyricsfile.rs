//! Lyricsfile, LRCLIB's YAML format with optional word timing.

use serde::Deserialize;

use crate::types::{LyricLine, LyricWord};

/// A silence at least this long after a line is shown as an instrumental gap.
const GAP_MS: u64 = 5000;
/// How long the last word lasts when nothing says when it ends.
const LAST_WORD_MS: u64 = 600;

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    lines: Option<Vec<Line>>,
}

#[derive(Deserialize)]
struct Line {
    #[serde(default)]
    text: String,
    start_ms: Option<u64>,
    end_ms: Option<u64>,
    #[serde(default)]
    words: Option<Vec<Word>>,
}

#[derive(Deserialize)]
struct Word {
    #[serde(default)]
    text: String,
    start_ms: u64,
    end_ms: Option<u64>,
}

/// The timed lines, sorted by start. `None` if the file cannot be read.
pub fn parse(yaml: &str) -> Option<Vec<LyricLine>> {
    let file: File = serde_saphyr::from_str(yaml).ok()?;
    let mut timed: Vec<(u64, Line)> = file
        .lines?
        .into_iter()
        .filter_map(|line| Some((line.start_ms?, line)))
        .collect();
    timed.sort_by_key(|(start, _)| *start);

    let mut lines = Vec::with_capacity(timed.len());
    for (i, (start_ms, line)) in timed.iter().enumerate() {
        let next = timed.get(i + 1).map(|(start, _)| *start);
        let end = line.end_ms.filter(|end| end > start_ms);
        lines.push(LyricLine {
            start_ms: *start_ms,
            text: line.text.trim().to_string(),
            words: words(line.words.as_deref().unwrap_or_default(), end, next),
        });
        if let (Some(end), Some(next)) = (end, next) {
            if !line.text.trim().is_empty() && next.saturating_sub(end) >= GAP_MS {
                lines.push(LyricLine {
                    start_ms: end,
                    text: String::new(),
                    words: Vec::new(),
                });
            }
        }
    }
    Some(lines)
}

/// Most files give only the start of each word, so a word lasts until the next.
fn words(words: &[Word], line_end: Option<u64>, next_line: Option<u64>) -> Vec<LyricWord> {
    let words: Vec<&Word> = words.iter().filter(|w| !w.text.trim().is_empty()).collect();
    // Out of order means the timing cannot be trusted.
    if words.windows(2).any(|w| w[0].start_ms > w[1].start_ms) {
        return Vec::new();
    }
    words
        .iter()
        .enumerate()
        .map(|(i, word)| {
            let end = word.end_ms.or(match words.get(i + 1) {
                Some(next) => Some(next.start_ms),
                None => line_end,
            });
            let fallback = || {
                let end = word.start_ms + LAST_WORD_MS;
                next_line.map_or(end, |next| end.min(next))
            };
            LyricWord {
                start_ms: word.start_ms,
                end_ms: end.unwrap_or_else(fallback).max(word.start_ms),
                text: word.text.trim().to_string(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "\
version: '1.0'
metadata:
  title: Glass Harbor
lines:
- text: Paper boats, don't sink
  start_ms: 1000
  end_ms: 3000
  words:
  - text: 'Paper '
    start_ms: 1000
  - text: 'boats, '
    start_ms: 1400
    end_ms: 1700
  - text: 'don''t '
    start_ms: 2000
  - text: sink
    start_ms: 2500
- text: Tin moon
  start_ms: 9000
plain: |-
  Paper boats
";

    fn times(line: &LyricLine) -> Vec<(u64, u64, &str)> {
        line.words
            .iter()
            .map(|w| (w.start_ms, w.end_ms, w.text.as_str()))
            .collect()
    }

    #[test]
    fn reads_words_and_fills_in_their_ends() {
        let lines = parse(FILE).unwrap();
        assert_eq!(lines[0].text, "Paper boats, don't sink");
        assert_eq!(
            times(&lines[0]),
            [
                (1000, 1400, "Paper"),
                (1400, 1700, "boats,"),
                (2000, 2500, "don't"),
                (2500, 3000, "sink")
            ]
        );
    }

    #[test]
    fn a_long_silence_becomes_an_empty_line() {
        let lines = parse(FILE).unwrap();
        assert_eq!(lines.len(), 3);
        assert_eq!((lines[1].start_ms, lines[1].text.as_str()), (3000, ""));
        assert!(lines[2].words.is_empty());
    }

    #[test]
    fn the_last_word_stops_before_the_next_line() {
        let yaml = "lines:\n- text: a\n  start_ms: 0\n  words:\n  - {text: a, start_ms: 0}\n- text: b\n  start_ms: 400\n";
        assert_eq!(times(&parse(yaml).unwrap()[0]), [(0, 400, "a")]);
    }

    #[test]
    fn unordered_words_and_broken_files_are_not_used() {
        let yaml = "lines:\n- text: a b\n  start_ms: 0\n  words:\n  - {text: a, start_ms: 90}\n  - {text: b, start_ms: 10}\n";
        assert!(parse(yaml).unwrap()[0].words.is_empty());
        assert!(parse("lines: [").is_none());
        assert!(parse("plain: hello").is_none());
    }
}
