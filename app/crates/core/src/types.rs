//! Data shared by the song sources, the lyrics code and the interface.
//! Everything here is sent to the web interface as camelCase JSON.

use serde::{Deserialize, Serialize};

/// What the system says is playing. `position_ms` is correct at the moment the
/// event is emitted; the interface moves it forward between events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub position_ms: u64,
    /// 0 when the player does not report a length.
    pub duration_ms: u64,
    pub playing: bool,
}

/// Everything a song source can report. "Nothing is playing" and "detection is
/// broken" are deliberately different.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SourceEvent {
    NowPlaying(NowPlaying),
    Idle,
    /// `message` is plain language for the person using the app.
    Unavailable {
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricWord {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub start_ms: u64,
    pub text: String,
    /// Optional word timings. Empty means only the line is timed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub words: Vec<LyricWord>,
}

/// The lyrics state for one song, as shown by the interface.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LyricsState {
    /// No song.
    None,
    Loading,
    Synced {
        lines: Vec<LyricLine>,
    },
    Plain {
        text: String,
    },
    NotFound,
    /// The lookup itself failed, for example with no connection.
    Failed {
        message: String,
    },
}
