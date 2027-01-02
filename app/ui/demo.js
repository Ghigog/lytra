// Browser-only stand-in for the app, so ui/index.html works from any web server.
// bridge.js loads this only when there is no Tauri, so it cannot run in the app.
// All lyrics here are invented.

import { sampleSong, sampleLines, timedLine } from './sample.js';

const plainLines = sampleLines.map((l) => l.text);
const linesOnly = (lines) => lines.map(({ startMs, text }) => ({ startMs, text }));

const rtlLines = [
  timedLine(500, 3500, 'أضواء الميناء تغفو على الماء'),
  timedLine(4300, 3500, 'والريح تحمل رسالة من بعيد'),
  timedLine(8200, 3500, 'أنا هنا أعدّ النجوم واحدة واحدة'),
  timedLine(12100, 3500, 'אור כחול נרדם על שפת הים'),
  timedLine(16000, 3500, '夜の窓にひかる青いしずく', ['夜の', '窓に', 'ひかる', '青い', 'しずく']),
  timedLine(20000, 3500, 'Тихая волна зовёт меня домой'),
];

const longLines = [
  timedLine(500, 4000, 'A short line before the very long one'),
  timedLine(5000, 9000, 'I wrote you a letter that wandered on and on past the harbour, past the orchard, past the last lamp on the road, and still it had not found the words it meant to say to you'),
  timedLine(14500, 4000, 'Ooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooooh'),
  timedLine(19000, 4000, 'and then a short one again'),
];

const synced = (lines) => ({ kind: 'synced', lines });

const states = {
  synced: { lyrics: synced(linesOnly(sampleLines)), t: 13000 },
  words: { lyrics: synced(sampleLines), t: 17900 },
  plain: { lyrics: { kind: 'plain', text: [...plainLines, '', ...plainLines].join('\n') }, t: 16000 },
  idle: { song: { kind: 'idle' }, lyrics: { kind: 'none' } },
  loading: { lyrics: { kind: 'loading' } },
  notfound: { lyrics: { kind: 'notFound' } },
  failed: { lyrics: { kind: 'failed', message: 'No internet connection. Lytra will try again with the next song.' } },
  unavailable: {
    song: { kind: 'unavailable', message: 'Lytra is not allowed to see what is playing. Check the permissions in your system settings.' },
    lyrics: { kind: 'none' },
  },
  long: {
    lyrics: synced(longLines),
    t: 8000,
    meta: {
      title: 'The Extraordinarily Long and Winding Ballad of the Lighthouse Keeper’s Second Cousin (Remastered Anniversary Edition)',
      artist: 'Orchestra of the Northern Shallows featuring the Saltmarsh Children’s Choir',
    },
  },
  rtl: { lyrics: synced(rtlLines), t: 9900, meta: { title: 'أضواء الميناء', artist: 'فرقة المدّ الأزرق' } },
};

const corners = ['topLeft', 'topRight', 'bottomRight', 'bottomLeft'];

/** ?melody shows the pitch line, with an invented tune and singer. */
function showMelody(from, playing, emit) {
  const tune = [0, 2, 4, 7, 5, 4, 2, 4, 7, 9, 7, 5, 4, 2, 0, -1, 0, 4, 5, 7, 9, 12, 9, 7];
  const original = [], singer = [];
  const harmony = [], scale = [0, 2, 4, 5, 7, 9, 11];
  // The interval to the note two steps up or down the scale.
  const third = (note, by) => {
    const from = scale.indexOf(note % 12) + by;
    return scale[(from + 7) % 7] + 12 * Math.floor(from / 7) - (note % 12);
  };
  let n = 0, pitch = 60, second = 0;
  for (const line of sampleLines) {
    for (const word of line.words) {
      const to = 60 + tune[n % tune.length];
      const off = [0.1, -0.2, 0, 0.15, -1.1, -0.2, 0.1, 0, 0.2, -2.4, -0.3, 0][n % 12];
      const voices = [third(to, 2), third(to, -2)];
      // One line is sung as the voice above.
      second = line === sampleLines[3] ? voices[0] : 0;
      for (let t = word.startMs / 1000; t < word.endMs / 1000 + 0.05; t += 0.032) {
        pitch += (to - pitch) * 0.35;
        // A long word is held with vibrato, as singers do.
        const into = t - word.startMs / 1000, long = word.endMs - word.startMs > 450;
        original.push([t, pitch + (long && into > 0.25 ? 0.4 * Math.min(1, (into - 0.25) * 4) : 0.08) * Math.sin(t * 34)]);
        harmony.push(voices);
        singer.push([t, pitch + (second || off) + 0.1 * Math.sin(t * 29 + 1)]);
      }
      n++;
    }
    original.push([original.at(-1)[0] + 0.01, null]);
    harmony.push(null);
    singer.push([singer.at(-1)[0] + 0.01, null]);
  }
  const started = performance.now();
  let sent = 0;
  const tell = () => {
    const now = from + (playing ? (performance.now() - started) / 1000 : 0);
    const next = singer.findIndex(([t]) => t > now - (playing ? 0.25 : 0));
    emit('melody', { restart: !sent, now, original: sent ? [] : original, harmony: sent ? [] : harmony, singer: singer.slice(sent, next) });
    sent = next;
  };
  tell();
  tell();
  if (playing) setInterval(tell, 100);
}

export function startDemo(params, emit) {
  const state = states[params.get('state')] ?? states.words;
  const meta = { ...sampleSong, ...state.meta };
  const playing = !params.has('paused');
  const from = Number(params.get('t') ?? state.t ?? 0);
  const started = performance.now();
  const overlay = { corner: params.get('corner') ?? 'topLeft', resizing: params.has('resizing') };

  const bg = params.get('bg') ?? 'photo';
  document.documentElement.dataset.demoBg = bg;

  const song = () =>
    state.song ?? {
      kind: 'nowPlaying',
      ...meta,
      positionMs: Math.round(playing ? (from + performance.now() - started) % meta.durationMs : from),
      playing,
    };

  const stage = params.get('karaoke') ?? (params.has('hint') ? 'on' : 'off');
  emit('karaoke', { available: true, stage, percent: 45, message: params.get('note') });
  emit('overlay', { ...overlay });
  emit('song', song());
  emit('lyrics', state.lyrics);
  // ?hint=low&score=72 shows scoring, ?rating=86 the end of a song, ?paused&wait=5000 the wait for the sound.
  const score = params.has('score') ? Number(params.get('score')) : null;
  if (params.has('hint')) emit('singing', { on: true, score, hint: params.get('hint') || null });
  if (params.has('melody')) showMelody(from / 1000, playing, emit);
  if (params.has('wait')) emit('starting', Number(params.get('wait')));
  if (params.has('rating')) emit('rating', { title: meta.title, score: Number(params.get('rating')), pitch: 91, sung: 94 });
  if (playing && !state.song) setInterval(() => emit('song', song()), 2000);

  return async (command) => {
    if (command === 'toggle_resizing') overlay.resizing = !overlay.resizing;
    else if (command === 'next_corner') overlay.corner = corners[(corners.indexOf(overlay.corner) + 1) % 4];
    else return;
    emit('overlay', { ...overlay });
  };
}
