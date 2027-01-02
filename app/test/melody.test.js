import { test } from 'node:test';
import assert from 'node:assert/strict';
import { calm, createMelody, notesOf, shapeOf } from '../ui/melody.js';

/** Plays both lines and returns, for each moment, how high the dot is and where the bars of the notes are, in pixels. */
function play(original, singer, seconds) {
  let time = 0, tick = null;
  const real = { performance: globalThis.performance, setInterval: globalThis.setInterval, clearInterval: globalThis.clearInterval };
  const stub = { performance: { now: () => time }, setInterval: (f) => ((tick = f), 1), clearInterval() {}, document: { hidden: false }, devicePixelRatio: 1,
    getComputedStyle: () => ({ fontFamily: 'x' }), Path2D: class { ellipse() {} } };
  for (const [name, value] of Object.entries(stub)) Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  let bars = [];
  let dot = null;
  let path = [];
  // A note is a thick white line.
  const stroke = () => {
    if (context.strokeStyle !== '#e9f3fd' || context.lineWidth < 5 || !path.length) return;
    const xs = path.map((p) => p[0]), ys = path.map((p) => p[1]);
    bars.push({ x: Math.min(...xs), w: Math.max(...xs) - Math.min(...xs), y: ys.reduce((a, b) => a + b) / ys.length });
  };
  const calls = { arc: (x, y) => (dot = y), beginPath: () => (path = []), moveTo: (x, y) => path.push([x, y]), lineTo: (x, y) => path.push([x, y]), stroke, createLinearGradient: () => ({ addColorStop() {} }), createRadialGradient: () => ({ addColorStop() {} }) };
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
      bars = [];
      tick();
      looks.push({ now, dot, bars });
    }
  } finally {
    Object.assign(globalThis, real);
  }
  return looks;
}
const line = (pitch, seconds) => Array.from({ length: seconds * 60 }, (_, i) => [i / 60, pitch(i / 60)]);
const at = (looks, time) => looks.find(({ now }) => now >= time);

/** How high the bar is that the mark for now is on, which is in the middle while the notes move past. */
const sung = ({ bars }) => bars.find(({ x, w }) => x <= 150 && x + w >= 150).y;
/** The heights of all bars, from the lowest note up. */
const heights = ({ bars }) => [...new Set(bars.map(({ y }) => Math.round(y * 10) / 10))].sort((a, b) => b - a);

test('the dot goes up when the voice does, however far the melody is', () => {
  const looks = play(line(() => 60, 8), line((t) => (t < 3 ? 60 : 65 + Math.min(2, t - 3) * 2), 6), 5.5);
  const above = (time) => sung(at(looks, time)) - at(looks, time).dot;
  assert.ok(above(5.4) > above(3.5) + 30 && above(3.5) > above(2.5) + 80, [2.5, 3.5, 5.4].map(above).join());
});

test('the voice is on the bar of the note that it sings', () => {
  // An octave lower, and a wide leap in the melody after a narrow part.
  const tune = (t) => (t < 4 ? 60 + 2 * (Math.floor(t) % 2) : 60 + 9 * (Math.floor(t) % 2));
  const looks = play(line(tune, 10), line((t) => tune(t) - 12, 8), 7.9);
  for (const time of [2.8, 3.8, 4.8, 5.8, 6.8]) {
    const look = at(looks, time);
    assert.ok(Math.abs(look.dot - sung(look)) < 4, `at ${time}: ${look.dot}, ${JSON.stringify(look.bars)}`);
  }
  // A tone is as high before the leap as after it.
  const [low, high] = heights(at(looks, 6.8)), [c, d] = heights(at(looks, 3.8));
  assert.ok(Math.abs((low - high) / 9 - (c - d) / 2) < 0.5, JSON.stringify([low, high, c, d]));
});

test('a held note is one bar, however it trembles, and a slide is none', () => {
  const points = [];
  for (let t = 0; t < 1; t += 0.016) points.push([t, 60 + 0.3 * Math.sin(t * 40)]);
  for (let t = 1; t < 1.1; t += 0.016) points.push([t, 60 + (t - 1) * 50]); // up to 65 in a tenth of a second
  for (let t = 1.1; t < 2; t += 0.016) points.push([t, 65]);
  points.push([2, null]);
  for (let t = 2.5; t < 2.54; t += 0.016) points.push([t, 70]); // too short to sing along to
  const notes = notesOf(points);
  assert.equal(notes.length, 2, JSON.stringify(notes));
  assert.ok(Math.abs(notes[0].pitch - 60) < 0.3 && Math.abs(notes[1].pitch - 65) < 0.1, JSON.stringify(notes));
  assert.ok(notes[0].from === 0 && notes[0].to < 1.05 && notes[1].from > 1 && notes[1].to > 1.95, JSON.stringify(notes));
});

test('a held note is drawn flat, and a bend keeps its shape', () => {
  const points = [];
  for (let t = 0; t < 1; t += 0.016) points.push([t, 60 + 0.1 * Math.sin(t * 190)]); // trembling
  for (let t = 1; t < 2; t += 0.016) points.push([t, 60 + 0.65 * Math.sin((t - 1) * Math.PI)]); // bent up and back
  points.push([2, null]);
  for (let t = 3; t < 3.2; t += 0.016) points.push([t, 64 + (t - 3) * 25]); // a slide up to 69
  for (let t = 3.2; t < 4; t += 0.016) points.push([t, 69]);
  const notes = notesOf(points);
  const shape = shapeOf(points, notes);
  const first = shape.notes[0];
  const still = first.filter(([t]) => t < 0.95).map((p) => p[1]), bent = first.filter(([t]) => t > 1.3 && t < 1.7).map((p) => p[1]);
  assert.ok(Math.max(...still) - Math.min(...still) < 0.1, `${Math.max(...still) - Math.min(...still)}`);
  assert.ok(Math.min(...bent) - still[0] > 0.2, `${Math.min(...bent) - still[0]}`);
  // The slide is a line of its own that ends where its note begins.
  assert.equal(shape.slides.length, 1);
  const slide = shape.slides[0], held = shape.notes.at(-1);
  assert.ok(slide[0][1] < 65 && Math.abs(slide.at(-1)[0] - held[0][0]) < 0.02, JSON.stringify([slide[0], slide.at(-1), held[0]]));
});

test('with a line of lyrics the notes stand still above its words', () => {
  let time = 0, tick = null;
  const real = { performance: globalThis.performance, setInterval: globalThis.setInterval, document: globalThis.document, devicePixelRatio: globalThis.devicePixelRatio, Path2D: globalThis.Path2D };
  const stub = { performance: { now: () => time }, setInterval: (f) => ((tick = f), 1), document: { hidden: false }, devicePixelRatio: 1, Path2D: class { ellipse() {} } };
  for (const [name, value] of Object.entries(stub)) Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  let bars = [], dots = [];
  let path = [];
  const stroke = () => {
    if (context.lineWidth !== 6 || !path.length) return;
    bars.push({ style: context.strokeStyle, from: Math.min(...path), to: Math.max(...path) });
  };
  const calls = { beginPath: () => (path = []), moveTo: (x) => path.push(x), lineTo: (x) => path.push(x), stroke, arc: (x, y, r) => r === 4 && dots.push(context.fillStyle),
    createLinearGradient: () => ({ addColorStop() {} }), createRadialGradient: () => ({ addColorStop() {} }) };
  const context = new Proxy({}, { get: (t, k) => calls[k] ?? t[k] ?? (() => {}), set: (t, k, v) => ((t[k] = v), true) });
  // Two words, at 10 to 11 and 11.5 to 12 seconds, drawn at 100 to 200 and 220 to 300 pixels.
  const words = [[10, 100], [11, 200], [11.5, 220], [12, 300]];
  let count = null;
  const melody = createMelody({ getContext: () => context, clientWidth: 400, clientHeight: 60 }, () => true, () => false,
    () => ({ from: 10 - time / 1000, to: 12 - time / 1000, stops: words.map(([t, x]) => [t - time / 1000, x]), count }));
  const original = [...line(() => 60, 1).map(([t, p]) => [t + 10, p]), [11, null], ...line(() => 64, 0.5).map(([t, p]) => [t + 11.5, p]), [12, null]];
  const look = (now) => {
    time = now * 1000;
    melody.add({ restart: now === 8, now, original: now === 8 ? original : [], singer: [] });
    bars = [], dots = [];
    tick();
    return (style) => bars.filter((bar) => bar.style === style).map(({ from, to }) => [from, to]);
  };
  const about = (found, wanted) => found.length === wanted.length && found.every((bar, i) => bar.every((x, k) => Math.abs(x - wanted[i][k]) < 4));
  try {
    // The same before the line and in it: only what is sung is drawn over in another colour.
    count = 1.5;
    let drawn = look(8);
    assert.ok(about(drawn('#e9f3fd'), [[100, 200], [220, 300]]), JSON.stringify(drawn('#e9f3fd')));
    assert.deepEqual(drawn('#5fdcff'), []);
    assert.equal(dots.filter((style) => style === '#5fdcff').length, 2, 'two of three dots are lit');
    count = null;
    drawn = look(10.5);
    assert.ok(about(drawn('#e9f3fd'), [[100, 200], [220, 300]]), JSON.stringify(drawn('#e9f3fd')));
    assert.ok(about(drawn('#5fdcff'), [[100, 150]]), JSON.stringify(drawn('#5fdcff')));
    assert.equal(dots.length, 0);
  } finally {
    for (const [name, value] of Object.entries(real)) Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  }
});

test('blips are left out, short notes and slides are not', () => {
  const points = (...parts) => parts.flatMap(([from, seconds, pitch]) => Array.from({ length: Math.round(seconds / 0.016) }, (_, i) => [from + i * 0.016, pitch]));
  const pitches = (list) => [...new Set(calm(list).map((p) => p[1]))];
  assert.deepEqual(pitches(points([0, 1, 60], [1, 0.08, 72], [1.08, 1, 62])), [60, 62]);
  assert.deepEqual(pitches(points([0, 1, 60], [1, 0.2, 72], [1.2, 1, 62])), [60, 72, 62]);
  assert.deepEqual(pitches(points([0, 1, 60], [1, 0.08, 63], [1.08, 1, 66])), [60, 63, 66]);
  assert.deepEqual(pitches(points([0, 0.08, 60])), [60]);
});
