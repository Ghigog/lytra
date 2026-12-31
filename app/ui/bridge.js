// The only link to the app: Tauri when present, otherwise the browser demo.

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

  const real = {};

  const receive = (name, payload) => {
    real[name] = payload;
    onEvent(name, payload);
  };

  await Promise.all(['song', 'lyrics', 'overlay', 'singing', 'karaoke', 'melody', 'rating', 'stopping', 'starting'].map((name) =>
    tauri.event.listen(name, (event) => receive(name, event.payload))));

  // Anything that arrived as an event while we asked is newer than the snapshot.
  const snapshot = await invoke('snapshot');
  for (const name of ['overlay', 'karaoke', 'song', 'lyrics', 'singing']) {
    if (snapshot?.[name] && !(name in real)) receive(name, snapshot[name]);
  }
  return invoke;
}
