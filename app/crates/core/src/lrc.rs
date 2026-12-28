//! LRC parsing.

use crate::types::LyricLine;

/// Parses LRC text into lines sorted by start time.
///
/// Accepts `[mm:ss]`, `[mm:ss.xx]` and `[mm:ss.xxx]`, several timestamps per
/// line, and `[offset:+/-ms]` (positive shows lyrics earlier). Other tags and
/// lines without a timestamp are ignored. A timestamp with no text is kept: it
/// marks an instrumental gap. Word tags (`<mm:ss.xx>`) are removed from the text.
pub fn parse(text: &str) -> Vec<LyricLine> {
    let mut offset_ms: i64 = 0;
    let mut timed: Vec<(u64, String)> = Vec::new();

    for raw in text.trim_start_matches('\u{feff}').lines() {
        let mut rest = raw.trim();
        let mut times = Vec::new();
        while let Some((tag, after)) = leading_tag(rest) {
            if let Some(ms) = parse_time(tag) {
                times.push(ms);
            } else if times.is_empty() {
                if let Some(value) = offset_value(tag) {
                    offset_ms = value;
                }
            } else {
                // A bracket after the timestamps is part of the lyric.
                break;
            }
            rest = after.trim_start();
        }
        if times.is_empty() {
            continue;
        }
        let words = strip_word_tags(rest);
        timed.extend(times.into_iter().map(|ms| (ms, words.clone())));
    }

    let mut lines: Vec<LyricLine> = timed
        .into_iter()
        .map(|(ms, text)| LyricLine {
            start_ms: ms.saturating_add_signed(offset_ms.saturating_neg()),
            text,
            words: Vec::new(),
        })
        .collect();
    lines.sort_by_key(|line| line.start_ms);
    lines
}

fn leading_tag(s: &str) -> Option<(&str, &str)> {
    s.strip_prefix('[')?.split_once(']')
}

fn offset_value(tag: &str) -> Option<i64> {
    let (key, value) = tag.split_once(':')?;
    if !key.trim().eq_ignore_ascii_case("offset") {
        return None;
    }
    value.trim().parse().ok()
}

fn digits(s: &str) -> Option<u64> {
    if s.is_empty() || s.len() > 6 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn parse_time(tag: &str) -> Option<u64> {
    let (minutes, rest) = tag.trim().split_once(':')?;
    let (seconds, fraction) = match rest.split_once('.') {
        Some((s, f)) => (s, Some(f)),
        None => (rest, None),
    };
    let millis = match fraction {
        None => 0,
        Some(f) if f.len() <= 3 => digits(f)? * 10u64.pow(3 - f.len() as u32),
        Some(_) => return None,
    };
    Some(digits(minutes)? * 60_000 + digits(seconds)? * 1000 + millis)
}

fn strip_word_tags(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        match after.find('>') {
            Some(close) if parse_time(&after[..close]).is_some() => {
                out.push_str(&rest[..open]);
                rest = &after[close + 1..];
            }
            _ => {
                out.push_str(&rest[..=open]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(text: &str) -> Vec<(u64, String)> {
        parse(text)
            .into_iter()
            .map(|l| (l.start_ms, l.text))
            .collect()
    }

    fn p(ms: u64, text: &str) -> (u64, String) {
        (ms, text.to_string())
    }

    #[test]
    fn fraction_widths() {
        assert_eq!(
            pairs("[00:01.5]a\n[00:02.25]b\n[00:03.125]c\n[01:04]d"),
            vec![p(1500, "a"), p(2250, "b"), p(3125, "c"), p(64_000, "d")]
        );
    }

    #[test]
    fn several_timestamps_are_sorted() {
        assert_eq!(
            pairs("[00:30.00][00:10.00] paper boats\n[00:20.00]tin moon"),
            vec![
                p(10_000, "paper boats"),
                p(20_000, "tin moon"),
                p(30_000, "paper boats")
            ]
        );
    }

    #[test]
    fn metadata_crlf_bom_and_gaps() {
        let text =
            "\u{feff}[ar:Nobody]\r\n[ti:Nothing]\r\nno stamp\r\n[00:05.00]\r\n[00:07.00] lamp\r\n";
        assert_eq!(pairs(text), vec![p(5000, ""), p(7000, "lamp")]);
    }

    #[test]
    fn offset_shifts_and_clamps() {
        assert_eq!(
            pairs("[offset:+500]\n[00:00.20]a\n[00:02.00]b"),
            vec![p(0, "a"), p(1500, "b")]
        );
        assert_eq!(pairs("[00:01.00]a\n[offset:-250]"), vec![p(1250, "a")]);
    }

    #[test]
    fn brackets_and_word_tags_in_text() {
        assert_eq!(
            pairs("[00:01.00][softly] 2 < 3\n[00:02.00]<00:02.00> green <00:02.50> kite"),
            vec![p(1000, "[softly] 2 < 3"), p(2000, "green kite")]
        );
        assert!(parse("[00:01.00]x")[0].words.is_empty());
    }

    #[test]
    fn junk_is_ignored() {
        assert!(parse("[xx:yy]a\n[00:01.1234]b\n[").is_empty());
    }
}
