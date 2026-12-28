//! The fallback for Macs where the adapter does not work: asking Spotify and
//! Music what they are playing. The scripts and the reading of their output.

use crate::track::Sample;

/// Separates fields. A control character that song names do not contain.
const SEPARATOR: char = '\u{1f}';

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Player {
    Spotify,
    Music,
}

impl Player {
    pub const ALL: [Self; 2] = [Self::Spotify, Self::Music];

    /// Both the application name and its process name.
    pub fn name(self) -> &'static str {
        match self {
            Self::Spotify => "Spotify",
            Self::Music => "Music",
        }
    }

    /// Only run this for an application that is already running: compiling it
    /// for a missing one can open a "Where is Spotify?" dialog.
    pub fn script(self) -> String {
        let app = self.name();
        format!(
            r#"set sep to character id 31
if application "{app}" is running then
    tell application "{app}"
        if player state is stopped then return "NONE"
        set t to current track
        return ((name of t) as text) & sep & ((artist of t) as text) & sep & ((album of t) as text) & sep & ((player position) as text) & sep & ((duration of t) as text) & sep & ((player state is playing) as text)
    end tell
end if
return "NONE""#
        )
    }

    /// Spotify gives durations in milliseconds, Music in seconds.
    fn duration_unit_ms(self) -> f64 {
        match self {
            Self::Spotify => 1.0,
            Self::Music => 1000.0,
        }
    }
}

/// Numbers come out in the user's locale, so the decimal mark may be a comma.
fn number(text: &str) -> Option<f64> {
    text.trim()
        .replace(',', ".")
        .parse()
        .ok()
        .filter(|n: &f64| n.is_finite() && *n >= 0.0)
}

/// `None` when the player has no song.
pub(crate) fn parse(player: Player, output: &str, now_ms: i64) -> Option<Sample> {
    let output = output.strip_suffix('\n').unwrap_or(output);
    let fields: Vec<&str> = output.split(SEPARATOR).collect();
    let [title, artist, album, position, duration, playing] = fields[..] else {
        return None;
    };
    let text = |field: &str| match field {
        "missing value" => String::new(),
        other => other.to_owned(),
    };
    let title = text(title);
    if title.is_empty() {
        return None;
    }
    let position_ms = number(position).map(|s| (s * 1000.0) as u64);
    Some(Sample {
        title,
        artist: text(artist),
        album: text(album),
        duration_ms: number(duration).map_or(0, |d| (d * player.duration_unit_ms()) as u64),
        playing: playing.trim() == "true",
        position_ms,
        updated_at_ms: position_ms.map(|_| now_ms),
        rate: 1.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(fields: [&str; 6]) -> String {
        fields.join("\u{1f}") + "\n"
    }

    #[test]
    fn decimal_commas_and_separators_in_names() {
        let output = line([
            "A::B",
            "Sigur Rós",
            "Ágætis byrjun",
            "47,897",
            "221421",
            "true",
        ]);
        let sample = parse(Player::Spotify, &output, 5).expect("a song");
        assert_eq!(sample.title, "A::B");
        assert_eq!(sample.artist, "Sigur Rós");
        assert_eq!(sample.position_ms, Some(47_897));
        assert_eq!(sample.duration_ms, 221_421);
        assert!(sample.playing);
    }

    #[test]
    fn music_durations_are_seconds_and_may_use_exponents() {
        let output = line(["t", "a", "missing value", "1,5E+1", "221.421000", "false"]);
        let sample = parse(Player::Music, &output, 5).expect("a song");
        assert_eq!(sample.position_ms, Some(15_000));
        assert_eq!(sample.duration_ms, 221_421);
        assert_eq!(sample.album, "");
        assert!(!sample.playing);
    }

    #[test]
    fn missing_values_and_junk() {
        let output = line(["t", "a", "", "missing value", "missing value", "true"]);
        let sample = parse(Player::Spotify, &output, 5).expect("a song");
        assert_eq!((sample.position_ms, sample.duration_ms), (None, 0));
        assert_eq!(parse(Player::Spotify, "NONE\n", 5), None);
        assert_eq!(parse(Player::Spotify, "", 5), None);
        assert_eq!(parse(Player::Spotify, "a::b::c::1::2::true", 5), None);
    }
}
