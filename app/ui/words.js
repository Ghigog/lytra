// Times the words of a line from the notes that are sung, for lyrics that only
// say when a line begins. Pure: no DOM, no timers. Times are milliseconds.
//
// Nothing here hears which word is sung. It knows how many syllables a line has
// and when the voice begins a note, and deals the one out over the other.

/** A voice that was silent for this long begins a phrase. */
export const BREATH_MS = 300;
/** A note that begins this long after the one before was sung anew, with a consonant or a breath. */
const APART_MS = 45;
/** Notes that begin more than this before a line belong to the one before. */
const EARLY_MS = 150;
/** A line is moved by at most this much to where its singing begins. */
export const REACH_MS = 700;

const VOWELS = /[aeiouyàáâãäåæèéêëìíîïòóôõöøùúûüýÿœāēīōūăĕĭŏŭ]+/giu;
/** Scripts that this can count syllables in. */
const KNOWN = /^[\p{Script=Latin}\p{N}\p{P}\p{S}\s]+$/u;

/** Whether the syllables of `text` can be counted. */
export const countable = (text) => KNOWN.test(text) && /\p{L}/u.test(text);

/** About how many syllables `word` has, at least one. */
export function syllables(word) {
  const letters = word.toLowerCase().replace(/[^\p{L}\p{N}]/gu, '');
  if (/^\d+$/.test(letters)) return letters.length;
  let count = (letters.match(VOWELS) ?? []).length;
  // English: a last "e" is mostly silent, as in "name", but not in "the" or "little".
  if (count > 1 && /[^aeiouyl]e$/.test(letters)) count--;
  if (count > 1 && /[^aeiouy]ed$/.test(letters) && !/[td]ed$/.test(letters)) count--;
  return Math.max(1, count);
}

/** The words of `text`, without times yet. */
export const split = (text) => text.trim().split(/\s+/).filter(Boolean).map((word) => ({ text: word, startMs: null, endMs: null }));

/**
 * Where the singing of a line begins: the start of the phrase nearest to `startMs`
 * among `notes` (`{ from, to }`, in order), or null if none is within reach.
 * `knownFrom` is how far back the notes go.
 */
export function onsetNear(notes, startMs, knownFrom = -Infinity) {
  let best = null;
  notes.forEach((note, i) => {
    const before = i ? notes[i - 1].to : knownFrom;
    if (note.from - before < BREATH_MS) return;
    if (Math.abs(note.from - startMs) <= REACH_MS && (best === null || Math.abs(note.from - startMs) < Math.abs(best - startMs))) best = note.from;
  });
  return best;
}

/**
 * Deals the syllables of `words` out over `notes`, in order: `[startMs, endMs]` for each word,
 * or null for those that no note has come for yet. `startMs` and `endMs` are those of the line.
 *
 * Each note that is sung anew takes the next syllable. A long note takes more, and a note
 * that the voice slides into without a break stays with the syllable before, both only as
 * far as the line would be by then if it were sung evenly. What a note gets depends only
 * on it and those before it, so that words stay where they are while more notes come.
 */
export function fitWords(words, notes, startMs, endMs) {
  const counts = words.map(({ text }) => syllables(text));
  const total = counts.reduce((a, b) => a + b, 0);
  const each = Math.max(120, (endMs - startMs) / Math.max(1, total)); // an even syllable
  const sung = []; // [from, to] for each syllable so far
  let before = null;
  for (const note of notes) {
    if (note.from < startMs - EARLY_MS || sung.length >= total) {
      if (sung.length >= total && before !== null && note.from - before < APART_MS && note.from < endMs) sung.at(-1)[1] = note.to;
      before = note.to;
      continue;
    }
    const anew = before === null || note.from - before >= APART_MS;
    const due = Math.round((total * (note.to - startMs)) / Math.max(1, endMs - startMs)) - sung.length;
    const room = Math.round((note.to - note.from) / each);
    const take = Math.min(total - sung.length, Math.max(anew || !sung.length ? 1 : 0, Math.min(due, room)));
    if (take === 0) sung.at(-1)[1] = note.to;
    for (let i = 0; i < take; i++) {
      const part = (note.to - note.from) / take;
      sung.push([note.from + i * part, note.from + (i + 1) * part]);
    }
    before = note.to;
  }
  let at = 0;
  return counts.map((count) => {
    const mine = sung.slice(at, at + count);
    at += count;
    return mine.length ? [Math.round(mine[0][0]), Math.round(mine.at(-1)[1])] : null;
  });
}
