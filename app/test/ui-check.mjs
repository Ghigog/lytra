// Browser checks for ui/. Run with `npm run check:ui` (needs Playwright and Chromium).
// Screenshots go to /tmp/lytra-ui/.

import { createRequire } from 'node:module';
import http from 'node:http';
import assert from 'node:assert/strict';
import { readFile, mkdir } from 'node:fs/promises';
import { fileURLToPath } from 'node:url';
import { sampleLines, sampleSong, timedLine } from '../ui/sample.js';
import { lineToShow } from '../ui/timeline.js';

const { chromium } = createRequire(import.meta.url)('playwright');
const root = fileURLToPath(new URL('../ui', import.meta.url));
const shots = '/tmp/lytra-ui';
const states = ['synced', 'words', 'plain', 'idle', 'loading', 'notfound', 'failed', 'unavailable', 'long', 'rtl'];
const sizes = [[800, 180], [420, 120], [1200, 400]];
const types = { js: 'text/javascript', css: 'text/css', png: 'image/png', html: 'text/html' };

const server = http.createServer(async (request, response) => {
  const path = new URL(request.url, 'http://x').pathname.replace(/^\/$/, '/index.html');
  try {
    const body = await readFile(root + path);
    response.setHeader('content-type', types[path.split('.').pop()] ?? 'application/octet-stream');
    response.end(body);
  } catch {
    response.statusCode = 404;
    response.end();
  }
});
await new Promise((done) => server.listen(0, done));
const base = `http://localhost:${server.address().port}/`;
const browser = await chromium.launch();
await mkdir(shots, { recursive: true });

const errors = [];
const requests = [];
let failures = 0;

async function open(query = '', { tauri = false, size = [800, 180], reducedMotion } = {}) {
  const page = await browser.newPage({ viewport: { width: size[0], height: size[1] }, reducedMotion });
  page.on('console', (m) => ['error', 'warning'].includes(m.type()) && errors.push(`${query}: ${m.text()}`));
  page.on('pageerror', (e) => errors.push(`${query}: ${e.message}`));
  page.on('request', (r) => requests.push(r.url()));
  if (tauri) {
    await page.addInitScript(() => {
      const listeners = {};
      window.__calls = [];
      window.__emit = (name, payload) => listeners[name]?.({ payload });
      window.__TAURI__ = {
        event: { listen: async (name, fn) => ((listeners[name] = fn), () => {}) },
        core: {
          invoke: async (command, args) => {
            window.__calls.push(args ? [command, args] : [command]);
            if (command === 'snapshot') {
              return { song: { kind: 'idle' }, lyrics: { kind: 'none' }, overlay: { corner: 'topLeft', resizing: false } };
            }
          },
        },
      };
    });
  }
  await page.goto(base + query);
  await page.waitForFunction(() => document.body.dataset.state);
  await page.waitForTimeout(150);
  return page;
}

async function check(name, run) {
  try {
    await run();
    console.log(`ok   ${name}`);
  } catch (error) {
    failures++;
    console.log(`FAIL ${name}\n     ${error.message.split('\n').join('\n     ')}`);
  }
}

const currentLine = (page) =>
  page.evaluate(() => {
    const line = document.querySelector('.line.current');
    if (!line) return null;
    const copy = line.cloneNode(true);
    copy.querySelectorAll('.clip').forEach((n) => n.remove());
    return copy.textContent;
  });

/** Reads the fill of every word of the current line from what is on screen. */
const fills = (page) =>
  page.evaluate(() => {
    const words = [...document.querySelectorAll('.line.current .word')].map((word) => {
      const clip = word.querySelector('.clip');
      const x = new DOMMatrix(getComputedStyle(clip).transform).m41;
      return {
        start: +word.dataset.start,
        end: +word.dataset.end,
        fraction: 1 - Math.abs(x) / clip.offsetWidth,
      };
    });
    return { words, now: performance.now() };
  });

/** Asserts that the words on screen show song time `t` to within 50 ms. */
function assertFill(words, t) {
  assert.ok(words.length, 'no words on screen');
  for (const { start, end, fraction } of words) {
    const shown = start + fraction * (end - start);
    const expected = Math.min(end, Math.max(start, t));
    assert.ok(Math.abs(shown - expected) <= 50, `word ${start}-${end}: shows ${shown.toFixed(0)} ms, expected ${expected.toFixed(0)}`);
  }
}

const running = (page) => page.evaluate(() => document.getAnimations().filter((a) => a.playState === 'running').length);

const song = (positionMs, extra = {}) => ({ kind: 'nowPlaying', ...sampleSong, positionMs, playing: true, ...extra });
const synced = { kind: 'synced', lines: sampleLines };

/** Sends a song event and returns the page time at which it was sent. */
const emit = (page, name, payload) =>
  page.evaluate(([n, p]) => (window.__emit(n, p), performance.now()), [name, payload]);

await check('every state loads cleanly at every size; screenshots', async () => {
  for (const size of sizes) {
    for (const state of states) {
      for (const bg of ['white', 'dark', 'photo']) {
        const page = await open(`?state=${state}&bg=${bg}&paused`, { size });
        await page.waitForTimeout(350);
        await page.screenshot({ path: `${shots}/${state}-${bg}-${size.join('x')}.png` });
        assert.equal(await running(page), 0, `${state}: animations run while paused`);
        // Nothing but the lyric and plain-text scrollers may spill out of the window.
        const spill = await page.evaluate(() =>
          [...document.querySelectorAll('#title, #artist, #notice p, #help li, .line.current')]
            .filter((n) => n.getClientRects().length)
            .filter((n) => {
              const r = n.getBoundingClientRect();
              return r.left < 0 || r.right > innerWidth + 1 || r.top < 0 || r.bottom > innerHeight;
            })
            .map((n) => n.id || n.textContent.slice(0, 30)));
        assert.deepEqual(spill, [], `${state} ${size}: outside the window`);
        await page.close();
      }
    }
  }
  for (const corner of ['topLeft', 'topRight', 'bottomRight', 'bottomLeft']) {
    const page = await open(`?state=words&corner=${corner}&resizing&paused&bg=photo`);
    await page.screenshot({ path: `${shots}/resizing-${corner}.png` });
    await page.close();
  }
  assert.deepEqual(errors, []);
});

await check('playing demo states have no console errors', async () => {
  for (const state of states) await (await open(`?state=${state}`)).close();
  assert.deepEqual(errors, []);
});

await check('the current line is right at several times', async () => {
  for (const t of [0, 900, 4599, 4600, 13000, 25000, 39000]) {
    const page = await open(`?state=synced&paused&t=${t}`);
    const index = lineToShow(sampleLines, t);
    assert.equal(await currentLine(page), index < 0 ? null : sampleLines[index].text, `at ${t}`);
    await page.close();
  }
});

await check('the next line shows rather than the one before when both do not fit', async () => {
  for (const [state, before] of [['long', false], ['synced', true]]) {
    const page = await open(`?state=${state}&paused&t=13000`);
    const lines = await page.evaluate(() => {
      const box = document.querySelector('#lines').getBoundingClientRect();
      const now = Number(document.querySelector('.line.current').dataset.index);
      return [...document.querySelectorAll('.line')].filter((n) => n.style.opacity > 0).map((n) => {
        const { top, bottom } = n.getBoundingClientRect();
        return [n.dataset.index - now, top >= box.top - 2 && bottom <= box.bottom + 2];
      });
    });
    assert.ok(lines.some(([i, whole]) => i === 1 && whole), `${state}: ${JSON.stringify(lines)}`);
    assert.equal(lines.some(([i]) => i === -1), before, `${state}: ${JSON.stringify(lines)}`);
    await page.close();
  }
});

await check('word fill matches the time when paused, left to right and right to left', async () => {
  for (const t of [800, 1500, 2750, 8999, 17900, 33333]) {
    const page = await open(`?state=words&paused&t=${t}`);
    assertFill((await fills(page)).words, t);
    await page.close();
  }
  const page = await open('?state=rtl&paused&t=9900');
  assertFill((await fills(page)).words, 9900);
});

await check('playing: fill keeps time, lines advance, jitter ignored, seeks and pause work', async () => {
  const page = await open('', { tauri: true });
  await emit(page, 'lyrics', synced);
  let sent = await emit(page, 'song', song(16500));
  const expectFrom = async (position, at) => {
    const seen = await fills(page);
    assertFill(seen.words, position + seen.now - at);
  };
  await page.waitForTimeout(700);
  assert.equal(await currentLine(page), sampleLines[4].text);
  await expectFrom(16500, sent);

  // 100 ms of jitter must not move anything.
  const nowAt = await page.evaluate(() => performance.now());
  await emit(page, 'song', song(Math.round(16500 + nowAt - sent - 100)));
  await page.waitForTimeout(100);
  await expectFrom(16500, sent);

  // Real seeks, forwards and back.
  for (const position of [29000, 5200]) {
    sent = await emit(page, 'song', song(position));
    await page.waitForTimeout(250);
    assert.equal(await currentLine(page), sampleLines[lineToShow(sampleLines, position)].text);
    await expectFrom(position, sent);
  }

  // Crossing into the next line with no event at all.
  sent = await emit(page, 'song', song(7900));
  await page.waitForTimeout(900);
  assert.equal(await currentLine(page), sampleLines[2].text);
  await expectFrom(7900, sent);

  await emit(page, 'song', song(13000, { playing: false }));
  await page.waitForTimeout(700);
  assertFill((await fills(page)).words, 13000);
  await page.waitForTimeout(3500);
  assert.equal(await currentLine(page), sampleLines[3].text, 'moved while paused');
  assertFill((await fills(page)).words, 13000);
  assert.equal(await running(page), 0);

  await emit(page, 'song', song(14000, { playing: false }));
  await page.waitForTimeout(100);
  assertFill((await fills(page)).words, 14000);
  sent = await emit(page, 'song', song(14000));
  await page.waitForTimeout(300);
  await expectFrom(14000, sent);
  await page.close();
});

await check('an event without word timing highlights the line; nothing runs when idle', async () => {
  const page = await open('', { tauri: true });
  await emit(page, 'lyrics', { kind: 'synced', lines: sampleLines.map(({ startMs, text }) => ({ startMs, text })) });
  await emit(page, 'song', song(9000));
  await page.waitForTimeout(600);
  assert.equal(await currentLine(page), sampleLines[2].text);
  assert.equal(await page.locator('.word').count(), 0);
  assert.equal(await running(page), 0);
  await emit(page, 'song', { kind: 'idle' });
  await page.waitForTimeout(600);
  assert.equal(await page.evaluate(() => document.body.dataset.state), 'idle');
  assert.equal(await running(page), 0);
  await emit(page, 'song', { kind: 'unavailable', message: 'A message from the source.' });
  assert.equal(await page.locator('#notice-detail').textContent(), 'A message from the source.');
  await page.close();
});

await check('the karaoke button follows the handle, and says what it waits for', async () => {
  const page = await open('', { tauri: true });
  const button = page.locator('#karaoke'), note = page.locator('#karaoke-note');
  assert.equal(await button.isVisible(), false);
  const karaoke = (stage, more = {}) => emit(page, 'karaoke', { available: true, stage, percent: 0, message: null, ...more });
  await karaoke('off');
  assert.equal(await button.getAttribute('aria-pressed'), 'false');
  const box = (selector) => page.locator(selector).evaluate((n) => n.getBoundingClientRect().toJSON());
  for (const [corner, x, y] of [['topLeft', 28, 0], ['topRight', 0, 28], ['bottomRight', -28, 0], ['bottomLeft', 0, -28]]) {
    await emit(page, 'overlay', { corner, resizing: false });
    const [handle, next] = [await box('#handle'), await box('#karaoke')];
    assert.deepEqual([next.x - handle.x, next.y - handle.y, next.width], [x, y, 28], corner);
  }
  for (const height of [120, 180]) {
    await page.setViewportSize({ width: 800, height });
    const places = new Set();
    for (const corner of ['topRight', 'bottomRight', 'bottomLeft', 'topLeft']) {
      await emit(page, 'overlay', { corner, resizing: false });
      await page.waitForTimeout(100);
      const [title, stage] = [await box('#title'), await box('#stage')];
      places.add([title.x, title.y, stage.x, stage.y].join());
      assert.ok(title.y >= 26.5, `the title is under the buttons in a window of ${height}`);
    }
    assert.equal(places.size, 1, 'the text moves with the buttons');
  }
  await button.click();
  assert.ok(await page.evaluate(() => window.__calls.some(([command]) => command === 'toggle_karaoke')));
  await karaoke('downloading', { percent: 45 });
  assert.equal(await note.innerText(), 'Downloading, 45%');
  assert.equal(await button.getAttribute('aria-pressed'), 'true');
  await karaoke('on');
  assert.equal(await note.isVisible(), false);
  await karaoke('off', { message: 'Stopped' });
  assert.equal(await note.innerText(), 'Stopped');
  await karaoke('off');
  assert.equal(await note.isVisible(), false);
});

await check('handle gestures call the right commands', async () => {
  const page = await open('', { tauri: true });
  const calls = () => page.evaluate(() => window.__calls.splice(0).map((c) => c[0]));
  await calls();
  await page.mouse.click(14, 14);
  assert.deepEqual(await calls(), ['toggle_resizing']);
  await page.mouse.move(14, 14);
  await page.mouse.down();
  await page.mouse.move(16, 16);
  await page.mouse.up();
  assert.deepEqual(await calls(), ['toggle_resizing'], 'a wobble is still a click');
  await page.mouse.move(14, 14);
  await page.mouse.down();
  await page.mouse.move(30, 20, { steps: 4 });
  await page.mouse.up();
  assert.deepEqual(await calls(), ['start_drag']);
  // On the Mac, Lytra moves the window itself.
  await page.evaluate(() => Object.defineProperty(navigator, 'platform', { value: 'MacIntel' }));
  for (let round = 0; round < 3; round++) {
    await page.mouse.move(14, 14);
    await page.mouse.down();
    await page.mouse.move(60, 40, { steps: 6 });
    await page.mouse.up();
    await page.waitForTimeout(50);
    const seen = await calls();
    assert.deepEqual([seen[0], seen.at(-2), seen.at(-1)], ['move_begin', 'resize_step', 'resize_end']);
    assert.equal(seen.filter((c) => c !== 'resize_step').length, 2);
  }
  await page.mouse.click(14, 14, { button: 'right' });
  assert.deepEqual(await calls(), ['next_corner']);

  for (const [corner, x, y] of [['topRight', 786, 14], ['bottomRight', 786, 166], ['bottomLeft', 14, 166]]) {
    await emit(page, 'overlay', { corner, resizing: false });
    await page.mouse.click(x, y);
    assert.deepEqual(await calls(), ['toggle_resizing'], corner);
  }
  const blocked = await page.evaluate(() =>
    ['contextmenu', 'selectstart'].map((type) => !document.body.dispatchEvent(new Event(type, { bubbles: true, cancelable: true }))));
  assert.deepEqual(blocked, [true, true]);
  await page.close();
});

await check('edges resize only while resizing is on', async () => {
  const page = await open('', { tauri: true });
  const calls = () => page.evaluate(() => window.__calls.splice(0));
  const drag = async (x, y, dx, dy) => {
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + dx, y + dy, { steps: 5 });
    await page.mouse.up();
    await page.waitForTimeout(50);
  };
  await calls();
  await drag(795, 90, 30, 0);
  assert.deepEqual(await calls(), []);
  await emit(page, 'overlay', { corner: 'topLeft', resizing: true });
  const zones = [
    ['n', 400, 5, 'ns'], ['ne', 795, 5, 'nesw'], ['e', 795, 90, 'ew'], ['se', 795, 175, 'nwse'],
    ['s', 400, 175, 'ns'], ['sw', 5, 175, 'nesw'], ['w', 5, 90, 'ew'],
  ];
  for (const [edge, x, y, cursor] of zones) {
    assert.equal(await page.evaluate(([a, b]) => getComputedStyle(document.elementFromPoint(a, b)).cursor, [x, y]), `${cursor}-resize`);
    await drag(x, y, -20, 10);
    const seen = await calls();
    assert.deepEqual(seen[0], ['resize_begin', { edge }]);
    assert.deepEqual(seen.at(-2), ['resize_step'], edge);
    assert.deepEqual(seen.at(-1), ['resize_end']);
  }
  // The north-west corner is under the handle there, so use it with the handle elsewhere.
  await emit(page, 'overlay', { corner: 'bottomRight', resizing: true });
  await drag(5, 5, 8, 8);
  assert.deepEqual((await calls())[0], ['resize_begin', { edge: 'nw' }]);
  await page.close();
});

await check('the app shows no demo content', async () => {
  requests.length = 0;
  const page = await open('?state=long&bg=white&t=5000', { tauri: true });
  assert.equal(await page.evaluate(() => document.body.dataset.state), 'idle');
  assert.equal(await page.evaluate(() => document.documentElement.dataset.demoBg), undefined);
  assert.ok(!requests.some((u) => u.endsWith('/demo.js')), 'demo.js was loaded');
  assert.ok(!requests.some((u) => u.endsWith('/sample.js')), 'sample.js was loaded');
  await page.close();
});

await check('the title section is as wide as its text, up to a limit', async () => {
  const page = await open('', { tauri: true });
  const widthWith = async (title) => {
    await emit(page, 'song', song(0, { title }));
    return page.evaluate(() => {
      const range = document.createRange();
      let text = 0;
      for (const id of ['title', 'artist']) {
        range.selectNodeContents(document.getElementById(id));
        for (const row of range.getClientRects()) text = Math.max(text, row.right);
      }
      return { text, stage: document.getElementById('stage').getBoundingClientRect().left };
    });
  };
  const short = await widthWith('Tide');
  const wrapped = await widthWith('Wandering lighthouse keepers');
  const long = await widthWith('Endless '.repeat(20));
  for (const { text, stage } of [short, wrapped]) assert.ok(stage - text < 24, `${stage} ${text}`);
  assert.ok(short.stage < wrapped.stage && long.stage < 800 * 0.36, JSON.stringify([short, wrapped, long]));
  await page.close();
});

await check('karaoke shows the notes above the words of one line, and a rating that goes away', async () => {
  const page = await open('', { tauri: true });
  await emit(page, 'lyrics', { kind: 'synced', lines: sampleLines });
  await emit(page, 'song', song(9000, { playing: false }));
  const singing = page.locator('#singing');
  const said = async () => (await singing.innerText()).replace(/\s+/g, ' ').trim();
  assert.equal(await singing.isVisible(), false);
  assert.equal(await page.locator('#melody').isVisible(), false);
  const box = (selector) => page.locator(selector).evaluate((n) => n.getBoundingClientRect().toJSON());
  const stage = (await box('#stage')).left;
  await emit(page, 'singing', { on: true, score: null, hint: null });
  assert.equal(await said(), 'Sing along');
  await emit(page, 'singing', { on: true, score: 72, hint: 'low' });
  assert.equal(await said(), '72%');
  await page.waitForTimeout(500);

  // From the top: the song's name in one row with the score, the notes, the line that is sung, and the next one.
  const line = sampleLines[2];
  assert.equal(await currentLine(page), line.text);
  const seen = await page.evaluate(() => [...document.querySelectorAll('.line')].filter((n) => n.style.opacity > 0).map((n) => {
    const copy = n.cloneNode(true);
    copy.querySelectorAll('.clip').forEach((clip) => clip.remove());
    return copy.textContent;
  }));
  assert.deepEqual(seen, [line.text, sampleLines[3].text]);
  const [title, artist, score, drawn, current] = [await box('#title'), await box('#artist'), await box('#score'), await box('#melody'), await box('.line.current')];
  assert.ok(Math.abs(title.top - artist.top) < 6 && artist.left >= title.right - 24 && score.left > artist.right, JSON.stringify([title, artist, score]));
  // The names have 12 px of room for their outline on each side.
  assert.ok(title.left + 12 >= 58 && score.right <= 800 - 30, 'clear of the buttons in any corner');
  assert.ok(title.bottom <= drawn.top + 1 && drawn.bottom <= current.top + 1 && drawn.height > 36, JSON.stringify([title, drawn, current]));
  assert.ok((await box('.line.current .line-text')).height < 50, 'the line that is sung is on one row');

  // A note for each word, at other heights, and the singer an octave lower all through.
  const original = line.words.flatMap((word, i) => [
    ...Array.from({ length: Math.round((word.endMs - word.startMs) / 20) }, (_, k) => [(word.startMs + k * 20) / 1000, 60 + (i % 3) * 2]),
    [word.endMs / 1000, null],
  ]);
  const own = original.filter(([t, p]) => p !== null && t <= 9).map(([t, p]) => [t, p - 12]);
  await emit(page, 'melody', { restart: true, now: 9, original, singer: [] });
  await page.waitForTimeout(150);
  /** For each word, which colours are in the columns under its middle, and whether anything is drawn in the gap after it. */
  const under = () => page.evaluate(() => {
    const c = document.getElementById('melody'), left = c.getBoundingClientRect().left, scale = c.width / c.clientWidth;
    const copy = Object.assign(document.createElement('canvas'), { width: c.width, height: c.height }).getContext('2d');
    copy.drawImage(c, 0, 0); // reading the page's own twice gives a warning
    const { data } = copy.getImageData(0, 0, c.width, c.height);
    const column = (x) => {
      const at = Math.round((x - left) * scale), found = new Set();
      for (let y = 0; y < c.height; y++) {
        const i = (y * c.width + at) * 4;
        if (data[i + 3] > 250) found.add(`#${[0, 1, 2].map((k) => data[i + k].toString(16).padStart(2, '0')).join('')}`);
      }
      return [...found];
    };
    const words = [...document.querySelectorAll('.line.current .word')].map((n) => n.getBoundingClientRect());
    return words.map((word, i) => ({
      note: column(word.left + word.width / 2),
      gap: i + 1 < words.length ? column((word.right + words[i + 1].left) / 2).filter((colour) => ['#e9f3fd', '#5fdcff'].includes(colour)) : [],
    }));
  });
  let notes = await under();
  line.words.forEach((word, i) => {
    // Sung words are blue, the others white.
    const wanted = word.endMs <= 9000 ? '#5fdcff' : word.startMs >= 9000 ? '#e9f3fd' : null;
    if (wanted) assert.ok(notes[i].note.includes(wanted), `${word.text}: ${notes[i].note}`);
    assert.deepEqual(notes[i].gap, [], `after ${word.text}`);
  });
  // The singer's line is on them, and green: an octave lower is right.
  await emit(page, 'melody', { restart: true, now: 9, original, singer: own });
  await page.waitForTimeout(150);
  notes = await under();
  line.words.forEach((word, i) => assert.equal(notes[i].note.includes('#7dffb2'), word.endMs <= 9000, `${word.text}: ${notes[i].note}`));
  const count = (...colour) => page.locator('#melody').evaluate((c, wanted) => {
    const copy = Object.assign(document.createElement('canvas'), { width: c.width, height: c.height }).getContext('2d');
    copy.drawImage(c, 0, 0);
    const { data } = copy.getImageData(0, 0, c.width, c.height);
    let count = 0;
    for (let i = 0; i < data.length; i += 4) count += wanted.every((v, k) => data[i + k] === v) && data[i + 3] === 255;
    return count;
  }, colour);
  // Other notes than the song's are orange.
  await emit(page, 'melody', { restart: true, now: 9, original, singer: own.map(([t, p]) => [t, p + 3]) });
  await page.waitForTimeout(150);
  assert.ok((await count(0xff, 0xb0, 0x5c)) > 30 && (await count(0x7d, 0xff, 0xb2)) === 0);

  // While the song is paused, all of it stands still. When it plays, only the mark and the colours move.
  const look = () => page.locator('#melody').evaluate((c) => c.toDataURL());
  const still = await look();
  await page.waitForTimeout(400);
  assert.equal(await look(), still);
  await emit(page, 'song', song(9000));
  await emit(page, 'melody', { restart: true, now: 9, original, singer: [] });
  await page.waitForTimeout(400);
  assert.notEqual(await look(), still);
  notes = await under();
  assert.ok(notes.every(({ note }) => note.some((colour) => ['#e9f3fd', '#5fdcff'].includes(colour))), 'the notes are still above their words');
  // Skipping forgets the rest of the melody.
  await emit(page, 'song', song(9000, { playing: false }));
  await emit(page, 'melody', { cut: 99, now: null, original: [], singer: [] });
  await page.waitForTimeout(150);
  assert.equal(await count(0xe9, 0xf3, 0xfd), 0);

  // A line after a break is counted in with dots, and shown through the break.
  const late = [sampleLines[0], { startMs: 20000, text: 'After a long break' }];
  await emit(page, 'lyrics', { kind: 'synced', lines: late });
  await emit(page, 'melody', { restart: true, now: 12, original: [[20, 60], [20.5, 60]], singer: [] });
  await emit(page, 'song', song(12000, { playing: false }));
  await page.waitForTimeout(500);
  assert.equal(await currentLine(page), 'After a long break');
  assert.equal(await count(0x5f, 0xdc, 0xff), 0);
  await emit(page, 'song', song(18500, { playing: false }));
  await emit(page, 'melody', { now: 18.5, original: [], singer: [] });
  await page.waitForTimeout(300);
  assert.ok((await count(0x5f, 0xdc, 0xff)) > 40, 'two dots are lit');

  // Lyrics without times: the notes move past above them.
  await emit(page, 'lyrics', { kind: 'plain', text: 'Some words\nwithout times' });
  await page.waitForTimeout(150);
  const [moving, words] = [await box('#melody'), await box('#plain')];
  assert.ok(await page.locator('#melody').isVisible() && moving.bottom <= words.top + 1, JSON.stringify([moving, words]));
  await emit(page, 'lyrics', { kind: 'synced', lines: sampleLines });

  // A low window has room for the two lines only.
  await page.setViewportSize({ width: 420, height: 120 });
  await page.waitForTimeout(500);
  assert.equal(await page.locator('#melody').isVisible(), false);
  const low = await page.evaluate(() => [...document.querySelectorAll('.line')].filter((n) => n.style.opacity > 0).map((n) => n.getBoundingClientRect().toJSON()));
  assert.ok(low.length === 2 && low[0].top >= (await box('#title')).bottom - 1 && low[1].bottom <= 120, JSON.stringify(low));
  await page.setViewportSize({ width: 800, height: 180 });
  await page.waitForTimeout(300);
  await emit(page, 'song', song(9400, { playing: false }));
  await page.clock.install();
  await emit(page, 'rating', { title: 'Tide', score: 86, pitch: 91, sung: 94 });
  assert.equal(await page.locator('#rating').isVisible(), true);
  assert.equal(await page.locator('#lines').evaluate((n) => getComputedStyle(n).opacity), '0');
  assert.equal(await page.locator('#rating-head').textContent(), 'Great singing');
  assert.equal(await page.locator('#rating-detail').textContent(), 'Tide: 91% in tune. You sang 94% of it.');
  await emit(page, 'rating', { title: 'Tide', score: 92, pitch: 91, sung: 94, harmony: 6 });
  assert.equal(await page.locator('#rating-detail').textContent(), 'Tide: 91% in tune + 6% harmony. You sang 94% of it.');
  // It covers the lyrics only until something plays.
  await emit(page, 'singing', { on: true, score: null, hint: null });
  assert.equal(await said(), '92% Last song');
  await emit(page, 'singing', { on: true, score: null, hint: 'nice' });
  assert.equal(await said(), 'Sing along');
  await page.clock.fastForward(5000);
  assert.equal(await page.locator('#rating').isVisible(), true);
  await emit(page, 'song', song(9000));
  assert.equal(await page.locator('#rating').isVisible(), false);
  // A rating that comes before the end waits for the last line.
  const last = sampleLines.at(-1).startMs;
  await emit(page, 'song', song(last + 500));
  await emit(page, 'rating', { title: 'Tide', score: 86, pitch: 91, sung: 94 });
  assert.equal(await page.locator('#rating').isVisible(), false);
  await page.clock.fastForward(4000);
  assert.equal(await page.locator('#rating').isVisible(), true);
  await emit(page, 'song', { ...song(0), title: 'Another' });
  assert.equal(await page.locator('#rating').isVisible(), false);
  assert.equal(await page.locator('#lines').isVisible(), true);
  await emit(page, 'singing', { on: false, score: null, hint: null });
  assert.equal(await singing.isVisible(), false);
  assert.equal(await page.locator('#melody').isVisible(), false);
  assert.ok((await box('#stage')).left <= stage);
  await page.close();
});

await check('stopping after the last words asks for the rating', async () => {
  const page = await open('', { tauri: true });
  const last = sampleLines.at(-1).startMs;
  const asked = () => page.evaluate(() => window.__calls.splice(0).filter(([name]) => name === 'rate_song').length);
  await emit(page, 'lyrics', { kind: 'synced', lines: sampleLines });
  await emit(page, 'song', song(last - 3000));
  await emit(page, 'stopping', null);
  await emit(page, 'song', song(last - 2500, { playing: false }));
  assert.equal(await asked(), 0);
  await emit(page, 'song', song(last + 100));
  await emit(page, 'stopping', null);
  assert.equal(await asked(), 1);
  // The last words began only between the pause and hearing it.
  await emit(page, 'song', song(last + 200, { playing: false }));
  assert.equal(await asked(), 1);
  await page.close();
});

await check('a skip counts down to the sound', async () => {
  const page = await open('', { tauri: true });
  await emit(page, 'song', song(0, { playing: false }));
  const wait = page.locator('#waiting');
  const seconds = () => page.locator('#waiting-seconds').textContent();
  assert.ok(!(await wait.isVisible()));
  await emit(page, 'starting', 1500);
  assert.ok(await wait.isVisible());
  assert.equal(await page.locator('#lines').evaluate((n) => getComputedStyle(n).opacity), '0');
  assert.equal(await seconds(), '2');
  await page.waitForTimeout(700);
  assert.equal(await seconds(), '1');
  await emit(page, 'song', song(0));
  assert.ok(!(await wait.isVisible()));
  // Paused and resumed so soon that the pause itself is still to be heard.
  await emit(page, 'starting', 2500);
  assert.ok(!(await wait.isVisible()));
  await emit(page, 'song', song(700, { playing: false }));
  assert.ok(await wait.isVisible());
  assert.match(await seconds(), /^[23]$/);
  await page.waitForTimeout(1600);
  assert.equal(await seconds(), '1');
  await emit(page, 'song', song(700));
  assert.ok(!(await wait.isVisible()));
  // Lyrics that arrive during the wait are where they would be without it.
  const tops = () => page.locator('.line').evaluateAll((all) => all.map((n) => n.style.transform));
  const words = { kind: 'synced', lines: [timedLine(9000, 12000, 'one two three'), timedLine(13000, 15000, 'four five')] };
  await emit(page, 'song', song(0));
  await emit(page, 'lyrics', words);
  const usual = await tops();
  await emit(page, 'lyrics', { kind: 'loading' });
  await emit(page, 'song', song(0, { playing: false }));
  await emit(page, 'starting', 5000);
  await emit(page, 'lyrics', words);
  assert.ok(await wait.isVisible());
  assert.deepEqual(await tops(), usual);
  // It fits, also in a small window.
  await emit(page, 'song', song(700, { playing: false }));
  await emit(page, 'starting', 5000);
  for (const size of [{ width: 420, height: 120 }, { width: 800, height: 130 }]) {
    await page.setViewportSize(size);
    const cut = await page.evaluate(() => {
      const stage = document.getElementById('stage').getBoundingClientRect();
      return [...document.querySelectorAll('#waiting p')].filter((p) => {
        const box = p.getBoundingClientRect();
        return box.top < stage.top - 1 || box.bottom > stage.bottom + 1 || p.scrollHeight > p.clientHeight + 3;
      }).map((p) => p.id);
    });
    assert.deepEqual(cut, [], JSON.stringify(size));
  }
  await page.close();
});

await check('window resize and reduced motion', async () => {
  const page = await open('', { tauri: true, reducedMotion: 'reduce' });
  await emit(page, 'lyrics', { kind: 'synced', lines: [timedLine(0, 4000, 'one two three four')] });
  await emit(page, 'song', song(1500, { playing: false }));
  const { words } = await fills(page);
  assert.ok(words.every((w) => Math.abs(w.fraction - (w.start <= 1500 ? 1 : 0)) < 0.05), JSON.stringify(words));
  await page.setViewportSize({ width: 420, height: 120 });
  await page.waitForTimeout(200);
  assert.equal(await currentLine(page), 'one two three four');
  await page.close();
});

await check('no console errors in the whole run', async () => assert.deepEqual(errors, []));

await browser.close();
server.close();
console.log(failures ? `${failures} failed` : 'all passed');
process.exitCode = failures ? 1 : 0;
