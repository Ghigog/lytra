// Pure timing logic: no DOM, no timers. Times are milliseconds in the song.

/** Drift smaller than this between a song event and our own clock is ignored. */
export const JITTER_MS = 150;

/** Index of the last line that has started at `t`, or -1 before the first. */
export function lineIndexAt(lines, t) {
  let lo = 0, hi = lines.length - 1, found = -1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (lines[mid].startMs <= t) { found = mid; lo = mid + 1; }
    else hi = mid - 1;
  }
  return found;
}

/** Start of the next line after `t`, or null. */
export function nextLineStart(lines, t) {
  const next = lines[lineIndexAt(lines, t) + 1];
  return next ? next.startMs : null;
}

/** How much of a word has been sung at `t`, 0 to 1. */
export function wordFraction(word, t) {
  if (t <= word.startMs) return 0;
  if (t >= word.endMs) return 1;
  return (t - word.startMs) / (word.endMs - word.startMs);
}

/** The latest word that has started at `t`: `{ index, fraction }`, index -1 if none. */
export function wordAt(words, t) {
  const index = lineIndexAt(words, t);
  return { index, fraction: index < 0 ? 0 : wordFraction(words[index], t) };
}

/**
 * Splits a line into word segments, taking the spacing from the line's own text
 * so that languages without spaces stay without them. `sep` goes before `text`.
 */
export function segmentLine(lineText, words) {
  let at = 0;
  return words.map((word, i) => {
    const text = word.text.trim();
    const found = lineText.indexOf(text, at);
    let sep;
    if (found >= 0) {
      sep = lineText.slice(at, found);
      at = found + text.length;
    } else {
      sep = i ? ' ' : '';
    }
    return { sep, text, startMs: word.startMs, endMs: word.endMs };
  });
}

/**
 * Keeps the song position between events.
 * `update` returns 'new', 'play', 'pause', 'seek' or 'steady'; anything but
 * 'steady' means whatever was timed from the old position must be redone.
 */
export function createClock(now = () => performance.now()) {
  let key = null, base = 0, at = 0, playing = false, duration = 0;

  const position = () => {
    const p = playing ? base + (now() - at) : base;
    return duration > 0 ? Math.min(p, duration) : p;
  };

  return {
    position,
    get playing() { return playing; },
    get duration() { return duration; },
    reset() { key = null; base = 0; playing = false; duration = 0; },
    update(song) {
      const nextKey = JSON.stringify([song.title, song.artist, song.album]);
      let change = 'steady';
      if (nextKey !== key) change = 'new';
      else if (song.playing !== playing) change = song.playing ? 'play' : 'pause';
      else if (Math.abs(song.positionMs - position()) >= (playing ? JITTER_MS : 1)) change = 'seek';
      duration = song.durationMs || 0;
      if (change !== 'steady') {
        key = nextKey;
        base = song.positionMs;
        at = now();
        playing = song.playing;
      }
      return change;
    },
  };
}
