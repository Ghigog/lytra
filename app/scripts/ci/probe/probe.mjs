// Temporary: what Chrome tells macOS about the position of a song.
import puppeteer from 'puppeteer-core';
import http from 'node:http';
import { spawn } from 'node:child_process';
import readline from 'node:readline';
const res = process.argv[2], t0 = Date.now();
const log = (...a) => console.log(((Date.now() - t0) / 1000).toFixed(2).padStart(7), ...a);
const secs = 90, rate = 8000, n = secs * rate, wav = Buffer.alloc(44 + n * 2);
wav.write('RIFF', 0); wav.writeUInt32LE(36 + n * 2, 4); wav.write('WAVEfmt ', 8); wav.writeUInt32LE(16, 16);
wav.writeUInt16LE(1, 20); wav.writeUInt16LE(1, 22); wav.writeUInt32LE(rate, 24); wav.writeUInt32LE(rate * 2, 28);
wav.writeUInt16LE(2, 32); wav.writeUInt16LE(16, 34); wav.write('data', 36); wav.writeUInt32LE(n * 2, 40);
for (let i = 0; i < n; i++) wav.writeInt16LE(Math.round(3000 * Math.sin(i / 3)), 44 + i * 2);
const page1 = `<title>one</title><audio id=a></audio><script>
const meta = (extra) => navigator.mediaSession.metadata = new MediaMetadata({ title: 'Probe Song', artist: 'Probe', album: 'A', ...extra });
fetch('/a.wav').then(r => r.blob()).then(b => { a.src = URL.createObjectURL(b); meta({}); window.ready = 1; });
</script>`;
http.createServer((q, r) => {
  if (q.url === '/a.wav') return r.end(wav);
  r.setHeader('content-type', 'text/html'); r.end(page1);
}).listen(8123);
const adapter = spawn('/usr/bin/perl', [res + '/mediaremote-adapter.pl', res + '/MediaRemoteAdapter.framework', 'stream', '--no-diff', '--no-artwork', '--micros', '--debounce=100'], { env: { ...process.env, LYTRA_PROBE: '1' } });
let audio = null;
readline.createInterface({ input: adapter.stdout }).on('line', async (l) => {
  const p = JSON.parse(l).payload;
  const real = audio ? await audio.evaluate(() => document.getElementById('a').currentTime).catch(() => -1) : -1;
  const el = p.elapsedTimeMicros / 1e6, ts = p.timestampEpochMicros / 1000, now = Date.now();
  log(`title=${p.title} playing=${p.playing} rate=${p.playbackRate} elapsed=${el} date=${((p.playbackDateEpochMicros / 1000 - t0) / 1000).toFixed(2)} stamped=${((ts - t0) / 1000).toFixed(2)} implied=${(el + (now - ts) / 1000).toFixed(2)} real=${real.toFixed?.(2)}`);
});
const watch = spawn(process.argv[3], ['170', res]);
readline.createInterface({ input: watch.stdout }).on('line', async (l) => {
  const real = audio ? await audio.evaluate(() => document.getElementById('a').currentTime).catch(() => -1) : -1;
  log('        LYTRA ' + l + ' real=' + real.toFixed(2));
});
adapter.stderr.on('data', (d) => log('ERR ' + d));
const wait = (s) => new Promise((r) => setTimeout(r, s * 1000));
const browser = await puppeteer.launch({ executablePath: '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', headless: false, args: ['--autoplay-policy=no-user-gesture-required', '--no-first-run'] });
log(await browser.version());
audio = (await browser.pages())[0];
await audio.goto('http://localhost:8123/'); await audio.waitForFunction('window.ready');
const js = async (what, f, s = 3) => { log('--- ' + what); await audio.evaluate(f); await wait(s); };
await js('play', () => { a.play(); }, 4);
await js('same metadata again', () => meta({}));
await js('artwork changes', () => meta({ artwork: [{ src: 'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==' }] }));
await js('album changes', () => meta({ album: 'B' }));
log('--- new tab in front'); const other = await browser.newPage(); await other.goto('http://localhost:8123/'); await other.waitForFunction('window.ready'); await other.evaluate(() => { meta({ title: 'Other Tab' }); a.play(); }); await wait(4); log('--- other tab closes'); await other.close(); await wait(3);
log('--- back to the song'); await audio.bringToFront(); await wait(3);
await js('seek to 30', () => { a.currentTime = 30; });
await js('album changes', () => meta({ album: 'C' }));
await js('restart from 0', () => { a.currentTime = 0; }, 4);
await js('album changes', () => meta({ album: 'D' }));
await js('pause', () => a.pause());
await js('resume', () => { a.play(); });
await js('loop round', () => { a.loop = true; a.currentTime = 86; }, 7);
log('done'); adapter.kill(); watch.kill(); await browser.close(); process.exit(0);
