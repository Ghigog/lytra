// The built-in word-by-word sample song, with invented lyrics. The app can turn
// it on; the browser demo uses it too.

export const sampleSong = {
  title: 'Glasshouse Tide',
  artist: 'The Paper Lanterns',
  album: 'Lytra sample',
  durationMs: 40000,
};

/** Builds a timed line: words share the line's length in proportion to their letters. */
export function timedLine(startMs, lengthMs, text, parts = text.split(' ')) {
  const total = parts.reduce((n, p) => n + p.length + 1, 0);
  let at = startMs;
  const words = parts.map((part) => {
    const span = Math.round((lengthMs * (part.length + 1)) / total);
    const word = { startMs: at, endMs: at + Math.round(span * 0.92), text: part };
    at += span;
    return word;
  });
  return { startMs, text, words };
}

export const sampleLines = [
  timedLine(800, 3400, 'Morning pours across the windowsill'),
  timedLine(4600, 3200, 'and the kettle hums a silver tune'),
  timedLine(8200, 3600, 'I folded every worry into paper boats'),
  timedLine(12200, 3400, 'and set them sailing on the afternoon'),
  timedLine(16000, 3800, 'Glasshouse tide, carry me slowly'),
  timedLine(20200, 3600, 'where the blue light learns my name'),
  timedLine(24200, 3600, 'every ripple keeps a little secret'),
  timedLine(28200, 3400, 'none of them will sound the same'),
  timedLine(32000, 4200, 'Glasshouse tide, carry me home'),
];
