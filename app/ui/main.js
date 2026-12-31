import { connect } from './bridge.js';
import { createClock, hasText, inBreak, lineDue, lineEnd, lineToShow, phraseToShow } from './timeline.js';
import { createLyricsView } from './lyrics-view.js';
import { setupHandle } from './handle.js';
import { createMelody } from './melody.js';

const $ = (id) => document.getElementById(id);
const clock = createClock();
const view = createLyricsView($('lines'));
/** When the song has words, as start and end in milliseconds, or null if that is not known. */
let parts = null;
const melody = createMelody($('melody'), (ahead) => {
  if (lyrics.kind === 'loading') return false;
  const at = clock.position() + ahead * 1000;
  return !parts || parts.some(([from, to]) => at >= from && at < to);
}, (ahead) => lyrics.kind !== 'loading' && inBreak(parts, clock.position() + ahead * 1000), page);

/** With karaoke on, one line is sung at a time, under its notes. */
const karaoke = () => document.body.classList.contains('melody');
/** A line that comes after this long without words is counted in. */
const GAP_MS = 4000;

/** The line that the melody is drawn for, in seconds from now. */
function page() {
  if (mode !== 'synced' || !karaoke() || shown < 0) return null;
  const { lines } = lyrics, line = lines[shown];
  if (!hasText(line)) return null;
  const position = clock.position();
  const from = (line.startMs - position) / 1000;
  let before = shown - 1;
  while (before >= 0 && !hasText(lines[before])) before--;
  const gap = line.startMs - (before < 0 ? 0 : lineEnd(lines, before));
  return {
    from,
    to: (lineEnd(lines, shown) - position) / 1000,
    stops: view.stops(shown)?.map(([ms, x]) => [(ms - position) / 1000, x]) ?? null,
    count: gap >= GAP_MS && from > 0 && from <= 3 ? from : null,
  };
}

let song = { kind: 'idle' };
let lyrics = { kind: 'none' };
let lyricsKey = '';
let mode = '';
let timer = null;
let shown = -1; // the current line on screen

/** After a skip or a pause the sound takes a few seconds, so count down in place of the lyrics. */
let startsAt = 0;
let startTimer = null;
function starting() {
  const seconds = Math.ceil((startsAt - performance.now()) / 1000);
  return song.kind === 'nowPlaying' && seconds > 0 && !song.playing ? String(seconds) : '';
}
function countDown() {
  clearTimeout(startTimer);
  render();
  // Also while it still plays: a pause may be on its way to the ears.
  if (startsAt > performance.now()) startTimer = setTimeout(countDown, ((startsAt - performance.now()) % 1000) + 20);
}

const modeOf = () => {
  if (song.kind === 'unavailable') return 'unavailable';
  if (song.kind !== 'nowPlaying') return 'idle';
  switch (lyrics.kind) {
    case 'synced': return lyrics.lines.length ? 'synced' : 'notFound';
    case 'plain': return lyrics.text.trim() ? 'plain' : 'notFound';
    case 'notFound': return 'notFound';
    case 'failed': return 'failed';
    default: return 'loading';
  }
};

const notices = {
  loading: () => ['Finding lyrics…', ''],
  notFound: () => ['No lyrics for this one', 'Lytra will look again with the next song.'],
  failed: () => ['Couldn’t get the lyrics', lyrics.message],
  unavailable: () => ['Can’t see what’s playing', song.message],
};

const languageOf = (text) =>
  /[\p{Script=Hiragana}\p{Script=Katakana}]/u.test(text) ? 'ja' : /\p{Script=Hangul}/u.test(text) ? 'ko' : '';

const setText = (node, text) => {
  if (node.textContent !== text) node.textContent = text;
};

/** A wrapped title still takes its full width in CSS, so narrow it to its longest row. */
function fitSong() {
  const meta = $('meta');
  meta.style.width = '';
  if (karaoke()) return; // the song's name is a row above the lyrics
  const room = meta.getBoundingClientRect().width;
  const range = document.createRange();
  let widest = 0;
  for (const node of [$('title'), $('artist')]) {
    range.selectNodeContents(node);
    for (const row of range.getClientRects()) widest = Math.max(widest, row.width);
  }
  widest = Math.max(widest, $('singing').offsetWidth, $('karaoke-note').offsetWidth);
  meta.style.width = `${Math.min(room, Math.ceil(widest))}px`;
}

function render(retime = false, moved = retime) {
  const next = modeOf();
  const fresh = next !== mode;
  mode = next;
  document.body.dataset.state = mode;

  const playingSong = song.kind === 'nowPlaying';
  const named = $('title').textContent + '\n' + $('artist').textContent;
  setText($('title'), playingSong ? song.title : 'Lytra');
  setText($('artist'), playingSong ? song.artist : mode === 'idle' ? 'Play a song to start' : '');
  if (named !== $('title').textContent + '\n' + $('artist').textContent) fitSong();
  $('title').title = playingSong ? song.title : '';

  const wait = starting();
  document.body.classList.toggle('waiting', !!wait);
  if (wait) setText($('waiting-seconds'), wait);

  if (notices[mode]) {
    const [head, detail] = notices[mode]();
    setText($('notice-head'), head);
    setText($('notice-detail'), detail);
  }
  if (fresh) {
    if (mode === 'synced') view.setLines(lyrics.lines);
    // Picks Japanese or Korean letter shapes, not Chinese ones.
    const words = mode === 'synced' ? lyrics.lines.map((line) => line.text).join('\n') : lyrics.text ?? '';
    const language = languageOf(words + song.title);
    $('stage').lang = language;
    $('meta').lang = language;
    if (mode === 'plain') {
      setText($('plain-text'), lyrics.text.trim());
      $('plain-text').style.transform = '';
      $('plain-text').style.transition = 'none'; // open at the right place, do not travel there
    }
    retime = true;
  }
  tick(retime, moved || fresh);
}

/** Shows the right place in the song, then sleeps until something is due. */
function tick(retime = false, moved = false) {
  clearTimeout(timer);
  const position = clock.position();
  let wait = null;
  if (mode === 'synced') {
    const index = karaoke() ? phraseToShow(lyrics.lines, position) : lineToShow(lyrics.lines, position);
    // A small correction just after a line change does not go back a line.
    if (moved || index > shown) {
      if (!moved && karaoke() && shown >= 0) judge(shown, position);
      shown = index;
    }
    view.show(shown, position, clock.playing, retime);
    if (karaoke()) wait = 100; // a line also ends by itself
    else if (shown + 1 < lyrics.lines.length) wait = Math.max(4, lineDue(lyrics.lines, shown + 1) - position);
  } else if (mode === 'plain') {
    scrollPlain(position);
    wait = 2000;
  }
  if (wait !== null && clock.playing) timer = setTimeout(() => tick(), wait);
}

/** Unsynced text drifts with the song in whole-row steps, so it rests in between. */
function scrollPlain(position) {
  const text = $('plain-text');
  const spare = text.offsetHeight - $('plain').clientHeight;
  let y = 0;
  if (spare > 0) {
    const row = parseFloat(getComputedStyle(text).lineHeight);
    // Some players give no length. Guess one from the amount of text.
    const duration = clock.duration || Math.max(180000, (text.offsetHeight / row) * 3500);
    const share = Math.min(1, Math.max(0, (position / duration - 0.08) / 0.84));
    y = Math.min(spare, Math.round((share * spare) / row) * row);
  }
  text.style.transform = `translateY(${-Math.round(y)}px)`;
  if (text.style.transition) text.offsetHeight, (text.style.transition = '');
}

/** A tick for a line that was sung in tune, for a moment. */
const IN_TUNE = 0.6;
let tickTimer = null;
function judge(index, position) {
  const { lines } = lyrics;
  const share = melody.sang((lines[index].startMs - position) / 1000, (lineEnd(lines, index) - position) / 1000 + 0.3);
  if (share === null || share < IN_TUNE) return;
  clearTimeout(tickTimer);
  $('tick').hidden = false;
  tickTimer = setTimeout(() => ($('tick').hidden = true), 2500);
}

const hints = {
  spotOn: 'Spot on',
  nice: 'Nice',
  low: 'A bit low ↓',
  high: 'A bit high ↑',
  offTune: 'Off the tune',
  harmony: '+3% harmony',
  moreHarmony: 'In harmony',
  quiet: '',
};

/** Karaoke mode has its button, and says what it waits for or what went wrong. */
let noteTimer = null;
function showKaraoke({ available, stage, percent, message }) {
  const button = $('karaoke');
  const on = stage !== 'off';
  button.hidden = $('help-karaoke').hidden = !available;
  document.body.classList.toggle('can-sing', available);
  button.setAttribute('aria-pressed', on);
  button.classList.toggle('busy', ['downloading', 'preparing'].includes(stage));
  const note = (text, after, until) => {
    clearTimeout(noteTimer);
    const show = (visible) => {
      setText($('karaoke-note'), text);
      $('karaoke-note').hidden = !visible;
      document.body.classList.toggle('noted', visible && on);
      fitSong();
    };
    show(Boolean(text) && !after);
    if (after) noteTimer = setTimeout(show, after, true);
    else if (until) noteTimer = setTimeout(show, until, false);
  };
  if (stage === 'downloading') note(`Downloading, ${percent}%`);
  else if (stage === 'preparing') note('Getting ready…');
  // Silence is normal for a moment, and also what a refused permission looks like.
  else if (stage === 'waiting') note('No sound yet. If a song is playing, allow System Audio Recording for Lytra.', 6000);
  else note(message ?? '', 0, 12000);
}

let lastScore = null; // of the song before, until this one has one
function showSinging({ on, score, hint, parts: sung }) {
  parts = sung ?? null;
  const node = $('singing');
  node.hidden = !on;
  node.dataset.hint = hint ?? '';
  // The song before stays until there is something to say about this one.
  if (score != null || !on || hints[hint]) lastScore = null;
  const idle = score != null ? '' : lastScore != null ? 'Last song' : 'Sing along';
  setText($('score'), `${score ?? lastScore ?? '–'}%`);
  // With the notes above the words, the voice's own line says whether it is high or low.
  setText(node.lastElementChild, idle);
  $('score').hidden = on && score == null && lastScore == null;
  if (!on) melody.clear(), ($('tick').hidden = true);
  makeRoom();
  fitSong();
}

/** While singing is scored, the notes are above the line that is sung, and the song's name is a row above them. */
function makeRoom() {
  const wanted = !$('singing').hidden;
  if (wanted === karaoke()) return;
  document.body.classList.toggle('melody', wanted);
  view.setFocus(wanted);
  fitSong();
  if (mode === 'synced') tick(true, true);
}

const verdicts = [[90, 'Superstar!'], [75, 'Great singing'], [55, 'Nice one'], [35, 'Getting there'], [0, 'Keep practising']];
let ratingTimer = null;

/** A last line gets this long before the rating covers it. */
const LAST_LINE_MS = 3500;

/** Covers the lyrics at the end of a song, until something plays again. */
function showRating({ title, score, pitch, sung, harmony }) {
  setText($('rating-score'), `${score}%`);
  setText($('rating-head'), verdicts.find(([from]) => score >= from)[1]);
  setText($('rating-detail'), `${title}: ${pitch}% in tune${harmony ? ` + ${harmony}% harmony` : ''}. You sang ${sung}% of it.`);
  lastScore = score;
  const last = lyrics.lines?.findLast((line) => line.text.trim())?.startMs ?? 0;
  const left = mode === 'synced' && clock.playing ? last + LAST_LINE_MS - clock.position() : 0;
  clearTimeout(ratingTimer);
  ratingTimer = setTimeout(() => {
    document.body.classList.add('rated');
    ratingTimer = setTimeout(hideRating, 15000);
  }, Math.max(0, left));
}
/** Whether the last words were reached. Without their times, the last tenth of the song counts. */
function lastWords() {
  const position = clock.position();
  if (mode === 'synced') return position >= (lyrics.lines.findLast((line) => line.text.trim()) ?? lyrics.lines.at(-1)).startMs;
  return clock.duration > 0 && position > clock.duration * 0.9;
}
function hideRating() {
  clearTimeout(ratingTimer);
  document.body.classList.remove('rated');
}

function onEvent(name, payload) {
  if (name === 'singing') return showSinging(payload);
  if (name === 'rating') return showRating(payload);
  if (name === 'karaoke') return showKaraoke(payload);
  if (name === 'melody') {
    return melody.add(payload);
  }
  if (name === 'stopping') {
    // The person paused or stopped, which is heard a little later.
    if (lastWords()) send('rate_song');
    return;
  }
  if (name === 'starting') {
    startsAt = performance.now() + payload;
    return countDown();
  }
  if (name === 'overlay') {
    document.body.dataset.corner = payload.corner;
    document.body.classList.toggle('resizing', payload.resizing);
    return;
  }
  if (name === 'song') {
    song = payload;
    let change = 'steady';
    if (payload.kind === 'nowPlaying') change = clock.update(payload);
    else clock.reset();
    melody.hold(payload.kind === 'nowPlaying' && !payload.playing);
    if (change === 'pause' && !document.body.classList.contains('rated') && lastWords()) send('rate_song');
    if (payload.playing && ['new', 'play', 'seek'].includes(change)) hideRating();
    render(change !== 'steady', !['steady', 'nudge', 'play', 'pause'].includes(change));
  } else if (name === 'lyrics') {
    const key = JSON.stringify(payload);
    if (key === lyricsKey) return;
    lyricsKey = key;
    lyrics = payload;
    mode = ''; // new content: draw it again
    render(true);
  }
}

// A new window or title width changes wrapping, so lay the lyrics out again.
let size = '';
let windowSize = '';
const resized = new ResizeObserver(() => {
  if (windowSize !== `${innerWidth}x${innerHeight}`) {
    windowSize = `${innerWidth}x${innerHeight}`;
    fitSong();
    tellSize();
  }
  const next = `${windowSize} ${$('stage').clientWidth}`;
  if (next === size) return;
  const first = !size;
  size = next;
  if (first) return;
  if (mode === 'synced') view.reset();
  tick(true, true);
});
resized.observe(document.documentElement);
resized.observe($('stage'));

document.addEventListener('visibilitychange', () => !document.hidden && tick(true, true));
for (const type of ['contextmenu', 'selectstart', 'dragstart']) {
  document.addEventListener(type, (event) => event.preventDefault());
}
document.addEventListener('wheel', (event) => event.preventDefault(), { passive: false });

let send = async () => {};
showSinging({ on: false });
// The app checks that this follows the window.
function tellSize() {
  send('page_size', { width: innerWidth, height: innerHeight });
}
$('karaoke').addEventListener('click', () => send('toggle_karaoke'));
setupHandle($('handle'), document.querySelectorAll('[data-edge]'), (command, args) => send(command, args));
render();
send = await connect(onEvent);
tellSize();
