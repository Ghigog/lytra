import test from 'node:test';
import assert from 'node:assert/strict';
import { countable, fitWords, onsetNear, split, syllables } from '../ui/words.js';

test('syllables are counted roughly', () => {
  const counts = { the: 1, name: 1, little: 2, morning: 2, afternoon: 3, 'windowsill,': 3, loved: 1, wanted: 2, corazón: 3, I: 1, hmm: 1, 1999: 4 };
  for (const [word, count] of Object.entries(counts)) assert.equal(syllables(word), count, word);
  assert.equal(countable('Glasshouse tide, carry me'), true);
  assert.equal(countable('夜の窓に'), false);
  assert.equal(countable('...'), false);
});

const note = (from, to) => ({ from, to });

test('a line moves to where its singing begins', () => {
  const notes = [note(1000, 1400), note(1450, 2000), note(5300, 5600), note(5650, 6000), note(9000, 9500)];
  // The phrase that begins at 5300, not the note at 5650 within it.
  assert.equal(onsetNear(notes, 5000), 5300);
  assert.equal(onsetNear(notes, 5800), 5300);
  // Nothing begins near enough.
  assert.equal(onsetNear(notes, 7500), null);
  // The first note counts only if the silence before it was heard.
  assert.equal(onsetNear(notes, 1000), 1000);
  assert.equal(onsetNear(notes, 1000, 900), null);
});

test('one note for each syllable puts each word on its notes', () => {
  // "Morning pours across": 2 + 1 + 2 syllables, sung as five notes with a consonant between them.
  const notes = [note(1000, 1300), note(1400, 1700), note(1800, 2400), note(2500, 2800), note(2900, 3600)];
  assert.deepEqual(fitWords(split('Morning pours across'), notes, 1000, 3600), [[1000, 1700], [1800, 2400], [2500, 3600]]);
});

test('a syllable that is held over several notes keeps them, and a long note takes several', () => {
  // "name" slides over three notes without a break.
  const held = [note(1000, 1400), note(1500, 2000), note(2010, 2300), note(2310, 2700)];
  assert.deepEqual(fitWords(split('my name'), held, 1000, 2700), [[1000, 1400], [1500, 2700]]);
  // Four syllables on one pitch come out as one long note.
  const flat = [note(1000, 3000), note(3100, 3500)];
  const fitted = fitWords(split('paper paper boat'), flat, 1000, 3500);
  assert.deepEqual(fitted, [[1000, 2000], [2000, 3000], [3100, 3500]]);
});

test('words keep their place while more notes come', () => {
  const notes = [note(1000, 1300), note(1400, 1700), note(1800, 2400), note(2500, 2800), note(2900, 3600)];
  const words = split('Morning pours across the windowsill');
  const whole = fitWords(words, notes, 1000, 6000);
  for (let known = 1; known < notes.length; known++) {
    const part = fitWords(words, notes.slice(0, known), 1000, 6000);
    part.forEach((times, i) => times && whole[i] && assert.equal(times[0], whole[i][0], `word ${i} with ${known} notes`));
  }
  // Words that no note has come for have no time yet.
  assert.equal(fitWords(words, notes.slice(0, 2), 1000, 6000)[4], null);
});
