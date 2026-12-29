//! Tells from timed lyrics when somebody sings.

use crate::types::{LyricLine, LyricsState};

/// Lyrics are not exact, and a line may be held a little longer than they say.
const EARLY_MS: u64 = 600;
const LATE_MS: u64 = 800;
/// Many lyrics do not mark where the singing stops, only where it goes on. A
/// line then lasts at most twice as long as is usual in its song, within these.
const SHORTEST_LIMIT_MS: u64 = 6000;
const LONGEST_LIMIT_MS: u64 = 12_000;

/// Whether anything is sung in this line. Some lyrics have a "♪" for a gap.
pub(crate) fn has_text(line: &LyricLine) -> bool {
    let text = line.text.trim();
    let inside = text.trim_matches(|c| "()[]♪ ".contains(c));
    text.chars().any(char::is_alphanumeric) && !inside.eq_ignore_ascii_case("instrumental")
}

/// Start and end of every line with words, in order.
pub(crate) fn spans(lines: &[LyricLine]) -> Vec<(u64, u64)> {
    let mut lasting: Vec<u64> = lines
        .windows(2)
        .filter(|pair| has_text(&pair[0]))
        .map(|pair| pair[1].start_ms.saturating_sub(pair[0].start_ms))
        .collect();
    lasting.sort_unstable();
    let usual = lasting.get(lasting.len() / 2).copied().unwrap_or(0);
    let limit = (2 * usual).clamp(SHORTEST_LIMIT_MS, LONGEST_LIMIT_MS);
    let end = |i: usize, line: &LyricLine| {
        let next = lines.get(i + 1).map_or(u64::MAX, |next| next.start_ms);
        match line.words.last() {
            Some(word) => word.end_ms.max(line.start_ms),
            None => next.min(line.start_ms + limit),
        }
    };
    let sung = lines.iter().enumerate().filter(|(_, l)| has_text(l));
    sung.map(|(i, l)| (l.start_ms, end(i, l))).collect()
}

/// When somebody sings, as start and end in the song. `None` if the lyrics are
/// not timed or not there, so that nothing is known.
pub fn singing(lyrics: &LyricsState) -> Option<Vec<(u64, u64)>> {
    let LyricsState::Synced { lines } = lyrics else {
        return None;
    };
    let mut parts: Vec<(u64, u64)> = Vec::new();
    for (start, end) in spans(lines) {
        let part = (start.saturating_sub(EARLY_MS), end + LATE_MS);
        match parts.last_mut() {
            Some(last) if part.0 <= last.1 => last.1 = last.1.max(part.1),
            _ => parts.push(part),
        }
    }
    Some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lyrics(lines: &[(u64, &str)]) -> LyricsState {
        LyricsState::Synced {
            lines: lines
                .iter()
                .map(|&(start_ms, text)| LyricLine {
                    start_ms,
                    text: text.into(),
                    words: Vec::new(),
                })
                .collect(),
        }
    }

    #[test]
    fn nobody_sings_before_the_first_line_or_in_a_marked_gap() {
        let song = lyrics(&[
            (20_000, "paper boats"),
            (24_000, "tin moon"),
            (28_000, ""),
            (40_000, "♪"),
            (50_000, "glass harbor"),
            (54_000, "(Instrumental)"),
        ]);
        let parts = singing(&song).unwrap();
        assert_eq!(parts, [(19_400, 28_800), (49_400, 54_800)]);
    }

    #[test]
    fn a_line_does_not_last_through_a_long_gap_that_is_not_marked() {
        let song = lyrics(&[(1000, "a"), (5000, "b"), (9000, "c"), (60_000, "d")]);
        assert_eq!(singing(&song).unwrap(), [(400, 17_800), (59_400, 68_800)]);
        // Slow songs have longer lines.
        let slow = lyrics(&[(0, "a"), (9000, "b"), (18_000, "c"), (60_000, "")]);
        assert_eq!(singing(&slow).unwrap(), [(0, 30_800)]);
    }

    #[test]
    fn instrumentals_have_no_singing_and_other_songs_are_not_known() {
        assert_eq!(singing(&lyrics(&[(0, "")])), Some(Vec::new()));
        let text = "words".to_string();
        assert_eq!(singing(&LyricsState::Plain { text }), None);
        assert_eq!(singing(&LyricsState::NotFound), None);
    }
}
