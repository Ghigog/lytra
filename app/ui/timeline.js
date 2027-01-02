// Pure timing logic: no DOM, no timers. Times are milliseconds in the song.

/** Errors smaller than this between a song event and our own clock are evened out, not jumped to. */
export const JITTER_MS = 150;
/** Late reports are common and going back a line looks broken, so allow more backwards. */
const LATE_MS = 400;
/** Correct this share of the error at each event. */
const CORRECTION = 0.2;
/** Redo what was timed from the old position after this much correction. */
const RETIME_MS = 30;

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

/** Lines come this much early: they take a moment to move, and a singer to read them. */
export const LEAD_MS = 350;

/** Shorter gaps in the singing are for breathing. */
const BREAK_MS = 5000;

/** Whether `t` is in a long part without singing. `parts` is when somebody sings, or null if that is not known. */
export function inBreak(parts, t) {
  if (!parts) return false;
  let from = 0;
  for (const [start, end] of parts) {
    if (t < start) return t >= from && start - from >= BREAK_MS;
    from = end;
  }
  return t >= from;
}

/** When to show line `i`: a little early, but not before the last word of the one before is sung. */
export function lineDue(lines, i) {
  const { startMs } = lines[i];
  const before = lines[i - 1]?.words?.at(-1)?.endMs ?? 0;
  return Math.min(startMs, Math.max(startMs - LEAD_MS, before));
}

/** Index of the line to show at `t`, or -1 before the first. */
export function lineToShow(lines, t) {
  const next = lineIndexAt(lines, t) + 1;
  return next < lines.length && lineDue(lines, next) <= t ? next : next - 1;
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
  const segments = words.map((word, i) => {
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
  // Closing punctuation after the last timed word.
  if (segments.length) segments.at(-1).text += lineText.slice(at).trimEnd();
  return segments;
}

/**
 * Keeps the song position between events.
 * `update` returns 'new', 'play', 'pause', 'seek', 'nudge' or 'steady'; anything but
 * 'steady' means whatever was timed from the old position must be redone.
 */
export function createClock(now = () => performance.now()) {
  let key = null, base = 0, at = 0, playing = false, duration = 0, corrected = 0;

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
      const error = song.positionMs - position();
      let change = 'steady';
      if (nextKey !== key) change = 'new';
      else if (song.playing !== playing) change = song.playing ? 'play' : 'pause';
      else if (playing ? error >= JITTER_MS || error <= -LATE_MS : Math.abs(error) >= 1) change = 'seek';
      duration = song.durationMs || 0;
      if (change !== 'steady') {
        key = nextKey;
        base = song.positionMs;
        at = now();
        playing = song.playing;
        corrected = 0;
      } else if (playing) {
        base = position() + error * CORRECTION;
        at = now();
        corrected += error * CORRECTION;
        if (Math.abs(corrected) >= RETIME_MS) {
          corrected = 0;
          change = 'nudge';
        }
      }
      return change;
    },
  };
}

/** Whether anything is sung in this line. Some lyrics have a "♪" or nothing for a gap. */
export function hasText(line) {
  const text = line.text.trim();
  const inside = text.replace(/^[()[\]♪ ]+|[()[\]♪ ]+$/g, '');
  return /[\p{L}\p{N}]/u.test(text) && inside.toLowerCase() !== 'instrumental';
}

/** Many lyrics do not say where a line ends. It then lasts at most twice as long as is usual in its song, within these. */
const SHORTEST_LIMIT_MS = 6000, LONGEST_LIMIT_MS = 12000;
const limits = new WeakMap();
function limitOf(lines) {
  if (!limits.has(lines)) {
    const lasting = lines.slice(0, -1).map((line, i) => (hasText(line) ? lines[i + 1].startMs - line.startMs : null))
      .filter((ms) => ms !== null).sort((a, b) => a - b);
    const usual = lasting[lasting.length >> 1] ?? 0;
    limits.set(lines, Math.min(LONGEST_LIMIT_MS, Math.max(SHORTEST_LIMIT_MS, 2 * usual)));
  }
  return limits.get(lines);
}

/** When the singing of line `i` ends, as far as the lyrics tell. */
export function lineEnd(lines, i) {
  const line = lines[i];
  // Words that were timed from the notes say nothing of the rest of the line.
  const word = line.fitted ? null : line.words?.at(-1);
  if (word) return Math.max(word.endMs, line.startMs);
  return Math.min(lines[i + 1]?.startMs ?? Infinity, line.startMs + limitOf(lines));
}

/** A line that is over stays this long, so that its last note is seen through. */
const AFTER_MS = 500;

/**
 * Index of the line to sing at `t`, for showing one line at a time: the one that is
 * sung, or the next one with words once that is over and in a gap. -1 without any.
 */
export function phraseToShow(lines, t) {
  // The last line with words that has begun.
  let current = Math.min(lines.length - 1, Math.max(0, lineToShow(lines, t)));
  while (current >= 0 && !hasText(lines[current])) current--;
  if (current >= 0 && t < lineEnd(lines, current) + AFTER_MS) return current;
  for (let next = current + 1; next < lines.length; next++) if (hasText(lines[next])) return next;
  return current;
}
