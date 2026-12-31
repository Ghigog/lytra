// Draws the original singer's melody as a line that moves past a mark for now,
// and the voice of whoever sings along on top of it.

/** Seconds on each side of now. */
const BEHIND = 2, AHEAD = 2;
/** The singer's pitch is known up to this long before now, in seconds. */
const LATE = 0.2;
/** How fast the dot moves to a new pitch, in seconds. */
const GLIDE = 0.05;
/** The pitch is found an octave off now and then. A part of the line this short,
 * in seconds, that is an octave from what is around it is such a mistake. At the
 * end of a line, where only one side is known, it has to be shorter. */
const SLIP = 1, SLIP_AT_END = 0.35, WIDE = 10;
/** The same for whoever sings along, who may well leap an octave for a moment. */
const OWN_SLIP = 0.5;
/** What leaps away for less than this many seconds is a hiss or a click, not a note. */
const BLIP = 0.12;
/** The view goes along with the singer only when they hold a note for about this long, in seconds. */
const HELD_NOTE = 0.6;
/** Semitones from the melody at which another octave is shown for the next stretch of singing. */
const FAR = 8;
/** Seconds that are remembered, longer than most people sing without a breath. */
const KEPT = 20;
/** Consonants and unsure moments up to this long, in seconds, do not break the line. */
const BRIDGE = 0.4;
/** How long the dot waits for the voice to go on. */
const WAIT = 0.3;
/** Seconds on each side over which the pitch is evened out, and its colour. */
const SMOOTH = 0.07, STEADY = 0.12;
/** Semitones off that are green, and that are yellow. */
const FULL = 0.4, NONE = 1.1;
const DARK = '#0b2545', FREE = '#e9f3fd', HARMONY = '#ffb3dc';
/** Semitones off that still count for a second voice, and seconds of one before it shows. */
const NEAR = 0.7, OTHER = 1.5, HELD = 0.8;
/** Seconds in which the mark for now turns into a note for a break, and back. */
const CALM = 0.35;
/** Pictures per second. More would keep the Mac busy, which vocal removal needs. */
const RATE = 30;
/** Semitones from top to bottom. Always the same, so that a step of a tone always looks the same. */
const RANGE = 13;
/** Semitones that the melody keeps from the edges, and seconds in which the view moves for that. */
const MARGIN = 1, MOVE = 0.3;
/** Width of the note names on the left, and their size, in pixels. */
const NAMES = 19, NAME = 9.5;
/** The share of the last minute from which a note gets a line in the grid, and to which it keeps it. */
const USED = 0.03, STILL_USED = 0.015;
const NOTES = ['C', 'C♯', 'D', 'D♯', 'E', 'F', 'F♯', 'G', 'G♯', 'A', 'A♯', 'B'];

const colourOf = (off) => (off <= FULL ? '#7dffb2' : off <= NONE ? '#ffd76a' : '#ff9d5c');

/** Moves `pitch` by octaves to be as near to `to` as possible, as any octave counts. */
export const nearest = (pitch, to) => pitch - 12 * Math.round((pitch - to) / 12);

/** Where in `points` the first one after `t` is. */
function firstAfter(points, t) {
  let low = 0, high = points.length;
  while (low < high) {
    const middle = (low + high) >> 1;
    if (points[middle][0] > t) high = middle;
    else low = middle + 1;
  }
  return low;
}

/** The points without mistaken octaves. */
export function tidy(points, longest = SLIP) {
  // Parts without a leap or a breath in them.
  const parts = [];
  let before = null;
  for (const point of points) {
    if (point[1] === null) continue;
    const near = before && point[0] - before[0] <= BRIDGE;
    if (near && Math.abs(point[1] - before[1]) < 5) parts.at(-1).points.push(point);
    else parts.push({ points: [point], joined: Boolean(near), by: 0 });
    before = point;
  }
  parts.forEach((part, i) => {
    const [first, last] = [part.points[0], part.points.at(-1)];
    const left = part.joined ? parts[i - 1] : null, right = parts[i + 1]?.joined ? parts[i + 1] : null;
    const length = last[0] - first[0];
    if (length > (left && right ? longest : SLIP_AT_END)) return;
    const leaps = (by) => (left ? Math.abs(first[1] + by - left.points.at(-1)[1] - left.by) : 0)
      + (right ? Math.abs(right.points[0][1] - last[1] - by) : 0);
    // Leaps of less than about an octave are sung, not mistaken.
    const wide = (!left || Math.abs(first[1] - left.points.at(-1)[1] - left.by) >= WIDE)
      && (!right || Math.abs(right.points[0][1] - last[1]) >= WIDE);
    if (wide) for (const by of [-12, 12]) if (leaps(by) + 6 < leaps(part.by)) part.by = by;
  });
  const moved = new Map(parts.flatMap(({ points: all, by }) => (by ? all.map((point) => [point, by]) : [])));
  return points.map((point) => (moved.has(point) ? [point[0], point[1] + moved.get(point), ...point.slice(2)] : point));
}

/** The points without moments that leap away and end at once. */
export function calm(points) {
  const kept = [];
  for (let from = 0; from < points.length; ) {
    let to = from + 1;
    while (to < points.length && points[to][0] - points[to - 1][0] <= 0.05 && Math.abs(points[to][1] - points[to - 1][1]) < 4) to++;
    const next = points[to], before = kept.at(-1);
    const away = (other, own) => other && Math.abs(other[0] - own[0]) <= BRIDGE && Math.abs(other[1] - own[1]) >= 4;
    const short = points[to - 1][0] - points[from][0] < BLIP;
    if (!short || !(away(before, points[from]) || away(next, points[to - 1]))) kept.push(...points.slice(from, to));
    from = to;
  }
  return kept;
}

/** `sings(ahead)` tells whether the song has words `ahead` seconds from now, and `rests(ahead)` whether it has a long break. */
export function createMelody(canvas, sings = () => true, rests = () => false) {
  const context = canvas.getContext('2d');
  let found = []; // the original: [seconds, semitones or null, and how far away the voices above and below are]
  let original = []; // the same without mistaken octaves
  let singer = []; // whoever sings along, only where they do
  let dot = null; // where it is, in semitones
  let sung = []; // the singer's line, evened out, without the moments of silence
  let start = null; // what performance.now() is at 0 seconds
  let timer = null;
  let paused = false;
  let resting = 0; // how much of a break it is, 0 to 1
  let held = null; // where it stands still, in seconds

  let notes = []; // the melody's in the last minute
  let used = new Set(); // those with a line in the grid
  let middle = null; // the semitone that is halfway up, and where it moves to
  let wanted = null;
  let last = 0;
  let stretches = []; // of singing, with the octaves that they are shown in: { from, to, octave }
  const bright = new Map(); // how bright each note's name is, 0 to 1

  function learn(points) {
    for (const [, pitch] of points) if (pitch !== null) notes.push(Math.round(pitch));
    notes = notes.slice(-3000);
    const count = new Map();
    for (const note of notes) count.set(note, (count.get(note) ?? 0) + 1);
    used = new Set([...count].filter(([note, n]) => n >= notes.length * (used.has(note) ? STILL_USED : USED)).map(([note]) => note));
  }

  /** Moves the view only when what is sung now or next would leave it. */
  function follow(now, step) {
    const near = original.filter(([t, p]) => p !== null && t > now - 0.3 && t < now + AHEAD && sings(t - now)).map((p) => p[1]);
    if (near.length) {
      const low = Math.min(...near), high = Math.max(...near), room = RANGE / 2 - MARGIN;
      wanted ??= (low + high) / 2;
      if (high - low > 2 * room) wanted = near[0] + Math.max(-room, Math.min(room, (low + high) / 2 - near[0]));
      else {
        const [least, most] = [high - room, low + room];
        wanted = Math.max(least, Math.min(most, wanted));
        // And the singer too, if there is room for both.
        const held = sung.filter(([t]) => t > now - HELD_NOTE).map((p) => p[1]).sort((a, b) => a - b);
        const own = held[held.length >> 1];
        if (dot && held.length * 0.016 > HELD_NOTE / 2 && held.at(-1) - held[0] < 5) wanted = Math.max(least, Math.min(most, Math.max(own - room, Math.min(own + room, wanted))));
      }
    }
    if (wanted !== null) middle = middle === null ? wanted : middle + (wanted - middle) * step(MOVE);
  }

  /** Evens out the singer's points: singing glides, but what is measured trembles. */
  function even(soon) {
    const points = place([...singer, ...soon]);
    let from = 0;
    sung = points.map(([t], i) => {
      while (points[from][0] < t - STEADY) from++;
      let sum = 0, total = 0;
      const count = new Map();
      for (let j = from; j < points.length && points[j][0] <= t + STEADY; j++) {
        const [at, pitch, colour] = points[j];
        const weight = 1 - Math.abs(at - t) / SMOOTH;
        if (weight > 0) sum += weight * pitch, total += weight;
        count.set(colour, (count.get(colour) ?? 0) + 1);
      }
      const colour = [...count].reduce((a, b) => (b[1] > a[1] ? b : a))[0];
      return [t, sum / total, colour, i > 0 && t - points[i - 1][0] <= BRIDGE];
    });
  }

  /** The nearest note of the melody around `t`, and how far `pitch` is from that and from a second voice. */
  function compare(t, pitch, now) {
    let near = null, apart = Infinity, beside = Infinity;
    // Being a little late is fine.
    for (let i = firstAfter(original, t - 0.3); i < original.length && original[i][0] <= t + 0.05; i++) {
      const [at, to, ...voices] = original[i];
      if (to === null || !sings(at - now)) continue;
      const off = Math.abs(nearest(pitch, to) - to);
      if (off < apart) [near, apart] = [to, off];
      for (const by of voices) beside = Math.min(beside, Math.abs(nearest(pitch, to + by) - to - by));
    }
    return { near, apart, beside };
  }

  /** Puts the singer's points near the melody, as any octave counts, and gives them colours. */
  function place(points) {
    const now = held ?? performance.now() / 1000 - start;
    const all = tidy(calm(points), OWN_SLIP).map(([t, pitch]) => {
      const { near, apart, beside } = compare(t, pitch, now);
      return { t, pitch, near, apart, beside, by: null };
    });
    // A stretch of singing is shown in one octave from end to end, so that every step
    // in it is as large as it was sung. It is the last one's, unless the melody is far from that.
    const seen = [];
    for (let from = 0; from < all.length; ) {
      let to = from + 1;
      while (to < all.length && all[to].t - all[to - 1].t <= BRIDGE) to++;
      const part = all.slice(from, to), [begin, end] = [part[0].t, part.at(-1).t];
      const same = stretches.find((s) => s.from <= end && s.to >= begin - 0.05);
      let octave = (same ?? seen.at(-1) ?? stretches.findLast((s) => s.to < begin))?.octave ?? null;
      const known = part.filter((p) => p.near !== null);
      const offs = (known.length ? known.map((p) => p.near - p.pitch) : part.map((p) => (middle ?? p.pitch) - p.pitch)).sort((a, b) => a - b);
      const off = offs[offs.length >> 1];
      if (octave === null || (known.length && Math.abs(off - octave) > FAR)) octave = 12 * Math.round(off / 12);
      for (const p of part) p.by = octave;
      seen.push({ from: begin, to: end, octave });
      from = to;
    }
    if (seen.length) stretches = [...stretches.filter((s) => s.to < seen[0].from - 0.05).slice(-1), ...seen];
    let second = null; // when the singer began to hold a second voice, and last did
    return all.map(({ t, pitch, by, near, apart, beside }) => {
      if (apart > OTHER && beside <= NEAR) {
        second ??= { from: t };
        second.last = t;
        return [t, pitch + by, t - second.from >= HELD ? HARMONY : FREE];
      }
      // A slide to the next note does not end it.
      if (second && t - second.last > 0.5) second = null;
      return [t, pitch + by, near === null || second ? FREE : colourOf(apart)];
    });
  }

  /** A line for each note that the song uses, brighter for those that come next. */
  function grid(width, height, free, coming, step) {
    const next = new Set(coming.map((p) => Math.round(p[1])));
    // The names of the next notes come first. The others get one where there is room.
    const named = [];
    const others = [...used].sort((a, b) => a - b);
    for (const note of [...next, ...others.filter((n) => bright.has(n)), ...others]) {
      const at = free(note);
      if (at < NAME / 2 || at > height - NAME / 2) continue;
      if (named.every((other) => Math.abs(free(other) - at) >= NAME)) named.push(note);
    }
    for (const note of new Set([...bright.keys(), ...named])) {
      const goal = !named.includes(note) ? 0 : next.has(note) ? 1 : 0.45;
      const now = bright.get(note) ?? 0;
      const to = now + (goal - now) * (held === null ? step(0.12) : 1);
      if (goal || to > 0.02) bright.set(note, to);
      else bright.delete(note);
    }
    for (const note of new Set([...used, ...next])) {
      const at = Math.round(free(note)) + 0.5;
      if (at < 1 || at > height - 1) continue;
      // Dark next to light, to show on any background.
      const alpha = next.has(note) ? 0.45 : 0.18;
      context.fillStyle = `rgb(11 37 69 / ${alpha * 0.6})`;
      context.fillRect(NAMES, at + 0.5, width - NAMES, 1);
      context.fillStyle = `rgb(255 255 255 / ${alpha})`;
      context.fillRect(NAMES, at - 0.5, width - NAMES, 1);
    }
  }

  function names(height, free) {
    context.font = `700 ${NAME}px ${getComputedStyle(canvas).fontFamily}`;
    context.textAlign = 'right';
    context.textBaseline = 'middle';
    context.lineWidth = 2.5;
    context.strokeStyle = DARK;
    context.fillStyle = '#fff';
    for (const [note, alpha] of bright) {
      const at = free(note);
      if (at < NAME / 2 - 1 || at > height - NAME / 2 + 1) continue;
      context.globalAlpha = alpha;
      const name = NOTES[((note % 12) + 12) % 12];
      context.strokeText(name, NAMES - 4, at + 0.5);
      context.fillText(name, NAMES - 4, at + 0.5);
    }
    context.globalAlpha = 1;
  }

  /** The mark for now: a line, or in a break a soft glow with a note in it. */
  function mark(x, height, time) {
    const sharp = 1 - resting;
    context.globalAlpha = sharp;
    for (const [style, wide] of [['rgb(11 37 69 / .7)', 4], ['#fff', 2]]) {
      context.lineWidth = wide;
      context.strokeStyle = style;
      context.beginPath();
      context.moveTo(x, 3);
      context.lineTo(x, height - 3);
      context.stroke();
    }
    context.globalAlpha = 1;
    if (!resting) return;
    // WebKit has no blur for canvases, so this is the line blurred by hand.
    context.save();
    context.translate(x, height / 2);
    context.scale(2 + height * 0.22 * resting, height / 2);
    const glow = context.createRadialGradient(0, 0, 0, 0, 0, 1);
    for (const [at, alpha] of [[0, 0.5], [0.4, 0.28], [1, 0]]) glow.addColorStop(at, `rgb(255 255 255 / ${alpha * resting})`);
    context.fillStyle = glow;
    context.fillRect(-1, -1, 2, 2);
    context.restore();

    context.save();
    const size = height * 0.6 * (0.7 + 0.3 * resting);
    context.translate(x, height / 2 + Math.sin(time * 2.4) * height * 0.04);
    context.rotate(Math.sin(time * 1.2) * 0.1);
    context.scale(size, size);
    context.globalAlpha = resting;
    const note = new Path2D();
    note.ellipse(-0.12, 0.33, 0.19, 0.14, -0.35, 0, 7);
    const stem = new Path2D('M.03 .3 V-.46 C.08 -.24 .34 -.2 .25 .1');
    for (const [style, wide] of [[DARK, 3 / size], ['#fff', 0]]) {
      context.strokeStyle = context.fillStyle = style;
      context.lineWidth = 0.09 + wide;
      context.stroke(stem);
      context.lineWidth = wide;
      if (wide) context.stroke(note);
      context.fill(note);
    }
    context.restore();
  }

  function draw() {
    const width = canvas.clientWidth, height = canvas.clientHeight;
    if (!width || !height || document.hidden) return;
    const dots = devicePixelRatio;
    if (canvas.width !== Math.round(width * dots) || canvas.height !== Math.round(height * dots)) {
      canvas.width = Math.round(width * dots);
      canvas.height = Math.round(height * dots);
    }
    context.setTransform(dots, 0, 0, dots, 0, 0);
    context.clearRect(0, 0, width, height);
    context.lineCap = context.lineJoin = 'round';

    const time = performance.now() / 1000;
    const now = held ?? time - start;
    const passed = Math.min(1, time - last);
    const step = (seconds) => 1 - Math.exp(-passed / seconds);
    if (held === null || middle === null) follow(now, step);
    last = time;

    const thick = Math.max(2.5, Math.min(5.5, height * 0.085));
    const edge = thick * 0.5 + 1.5; // the lines stay whole
    const x = (t) => NAMES + ((t - now + BEHIND) / (BEHIND + AHEAD)) * (width - NAMES);
    const row = (height - 2 * edge) / RANGE;
    const free = (p) => height / 2 - (p - (middle ?? p)) * row;
    const y = (p) => Math.min(height - edge, Math.max(edge, free(p)));
    const line = (points, thickness, style) => {
      context.lineWidth = thickness;
      context.strokeStyle = style;
      context.beginPath();
      let before = null;
      for (const [t, p] of points) {
        if (p !== null) context[before === null ? 'moveTo' : 'lineTo'](x(t), y(p));
        before = p;
      }
      context.stroke();
    };

    const visible = original.filter(([t]) => t > now - BEHIND - 0.1 && t < now + AHEAD + 0.1)
      .map((p) => (p[1] === null || sings(p[0] - now) ? p : [p[0], null]));
    grid(width, height, free, visible.filter(([t, p]) => p !== null && t > now - 0.1), step);
    for (const which of [2, 3]) {
      const voice = visible.map((p) => [p[0], p[which] === undefined ? null : p[1] + p[which]]);
      line(voice, Math.max(1, thick * 0.35), 'rgb(233 243 253 / .4)');
    }
    line(visible, thick + 2, 'rgb(11 37 69 / .75)');
    line(visible, thick, '#e9f3fd');
    line(visible.filter(([t]) => t <= now), thick, '#5fb8e6');

    // The line is back when the melody comes into view, which is the time to get ready.
    const rest = rests(0) && rests(AHEAD);
    resting = Math.min(1, Math.max(0, resting + (rest ? passed : -passed) / CALM));
    mark(x(now), height, time);

    // In a break there is nothing to compare a voice with.
    const trail = sung.filter(([t]) => t > now - BEHIND - 0.1 && t <= now && !rests(t - now));
    const newest = trail.at(-1);
    const left = newest && held === null ? 1 - (now - newest[0] - LATE) / WAIT : 0;
    if (left > 0) {
      dot ??= { pitch: newest[1] };
      dot.pitch += (newest[1] - dot.pitch) * step(GLIDE);
      if (now - newest[0] < LATE) trail.push([now, dot.pitch, newest[2], true]);
    } else dot = null;
    // One stroke for each stretch of the same colour, after a dark one for all.
    const strokes = [];
    for (const point of trail) {
      const stroke = strokes.at(-1);
      if (stroke && point[3] && stroke.style === point[2]) stroke.points.push(point);
      else strokes.push({ style: point[2], points: point[3] && stroke ? [stroke.points.at(-1), point] : [point] });
    }
    for (const { points } of strokes) line(points, thick * 0.5 + 2, DARK);
    for (const { points, style } of strokes) line(points, thick * 0.5, style);
    if (dot) {
      context.globalAlpha = Math.min(1, 1.5 * left);
      context.beginPath();
      const beyond = free(dot.pitch) < 0 ? -1 : free(dot.pitch) > height ? 1 : 0;
      if (beyond) {
        // Higher or lower than there is room for.
        const tip = beyond < 0 ? 1.5 : height - 1.5, size = thick * 1.1;
        context.moveTo(x(now), tip);
        for (const side of [-1, 1]) context.lineTo(x(now) + side * size, tip - beyond * size * 1.5);
        context.closePath();
      } else context.arc(x(now), y(dot.pitch), thick * 0.95, 0, 7);
      context.fillStyle = newest[2];
      context.strokeStyle = DARK;
      context.lineWidth = 1.5;
      context.fill();
      context.stroke();
      context.globalAlpha = 1;
    }

    // Fade out at both ends, next to the names.
    const fade = context.createLinearGradient(NAMES, 0, width, 0);
    for (const [at, alpha] of [[0, 0], [0.05, 1], [0.95, 1], [1, 0]]) fade.addColorStop(at, `rgb(0 0 0 / ${alpha})`);
    context.globalCompositeOperation = 'destination-in';
    context.fillStyle = fade;
    context.fillRect(NAMES, 0, width - NAMES, height);
    context.globalCompositeOperation = 'source-over';
    names(height, free);
  }

  return {
    /** Whether it is known what is heard now. */
    get running() {
      return start !== null;
    },

    /** Takes a `melody` event: what is heard now, and new points of both lines. */
    add({ restart, cut, now, original: next, harmony = [], singer: heard, soon = [] }) {
      if (restart) found = [], original = [], singer = [], stretches = [], held = dot = null;
      if (cut != null) {
        // What was on its way is not heard any more. It may be another song now.
        found = found.filter(([t]) => t >= cut);
        singer = [], stretches = [];
        notes = [], used = new Set();
        wanted = null;
      }
      if (next.length || cut != null) {
        found.push(...next.map((p, i) => (p[1] !== null && harmony[i] ? [...p, ...harmony[i]] : p)));
        original = tidy(found);
      }
      const time = performance.now() / 1000 - start;
      if (next.length) learn(original.slice(-next.length).filter(([t]) => start === null || sings(t - time)));
      const there = (points) => points.filter(([, pitch]) => pitch !== null);
      singer.push(...there(heard));
      even(there(soon));
      if (now == null) return;
      const from = performance.now() / 1000 - now;
      // Events come a little unevenly, so follow them slowly.
      start = start === null || Math.abs(from - start) > 0.5 ? from : start + (from - start) * 0.05;
      if (paused) held ??= now;
      if (held !== null) found = found.filter(([t]) => t <= held || t >= now), original = tidy(found);
      const old = (held ?? now) - KEPT;
      for (const points of [found, original]) while (points.length && points[0][0] < old) points.shift();
      while (singer.length && singer[0][0] < old) singer.shift();
      timer ??= setInterval(draw, 1000 / RATE);
    },

    /** Stands still while the song does, and then goes on from there. */
    hold(on) {
      if (on === paused) return;
      paused = on;
      if (start === null) return;
      const now = performance.now() / 1000 - start;
      if (on) return void (held ??= now);
      if (held === null) return;
      const move = (points) => points
        .filter(([t]) => t <= held || t > now)
        .map(([t, ...rest]) => [t <= held ? t + now - held : t, ...rest]);
      found = move(found), original = tidy(found), singer = move(singer);
      even([]);
      held = null;
    },

    clear() {
      clearInterval(timer);
      found = [], original = [], singer = [], sung = [], notes = [], stretches = [];
      used = new Set();
      bright.clear();
      start = middle = wanted = timer = held = dot = null;
      resting = 0;
    },
  };
}
