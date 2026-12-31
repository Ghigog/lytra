import { test } from 'node:test';
import assert from 'node:assert/strict';
import { calm, createMelody } from '../ui/melody.js';

/** Plays both lines and returns, for each moment, how high the dot is and the notes that are named, in pixels. */
function play(original, singer, seconds) {
  let time = 0, tick = null;
  const real = { performance: globalThis.performance, setInterval: globalThis.setInterval, clearInterval: globalThis.clearInterval };
  const stub = { performance: { now: () => time }, setInterval: (f) => ((tick = f), 1), clearInterval() {}, document: { hidden: false }, devicePixelRatio: 1,
    getComputedStyle: () => ({ fontFamily: 'x' }), Path2D: class { ellipse() {} } };
  for (const [name, value] of Object.entries(stub)) Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  const names = new Map();
  let dot = null;
  const calls = { arc: (x, y) => (dot = y), fillText: (name, x, y) => names.set(name, y), createLinearGradient: () => ({ addColorStop() {} }), createRadialGradient: () => ({ addColorStop() {} }) };
  const context = new Proxy({}, { get: (t, k) => calls[k] ?? t[k] ?? (() => {}), set: (t, k, v) => ((t[k] = v), true) });
  const melody = createMelody({ getContext: () => context, clientWidth: 300, clientHeight: 260 });
  const looks = [];
  try {
    let sent = 0;
    for (let i = 0; i <= seconds * 30; i++) {
      const now = i / 30;
      time = now * 1000;
      const next = singer.filter(([t]) => t <= now).length;
      melody.add({ restart: !i, now, original: i ? [] : original, singer: singer.slice(sent, next) });
      sent = next;
      dot = null;
      names.clear();
      tick();
      looks.push({ now, dot, names: new Map(names) });
    }
  } finally {
    Object.assign(globalThis, real);
  }
  return looks;
}
const line = (pitch, seconds) => Array.from({ length: seconds * 60 }, (_, i) => [i / 60, pitch(i / 60)]);
const at = (looks, time) => looks.find(({ now }) => now >= time);

test('the dot goes up when the voice does, however far the melody is', () => {
  const looks = play(line(() => 60, 8), line((t) => (t < 3 ? 60 : 65 + Math.min(2, t - 3) * 2), 6), 5.5);
  const above = (time) => at(looks, time).names.get('C') - at(looks, time).dot;
  assert.ok(above(5.4) > above(3.5) + 30 && above(3.5) > above(2.5) + 80, [2.5, 3.5, 5.4].map(above).join());
});

test('the voice is on the line of the note that it sings', () => {
  // An octave lower, and a wide leap in the melody after a narrow part.
  const tune = (t) => (t < 4 ? 60 + 2 * (Math.floor(t) % 2) : 60 + 9 * (Math.floor(t) % 2));
  const looks = play(line(tune, 10), line((t) => tune(t) - 12, 8), 7.9);
  for (const [time, name] of [[2.8, 'C'], [3.8, 'D'], [4.8, 'C'], [5.8, 'A'], [6.8, 'C']]) {
    const { dot, names } = at(looks, time);
    assert.ok(Math.abs(dot - names.get(name)) < 4, `${name} at ${time}: ${dot}, ${JSON.stringify([...names])}`);
  }
  // A tone is as high before the leap as after it.
  const { names } = at(looks, 6.8);
  assert.ok(Math.abs((names.get('C') - names.get('A')) / 9 - (at(looks, 3.8).names.get('C') - at(looks, 3.8).names.get('D')) / 2) < 0.5);
});

test('blips are left out, short notes and slides are not', () => {
  const points = (...parts) => parts.flatMap(([from, seconds, pitch]) => Array.from({ length: Math.round(seconds / 0.016) }, (_, i) => [from + i * 0.016, pitch]));
  const pitches = (list) => [...new Set(calm(list).map((p) => p[1]))];
  assert.deepEqual(pitches(points([0, 1, 60], [1, 0.08, 72], [1.08, 1, 62])), [60, 62]);
  assert.deepEqual(pitches(points([0, 1, 60], [1, 0.2, 72], [1.2, 1, 62])), [60, 72, 62]);
  assert.deepEqual(pitches(points([0, 1, 60], [1, 0.08, 63], [1.08, 1, 66])), [60, 63, 66]);
  assert.deepEqual(pitches(points([0, 0.08, 60])), [60]);
});
