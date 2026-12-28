import { connect } from './bridge.js';
import { createClock, lineIndexAt, nextLineStart } from './timeline.js';
import { createLyricsView } from './lyrics-view.js';
import { setupHandle } from './handle.js';

const $ = (id) => document.getElementById(id);
const clock = createClock();
const view = createLyricsView($('lines'));

let song = { kind: 'idle' };
let lyrics = { kind: 'none' };
let lyricsKey = '';
let mode = '';
let timer = null;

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

const setText = (node, text) => {
  if (node.textContent !== text) node.textContent = text;
};

function render(retime = false) {
  const next = modeOf();
  const fresh = next !== mode;
  mode = next;
  document.body.dataset.state = mode;

  const playingSong = song.kind === 'nowPlaying';
  setText($('title'), playingSong ? song.title : 'Lytra');
  setText($('artist'), playingSong ? song.artist : mode === 'idle' ? 'Play a song to start' : '');
  $('title').title = playingSong ? song.title : '';

  if (notices[mode]) {
    const [head, detail] = notices[mode]();
    setText($('notice-head'), head);
    setText($('notice-detail'), detail);
  }
  if (fresh) {
    if (mode === 'synced') view.setLines(lyrics.lines);
    if (mode === 'plain') {
      setText($('plain-text'), lyrics.text.trim());
      $('plain-text').style.transform = '';
      $('plain-text').style.transition = 'none'; // open at the right place, do not travel there
    }
    retime = true;
  }
  tick(retime);
}

/** Shows the right place in the song, then sleeps until something is due. */
function tick(retime = false) {
  clearTimeout(timer);
  const position = clock.position();
  let wait = null;
  if (mode === 'synced') {
    view.show(lineIndexAt(lyrics.lines, position), position, clock.playing, retime);
    const next = nextLineStart(lyrics.lines, position);
    if (next !== null) wait = Math.max(4, next - position);
  } else if (mode === 'plain') {
    scrollPlain(position);
    wait = 2000;
  }
  if (wait !== null && clock.playing) timer = setTimeout(tick, wait);
}

/** Unsynced text drifts with the song in whole-row steps, so it rests in between. */
function scrollPlain(position) {
  const text = $('plain-text');
  const spare = text.offsetHeight - $('plain').clientHeight;
  let y = 0;
  if (spare > 0 && clock.duration > 0) {
    const share = Math.min(1, Math.max(0, (position / clock.duration - 0.08) / 0.84));
    const row = parseFloat(getComputedStyle(text).lineHeight);
    y = Math.min(spare, Math.round((share * spare) / row) * row);
  }
  text.style.transform = `translateY(${-Math.round(y)}px)`;
  if (text.style.transition) text.offsetHeight, (text.style.transition = '');
}

function onEvent(name, payload) {
  if (name === 'overlay') {
    document.body.dataset.corner = payload.corner;
    document.body.classList.toggle('resizing', payload.resizing);
    return;
  }
  if (name === 'song') {
    song = payload;
    let retime = false;
    if (payload.kind === 'nowPlaying') retime = clock.update(payload) !== 'steady';
    else clock.reset();
    render(retime);
  } else if (name === 'lyrics') {
    const key = JSON.stringify(payload);
    if (key === lyricsKey) return;
    lyricsKey = key;
    lyrics = payload;
    mode = ''; // new content: draw it again
    render(true);
  }
}

// A new window size changes wrapping, so lay the lyrics out again.
let size = '';
new ResizeObserver(() => {
  const next = `${innerWidth}x${innerHeight}`;
  if (next === size) return;
  const first = !size;
  size = next;
  if (first) return;
  if (mode === 'synced') view.reset();
  tick(true);
}).observe(document.documentElement);

document.addEventListener('visibilitychange', () => !document.hidden && tick(true));
for (const type of ['contextmenu', 'selectstart', 'dragstart']) {
  document.addEventListener(type, (event) => event.preventDefault());
}
document.addEventListener('wheel', (event) => event.preventDefault(), { passive: false });

let send = async () => {};
setupHandle($('handle'), document.querySelectorAll('[data-edge]'), (command, args) => send(command, args));
render();
send = await connect(onEvent);
