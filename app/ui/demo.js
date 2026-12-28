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

  emit('overlay', { ...overlay });
  emit('song', song());
  emit('lyrics', state.lyrics);
  // ?hint=low&score=72 shows scoring, ?rating=86 the end of a song.
  const score = params.has('score') ? Number(params.get('score')) : null;
  if (params.has('hint')) emit('singing', { on: true, score, hint: params.get('hint') || null });
  if (params.has('rating')) emit('rating', { title: meta.title, score: Number(params.get('rating')), pitch: 91, sung: 94 });
  if (playing && !state.song) setInterval(() => emit('song', song()), 2000);

  return async (command) => {
    if (command === 'toggle_resizing') overlay.resizing = !overlay.resizing;
    else if (command === 'next_corner') overlay.corner = corners[(corners.indexOf(overlay.corner) + 1) % 4];
    else return;
    emit('overlay', { ...overlay });
  };
}
