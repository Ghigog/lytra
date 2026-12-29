// Draws the original singer's melody as a line that moves past a mark for now,
// and the voice of whoever sings along on top of it.

/** Seconds on each side of now. */
const BEHIND = 2, AHEAD = 2;
/** A singer's pitch is known this much later at most. Until then the last one stands for now. */
const LATE = 0.6;
const FULL = 0.5; // semitones that still count in full, as in crates/score
const NONE = 1.5;
const DARK = '#0b2545', FREE = '#e9f3fd', HARMONY = '#ffb3dc';
/** Semitones off that still count for a second voice, and seconds of one before it shows. */
const NEAR = 0.7, HELD = 0.8;
/** Pictures per second. More would keep the Mac busy, which vocal removal needs. */
const RATE = 30;
/** The fewest semitones from top to bottom. */
const LEAST = 8;
/** More of them, for the voices above and below. */
const ROOM = 6;

const colourOf = (off) => (off <= FULL ? '#7dffb2' : off <= NONE ? '#ffd76a' : '#ff9d5c');

/** Moves `pitch` by octaves to be as near to `to` as possible, as any octave counts. */
export const nearest = (pitch, to) => pitch - 12 * Math.round((pitch - to) / 12);

/** `sings(ahead)` tells whether the song has words `ahead` seconds from now. */
export function createMelody(canvas, sings = () => true) {
  const context = canvas.getContext('2d');
  let original = []; // [seconds, semitones or null, and how far away the voices above and below are]
  let singer = []; // the same, with a colour
  let start = null; // what performance.now() is at 0 seconds
  let timer = null;
  let paused = false;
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

  /** The octave to show the singer in. It stays for as long as the voice goes on. */
  let octave = null;
  let since = null; // when the singer began to hold a second voice, and last did
  function place(t, pitch) {
    // Being a little late is fine.
    let near = null, apart = Infinity, beside = Infinity;
    for (let i = original.length - 1; i >= 0 && original[i][0] > t - 0.3; i--) {
      const [at, to, ...voices] = original[i];
      if (to === null || at > t + 0.05 || !sings(at - (held ?? performance.now() / 1000 - start))) continue;
      const off = Math.abs(nearest(pitch, to) - to);
      if (off < apart) [near, apart] = [to, off];
      for (const by of voices) beside = Math.min(beside, Math.abs(nearest(pitch, to + by) - to - by));
    }
    const to = near ?? scale?.middle ?? pitch;
    if (octave === null || Math.abs(pitch + octave - to) > 8) octave = nearest(pitch, to) - pitch;
    if (apart > FULL && beside <= NEAR) {
      since ??= { from: t };
      since.last = t;
      return [t, pitch + octave, t - since.from >= HELD ? HARMONY : FREE];
    }
    // A slide to the next note does not end it.
    if (since && t - since.last > 0.5) since = null;
    return [t, pitch + octave, near === null || since ? FREE : colourOf(apart)];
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
    if (wanted) {
      const step = 1 - Math.exp(-Math.min(1, time - last) / 4);
      for (const key in wanted) scale[key] += (wanted[key] - scale[key]) * step;
    }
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

    // The mark for now.
    context.fillStyle = 'rgb(11 37 69 / .7)';
    context.fillRect(x(now) - 2, 0, 4, height);
    context.fillStyle = '#fff';
    context.fillRect(x(now) - 1, 0, 2, height);

    const trail = singer.filter(([t]) => t > now - BEHIND - 0.1 && t <= now);
    const latest = trail.at(-1);
    const singing = held === null && latest && latest[1] !== null && now - latest[0] < LATE;
    if (singing) trail.push([now, latest[1], latest[2]]);
    line(trail, thick * 0.5 + 2, DARK);
    // One stroke for each stretch of the same colour.
    for (let from = 0; from < trail.length; ) {
      let to = from + 1;
      while (to < trail.length && trail[to][2] === trail[from][2]) to++;
      if (trail[from][2]) line(trail.slice(Math.max(0, from - 1), to), thick * 0.5, trail[from][2]);
      from = to;
    }
    if (singing) {
      context.beginPath();
      context.arc(x(now), y(latest[1]), thick * 0.95, 0, 7);
      context.fillStyle = latest[2];
      context.strokeStyle = DARK;
      context.lineWidth = 1.5;
      context.fill();
      context.stroke();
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
    add({ restart, cut, now, original: next, harmony = [], singer: sung }) {
      if (restart) original = [], singer = [], octave = since = held = null;
      if (cut != null) {
        // What was on its way is not heard any more. It may be another song now.
        original = original.filter(([t]) => t >= cut);
        singer = [];
        notes = [];
      }
      original.push(...next.map((p, i) => (p[1] !== null && harmony[i] ? [...p, ...harmony[i]] : p)));
      const time = performance.now() / 1000 - start;
      if (next.length) fit(next.filter(([t]) => start === null || sings(t - time)));
      for (const [t, pitch] of sung) {
        if (pitch === null) octave = null; // the second voice may go on after a breath
        singer.push(pitch === null ? [t, null, null] : place(t, pitch));
      }
      if (now == null) return;
      const from = performance.now() / 1000 - now;
      // Events come a little unevenly, so follow them slowly.
      start = start === null || Math.abs(from - start) > 0.5 ? from : start + (from - start) * 0.05;
      if (paused) held ??= now;
      if (held !== null) original = original.filter(([t]) => t <= held || t >= now);
      const old = (held ?? now) - BEHIND - 1;
      while (original.length && original[0][0] < old) original.shift();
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
      original = move(original), singer = move(singer);
      held = null;
    },

    clear() {
      clearInterval(timer);
      original = [], singer = [], notes = [];
      start = octave = since = scale = wanted = timer = held = null;
    },
  };
}
