// The only link to the app: Tauri when present, otherwise the browser demo.

import { sampleSong, sampleLines } from './sample.js';

/**
 * `onEvent(name, payload)` receives 'song', 'lyrics', 'overlay', 'singing', 'karaoke', 'melody', 'rating', 'stopping' and 'starting'.
 * Returns `invoke(command, args)`.
 */
export async function connect(onEvent) {
  const tauri = window.__TAURI__;
  if (!tauri) {
    const { startDemo } = await import('./demo.js');
    return startDemo(new URLSearchParams(location.search), onEvent);
  }

  const invoke = (command, args) =>
    tauri.core.invoke(command, args).catch((error) => console.warn(command, error));

  // What the app last said, kept while the sample song covers it.
  const real = {};
  let sample = null;

  const receive = (name, payload) => {
    real[name] = payload;
    if (!sample || !['song', 'lyrics'].includes(name)) onEvent(name, payload);
  };

  const setSample = (on) => {
    if (on === !!sample) return;
    if (!on) {
      clearInterval(sample);
      sample = null;
      onEvent('song', real.song ?? { kind: 'idle' });
      onEvent('lyrics', real.lyrics ?? { kind: 'none' });
      return;
    }
    const started = performance.now();
    const send = () =>
      onEvent('song', {
        kind: 'nowPlaying',
        ...sampleSong,
        positionMs: Math.round((performance.now() - started) % sampleSong.durationMs),
        playing: true,
      });
    send();
    onEvent('lyrics', { kind: 'synced', lines: sampleLines });
    sample = setInterval(send, 1000);
  };

  await Promise.all([
    ...['song', 'lyrics', 'overlay', 'singing', 'karaoke', 'melody', 'rating', 'stopping', 'starting'].map((name) =>
      tauri.event.listen(name, (event) => receive(name, event.payload))),
    tauri.event.listen('sample', (event) => setSample(event.payload === true)),
  ]);

  // Anything that arrived as an event while we asked is newer than the snapshot.
  const snapshot = await invoke('snapshot');
  for (const name of ['overlay', 'karaoke', 'song', 'lyrics', 'singing']) {
    if (snapshot?.[name] && !(name in real)) receive(name, snapshot[name]);
  }
  if (snapshot?.sample) setSample(true);
  return invoke;
}
