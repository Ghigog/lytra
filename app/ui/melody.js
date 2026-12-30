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
const SLIP = 1, SLIP_AT_END = 0.35;
/** The singer's octave changes only after being off for this many seconds. */
const OTHER_OCTAVE = 0.7;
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
/** The fewest semitones from top to bottom. */
const LEAST = 8;
/** More of them, for the voices above and below. */
const ROOM = 6;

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
export function tidy(points) {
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
    if (length > (left && right ? SLIP : SLIP_AT_END)) return;
    const leaps = (by) => (left ? Math.abs(first[1] + by - left.points.at(-1)[1] - left.by) : 0)
      + (right ? Math.abs(right.points[0][1] - last[1] - by) : 0);
    for (const by of [-12, 12]) if (leaps(by) + 6 < leaps(part.by)) part.by = by;
  });
  const moved = new Map(parts.flatMap(({ points: all, by }) => (by ? all.map((point) => [point, by]) : [])));
  return points.map((point) => (moved.has(point) ? [point[0], point[1] + moved.get(point), ...point.slice(2)] : point));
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
  let calm = 0; // how much of a break it is, 0 to 1
  let held = null; // where it stands still, in seconds

  // The scale fits the notes of the last minute and changes slowly, so that a
  // line moves up and down only when the singing does.
  let notes = [];
  let scale = null; // what is shown: the middle, and semitones from top to bottom
  let wanted = null;
  let last = 0;

  function fit(points) {
    for (const [, pitch] of points) if (pitch !== null) notes.push(pitch);
    if (notes.length < 10) return;
    notes = notes.slice(-3000);
    const sorted = [...notes].sort((a, b) => a - b);
    const low = sorted[Math.floor(sorted.length * 0.03)], high = sorted[Math.floor(sorted.length * 0.97)];
    wanted = { middle: (low + high) / 2, range: Math.max(LEAST, high - low + 1) + ROOM };
    scale ??= { ...wanted };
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
    const all = tidy(points).map(([t, pitch]) => {
      const { near, apart, beside } = compare(t, pitch, now);
      return { t, pitch, near, apart, beside, by: null };
    });
    // The octave depends on how each stretch of singing begins, and changes only
    // if another one is nearer for long. Otherwise the voice would follow the melody.
    let octave = null;
    for (let from = 0; from < all.length; ) {
      let to = from + 1;
      while (to < all.length && all[to].t - all[to - 1].t <= BRIDGE) to++;
      const target = ({ near, pitch }) => near ?? scale?.middle ?? pitch;
      const middle = (points) => {
        const known = points.filter((p) => p.near !== null);
        const offs = (known.length ? known : points).map((p) => target(p) - p.pitch).sort((a, b) => a - b);
        return offs[offs.length >> 1];
      };
      const decide = (points) => {
        const off = middle(points);
        if (octave === null || Math.abs(off - octave) > 8) octave = 12 * Math.round(off / 12);
      };
      decide(all.slice(from, to).filter((p) => p.t < all[from].t + 1));
      let away = null; // since when another octave is nearer
      for (let i = from; i < to; i++) {
        all[i].by = octave;
        if (all[i].near === null || Math.abs(all[i].pitch + octave - all[i].near) <= 8) {
          if (all[i].near !== null) away = null;
          continue;
        }
        away ??= i;
        if (all[i].t - all[away].t < OTHER_OCTAVE) continue;
        decide(all.slice(away, i + 1));
        for (let j = away; j <= i; j++) all[j].by = octave;
        away = null;
      }
      from = to;
    }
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

  /** The mark for now: a line, or in a break a soft glow with a note in it. */
  function mark(x, height, time) {
    const sharp = 1 - calm;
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
    if (!calm) return;
    // WebKit has no blur for canvases, so this is the line blurred by hand.
    context.save();
    context.translate(x, height / 2);
    context.scale(2 + height * 0.22 * calm, height / 2);
    const glow = context.createRadialGradient(0, 0, 0, 0, 0, 1);
    for (const [at, alpha] of [[0, 0.5], [0.4, 0.28], [1, 0]]) glow.addColorStop(at, `rgb(255 255 255 / ${alpha * calm})`);
    context.fillStyle = glow;
    context.fillRect(-1, -1, 2, 2);
    context.restore();

    context.save();
    const size = height * 0.6 * (0.7 + 0.3 * calm);
    context.translate(x, height / 2 + Math.sin(time * 2.4) * height * 0.04);
    context.rotate(Math.sin(time * 1.2) * 0.1);
    context.scale(size, size);
    context.globalAlpha = calm;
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
    if (wanted && held === null) for (const key in wanted) scale[key] += (wanted[key] - scale[key]) * step(4);
    last = time;

    const thick = Math.max(2.5, Math.min(8, height * 0.085));
    const edge = thick * 0.5 + 1.5; // the lines stay whole
    const x = (t) => ((t - now + BEHIND) / (BEHIND + AHEAD)) * width;
    const y = (p) => {
      const up = scale ? (p - scale.middle) / scale.range : 0;
      return Math.min(height - edge, Math.max(edge, height / 2 - up * (height - 2 * edge)));
    };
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
    for (const which of [2, 3]) {
      const voice = visible.map((p) => [p[0], p[which] === undefined ? null : p[1] + p[which]]);
      line(voice, Math.max(1, thick * 0.35), 'rgb(233 243 253 / .55)');
    }
    line(visible, thick + 2, 'rgb(11 37 69 / .75)');
    line(visible, thick, '#e9f3fd');
    line(visible.filter(([t]) => t <= now), thick, '#5fb8e6');

    // The line is back when the melody comes into view, which is the time to get ready.
    const rest = rests(0) && rests(AHEAD);
    calm = Math.min(1, Math.max(0, calm + (rest ? passed : -passed) / CALM));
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
      context.arc(x(now), y(dot.pitch), thick * 0.95, 0, 7);
      context.fillStyle = newest[2];
      context.strokeStyle = DARK;
      context.lineWidth = 1.5;
      context.fill();
      context.stroke();
      context.globalAlpha = 1;
    }

    // Fade out at both ends.
    const fade = context.createLinearGradient(0, 0, width, 0);
    for (const [at, alpha] of [[0, 0], [0.05, 1], [0.95, 1], [1, 0]]) fade.addColorStop(at, `rgb(0 0 0 / ${alpha})`);
    context.globalCompositeOperation = 'destination-in';
    context.fillStyle = fade;
    context.fillRect(0, 0, width, height);
    context.globalCompositeOperation = 'source-over';
  }

  return {
    /** Whether it is known what is heard now. */
    get running() {
      return start !== null;
    },

    /** Takes a `melody` event: what is heard now, and new points of both lines. */
    add({ restart, cut, now, original: next, harmony = [], singer: heard, soon = [] }) {
      if (restart) found = [], original = [], singer = [], held = dot = null;
      if (cut != null) {
        // What was on its way is not heard any more. It may be another song now.
        found = found.filter(([t]) => t >= cut);
        singer = [];
        notes = [];
      }
      if (next.length || cut != null) {
        found.push(...next.map((p, i) => (p[1] !== null && harmony[i] ? [...p, ...harmony[i]] : p)));
        original = tidy(found);
      }
      const time = performance.now() / 1000 - start;
      if (next.length) fit(original.slice(-next.length).filter(([t]) => start === null || sings(t - time)));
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
      found = [], original = [], singer = [], sung = [], notes = [];
      start = scale = wanted = timer = held = dot = null;
      calm = 0;
    },
  };
}
