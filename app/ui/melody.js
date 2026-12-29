// Draws the original singer's melody as a line that moves past a mark for now,
// and the voice of whoever sings along on top of it.

/** Seconds on each side of now. */
const BEHIND = 2, AHEAD = 2;
/** A singer's pitch is known this much later at most. Until then the last one stands for now. */
const LATE = 0.6;
const FULL = 0.5; // semitones that still count in full, as in crates/score
const NONE = 1.5;
const DARK = '#0b2545';

const colourOf = (off) => (Math.abs(off) <= FULL ? '#7dffb2' : Math.abs(off) <= NONE ? '#ffd76a' : '#ff8fa8');

/** Moves `pitch` by octaves to be as near to `to` as possible, as any octave counts. */
export const nearest = (pitch, to) => pitch - 12 * Math.round((pitch - to) / 12);

export function createMelody(canvas) {
  const context = canvas.getContext('2d');
  let original = []; // [seconds, semitones or null]
  let singer = []; // the same, with a colour
  let start = null; // what performance.now() is at 0 seconds
  let middle = null; // the pitch halfway up
  let frame = null;

  /** What the original sang at `t`, or just before or after it. */
  function originalAt(t) {
    let found = null, apart = 0.15;
    for (const [at, pitch] of original) {
      if (pitch !== null && Math.abs(at - t) < apart) [found, apart] = [pitch, Math.abs(at - t)];
    }
    return found;
  }

  function draw() {
    frame = requestAnimationFrame(draw);
    const width = canvas.clientWidth, height = canvas.clientHeight;
    if (!width || !height) return;
    const scale = devicePixelRatio;
    if (canvas.width !== Math.round(width * scale) || canvas.height !== Math.round(height * scale)) {
      canvas.width = Math.round(width * scale);
      canvas.height = Math.round(height * scale);
    }
    context.setTransform(scale, 0, 0, scale, 0, 0);
    context.clearRect(0, 0, width, height);
    context.lineCap = context.lineJoin = 'round';

    const now = performance.now() / 1000 - start;
    const visible = original.filter(([t]) => t > now - BEHIND - 0.1 && t < now + AHEAD + 0.1);
    const pitches = visible.filter(([, p]) => p !== null).map(([, p]) => p);
    let range = 7; // semitones from top to bottom
    if (pitches.length) {
      const low = Math.min(...pitches), high = Math.max(...pitches);
      middle = middle === null ? (low + high) / 2 : middle + ((low + high) / 2 - middle) * 0.06;
      range = Math.max(range, high - low);
    }
    const thick = Math.max(3, Math.min(9, height * 0.17));
    const edge = thick * 0.5 + 1.5; // the lines stay whole
    const x = (t) => ((t - now + BEHIND) / (BEHIND + AHEAD)) * width;
    const y = (p) => Math.min(height - edge, Math.max(edge, height / 2 - ((p - (middle ?? p)) / range) * (height - 2 * edge)));

    const line = (points, thickness, style) => {
      context.lineWidth = thickness;
      context.strokeStyle = style;
      context.beginPath();
      let last = null;
      for (const [t, p] of points) {
        if (p !== null) context[last === null ? 'moveTo' : 'lineTo'](x(t), y(p));
        last = p;
      }
      context.stroke();
    };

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
    const singing = latest && latest[1] !== null && now - latest[0] < LATE;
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
      context.fillStyle = context.shadowColor = latest[2];
      context.strokeStyle = DARK;
      context.lineWidth = 1.5;
      context.shadowBlur = 6;
      context.fill();
      context.shadowBlur = 0;
      context.stroke();
    }
  }

  return {
    /** Whether it is known what is heard now. */
    get running() {
      return start !== null;
    },

    /** Takes a `melody` event: what is heard now, and new points of both lines. */
    add({ restart, now, original: next, singer: sung }) {
      if (restart) original = [], singer = [], middle = null;
      original.push(...next);
      for (const [t, pitch] of sung) {
        if (pitch === null) {
          singer.push([t, null, null]);
          continue;
        }
        const to = originalAt(t);
        const near = nearest(pitch, to ?? middle ?? pitch);
        singer.push([t, near, colourOf(to === null ? Infinity : near - to)]);
      }
      if (now === null) return;
      const from = performance.now() / 1000 - now;
      // Events come a little unevenly, so follow them slowly.
      start = start === null || Math.abs(from - start) > 0.5 ? from : start + (from - start) * 0.05;
      const old = now - BEHIND - 1;
      while (original.length && original[0][0] < old) original.shift();
      while (singer.length && singer[0][0] < old) singer.shift();
      frame ??= requestAnimationFrame(draw);
    },

    clear() {
      cancelAnimationFrame(frame);
      original = [], singer = [];
      start = middle = frame = null;
    },
  };
}
