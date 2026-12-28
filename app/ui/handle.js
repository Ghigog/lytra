// The corner bead and the resize edges.

const DRAG_THRESHOLD = 4;

export function setupHandle(handle, edges, invoke) {
  let press = null;

  handle.addEventListener('pointerdown', (event) => {
    if (event.button !== 0 || event.ctrlKey) return; // ctrl-click is a right-click on Mac
    press = { id: event.pointerId, x: event.screenX, y: event.screenY };
    handle.setPointerCapture(event.pointerId);
  });
  handle.addEventListener('pointermove', (event) => {
    if (press?.id !== event.pointerId) return;
    if (Math.hypot(event.screenX - press.x, event.screenY - press.y) <= DRAG_THRESHOLD) return;
    press = null; // the system takes the pointer from here
    handle.releasePointerCapture(event.pointerId);
    invoke('start_drag');
  });
  handle.addEventListener('pointerup', (event) => {
    if (press?.id !== event.pointerId) return;
    press = null;
    invoke('toggle_resizing');
  });
  handle.addEventListener('pointercancel', () => (press = null));
  handle.addEventListener('contextmenu', () => {
    press = null;
    invoke('next_corner');
  });

  for (const zone of edges) {
    let resize = null;
    zone.addEventListener('pointerdown', (event) => {
      if (event.button !== 0 || resize) return;
      zone.setPointerCapture(event.pointerId);
      const state = { id: event.pointerId, x: event.screenX, y: event.screenY, next: null, busy: true };
      resize = state;
      state.chain = Promise.resolve(invoke('resize_begin', { edge: zone.dataset.edge }))
        .finally(() => ((state.busy = false), send(state)));
    });
    // One resize_by in flight at a time; only the newest pointer position matters.
    function send(state) {
      if (state.busy || !state.next) return;
      const delta = state.next;
      state.next = null;
      state.busy = true;
      state.chain = Promise.resolve(invoke('resize_by', delta))
        .finally(() => ((state.busy = false), send(state)));
    }
    const move = (event) => {
      resize.next = { dx: Math.round(event.screenX - resize.x), dy: Math.round(event.screenY - resize.y) };
      send(resize);
    };
    zone.addEventListener('pointermove', (event) => {
      if (resize?.id === event.pointerId) move(event);
    });
    const end = async (event) => {
      if (resize?.id !== event.pointerId) return;
      const state = resize;
      resize = null;
      // Wait for queued moves so that resize_end is last.
      let last;
      do { last = state.chain; await last; } while (last !== state.chain);
      invoke('resize_end');
    };
    zone.addEventListener('pointerup', end);
    zone.addEventListener('pointercancel', end);
    zone.addEventListener('lostpointercapture', end);
  }
}
