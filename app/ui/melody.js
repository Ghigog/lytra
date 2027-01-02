// Draws the original singer's melody as a bar for each note, in the shape that the
// voice gives it, and the voice of whoever sings along on top of it. With timed lyrics it shows one line of them
// at a time, standing still, while a mark for now goes across. Otherwise the
// notes move past the mark.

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
/** The song is white and turns blue as it is sung. The singer is green, and orange when off the note. */
const DARK = '#0b2545', FREE = '#e9f3fd', SUNG = '#5fdcff', GOOD = '#7dffb2', OFF = '#ffb05c';
/** A second voice is right too. */
const HARMONY = GOOD;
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
/** Semitones that a held note may waver, and the shortest that gets a bar, in seconds. */
const WAVER = 0.7, SHORTEST = 0.09;
/** Pixels that a line of lyrics without word times keeps from the sides, like its text. */
const INSET = 12;
/** Seconds before a line that the dots count, one for each. */
const COUNT = 3;
/** Fewer points of singing than this say nothing about a line. */
const ENOUGH = 12;

const colourOf = (off) => (off <= NONE ? GOOD : OFF);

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

/** The notes in `points`, as `{ from, to, pitch }`: a voice glides and trembles, a note is where it stays. */
export function notesOf(points) {
  const notes = [];
  let note = null, away = [], before = null;
  const end = () => {
    if (note && note.to - note.from >= SHORTEST) {
      const sorted = note.pitches.sort((a, b) => a - b);
      notes.push({ from: note.from, to: note.to, pitch: sorted[sorted.length >> 1] });
    }
    note = null;
    away = [];
  };
  const begin = ([t, pitch]) => (note = { from: t, to: t, pitches: [pitch], sum: pitch });
  for (const point of points) {
    const [t, pitch] = point;
    if (pitch === null || (before !== null && t - before > BRIDGE)) end();
    before = pitch === null ? null : t;
    if (pitch === null) continue;
    if (!note) begin(point);
    else if (Math.abs(pitch - note.sum / note.pitches.length) <= WAVER) {
      note.to = t;
      note.pitches.push(pitch);
      note.sum += pitch;
      away = [];
    } else if (away.push(point) >= 2) {
      // It has left the note: the next one begins where it did.
      const left = away;
      end();
      begin(left[0]);
      for (const [at, other] of left.slice(1)) {
        if (Math.abs(other - note.sum / note.pitches.length) > WAVER) begin([at, other]);
        else note.to = at, note.pitches.push(other), (note.sum += other);
      }
    }
  }
  end();
  return notes;
}

/**
 * Within a note, less than this many semitones is how the measuring trembles and is drawn flat, and the pitch is
 * evened out over this many seconds on each side. A bend, a vibrato or a run is wider and slower than both.
 */
const STILL = 0.12, EVEN = 0.045;

/**
 * What the voice does in each of `notes` and between them: `{ notes, slides }`, each a list of
 * lines of `[seconds, semitones]`. A held note comes out flat, and a bend, a vibrato or
 * a run keeps its shape. Slides are the ways from one note to the next.
 */
export function shapeOf(points, notes) {
  const lines = notes.map(() => []), slides = [];
  let k = 0, slide = null, last = null;
  for (const [t, pitch] of points) {
    if (pitch === null || (last && t - last[0] > 0.06)) slide = last = null;
    if (pitch === null) continue;
    while (k < notes.length && t > notes[k].to) k++;
    const note = notes[k];
    let point = [t, pitch];
    if (note && t >= note.from) {
      const off = pitch - note.pitch;
      point = [t, note.pitch + Math.sign(off) * Math.max(0, Math.abs(off) - STILL)];
      lines[k].push(point);
      if (slide) slide.push(point);
      slide = null;
    } else {
      if (!slide) slides.push((slide = last ? [last] : []));
      slide.push(point);
    }
    last = point;
  }
  const even = (line) => line.map(([t]) => {
    const near = line.filter(([other]) => Math.abs(other - t) <= EVEN);
    return [t, near.reduce((sum, point) => sum + point[1], 0) / near.length];
  });
  return { notes: lines.map(even), slides: slides.filter((line) => line.length > 1) };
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

/**
 * `sings(ahead)` tells whether the song has words `ahead` seconds from now, and `rests(ahead)` whether it has a long break.
 * `page()` gives the line of lyrics to show, or null to let the notes move past: `{ from, to }` in seconds from now,
 * `stops` as `[seconds from now, pixels]` where its words are, if that is known, and `count`, the seconds until it
 * begins, if it comes after a break.
 */
export function createMelody(canvas, sings = () => true, rests = () => false, page = () => null) {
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

  let middle = null; // the semitone that is halfway up, and where it moves to
  let wanted = null;
  let last = 0;
  let stretches = []; // of singing, with the octaves that they are shown in: { from, to, octave }

  /** Moves the view only when what is sung now or next would leave it. */
  function follow(now, step, shown) {
    // A line of lyrics stands still, so it is placed by all of it that is known.
    const [from, to] = shown ? [now + shown.from - 0.3, now + shown.to] : [now - 0.3, now + AHEAD];
    const near = original.filter(([t, p]) => p !== null && t > from && t < to && sings(t - now)).map((p) => p[1]);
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

  /** The mark for now: a line, or in a break a soft glow with a note in it. */
  function mark(x, height, time, reach = height) {
    const sharp = 1 - resting;
    context.globalAlpha = sharp;
    for (const [style, wide] of [['rgb(11 37 69 / .7)', 4], ['#fff', 2]]) {
      context.lineWidth = wide;
      context.strokeStyle = style;
      context.beginPath();
      context.moveTo(x, 3);
      context.lineTo(x, reach - 3);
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
    const shown = page();
    if (held === null || middle === null) follow(now, step, shown);
    last = time;

    const thick = Math.max(3, Math.min(7, height * 0.1));
    const edge = thick * 0.5 + 1.5; // the bars stay whole
    const stops = shown && (shown.stops ?? [[shown.from, INSET], [shown.to, width - INSET]]);
    const x = (t) => {
      if (!stops) return ((t - now + BEHIND) / (BEHIND + AHEAD)) * width;
      const ahead = t - now;
      if (ahead <= stops[0][0]) return stops[0][1];
      for (let i = 1; i < stops.length; i++) {
        const [a, left] = stops[i - 1], [b, right] = stops[i];
        if (ahead <= b) return b > a ? left + ((ahead - a) / (b - a)) * (right - left) : right;
      }
      return stops.at(-1)[1];
    };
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
    const [first, end] = shown ? [now + shown.from - 0.05, now + shown.to + 0.05] : [now - BEHIND - 0.1, now + AHEAD + 0.1];
    const visible = original.filter(([t]) => t > first && t < end)
      .map((p) => (p[1] === null || sings(p[0] - now) ? p : [p[0], null]));
    // Each note as the voice sings it, thick, and the ways between them thin. Too narrow to see is left out.
    const wide = (points) => points.length > 1 && Math.abs(x(points.at(-1)[0]) - x(points[0][0])) >= 2;
    const shape = shapeOf(visible, notesOf(visible));
    const past = (points) => points.filter(([t]) => t <= now);
    for (const [lines, width] of [[shape.slides.filter(wide), thick * 0.35], [shape.notes.filter(wide), thick]]) {
      for (const points of lines) line(points, width + 3, 'rgb(11 37 69 / .8)');
      for (const points of lines) line(points, width, FREE);
      for (const points of lines) if (past(points).length > 1) line(past(points), width, SUNG);
    }

    // The line is back when the melody comes into view, which is the time to get ready.
    const rest = rests(0) && rests(AHEAD);
    resting = Math.min(1, Math.max(0, resting + (rest ? passed : -passed) / CALM));
    mark(x(now), height, time);
    if (shown?.count != null) {
      // One more dot for each second that the line is nearer.
      const lit = COUNT - Math.floor(Math.min(COUNT, shown.count));
      for (let i = 0; i < COUNT; i++) {
        context.fillStyle = i < lit ? SUNG : 'rgb(255 255 255 / .25)';
        context.strokeStyle = DARK;
        context.lineWidth = 1.5;
        context.beginPath();
        context.arc(stops[0][1] + 5 + i * 14, 6, 4, 0, 7);
        context.fill();
        context.stroke();
      }
    }

    // In a break there is nothing to compare a voice with.
    const trail = sung.filter(([t]) => t > (shown ? first - 0.25 : first) && t <= now && !rests(t - now));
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

    if (shown) return;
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
      if (restart) found = [], original = [], singer = [], stretches = [], held = dot = null;
      if (cut != null) {
        // What was on its way is not heard any more. It may be another song now.
        found = found.filter(([t]) => t >= cut);
        singer = [], stretches = [];
        wanted = null;
      }
      if (next.length || cut != null) {
        found.push(...next.map((p, i) => (p[1] !== null && harmony[i] ? [...p, ...harmony[i]] : p)));
        original = tidy(found);
      }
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

    /**
     * The song's notes between `from` and `to`, as `{ from, to }`, all in seconds from now,
     * and from when to when the song is known.
     */
    notes(from, to) {
      if (start === null || !original.length) return { notes: [], knownFrom: Infinity, knownTo: -Infinity };
      const now = held ?? performance.now() / 1000 - start;
      const points = original.filter(([t]) => t >= now + from && t <= now + to);
      return {
        notes: notesOf(points).map((note) => ({ from: note.from - now, to: note.to - now })),
        knownFrom: original[0][0] - now,
        knownTo: original.at(-1)[0] - now,
      };
    },

    /** How much of the singing between `from` and `to`, in seconds from now, was on the note: 0 to 1, or null if there was too little. */
    sang(from, to) {
      if (start === null) return null;
      const now = held ?? performance.now() / 1000 - start;
      const own = sung.filter(([t, , colour]) => t >= now + from && t <= now + to && colour !== FREE);
      return own.length < ENOUGH ? null : own.filter((point) => point[2] === GOOD).length / own.length;
    },

    clear() {
      clearInterval(timer);
      found = [], original = [], singer = [], sung = [], stretches = [];
      start = middle = wanted = timer = held = dot = null;
      resting = 0;
    },
  };
}
