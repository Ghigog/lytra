// Draws the original singer's melody as a line that moves past a mark for now,
// and the voice of whoever sings along on top of it.

/** Seconds on each side of now. */
const BEHIND = 3, AHEAD = 3;
const FULL = 0.5; // semitones that still count in full, as in crates/score
const NONE = 1.5;

const colour = (off) => (Math.abs(off) <= FULL ? '#7dffb2' : Math.abs(off) <= NONE ? '#ffd76a' : '#ff8fa8');

/** Moves `pitch` by octaves to be as near to `to` as possible, as any octave counts. */
export const nearest = (pitch, to) => pitch - 12 * Math.round((pitch - to) / 12);

/**
 * `original` and `singer` are lists of `[seconds, semitones or null]`, in order.
 * `original` also covers what comes next. Call `draw(now)` for every picture.
 */
export function createMelody(canvas) {
  const context = canvas.getContext('2d');
  let middle = null;

  return function draw(now, original, singer) {
    const scale = devicePixelRatio;
    const width = canvas.clientWidth, height = canvas.clientHeight;
    if (canvas.width !== Math.round(width * scale) || canvas.height !== Math.round(height * scale)) {
      canvas.width = Math.round(width * scale);
      canvas.height = Math.round(height * scale);
    }
    context.setTransform(scale, 0, 0, scale, 0, 0);
    context.clearRect(0, 0, width, height);

    const near = original.filter(([t, p]) => p !== null && t > now - BEHIND && t < now + AHEAD);
    const pitches = near.map(([, p]) => p);
    const low = Math.min(...pitches), high = Math.max(...pitches);
    if (near.length) middle = middle === null ? (low + high) / 2 : middle + ((low + high) / 2 - middle) * 0.06;
    const range = Math.max(10, high - low + 3); // semitones from top to bottom
    const x = (t) => ((t - now + BEHIND) / (BEHIND + AHEAD)) * width;
    const y = (p) => Math.min(height - 5, Math.max(5, height / 2 - ((p - middle) / range) * height));

    const line = (points, thickness, style, blur = 0) => {
      context.lineCap = context.lineJoin = 'round';
      context.lineWidth = thickness;
      context.strokeStyle = style;
      context.shadowBlur = blur;
      context.shadowColor = style;
      context.beginPath();
      let last = null;
      for (const [t, p] of points) {
        if (p !== null) context[last === null ? 'moveTo' : 'lineTo'](x(t), y(p));
        last = p;
      }
      context.stroke();
      context.shadowBlur = 0;
    };
    const part = (points, from, to) => points.filter(([t]) => t >= from && t <= to);

    const thick = Math.max(5, height * 0.11);
    const visible = part(original, now - BEHIND, now + AHEAD);
    line(visible, thick + 3, 'rgb(11 37 69 / .75)');
    line(visible, thick, '#e9f3fd');
    line(part(original, now - BEHIND, now), thick, '#5fb8e6');

    // The mark for now.
    context.fillStyle = 'rgb(11 37 69 / .7)';
    context.fillRect(x(now) - 2, 0, 4, height);
    context.fillStyle = '#fff';
    context.fillRect(x(now) - 1, 0, 2, height);

    // The singer, coloured by how near each moment was.
    const pitchAt = (t) => {
      let found = null;
      for (const [at, p] of near) if (p !== null && Math.abs(at - t) < 0.15 && (!found || Math.abs(at - t) < Math.abs(found[0] - t))) found = [at, p];
      return found && found[1];
    };
    let last = null;
    const pieces = [];
    for (const [t, p] of part(singer, now - BEHIND, now)) {
      const to = p === null ? null : pitchAt(t);
      const next = p === null ? null : [t, nearest(p, to ?? middle), colour(to === null ? 9 : nearest(p, to) - to)];
      if (next && last) pieces.push([last, next]);
      last = next;
    }
    for (const [a, b] of pieces) line([a, b], thick * 0.42 + 3, '#0b2545');
    for (const [a, b] of pieces) line([a, b], thick * 0.42, b[2]);
    if (last) {
      context.beginPath();
      context.arc(x(now), y(last[1]), thick * 0.75, 0, 7);
      context.fillStyle = last[2];
      context.strokeStyle = '#0b2545';
      context.lineWidth = 2;
      context.shadowBlur = 10;
      context.shadowColor = last[2];
      context.fill();
      context.shadowBlur = 0;
      context.stroke();
    }
  };
}
