// The corner bead and the resize edges.

const DRAG_THRESHOLD = 4;

export function setupHandle(handle, edges, invoke) {
  // One step in flight at a time. The app reads the cursor itself, so a step
  // carries no position and none is lost by skipping some.
  function send(state) {
    if (state.busy || !state.next) return;
    state.next = false;
    state.busy = true;
    state.chain = Promise.resolve(invoke('resize_step'))
      .finally(() => ((state.busy = false), send(state)));
  }
  function begin(id, command, args) {
    const state = { id, next: false, busy: true };
    state.chain = Promise.resolve(invoke(command, args)).finally(() => ((state.busy = false), send(state)));
    return state;
  }
  async function finish(state) {
    // Wait for queued moves so that resize_end is last.
    let last;
    do { last = state.chain; await last; } while (last !== state.chain);
    invoke('resize_end');
  }

  let press = null;
  let drag = null;

  handle.addEventListener('pointerdown', (event) => {
    if (event.button !== 0 || event.ctrlKey) return; // ctrl-click is a right-click on Mac
    press = { id: event.pointerId, x: event.screenX, y: event.screenY };
    handle.setPointerCapture(event.pointerId);
  });
  handle.addEventListener('pointermove', (event) => {
    if (press?.id !== event.pointerId) return;
    if (Math.hypot(event.screenX - press.x, event.screenY - press.y) <= DRAG_THRESHOLD) return;
    press = null;
    if (/Mac/.test(navigator.platform)) {
      drag = begin(event.pointerId, 'move_begin');
      return;
    }
    handle.releasePointerCapture(event.pointerId); // the system takes the pointer from here
    invoke('start_drag');
  });
  handle.addEventListener('pointerup', (event) => {
    if (press?.id !== event.pointerId) return;
    press = null;
    invoke('toggle_resizing');
  });
  handle.addEventListener('pointercancel', () => (press = null));
  handle.addEventListener('pointermove', (event) => {
    if (drag?.id !== event.pointerId) return;
    drag.next = true;
    send(drag);
  });
  for (const name of ['pointerup', 'pointercancel', 'lostpointercapture']) {
    handle.addEventListener(name, (event) => {
      if (drag?.id !== event.pointerId) return;
      finish(drag);
      drag = null;
    });
  }
  handle.addEventListener('contextmenu', () => {
    press = null;
    invoke('next_corner');
  });

  for (const zone of edges) {
    let resize = null;
    zone.addEventListener('pointerdown', (event) => {
      if (event.button !== 0 || resize) return;
      zone.setPointerCapture(event.pointerId);
      resize = begin(event.pointerId, 'resize_begin', { edge: zone.dataset.edge });
    });
    zone.addEventListener('pointermove', (event) => {
      if (resize?.id !== event.pointerId) return;
      resize.next = true;
      send(resize);
    });
    const end = (event) => {
      if (resize?.id !== event.pointerId) return;
      finish(resize);
      resize = null;
    };
    zone.addEventListener('pointerup', end);
    zone.addEventListener('pointercancel', end);
    zone.addEventListener('lostpointercapture', end);
  }
}
