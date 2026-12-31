//! Client for <https://lrclib.net>.
//!
//! Order of requests, stopping at the first synced result:
//! 1. For a video, `/api/search` for its whole title, as a video is often cut
//!    differently from the song and some have records of their own.
//! 2. `/api/get` for each candidate, with album and length when known. The
//!    server only matches lengths within 2 s.
//! 3. `/api/get` for each candidate without a length. Videos often differ from
//!    the album track: up to [`VIDEO_TOLERANCE_S`] the timings are used,
//!    beyond that only the words are shown, as plain text.
//! 4. `/api/search`, accepting only the same title and artist within
//!    [`SEARCH_TOLERANCE_S`].
//!
//! 5. When the synced result has no word timing, one more `/api/search` for the
//!    same recording with word timing, or with words up to a later moment, as
//!    some records carry the times of a shorter version. If that fails, the
//!    synced result stands.
//!
//! A network error or unexpected status stops the lookup.

use std::time::Duration;

use serde::Deserialize;
use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};

use crate::lrc;
use crate::lyricsfile;
use crate::names::{self, Candidate};
use crate::parts;
use crate::types::{LyricLine, LyricsState};

pub const USER_AGENT: &str = concat!(
    "Lytra/",
    env!("CARGO_PKG_VERSION"),
    " (https://github.com/Ghigog/lytra)"
);
pub const BASE_URL: &str = "https://lrclib.net";
/// Largest length difference at which a record's timings are still used.
pub const VIDEO_TOLERANCE_S: f64 = 10.0;
/// Largest length difference for a search result.
pub const SEARCH_TOLERANCE_S: f64 = 3.0;
/// Words this long after the end of a song belong to another version.
const OVER_S: f64 = 3.0;
/// Records of one recording end their words within this of each other.
const SAME_END_MS: u64 = 20_000;
/// Records whose first and last lines are nearer than this are one version.
const SAME_TIMES_MS: u64 = 1500;
const MAX_VERSIONS: usize = 6;
const MAX_CANDIDATES: usize = 4;
const MAX_SEARCHES: usize = 2;

/// The song to find lyrics for, as the player reports it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SongQuery {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// 0 when unknown.
    pub duration_ms: u64,
}

/// Anything that can find lyrics. Blocks until done.
pub trait LyricsLookup: Send + Sync {
    /// Returns `Synced`, `Plain`, `NotFound` or `Failed`. Once `wanted` is
    /// false the result is thrown away, so it may stop early.
    fn lookup(&self, song: &SongQuery, wanted: &dyn Fn() -> bool) -> LyricsState;

    /// All the different timings of the song's words there are, whatever the
    /// length of the recording, from the nearest length on. Empty if it fails.
    fn versions(&self, _song: &SongQuery) -> Vec<Vec<LyricLine>> {
        Vec::new()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

/// The one HTTP operation needed. `Err` means no response was received.
pub trait HttpClient: Send + Sync {
    fn get(&self, url: &str, query: &[(&str, &str)]) -> Result<HttpResponse, String>;
}

/// [`HttpClient`] over `ureq` with rustls.
pub struct UreqHttp {
    agent: ureq::Agent,
}

impl UreqHttp {
    pub fn new() -> Self {
        let config = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(15)))
            .http_status_as_error(false)
            .user_agent(USER_AGENT)
            .build();
        Self {
            agent: config.into(),
        }
    }
}

impl Default for UreqHttp {
    fn default() -> Self {
        Self::new()
    }
}

impl HttpClient for UreqHttp {
    fn get(&self, url: &str, query: &[(&str, &str)]) -> Result<HttpResponse, String> {
        let mut request = self.agent.get(url);
        for (key, value) in query {
            request = request.query(*key, *value);
        }
        let mut response = request.call().map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let body = response
            .body_mut()
            .read_to_string()
            .map_err(|e| e.to_string())?;
        Ok(HttpResponse { status, body })
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    #[serde(default)]
    track_name: Option<String>,
    #[serde(default)]
    artist_name: Option<String>,
    #[serde(default)]
    duration: Option<f64>,
    #[serde(default)]
    instrumental: Option<bool>,
    #[serde(default)]
    plain_lyrics: Option<String>,
    #[serde(default)]
    synced_lyrics: Option<String>,
    #[serde(default)]
    has_word_sync: Option<bool>,
    /// LRCLIB's own format, the only one with word timing.
    #[serde(default)]
    lyricsfile: Option<String>,
}

impl Record {
    fn timed_words(&self) -> Option<Vec<LyricLine>> {
        self.has_word_sync
            .unwrap_or(false)
            .then_some(self.lyricsfile.as_deref())
            .flatten()
            .and_then(lyricsfile::parse)
            .filter(|lines| has_words(lines))
    }

    /// Whether the times can be right for a song of this length, in seconds. Some
    /// records have the length of a short version and the times of a longer one.
    fn fits(&self, duration: Option<f64>, tolerance: f64) -> bool {
        let last = self.lines().map_or(0, |lines| last_line(&lines)) as f64 / 1000.0;
        within(duration, self.duration, tolerance)
            && duration.is_none_or(|duration| last <= duration + OVER_S)
            && !self.hurried()
    }

    fn hurried(&self) -> bool {
        self.lines().is_some_and(|lines| hurried(&lines))
    }

    /// The timed lines, if there are any.
    fn lines(&self) -> Option<Vec<LyricLine>> {
        self.timed_words()
            .or_else(|| self.synced_lyrics.as_deref().map(lrc::parse))
            .filter(|lines| lines.iter().any(|line| !line.text.is_empty()))
    }
}

fn has_words(lines: &[LyricLine]) -> bool {
    lines.iter().any(|line| !line.words.is_empty())
}

/// The best result so far that is not synced lyrics.
#[derive(Default)]
struct Fallback {
    /// What was found was made for this very recording.
    exact: bool,
    plain: Option<String>,
    instrumental: bool,
}

impl Fallback {
    /// Returns synced lines if the record has usable ones; otherwise keeps
    /// what else it offers.
    fn take(&mut self, record: &Record, timings_fit: bool) -> Option<LyricsState> {
        if let Some(lines) = record.lines() {
            if timings_fit {
                return Some(LyricsState::Synced { lines });
            }
            let words: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
            self.keep_plain(record.plain_lyrics.as_deref());
            self.keep_plain(Some(&words.join("\n")));
        } else {
            self.keep_plain(record.plain_lyrics.as_deref());
            self.instrumental |= record.instrumental == Some(true);
        }
        None
    }

    fn keep_plain(&mut self, text: Option<&str>) {
        if let Some(text) = text.map(str::trim).filter(|t| !t.is_empty()) {
            self.plain.get_or_insert_with(|| text.to_string());
        }
    }

    fn finish(self) -> Option<LyricsState> {
        if let Some(text) = self.plain {
            return Some(LyricsState::Plain { text });
        }
        // One empty line: the whole song is an instrumental gap.
        self.instrumental.then(|| LyricsState::Synced {
            lines: vec![LyricLine {
                start_ms: 0,
                text: String::new(),
                words: Vec::new(),
            }],
        })
    }
}

pub struct LrclibClient<H: HttpClient = UreqHttp> {
    http: H,
    base_url: String,
}

impl LrclibClient<UreqHttp> {
    pub fn new() -> Self {
        Self::with_http(UreqHttp::new())
    }
}

impl Default for LrclibClient<UreqHttp> {
    fn default() -> Self {
        Self::new()
    }
}

impl<H: HttpClient> LrclibClient<H> {
    pub fn with_http(http: H) -> Self {
        Self {
            http,
            base_url: BASE_URL.to_string(),
        }
    }

    /// `Ok(None)` is "not found".
    fn request(&self, path: &str, query: &[(&str, &str)]) -> Result<Option<String>, String> {
        let url = format!("{}{path}", self.base_url);
        let response = self
            .http
            .get(&url, query)
            .map_err(|e| format!("Could not reach the lyrics service: {e}"))?;
        match response.status {
            200 => Ok(Some(response.body)),
            // 400 means the server rejects these names; nothing to retry.
            400 | 404 => Ok(None),
            status => Err(format!("The lyrics service returned error {status}.")),
        }
    }

    fn get(
        &self,
        candidate: &Candidate,
        album: Option<&str>,
        duration_s: Option<f64>,
    ) -> Result<Option<Record>, String> {
        let duration = duration_s.map(|d| d.round().to_string());
        let mut query = vec![
            ("artist_name", candidate.artist.as_str()),
            ("track_name", candidate.title.as_str()),
        ];
        query.extend(album.map(|a| ("album_name", a)));
        query.extend(duration.as_deref().map(|d| ("duration", d)));
        self.request("/api/get", &query)?
            .map(|body| parse_json(&body))
            .transpose()
    }

    fn search(&self, candidate: &Candidate) -> Result<Vec<Record>, String> {
        let query = [
            ("artist_name", candidate.artist.as_str()),
            ("track_name", candidate.title.as_str()),
        ];
        match self.request("/api/search", &query)? {
            Some(body) => parse_json(&body),
            None => Ok(Vec::new()),
        }
    }

    /// The records of this very video.
    fn uploads(&self, song: &SongQuery) -> Result<Vec<Record>, String> {
        let title = song.title.trim();
        if !names::is_video(title) {
            return Ok(Vec::new());
        }
        let Some(body) = self.request("/api/search", &[("track_name", title)])? else {
            return Ok(Vec::new());
        };
        let mut records: Vec<Record> = parse_json(&body)?;
        records.retain(|r| {
            let same = |t: &String| normalise(t) == normalise(title);
            let by = r.artist_name.as_deref().unwrap_or_default();
            r.track_name.as_ref().is_some_and(same) && names::same_upload(title, &song.artist, by)
        });
        Ok(records)
    }

    fn find(
        &self,
        song: &SongQuery,
        wanted: &dyn Fn() -> bool,
        fallback: &mut Fallback,
    ) -> Result<Option<LyricsState>, String> {
        let mut candidates = names::candidates(&song.title, &song.artist);
        candidates.retain(|c| !c.artist.is_empty() && !c.title.is_empty());
        candidates.truncate(MAX_CANDIDATES);
        let album = Some(song.album.trim()).filter(|a| !a.is_empty());
        // The server rejects lengths outside 1 to 3600 seconds.
        let duration =
            Some(song.duration_ms as f64 / 1000.0).filter(|d| (1.0..=3600.0).contains(d));

        if duration.is_some() {
            // It is only a better guess, so the rest may still work.
            for record in self.uploads(song).unwrap_or_default() {
                let fits = record.duration.is_some() && record.fits(duration, SEARCH_TOLERANCE_S);
                if let Some(found) = fallback.take(&record, fits) {
                    fallback.exact = true;
                    return Ok(Some(found));
                }
            }
        }

        for candidate in &candidates {
            if !wanted() {
                return Ok(None);
            }
            let albums = if album.is_some() {
                vec![album, None]
            } else {
                vec![None]
            };
            for album in albums {
                if !wanted() {
                    return Ok(None);
                }
                if let Some(record) = self.get(candidate, album, duration)? {
                    let fits = record.fits(duration, VIDEO_TOLERANCE_S);
                    if candidate.guess && !(fits && duration.is_some()) {
                        continue;
                    }
                    if let Some(found) = fallback.take(&record, fits) {
                        return Ok(Some(found));
                    }
                }
            }
        }

        if duration.is_some() {
            for candidate in &candidates {
                if !wanted() {
                    return Ok(None);
                }
                if let Some(record) = self.get(candidate, None, None)? {
                    let fits = record.fits(duration, VIDEO_TOLERANCE_S);
                    if candidate.guess && !(fits && duration.is_some()) {
                        continue;
                    }
                    if let Some(found) = fallback.take(&record, fits) {
                        return Ok(Some(found));
                    }
                }
            }
        }

        for candidate in candidates.iter().take(MAX_SEARCHES) {
            if !wanted() {
                return Ok(None);
            }
            for record in self.search(candidate)? {
                if !matches(candidate, &record) || !record.fits(duration, SEARCH_TOLERANCE_S) {
                    continue;
                }
                if let Some(found) = fallback.take(&record, true) {
                    return Ok(Some(found));
                }
            }
        }
        Ok(None)
    }

    /// The records of this song, from the one whose length is nearest.
    fn records(&self, song: &SongQuery) -> Vec<Record> {
        let duration = song.duration_ms as f64 / 1000.0;
        let distance = |record: &Record| (record.duration.unwrap_or(0.0) - duration).abs();
        let mut candidates = names::candidates(&song.title, &song.artist);
        candidates.retain(|c| !c.artist.is_empty() && !c.title.is_empty());
        let sure = candidates.iter().find(|c| !c.guess);
        let guess = candidates.iter().find(|c| c.guess);
        let mut records = Vec::new();
        for candidate in sure.into_iter().chain(guess) {
            if records.is_empty() {
                records = self.search(candidate).unwrap_or_default();
                records.retain(|r| matches(candidate, r) && !r.hurried());
            }
        }
        records.extend(self.uploads(song).unwrap_or_default());
        records.sort_by(|a, b| distance(a).total_cmp(&distance(b)));
        records
    }

    /// Something better than `lines` among the other records of the same
    /// recording. Needs the length, because a live or extended version has the
    /// same names.
    ///
    /// Some records have the length of one version and the times of a shorter
    /// one. Those end early, so records that go on for longer are preferred.
    /// Of the rest, one with word timing is best.
    fn improve(&self, song: &SongQuery, lines: Vec<LyricLine>) -> Vec<LyricLine> {
        let duration = song.duration_ms as f64 / 1000.0;
        if duration < 1.0 {
            return lines;
        }
        let mut found: Vec<Vec<LyricLine>> = self
            .records(song)
            .iter()
            .filter(|r| r.duration.is_some() && r.fits(Some(duration), SEARCH_TOLERANCE_S))
            .filter_map(Record::lines)
            .collect();
        found.insert(0, lines);
        let latest = found.iter().map(|l| last_line(l)).max().unwrap_or(0);
        found.retain(|l| last_line(l) + SAME_END_MS >= latest.min(song.duration_ms));
        let best = found.iter().position(|l| has_words(l)).unwrap_or(0);
        found.swap_remove(best)
    }
}

/// When the last words begin.
fn last_line(lines: &[LyricLine]) -> u64 {
    let last = lines.iter().rfind(|line| parts::has_text(line));
    last.map_or(0, |line| line.start_ms)
}

/// Whether many lines go by faster than anyone sings. Whoever timed those stopped
/// for a while, and then tapped through what was missed.
fn hurried(lines: &[LyricLine]) -> bool {
    const FASTEST: f64 = 8.0; // words in a second
    let (mut all, mut fast) = (0, 0);
    for (i, line) in lines.iter().enumerate() {
        let words = line.text.split_whitespace().count();
        // Translations have the time of their line.
        let next = lines[i..].iter().find(|l| l.start_ms > line.start_ms);
        if let (3.., Some(next)) = (words, next) {
            all += 1;
            let seconds = (next.start_ms - line.start_ms) as f64 / 1000.0;
            fast += usize::from(words as f64 > FASTEST * seconds);
        }
    }
    fast >= 4 && fast * 5 > all
}

/// Whether two records have the same times, give or take.
fn same_times(a: &[LyricLine], b: &[LyricLine]) -> bool {
    let first = |lines: &[LyricLine]| {
        let first = lines.iter().find(|line| parts::has_text(line));
        first.map_or(0, |line| line.start_ms)
    };
    first(a).abs_diff(first(b)) < SAME_TIMES_MS
        && last_line(a).abs_diff(last_line(b)) < SAME_TIMES_MS
}

impl<H: HttpClient> LyricsLookup for LrclibClient<H> {
    fn lookup(&self, song: &SongQuery, wanted: &dyn Fn() -> bool) -> LyricsState {
        let mut fallback = Fallback::default();
        match self.find(song, wanted, &mut fallback) {
            Ok(Some(LyricsState::Synced { lines }))
                if !has_words(&lines) && !fallback.exact && wanted() =>
            {
                LyricsState::Synced {
                    lines: self.improve(song, lines),
                }
            }
            Ok(Some(found)) => found,
            Ok(None) => fallback.finish().unwrap_or(LyricsState::NotFound),
            Err(message) => fallback.finish().unwrap_or(LyricsState::Failed { message }),
        }
    }

    fn versions(&self, song: &SongQuery) -> Vec<Vec<LyricLine>> {
        let mut versions: Vec<Vec<LyricLine>> = Vec::new();
        let records = self.records(song);
        for lines in records
            .iter()
            .filter_map(Record::lines)
            .filter(|l| !hurried(l))
        {
            if versions.len() < MAX_VERSIONS && !versions.iter().any(|v| same_times(v, &lines)) {
                versions.push(lines);
            }
        }
        versions
    }
}

fn parse_json<T: serde::de::DeserializeOwned>(body: &str) -> Result<T, String> {
    serde_json::from_str(body)
        .map_err(|_| "The lyrics service sent a reply that could not be read.".to_string())
}

/// True when the lengths are close, or either one is unknown.
fn within(ours: Option<f64>, theirs: Option<f64>, tolerance: f64) -> bool {
    match (ours, theirs.filter(|d| *d > 0.0)) {
        (Some(a), Some(b)) => (a - b).abs() <= tolerance,
        _ => true,
    }
}

fn matches(candidate: &Candidate, record: &Record) -> bool {
    let same = |ours: &str, theirs: &Option<String>| {
        theirs
            .as_deref()
            .is_some_and(|t| normalise(ours) == normalise(t))
    };
    same(&candidate.title, &record.track_name) && same(&candidate.artist, &record.artist_name)
}

/// Ignores case, Latin accents, punctuation, "&" against "and", and a leading
/// "the".
fn normalise(s: &str) -> String {
    let folded: String = s
        .nfkd()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .nfc()
        .collect::<String>()
        .to_lowercase()
        .replace('&', " and ")
        .replace(['\'', '’'], "");
    let spaced: String = folded
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || is_combining_mark(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    let joined = spaced.split_whitespace().collect::<Vec<_>>().join(" ");
    if joined.is_empty() {
        // Titles made only of punctuation, such as "?".
        return s.trim().to_string();
    }
    joined.strip_prefix("the ").unwrap_or(&joined).to_string()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use serde_json::json;

    use super::*;

    type Query = Vec<(String, String)>;
    type Answer = Box<dyn Fn(&str, &Query) -> Result<HttpResponse, String> + Send + Sync>;

    struct Fake {
        calls: Mutex<Vec<(String, Query)>>,
        answer: Answer,
    }

    impl HttpClient for Fake {
        fn get(&self, url: &str, query: &[(&str, &str)]) -> Result<HttpResponse, String> {
            let path = url.strip_prefix(BASE_URL).unwrap().to_string();
            let query: Query = query
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            let result = (self.answer)(&path, &query);
            self.calls.lock().unwrap().push((path, query));
            result
        }
    }

    fn client(
        answer: impl Fn(&str, &Query) -> Result<HttpResponse, String> + Send + Sync + 'static,
    ) -> LrclibClient<Fake> {
        LrclibClient::with_http(Fake {
            calls: Mutex::new(Vec::new()),
            answer: Box::new(answer),
        })
    }

    fn param<'a>(query: &'a Query, key: &str) -> Option<&'a str> {
        query
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn reply(status: u16, body: serde_json::Value) -> Result<HttpResponse, String> {
        Ok(HttpResponse {
            status,
            body: body.to_string(),
        })
    }

    fn missing() -> Result<HttpResponse, String> {
        reply(404, json!({"name": "TrackNotFound"}))
    }

    fn record(duration: f64, synced: Option<&str>, plain: Option<&str>) -> serde_json::Value {
        json!({"trackName": "Glass Harbor", "artistName": "Mira Vale", "duration": duration,
               "instrumental": false, "syncedLyrics": synced, "plainLyrics": plain})
    }

    fn song(duration_ms: u64) -> SongQuery {
        SongQuery {
            title: "Glass Harbor".into(),
            artist: "Mira Vale".into(),
            album: "Tin Moon".into(),
            duration_ms,
        }
    }

    const SYNCED: &str = "[00:01.00]paper boats\n[00:02.00]tin moon";

    /// A record with word timing for one line, `text`.
    fn word_record(duration: f64, text: &str) -> serde_json::Value {
        let mut r = record(duration, Some(SYNCED), None);
        r["hasWordSync"] = json!(true);
        r["lyricsfile"] = json!(format!(
            "lines:\n- text: {text}\n  start_ms: 900\n  words:\n  - text: {text}\n    start_ms: 900\n"
        ));
        r
    }

    fn first_word(state: LyricsState) -> Option<String> {
        match state {
            LyricsState::Synced { lines } => lines[0].words.first().map(|w| w.text.clone()),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn exact_match_with_word_timing_takes_one_request() {
        let c = client(|_, _| reply(200, word_record(200.0, "boats")));
        let state = c.lookup(&song(200_400), &|| true);
        assert_eq!(first_word(state).as_deref(), Some("boats"));
        let calls = c.http.calls.lock().unwrap();
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].0, "/api/get");
        assert_eq!(param(&calls[0].1, "album_name"), Some("Tin Moon"));
        assert_eq!(param(&calls[0].1, "duration"), Some("200"));
    }

    #[test]
    fn word_timing_may_come_from_another_record_of_the_same_length() {
        let c = client(|path, _| match path {
            "/api/get" => reply(200, record(200.0, Some(SYNCED), None)),
            _ => reply(
                200,
                json!([word_record(230.0, "live"), word_record(201.0, "studio")]),
            ),
        });
        let state = c.lookup(&song(200_000), &|| true);
        assert_eq!(first_word(state).as_deref(), Some("studio"));
        // Without a length there is no telling versions apart.
        assert_eq!(first_word(c.lookup(&song(0), &|| true)), None);
    }

    /// Seen with "Virtual Insanity": 341 seconds long, with the words of 228.
    #[test]
    fn a_record_with_the_times_of_a_shorter_version_is_passed_over() {
        const SHORT: &str = "[00:01.00]paper boats\n[03:40.00]tin moon";
        const FULL: &str = "[00:21.00]paper boats\n[05:34.00]tin moon";
        let c = client(|path, _| match path {
            "/api/get" => reply(200, record(341.0, Some(SHORT), None)),
            _ => reply(
                200,
                json!([
                    record(228.0, Some(SHORT), None),
                    record(341.0, Some(SHORT), None),
                    record(341.0, Some(FULL), None),
                    record(480.0, Some("[07:00.00]live"), None),
                ]),
            ),
        });
        let first = |state| match state {
            LyricsState::Synced { lines } => lines[0].start_ms,
            other => panic!("{other:?}"),
        };
        assert_eq!(first(c.lookup(&song(341_000), &|| true)), 21_000);
        assert_eq!(first(c.lookup(&song(228_000), &|| true)), 1000);
        let versions = c.versions(&song(341_000));
        let starts: Vec<_> = versions.iter().map(|v| v[0].start_ms).collect();
        assert_eq!(starts, [1000, 21_000, 420_000]);
    }

    /// Seen with "Virtual Insanity": the video is cut differently from the song.
    #[test]
    fn a_video_has_its_own_times() {
        let title = "Mira Vale - Glass Harbor (Official Video)";
        let video = move |artist: &str, duration: f64, synced: &str| {
            let mut r = record(duration, Some(synced), None);
            r["trackName"] = json!(title);
            r["artistName"] = json!(artist);
            r
        };
        let c = client(move |path, query| match path {
            "/api/get" => reply(200, record(234.0, Some(SYNCED), None)),
            _ if param(query, "artist_name").is_some() => {
                reply(200, json!([record(234.0, Some(SYNCED), None)]))
            }
            _ => reply(
                200,
                json!([
                    video("Somebody Else", 234.0, "[00:07.00]paper boats"),
                    video("Mira Vale Official", 341.0, "[00:08.00]paper boats"),
                    video("Mira Vale Official", 235.0, "[00:10.00]paper boats"),
                ]),
            ),
        });
        let first = |name: &str| {
            let song = SongQuery {
                title: name.into(),
                artist: "MiraValeVEVO".into(),
                album: String::new(),
                duration_ms: 234_000,
            };
            match c.lookup(&song, &|| true) {
                LyricsState::Synced { lines } => lines[0].start_ms,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(first(title), 10_000);
        assert_eq!(first("Glass Harbor"), 1000);
    }

    /// Seen with an upload of "I'm Hurting Inside".
    #[test]
    fn times_that_were_tapped_in_a_hurry_are_not_used() {
        let steady: String = {
            let line = |i: usize| {
                let ms = 10_000 + i * 4000;
                format!(
                    "[00:{:02}.{:02}]paper boats on tin moon\n",
                    ms / 1000 % 60,
                    ms % 1000 / 10
                )
            };
            (0..8).map(line).collect()
        };
        assert!(!hurried(&lrc::parse(&steady)));
        let hurry: String = (0..8)
            .map(|i| {
                format!(
                    "[00:{:02}.{:02}]paper boats on tin moon\n",
                    10 + i / 2,
                    i % 2 * 45
                )
            })
            .collect();
        assert!(hurried(&lrc::parse(&hurry)));
        let c = client(move |path, _| match path {
            "/api/get" => reply(200, record(60.0, Some(&hurry), None)),
            _ => reply(
                200,
                json!([
                    record(60.0, Some(&hurry), None),
                    record(61.0, Some(SYNCED), None)
                ]),
            ),
        });
        let LyricsState::Synced { lines } = c.lookup(&song(60_000), &|| true) else {
            panic!("timed lyrics are there");
        };
        assert_eq!(lines[0].start_ms, 1000);
        assert_eq!(c.versions(&song(60_000)).len(), 1);
    }

    /// Seen with "Virtual Insanity": 241 seconds long, with the words of 341.
    #[test]
    fn times_after_the_end_of_the_song_are_not_used() {
        let long = "[00:25.00]paper boats\n[05:34.00]tin moon";
        let c = client(move |path, _| match path {
            "/api/get" => reply(200, record(241.0, Some(long), None)),
            _ => reply(200, json!([record(240.0, Some(long), None)])),
        });
        let state = c.lookup(&song(240_000), &|| true);
        assert!(matches!(state, LyricsState::Plain { .. }), "{state:?}");
    }

    #[test]
    fn line_timing_stands_when_the_search_for_words_fails() {
        let c = client(|path, _| match path {
            "/api/get" => reply(200, record(200.0, Some(SYNCED), None)),
            _ => Err("offline".into()),
        });
        let state = c.lookup(&song(200_000), &|| true);
        assert!(matches!(state, LyricsState::Synced { lines } if lines.len() == 2));
    }

    #[test]
    fn an_unreadable_lyricsfile_falls_back_to_line_timing() {
        let c = client(|_, _| {
            let mut r = word_record(200.0, "boats");
            r["lyricsfile"] = json!("lines: [");
            reply(200, r)
        });
        let state = c.lookup(&song(0), &|| true);
        assert!(matches!(state, LyricsState::Synced { lines } if lines.len() == 2));
    }

    #[test]
    fn synced_is_preferred_over_an_earlier_plain_result() {
        let c = client(|_, q| match param(q, "album_name") {
            Some(_) => reply(200, record(200.0, None, Some("plain words"))),
            None => reply(200, record(200.0, Some(SYNCED), None)),
        });
        assert!(matches!(
            c.lookup(&song(200_000), &|| true),
            LyricsState::Synced { .. }
        ));
    }

    #[test]
    fn length_rules_for_videos() {
        for (length, synced) in [(207.0, true), (260.0, false)] {
            let c = client(move |path, q| {
                if path == "/api/get" && param(q, "duration").is_none() {
                    reply(200, record(200.0, Some(SYNCED), None))
                } else if path == "/api/get" {
                    missing()
                } else {
                    reply(200, json!([]))
                }
            });
            let state = c.lookup(&song((length * 1000.0) as u64), &|| true);
            if synced {
                assert!(matches!(state, LyricsState::Synced { .. }));
            } else {
                assert_eq!(
                    state,
                    LyricsState::Plain {
                        text: "paper boats\ntin moon".into()
                    }
                );
            }
        }
    }

    #[test]
    fn search_accepts_only_matching_results() {
        let c = client(|path, _| {
            if path != "/api/search" {
                return missing();
            }
            let mut wrong_artist = record(200.0, Some("[00:01.00]wrong"), None);
            wrong_artist["artistName"] = json!("Somebody Else");
            let wrong_length = record(230.0, Some("[00:01.00]wrong"), None);
            let mut good = record(202.0, Some("[00:01.00]right"), None);
            good["artistName"] = json!("MIRA VALE");
            good["trackName"] = json!("Gláss Harbor!");
            reply(200, json!([wrong_artist, wrong_length, good]))
        });
        match c.lookup(&song(200_000), &|| true) {
            LyricsState::Synced { lines } => assert_eq!(lines[0].text, "right"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn not_found_and_failed_are_different() {
        let c = client(|path, _| match path {
            "/api/get" => missing(),
            _ => reply(200, json!([])),
        });
        assert_eq!(c.lookup(&song(0), &|| true), LyricsState::NotFound);

        for answer in [reply(503, json!({})), Err("offline".to_string())] {
            let c = client(move |_, _| answer.clone());
            assert!(matches!(
                c.lookup(&song(0), &|| true),
                LyricsState::Failed { .. }
            ));
            assert_eq!(c.http.calls.lock().unwrap().len(), 1);
        }

        let c = client(|_, _| {
            Ok(HttpResponse {
                status: 200,
                body: "<html>".into(),
            })
        });
        assert!(matches!(
            c.lookup(&song(0), &|| true),
            LyricsState::Failed { .. }
        ));
    }

    #[test]
    fn instrumental_is_an_empty_line() {
        let c = client(|path, _| {
            if path == "/api/get" {
                let mut r = record(200.0, None, None);
                r["instrumental"] = json!(true);
                reply(200, r)
            } else {
                reply(200, json!([]))
            }
        });
        assert!(matches!(c.lookup(&song(200_000), &|| true),
            LyricsState::Synced { lines } if lines.len() == 1 && lines[0].text.is_empty()));
    }

    #[test]
    fn a_dash_in_a_real_title_does_not_bring_another_songs_words() {
        let song = SongQuery {
            title: "Intro - Angel".into(),
            artist: "Mira Vale".into(),
            album: String::new(),
            duration_ms: 90_000,
        };
        let c = client(|path, q| match (path, param(q, "artist_name")) {
            ("/api/get", Some("Intro")) => reply(200, record(240.0, None, Some("other words"))),
            ("/api/get", _) => missing(),
            _ => reply(200, json!([])),
        });
        assert_eq!(c.lookup(&song, &|| true), LyricsState::NotFound);
    }

    #[test]
    fn stops_when_no_longer_wanted() {
        let c = client(|_, _| missing());
        c.lookup(&song(200_000), &|| false);
        assert!(c.http.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn normalising() {
        assert_eq!(
            normalise("The Salt & Pepper’s"),
            normalise("salt and peppers")
        );
        assert_ne!(normalise("が"), normalise("か"));
        assert_eq!(normalise("?"), "?");
    }

    #[test]
    fn user_agent_names_the_app() {
        assert!(USER_AGENT.starts_with("Lytra/"));
        assert!(USER_AGENT.ends_with("(https://github.com/Ghigog/lytra)"));
    }
}
