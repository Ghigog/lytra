import test from 'node:test';
import assert from 'node:assert/strict';
import { tidy } from '../ui/melody.js';

/** Points for [seconds, semitones] after each other. */
const line = (...parts) => {
  const points = [];
  let t = 0;
  for (const [seconds, pitch] of parts) for (const end = t + seconds; t < end - 1e-6; t += 0.016) points.push([t, pitch, 4, -3]);
  return points;
};
const pitches = (points) => [...new Set(tidy(points).map((p) => p[1]))];

test('a mistaken octave is put right', () => {
  assert.deepEqual(pitches(line([1, 60], [0.4, 48], [1, 60])), [60]);
  // Also if the note after it is another one, and at the end.
  assert.deepEqual(pitches(line([1, 60], [0.4, 48], [1, 58])), [60, 58]);
  assert.deepEqual(pitches(line([1, 60], [0.2, 72])), [60]);
  assert.deepEqual(tidy(line([1, 60], [0.2, 72])).at(-1).slice(1), [60, 4, -3]);
});

test('other leaps stay', () => {
  for (const parts of [
    [[1, 60], [0.4, 53], [1, 60]], // a fifth
    [[1, 60], [2, 72], [1, 60]], // an octave that is held
    [[1, 60], [0.5, null], [0.5, 48]], // after a breath
  ]) assert.deepEqual(tidy(line(...parts)), line(...parts));
});
