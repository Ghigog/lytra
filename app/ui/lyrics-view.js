// Draws the lyric column. Only transform and opacity ever animate.

import { segmentLine } from './timeline.js';

const SMALL = 0.68;
/** A line that is sung is shrunk at most this far to stay on one row. */
const ONE_ROW = 0.62;
const RTL = /^[^\p{L}]*[\p{Script=Arabic}\p{Script=Hebrew}\p{Script=Syriac}\p{Script=Thaana}\p{Script=Nko}]/u;
// Scripts that are written without spaces may break between any two words.
const UNSPACED = /[\p{Script=Han}\p{Script=Hiragana}\p{Script=Katakana}\p{Script=Thai}\p{Script=Lao}\p{Script=Khmer}]/u;

const el = (tag, className, text) => {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
};
const direction = (text, fallback = 'ltr') => (RTL.test(text) ? 'rtl' : /\p{L}/u.test(text) ? 'ltr' : fallback);

export function createLyricsView(box) {
  const reduced = matchMedia('(prefers-reduced-motion: reduce)');
  let lines = [];
  let nodes = new Map(); // line index -> element
  let current = null; // last index shown
  let animations = [];
  let focus = false; // only the line that is sung and the next one
  let stops = new Map(); // line index -> where its words are

  function build(index) {
    const line = lines[index];
    const node = el('div', 'line');
    node.dataset.index = index;
    node.dir = direction(line.text);
    const inner = el('div', 'line-text');
    if (line.words?.length) {
      node.classList.add('has-words');
      let group = null;
      for (const segment of segmentLine(line.text, line.words)) {
        const attached = /[「『（【《〈]$/u.test(group?.textContent ?? '') && !segment.sep;
        if (segment.sep || !group || (UNSPACED.test(segment.text) && !attached)) {
          if (segment.sep) inner.append(segment.sep);
          group = el('span', 'group');
          inner.append(group);
        }
        const word = el('span', 'word');
        word.dir = direction(segment.text, node.dir);
        word.dataset.start = segment.startMs ?? '';
        word.dataset.end = segment.endMs ?? '';
        const clip = el('span', 'clip');
        clip.setAttribute('aria-hidden', 'true');
        clip.append(el('span', 'ink', segment.text));
        word.append(el('span', 'base', segment.text), clip);
        group.append(word);
      }
    } else {
      inner.textContent = line.text.trim() || '♪';
    }
    node.append(inner);
    box.append(node);
    node.classList.add('current'); // measure at the current line's width
    fit(node);
    node.classList.remove('current');
    nodes.set(index, node);
    return node;
  }

  /** Shrinks a long line a little, never so far that it stops being the biggest. */
  function fit(node) {
    const base = parseFloat(getComputedStyle(node).fontSize);
    const limit = () => Math.min(box.clientHeight * 0.92, parseFloat(getComputedStyle(node).lineHeight) * 2.2);
    let size = base;
    if (focus) {
      // The notes are drawn above the words, which takes one row.
      const row = () => parseFloat(getComputedStyle(node).lineHeight) * 1.5;
      while (node.offsetHeight > row() && size > Math.max(13, base * ONE_ROW)) {
        size -= 1;
        node.style.fontSize = `${size}px`;
      }
      if (node.offsetHeight > row()) node.style.fontSize = '', (size = base);
    }
    while (node.offsetHeight > limit() && size > Math.max(13, base * 0.75)) {
      size -= 1;
      node.style.fontSize = `${size}px`;
    }
    if (node.offsetHeight > box.clientHeight) {
      const row = parseFloat(getComputedStyle(node).lineHeight);
      const text = node.querySelector('.line-text');
      text.style.maxHeight = `${Math.floor(box.clientHeight / row) * row}px`;
      text.style.overflow = 'hidden';
    }
  }

  /** Where every built line goes when `index` is the current one. */
  function layout(index) {
    const places = new Map();
    // The current line is laid out narrower, so set that before measuring.
    for (const [i, node] of nodes) node.classList.toggle('current', i === index);
    const anchor = Math.max(index, 0);
    const main = nodes.get(anchor);
    if (!main) return places;
    const gap = Math.max(2, parseFloat(getComputedStyle(box).fontSize) * 0.16);
    const scaleOf = (i) => (i === index ? 1 : SMALL);
    const heightOf = (i) => nodes.get(i).offsetHeight * scaleOf(i);
    // Before the first line, it waits just below the middle.
    let top = focus ? 0 : index < 0 ? box.clientHeight * 0.55 : (box.clientHeight - heightOf(anchor)) / 2;
    // With little room, the next line matters more than the one before.
    if (index >= 0 && nodes.has(anchor + 1)) {
      const highest = box.clientHeight - heightOf(anchor) - gap - heightOf(anchor + 1);
      if (highest >= 0) top = Math.min(top, highest);
    }
    places.set(anchor, top);
    for (let i = anchor - 1, y = top; nodes.has(i); i--) places.set(i, (y -= heightOf(i) + gap));
    for (let i = anchor + 1, y = top + heightOf(anchor) + gap; nodes.has(i); i++) {
      places.set(i, y);
      y += heightOf(i) + gap;
    }
    return places;
  }

  function place(index, places) {
    for (const [i, y] of places) {
      const node = nodes.get(i);
      const distance = Math.abs(i - Math.max(index, 0));
      node.style.transform = `translateY(${Math.round(y)}px) scale(${i === index ? 1 : SMALL})`;
      node.style.opacity = i === index ? 1 : Math.max(0.88, 1 - 0.06 * distance);
      if (focus && i !== index) node.style.opacity = i === index + 1 ? 0.8 : 0;
      // A line that would be cut in half is hidden rather than shown sliced.
      const height = node.offsetHeight * (i === index ? 1 : SMALL);
      const visible = Math.min(y + height, box.clientHeight) - Math.max(y, 0);
      if (i !== index && visible < height * 0.94) node.style.opacity = 0;
    }
  }

  function stopWords() {
    for (const animation of animations) animation.cancel();
    animations = [];
  }

  /** Times the word fill of `node` from the song position, so it is never "started late". */
  function fill(node, position, playing) {
    stopWords();
    const origin = performance.now() - position; // same time base as document.timeline
    for (const word of node.querySelectorAll('.word')) {
      if (word.dataset.start === '') continue; // not timed yet
      const start = Number(word.dataset.start);
      const timing = {
        delay: start,
        duration: Math.max(1, Number(word.dataset.end) - start),
        easing: reduced.matches ? 'steps(1, jump-start)' : 'linear',
        fill: 'both',
      };
      const from = word.dir === 'rtl' ? 100 : -100;
      for (const [part, offset] of [['.clip', from], ['.ink', -from]]) {
        const animation = word.querySelector(part).animate(
          [{ transform: `translateX(${offset}%)` }, { transform: 'translateX(0%)' }], timing);
        if (playing) {
          animation.startTime = origin;
        } else {
          animation.pause();
          animation.currentTime = position;
        }
        animations.push(animation);
      }
    }
  }

  return {
    setLines(next) {
      stopWords();
      lines = next;
      nodes = new Map();
      stops = new Map();
      current = null;
      box.replaceChildren();
    },

    /** Takes the times of the words again from the lines, which were moved or timed since they were drawn. */
    retime() {
      stops = new Map();
      for (const [index, node] of nodes) {
        const words = lines[index].words ?? [];
        node.querySelectorAll('.word').forEach((word, i) => {
          word.dataset.start = words[i]?.startMs ?? '';
          word.dataset.end = words[i]?.endMs ?? '';
        });
      }
    },

    /** Shows only the line that is sung and the one after it, from the top. */
    setFocus(on) {
      if (on === focus) return;
      focus = on;
      this.setLines(lines);
    },

    /**
     * Where the words of line `index` are, as `[milliseconds, pixels from the left of the box]` in order,
     * or null if they have no times or are on more than one row.
     */
    stops(index) {
      if (!stops.has(index)) {
        const node = nodes.get(index);
        if (!node) return null;
        const words = [...node.querySelectorAll('.word')];
        const tops = new Set(words.map((word) => word.offsetTop));
        const rtl = node.dir === 'rtl';
        const timed = words.filter((word) => word.dataset.start !== '');
        let places = null;
        if (words.length && tops.size === 1 && !rtl) {
          places = timed.flatMap((word) => [[Number(word.dataset.start), node.offsetLeft + word.offsetLeft], [Number(word.dataset.end), node.offsetLeft + word.offsetLeft + word.offsetWidth]]);
          // Until its first word is timed, there is nowhere to draw a note.
          if (!timed.length) places = [[lines[index].startMs, node.offsetLeft + words[0].offsetLeft]];
        }
        stops.set(index, places);
      }
      return stops.get(index);
    },

    /** `retime` redoes the word fill after a seek, pause or resume. */
    show(index, position, playing, retime) {
      if (!lines.length) return;
      const changed = index !== current;
      if (changed) {
        const jump = current === null || Math.abs(index - current) > 2;
        if (jump) box.replaceChildren(), (nodes = new Map());
        stops = new Map();
        const rows = box.clientHeight / (parseFloat(getComputedStyle(box).fontSize) * SMALL * 1.3);
        const reach = Math.min(10, Math.ceil(rows / 2) + 2);
        const anchor = Math.max(index, 0);
        const first = Math.max(0, anchor - reach), last = Math.min(lines.length - 1, anchor + reach);
        for (const [i, node] of nodes) if (i < first - 1 || i > last) node.remove(), nodes.delete(i);
        const added = [];
        for (let i = first; i <= last; i++) if (!nodes.has(i)) added.push(build(i));
        // Lines that just entered start where the old view would have had them.
        if (!jump && added.length) {
          const before = layout(current);
          for (const node of added) {
            const y = before.get(Number(node.dataset.index));
            if (y !== undefined) node.style.transform = `translateY(${y}px) scale(${SMALL})`;
            node.style.opacity = 0;
          }
          box.offsetHeight; // apply the starting point before transitioning
        }
        box.classList.toggle('jump', jump);
        if (jump) box.offsetHeight;
        place(index, layout(index));
        current = index;
      }
      if (changed || retime) {
        const node = nodes.get(index);
        if (node?.classList.contains('has-words')) fill(node, position, playing);
        else stopWords();
      }
    },

    /** Lay out again after the window changes size. */
    reset() {
      this.setLines(lines);
    },
  };
}
