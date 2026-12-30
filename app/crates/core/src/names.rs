//! Turns what a player reports into search candidates.

/// One artist and title pair to search for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub artist: String,
    pub title: String,
    /// Only a dash in the title suggests this pair, so it may be another song.
    pub guess: bool,
}

/// Search candidates, best first, without duplicates (ignoring case). The
/// reported pair is always among them.
pub fn candidates(title: &str, artist: &str) -> Vec<Candidate> {
    let original = pair(artist.trim(), title.trim());
    let channel = clean_artist(artist);
    let cleaned = clean_title(title);
    let dirty_channel = channel.name != original.artist;

    let split = split_prefix(&cleaned.title).map(|(left, right)| {
        if same_name(left, &channel.name) {
            (pair(&strip_feat(left), right), true)
        } else if same_name(right, &channel.name) {
            (pair(&strip_feat(right), left), true)
        } else {
            (pair(&strip_feat(left), right), false)
        }
    });
    let tidy = pair(&channel.name, &cleaned.title);

    let mut list = Vec::new();
    match split {
        // The title names the channel, or looks like a video upload.
        Some((split, matched)) if matched || cleaned.had_video_noise => {
            list.push(split);
            list.push(tidy);
        }
        Some((split, _)) => {
            if !dirty_channel {
                list.push(original.clone());
            }
            list.push(tidy);
            list.push(Candidate {
                guess: true,
                ..split
            });
        }
        None => {
            if !dirty_channel {
                list.push(original.clone());
            }
            list.push(tidy);
        }
    }
    if let Some(spaced) = channel.spaced {
        list.push(pair(&spaced, &cleaned.title));
    }
    list.push(original);

    let mut seen = Vec::new();
    list.retain(|c| {
        let key = (c.artist.to_lowercase(), c.title.to_lowercase());
        let new = !seen.contains(&key);
        seen.push(key);
        new
    });
    list
}

/// Whether this is the title of a video and not only of a song, so that it says
/// which recording it is.
pub fn is_video(title: &str) -> bool {
    clean_title(title).had_video_noise
}

/// Whether a record under the title of this video, by `other`, is of the same
/// artist. Channels change their names, and titles mostly name the artist.
pub fn same_upload(title: &str, artist: &str, other: &str) -> bool {
    let (ours, theirs) = (clean_artist(artist).name, clean_artist(other).name);
    let named = split_prefix(&clean_title(title).title)
        .is_some_and(|(left, right)| same_name(left, &theirs) || same_name(right, &theirs));
    named || same_name(&ours, &theirs)
}

fn pair(artist: &str, title: &str) -> Candidate {
    Candidate {
        artist: artist.to_string(),
        title: title.to_string(),
        guess: false,
    }
}

struct Channel {
    name: String,
    /// "TaylorSwift" from a VEVO channel, split into words.
    spaced: Option<String>,
}

fn clean_artist(artist: &str) -> Channel {
    let mut name = artist.trim();
    let mut vevo = false;
    for suffix in [" - topic", "vevo", " official"] {
        if let Some(head) = strip_suffix_ignore_case(name, suffix) {
            name = head.trim_end();
            vevo |= suffix == "vevo";
        }
    }
    let name = strip_feat(name);
    let spaced = if vevo { split_camel_case(&name) } else { None };
    Channel { name, spaced }
}

/// Removes `suffix` (ASCII, lower case) if something is left over.
fn strip_suffix_ignore_case<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let at = s.len().checked_sub(suffix.len()).filter(|&at| at > 0)?;
    let tail = s.get(at..)?;
    tail.eq_ignore_ascii_case(suffix).then(|| &s[..at])
}

fn split_camel_case(name: &str) -> Option<String> {
    let mut out = String::new();
    let mut previous_lower = false;
    for c in name.chars() {
        if previous_lower && c.is_uppercase() {
            out.push(' ');
        }
        previous_lower = c.is_lowercase();
        out.push(c);
    }
    (out != name).then_some(out)
}

fn same_name(a: &str, b: &str) -> bool {
    let compact = |s: &str| -> String {
        strip_feat(s)
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let a = compact(a);
    !a.is_empty() && a == compact(b)
}

/// Removes "feat. X" from the end of a name.
fn strip_feat(s: &str) -> String {
    // ASCII lowering keeps byte positions, so they are valid in `s`.
    let lower = s.to_ascii_lowercase();
    let cut = [" feat. ", " ft. "]
        .iter()
        .filter_map(|marker| lower.find(marker))
        .min();
    match cut {
        Some(at) if at > 0 => s[..at].trim_end().to_string(),
        _ => s.trim().to_string(),
    }
}

struct Title {
    title: String,
    had_video_noise: bool,
}

fn clean_title(title: &str) -> Title {
    let mut noise = false;
    // Some uploads have a wide gap where others have a dash.
    let mut text = dashed(title.trim());

    if let Some(at) = text.find(['|', '｜']) {
        if !text[..at].trim().is_empty() {
            text.truncate(at);
            noise = true;
        }
    }

    text = remove_noise_groups(&text, &mut noise);

    // " - 2011 Remaster", " - Official Video"
    while let Some((head, tail)) = last_dash(&text) {
        if !is_noise(tail) || head.trim().is_empty() {
            break;
        }
        noise |= is_video_noise(tail);
        text = head.to_string();
    }

    text = text.trim().to_string();
    for suffix in [
        " official music video",
        " official lyric video",
        " official video",
        " official audio",
        " lyric video",
        " hd",
        " hq",
        " 4k",
    ] {
        if let Some(head) = strip_suffix_ignore_case(&text, suffix) {
            text = head.trim_end().to_string();
            noise = true;
        }
    }

    // A featured artist in the title, but not one in an "Artist - " prefix.
    text = match split_prefix(&text) {
        Some((left, right)) => format!("{left} - {}", strip_feat(right)),
        None => strip_feat(&text),
    };

    text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        text = title.trim().to_string();
    }
    Title {
        title: text,
        had_video_noise: noise,
    }
}

/// "Artist     Title" as "Artist - Title".
fn dashed(title: &str) -> String {
    match title.split_once("   ").map(|(l, r)| (l, r.trim_start())) {
        Some((left, right)) if last_dash(left).is_none() => format!("{left} - {right}"),
        _ => title.to_string(),
    }
}

/// Drops bracketed groups such as "(Official Video)" or "[feat. X]".
fn remove_noise_groups(text: &str, video_noise: &mut bool) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((at, open)) = rest
        .char_indices()
        .find(|(_, c)| matches!(c, '(' | '[' | '{' | '【' | '（'))
    {
        let close = match open {
            '(' => ')',
            '[' => ']',
            '{' => '}',
            '【' => '】',
            _ => '）',
        };
        let inner_start = at + open.len_utf8();
        let Some(length) = rest[inner_start..].find(close) else {
            break;
        };
        let inner = &rest[inner_start..inner_start + length];
        let end = inner_start + length + close.len_utf8();
        out.push_str(&rest[..at]);
        if is_noise(inner) {
            *video_noise |= is_video_noise(inner);
        } else if !is_featuring(inner) {
            out.push_str(&rest[at..end]);
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

fn is_featuring(inner: &str) -> bool {
    let lower = inner.trim().to_lowercase();
    ["feat.", "feat ", "ft.", "ft ", "featuring "]
        .iter()
        .any(|p| lower.starts_with(p))
}

fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Upload or release decoration: every word is filler, and at least one says so.
fn is_noise(s: &str) -> bool {
    const STRONG: &[&str] = &[
        "official",
        "video",
        "audio",
        "lyric",
        "lyrics",
        "letra",
        "visualizer",
        "visualiser",
        "hd",
        "hq",
        "uhd",
        "4k",
        "1080p",
        "720p",
        "mv",
        "remaster",
        "remastered",
    ];
    const FILLER: &[&str] = &[
        "music", "version", "full", "high", "quality", "with", "on", "screen", "clip", "upgrade",
        "digital",
    ];
    let words = words(s);
    words.iter().any(|w| STRONG.contains(&w.as_str()))
        && words.iter().all(|w| {
            STRONG.contains(&w.as_str())
                || FILLER.contains(&w.as_str())
                || (w.len() == 4 && w.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// Noise that suggests an uploaded video, not a catalogue release.
fn is_video_noise(s: &str) -> bool {
    !words(s).iter().any(|w| w.starts_with("remaster"))
}

const DASHES: [&str; 3] = [" - ", " – ", " — "];

fn last_dash(s: &str) -> Option<(&str, &str)> {
    DASHES
        .iter()
        .filter_map(|d| s.rfind(d).map(|at| (at, d.len())))
        .max()
        .map(|(at, len)| (&s[..at], &s[at + len..]))
}

/// "Artist - Title". Not a version label such as "Song - Live at Somewhere".
fn split_prefix(title: &str) -> Option<(&str, &str)> {
    const VERSION: &[&str] = &[
        "live",
        "acoustic",
        "remix",
        "mix",
        "edit",
        "version",
        "demo",
        "instrumental",
        "reprise",
        "mono",
        "stereo",
        "remaster",
        "remastered",
        "unplugged",
        "karaoke",
    ];
    let (at, len) = DASHES
        .iter()
        .filter_map(|d| title.find(d).map(|at| (at, d.len())))
        .min()?;
    let (left, right) = (title[..at].trim(), title[at + len..].trim());
    let right_words = words(right);
    let is_version = right_words.first().is_some_and(|w| w == "live")
        || right_words
            .last()
            .is_some_and(|w| VERSION.contains(&w.as_str()));
    (!left.is_empty() && !right.is_empty() && !is_version).then_some((left, right))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(title: &str, artist: &str) -> (String, String) {
        let c = candidates(title, artist).remove(0);
        (c.artist, c.title)
    }

    fn has(title: &str, artist: &str, want_artist: &str, want_title: &str) -> bool {
        candidates(title, artist)
            .iter()
            .any(|c| c.artist == want_artist && c.title == want_title)
    }

    fn s(a: &str, t: &str) -> (String, String) {
        (a.to_string(), t.to_string())
    }

    #[test]
    fn a_wide_gap_is_a_dash() {
        let found = candidates("Mira Vale     Glass Harbor", "someone123");
        let split = found.iter().find(|c| c.guess).unwrap();
        assert_eq!(
            (&*split.artist, &*split.title),
            ("Mira Vale", "Glass Harbor")
        );
        assert_eq!(dashed("A - B     C"), "A - B     C");
        assert_eq!(dashed("Glass  Harbor"), "Glass  Harbor");
    }

    #[test]
    fn youtube_on_a_mac() {
        let list = candidates("Sade - Like a Tattoo (Audio)", "SadeVEVO");
        assert_eq!(list[0], pair("Sade", "Like a Tattoo"));
        assert_eq!(
            list.last(),
            Some(&pair("SadeVEVO", "Sade - Like a Tattoo (Audio)"))
        );
    }

    #[test]
    fn channel_and_title_decorations() {
        assert_eq!(
            first("Glass Harbor", "Mira Vale - Topic"),
            s("Mira Vale", "Glass Harbor")
        );
        for title in [
            "Glass Harbor (Official Video)",
            "Glass Harbor [Lyrics]",
            "Glass Harbor (Official Music Video) [4K]",
            "Glass Harbor HD",
            "Glass Harbor | Some Channel",
            "Glass Harbor (feat. Other One)",
            "Glass Harbor ft. Other One",
            "Glass Harbor - 2011 Remaster",
            "Glass Harbor - Remastered 2011",
            "Glass Harbor (Remastered)",
        ] {
            assert!(
                has(title, "Mira Vale", "Mira Vale", "Glass Harbor"),
                "{title}"
            );
            assert_eq!(first(title, "Mira Vale"), s("Mira Vale", title), "{title}");
        }
        assert!(has(
            "Glass Harbor",
            "Mira Vale feat. Jo",
            "Mira Vale",
            "Glass Harbor"
        ));
        assert!(has(
            "Glass Harbor",
            "MiraValeVEVO",
            "Mira Vale",
            "Glass Harbor"
        ));
    }

    #[test]
    fn prefix_from_an_uploader() {
        assert_eq!(
            first("Mira Vale - Glass Harbor (Official Video)", "Tunes Daily"),
            s("Mira Vale", "Glass Harbor")
        );
        assert_eq!(
            first("Mira Vale – Glass Harbor", "MiraValeVEVO"),
            s("Mira Vale", "Glass Harbor")
        );
        assert!(has(
            "Mira Vale - Glass Harbor",
            "Tunes Daily",
            "Mira Vale",
            "Glass Harbor"
        ));
    }

    #[test]
    fn legitimate_titles_are_untouched() {
        for title in [
            "Video Killed the Radio Star",
            "Live and Let Die",
            "(I Can't Get No) Satisfaction",
            "Anti-Hero",
            "Song 2 - Live",
            "Lyrics to Go",
            "Audio, Video, Disco",
            "10 ft Tall",
            "A Great Feat of Strength",
        ] {
            let list = candidates(title, "Some Band");
            assert_eq!(list, vec![pair("Some Band", title)], "{title}");
        }
    }

    #[test]
    fn non_latin_text_survives() {
        assert_eq!(first("夜に駆ける", "ヨアソビ"), s("ヨアソビ", "夜に駆ける"));
        assert!(has(
            "夜に駆ける【Official Video】",
            "歌手",
            "歌手",
            "夜に駆ける"
        ));
        assert!(has(
            "Дом - Тихая река (Audio)",
            "Дом - Topic",
            "Дом",
            "Тихая река"
        ));
    }

    #[test]
    fn no_duplicates_and_never_empty() {
        assert_eq!(candidates("HD", "Band").len(), 1);
        assert_eq!(candidates("(Audio)", "Band").len(), 1);
        assert_eq!(candidates("", "").len(), 1);
    }
}
