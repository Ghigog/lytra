import test from 'node:test';
import assert from 'node:assert/strict';
import { createClock, inBreak, lineIndexAt, lineToShow, segmentLine, wordAt, wordFraction } from '../ui/timeline.js';
import { hasText, lineEnd, phraseToShow } from '../ui/timeline.js';

const lines = [{ startMs: 1000 }, { startMs: 3000 }, { startMs: 7000 }];

test('current line', () => {
  assert.equal(lineIndexAt(lines, 0), -1);
  assert.equal(lineIndexAt(lines, 1000), 0);
  assert.equal(lineIndexAt(lines, 6999), 1);
  assert.equal(lineIndexAt(lines, 99999), 2);
  assert.equal(lineIndexAt([], 5), -1);
});

test('lines come a little early, but not into the words before', () => {
  assert.equal(lineToShow(lines, 640), -1);
  assert.equal(lineToShow(lines, 650), 0);
  assert.equal(lineToShow(lines, 2650), 1);
  assert.equal(lineToShow(lines, 99999), 2);
  assert.equal(lineToShow([], 5), -1);
  const sung = [{ startMs: 0, words: [{ startMs: 0, endMs: 900 }] }, { startMs: 1000 }];
  assert.equal(lineToShow(sung, 899), 0);
  assert.equal(lineToShow(sung, 900), 1);
});

test('word progress', () => {
  const words = [{ startMs: 100, endMs: 300 }, { startMs: 400, endMs: 400 }];
  assert.equal(wordFraction(words[0], 0), 0);
  assert.equal(wordFraction(words[0], 200), 0.5);
  assert.equal(wordFraction(words[0], 900), 1);
  assert.equal(wordFraction(words[1], 401), 1);
  assert.deepEqual(wordAt(words, 50), { index: -1, fraction: 0 });
  assert.deepEqual(wordAt(words, 250), { index: 0, fraction: 0.75 });
});

test('spacing comes from the line text', () => {
  const w = (...t) => t.map((text) => ({ text, startMs: 0, endMs: 1 }));
  assert.deepEqual(segmentLine('paper boats', w('paper ', 'boats')).map((s) => s.sep), ['', ' ']);
  assert.deepEqual(segmentLine('夜の海', w('夜', 'の', '海')).map((s) => s.sep), ['', '', '']);
  assert.deepEqual(segmentLine('lantern', w('lan', 'tern')).map((s) => s.sep), ['', '']);
  assert.deepEqual(segmentLine('hello (oh yeah)!', w('hello', 'oh', 'yeah')).map((s) => s.sep + s.text).join(''), 'hello (oh yeah)!');
  assert.deepEqual(segmentLine('', w('a', 'b')).map((s) => s.sep), ['', ' ']);
});

const song = (positionMs, extra = {}) => ({ title: 'a', artist: 'b', album: '', durationMs: 60000, playing: true, positionMs, ...extra });

test('clock interpolates, ignores jitter and snaps on seeks', () => {
  let t = 0;
  const clock = createClock(() => t);
  assert.equal(clock.update(song(1000)), 'new');
  t = 2000;
  assert.equal(clock.position(), 3000);
  assert.equal(clock.update(song(3100)), 'steady');
  assert.equal(clock.position(), 3020);
  assert.equal(clock.update(song(2920)), 'steady');
  assert.equal(clock.position(), 3000);
  assert.equal(clock.update(song(2700)), 'nudge'); // late, not a seek
  assert.equal(clock.update(song(3150)), 'seek');
  assert.equal(clock.position(), 3150);
  assert.equal(clock.update(song(500)), 'seek');
  assert.equal(clock.position(), 500);
});

test('a wrong first report is corrected over time', () => {
  let t = 0;
  const clock = createClock(() => t);
  clock.update(song(860));
  for (let i = 1; i <= 10; i++) {
    t = i * 1000;
    clock.update(song(1000 + t));
  }
  assert.ok(Math.abs(clock.position() - (1000 + t)) < 20);
});

test('small errors do not accumulate past the threshold', () => {
  let t = 0;
  const clock = createClock(() => t);
  clock.update(song(0));
  for (let i = 1; i <= 10; i++) {
    t = i * 2000;
    clock.update(song(i * 2060));
    assert.ok(Math.abs(clock.position() - i * 2060) < 150);
  }
});

test('pause, seek while paused, resume, new song, end of song', () => {
  let t = 0;
  const clock = createClock(() => t);
  clock.update(song(1000));
  t = 500;
  assert.equal(clock.update(song(1490, { playing: false })), 'pause');
  t = 5000;
  assert.equal(clock.position(), 1490);
  assert.equal(clock.update(song(1530, { playing: false })), 'seek');
  assert.equal(clock.update(song(1530)), 'play');
  assert.equal(clock.update(song(0, { title: 'c' })), 'new');
  t = 999999;
  assert.equal(clock.position(), 60000);
});

test('only long parts without singing are breaks', () => {
  const parts = [[6000, 20000], [23000, 40000], [50000, 60000]];
  const at = (...times) => times.map((t) => inBreak(parts, t));
  assert.deepEqual(at(0, 5999, 6000, 21000, 39999, 40000, 49999, 50000, 60000), [true, true, false, false, false, true, true, false, true]);
  assert.equal(inBreak([[3000, 9000]], 1000), false);
  assert.equal(inBreak([], 1000), true);
  assert.equal(inBreak(null, 1000), false);
});

test('one line at a time: the next line waits in a gap, and lines without words are passed over', () => {
  const lines = [
    { startMs: 10000, text: 'First line' },
    { startMs: 14000, text: 'Second line' },
    { startMs: 18000, text: '' },
    { startMs: 40000, text: 'After the break', words: [{ startMs: 40000, endMs: 41000, text: 'After' }, { startMs: 41000, endMs: 42500, text: 'the break' }] },
    { startMs: 60000, text: '♪' },
  ];
  assert.equal(hasText(lines[2]), false);
  assert.equal(hasText(lines[4]), false);
  // A line ends with its last word, or where the next one begins.
  assert.equal(lineEnd(lines, 0), 14000);
  assert.equal(lineEnd(lines, 3), 42500);
  // Before the song's first words, they are already there to read.
  assert.equal(phraseToShow(lines, 0), 0);
  assert.equal(phraseToShow(lines, 12000), 0);
  assert.equal(phraseToShow(lines, 14100), 1);
  // Its end is seen through, then the next one with words is shown through the break.
  assert.equal(phraseToShow(lines, 18200), 1);
  assert.equal(phraseToShow(lines, 19000), 3);
  assert.equal(phraseToShow(lines, 41000), 3);
  // Nothing comes after the last one.
  assert.equal(phraseToShow(lines, 70000), 3);
  assert.equal(phraseToShow([{ startMs: 0, text: '' }], 5), -1);
});

test('a line that says nothing of its end is not held through a long break', () => {
  const lines = [0, 3000, 6000, 9000, 60000].map((startMs, i) => ({ startMs, text: `line ${i}` }));
  assert.equal(lineEnd(lines, 3), 15000);
  assert.equal(phraseToShow(lines, 14000), 3);
  assert.equal(phraseToShow(lines, 16000), 4);
});
