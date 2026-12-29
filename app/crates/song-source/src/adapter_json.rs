//! Reads the line-delimited JSON that `mediaremote-adapter.pl stream --micros`
//! prints: `{"type":"data","diff":bool,"payload":{...}}`.

use serde_json::{Map, Value};

use crate::track::Sample;

/// The now playing information as last described by the adapter.
#[derive(Debug, Default)]
pub(crate) struct AdapterState {
    payload: Map<String, Value>,
}

/// The line was not something the adapter prints.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Malformed;

impl AdapterState {
    /// Applies one line of output. A bad line changes nothing.
    pub fn apply_line(&mut self, line: &str) -> Result<(), Malformed> {
        let Ok(Value::Object(mut message)) = serde_json::from_str(line) else {
            return Err(Malformed);
        };
        if message.get("type").and_then(Value::as_str) != Some("data") {
            return Err(Malformed);
        }
        let diff = message.get("diff").and_then(Value::as_bool) == Some(true);
        let Some(Value::Object(payload)) = message.remove("payload") else {
            return Err(Malformed);
        };
        if !diff {
            self.payload.clear();
        }
        for (key, value) in payload {
            if value.is_null() {
                self.payload.remove(&key);
            } else {
                self.payload.insert(key, value);
            }
        }
        Ok(())
    }

    /// `None` when nothing is playing.
    pub fn sample(&self) -> Option<Sample> {
        let text = |key| {
            self.payload
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        let number = |key| {
            self.payload
                .get(key)
                .and_then(Value::as_f64)
                .filter(|n| n.is_finite() && *n >= 0.0)
        };
        let title = text("title");
        if title.is_empty() {
            return None;
        }
        let duration_ms = number("durationMicros").map_or(0, |us| (us / 1000.0) as u64);
        let position_ms = number("elapsedTimeMicros").map(|us| (us / 1000.0) as u64);
        let stamped = number("timestampEpochMicros").map(|us| (us / 1000.0) as i64);
        // Chrome sends its last known position again whenever a song's artwork or
        // album changes or another tab stops playing. macOS stamps that with the
        // current time, but Chrome also says when the position was right. Other
        // players could mean something else by it, so it has to be plausible.
        let right_at = number("playbackDateEpochMicros").map(|us| (us / 1000.0) as i64);
        let updated_at_ms = match (right_at, stamped, position_ms) {
            (Some(right), Some(stamped), Some(position))
                if right <= stamped
                    // Right after pressing play this is when it was pressed, not
                    // when the sound began.
                    && (position > 0 || stamped - right > 1500)
                    && duration_ms > 0
                    && position.saturating_add((stamped - right) as u64) <= duration_ms =>
            {
                Some(right)
            }
            _ => stamped,
        };
        Some(Sample {
            title,
            artist: text("artist"),
            album: text("album"),
            duration_ms,
            playing: self.payload.get("playing").and_then(Value::as_bool) == Some(true),
            position_ms,
            updated_at_ms,
            rate: number("playbackRate").unwrap_or(1.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r#"{"type":"data","diff":false,"payload":{"bundleIdentifier":"com.spotify.client","title":"Like :: a Tattoo","artist":"Sade","album":"Love Deluxe","durationMicros":221421000,"elapsedTimeMicros":47897089,"timestampEpochMicros":1800000000000000,"playbackRate":1,"playing":true}}"#;

    fn state(lines: &[&str]) -> AdapterState {
        let mut state = AdapterState::default();
        for line in lines {
            state.apply_line(line).expect("valid line");
        }
        state
    }

    #[test]
    fn full_payload_with_separator_in_the_title() {
        let sample = state(&[FULL]).sample().expect("a song");
        assert_eq!(sample.title, "Like :: a Tattoo");
        assert_eq!(sample.artist, "Sade");
        assert_eq!(sample.duration_ms, 221_421);
        assert_eq!(sample.position_ms, Some(47_897));
        assert_eq!(sample.updated_at_ms, Some(1_800_000_000_000));
        assert!(sample.playing);
    }

    /// As Chrome 159 on macOS 26 reports it when the artwork changes mid-song.
    #[test]
    fn an_old_position_keeps_its_own_time() {
        let line = |right_at: i64| {
            format!(
                r#"{{"type":"data","diff":false,"payload":{{"title":"t","durationMicros":90000000,"elapsedTimeMicros":64000,"timestampEpochMicros":1800000013450000,"playbackDateEpochMicros":{right_at},"playbackRate":1,"playing":true}}}}"#
            )
        };
        let updated_at = |right_at| state(&[&line(right_at)]).sample().unwrap().updated_at_ms;
        assert_eq!(updated_at(1_800_000_008_020_000), Some(1_800_000_008_020));
        // In the future, or longer ago than the song lasts.
        assert_eq!(updated_at(1_800_000_020_000_000), Some(1_800_000_013_450));
        assert_eq!(updated_at(1_700_000_000_000_000), Some(1_800_000_013_450));
    }

    #[test]
    fn a_song_that_just_began_counts_from_when_it_was_reported() {
        let line = r#"{"type":"data","diff":false,"payload":{"title":"t","durationMicros":90000000,"elapsedTimeMicros":0,"timestampEpochMicros":1800000005220000,"playbackDateEpochMicros":1800000004560000,"playbackRate":1,"playing":true}}"#;
        let sample = state(&[line]).sample().unwrap();
        assert_eq!(sample.updated_at_ms, Some(1_800_000_005_220));
    }

    #[test]
    fn diffs_merge_and_null_removes() {
        let sample = state(&[
            FULL,
            r#"{"type":"data","diff":true,"payload":{"playing":false,"album":null,"durationMicros":null}}"#,
        ])
        .sample()
        .expect("a song");
        assert_eq!(sample.title, "Like :: a Tattoo");
        assert!(!sample.playing);
        assert_eq!((sample.album.as_str(), sample.duration_ms), ("", 0));
    }

    #[test]
    fn a_full_payload_replaces_everything() {
        let next = r#"{"type":"data","diff":false,"payload":{"title":"夜に駆ける","artist":"YOASOBI","playing":true}}"#;
        let sample = state(&[FULL, next]).sample().expect("a song");
        assert_eq!(sample.title, "夜に駆ける");
        assert_eq!(sample.position_ms, None);
        assert_eq!(sample.duration_ms, 0);
    }

    #[test]
    fn empty_payload_means_nothing_is_playing() {
        let empty = r#"{"type":"data","diff":false,"payload":{}}"#;
        assert_eq!(state(&[FULL, empty]).sample(), None);
    }

    #[test]
    fn null_fields_are_tolerated() {
        let line = r#"{"type":"data","diff":false,"payload":{"title":"t","artist":null,"durationMicros":null,"playbackRate":null,"playing":null}}"#;
        let sample = state(&[line]).sample().expect("a song");
        assert_eq!(sample.artist, "");
        assert!(!sample.playing);
    }

    #[test]
    fn malformed_lines_change_nothing() {
        let mut state = state(&[FULL]);
        let before = state.sample();
        for line in [
            "",
            "null",
            "{",
            "[1]",
            "Failed to load framework",
            r#"{"type":"other","payload":{}}"#,
            r#"{"type":"data","diff":false}"#,
            r#"{"type":"data","diff":false,"payload":null}"#,
        ] {
            assert_eq!(state.apply_line(line), Err(Malformed), "{line}");
        }
        assert_eq!(state.sample(), before);
    }
}
