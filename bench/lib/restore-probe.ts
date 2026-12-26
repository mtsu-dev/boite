/** What the benches of a launch read in the page of a person who comes back to a long conversation. */
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';

/** The key typed. */
export const KEY = 'h';

/** Milliseconds from navigation start, null when it never happened within the run. */
export interface Marks {
  fcp: number | null;
  /** The first socket opened, and its first frame back: the hello's answer. */
  socket: number | null;
  hello: number | null;
  /** The first conversation of the list on screen. */
  rows: number | null;
  /** A message of the long conversation in the timeline. */
  transcript: number | null;
  /** Phone only: the launch drew the list, not the conversation, and the conversation's row was tapped. */
  list: number | null;
  /** The composer's field on screen and reachable: its centre in the viewport and not under another layer. */
  composer: number | null;
  /** The field took the focus: by itself on desktop, from the tap on a phone. */
  focus: number | null;
  /** The typed key's `input` event on the field. */
  typed: number | null;
  /** Send enabled with the typed key in the field: the machine's own page replaced the copy. */
  send: number | null;
  /** The store's `boite:ready` mark. */
  ready: number | null;
  /** Pixels, not a time: the farthest the field moved, up, down or sideways, after it was first reachable. */
  jump: number;
  /** Phone only: what the first tap aimed at the drawn field reached instead of it, by its test id. */
  missed: string | null;
  /** Whether the effort chip was on screen in the frame the field first was reachable; null when it never was. */
  chip: boolean | null;
  /** The longest the page's thread was held, a duration: in the whole run, and once Send was live. */
  held: number;
  heldLate: number;
  /** The conversation whose field the first input event left holding the key alone; null when it held more or none. */
  typedOn: string | null;
}
/** Installed before the page's own scripts on every document of the measured launch, or as early in it as a driver gets there. */
export const PROBE = `(() => {
  const marks = window.__restore = { rows: null, list: null, fcp: null, socket: null, hello: null, transcript: null, composer: null, focus: null, typed: null, send: null, ready: null, jump: 0, missed: null, chip: null, typedOn: null, held: 0, heldLate: 0 };
  const tasks = [];
  new PerformanceObserver(list => tasks.push(...list.getEntries())).observe({ type: 'longtask', buffered: true });
  const Native = WebSocket;
  window.WebSocket = class extends Native {
    constructor(...args) {
      super(...args);
      this.addEventListener('open', () => { marks.socket ??= performance.now(); });
      this.addEventListener('message', () => { marks.hello ??= performance.now(); });
    }
  };
  const field = () => document.querySelector('[data-testid="composer-input"]');
  const threadOf = (node) => node?.closest('[data-testid="composer"]')?.dataset.composerThread ?? null;
  document.addEventListener('input', (event) => {
    if (event.target !== field() || marks.typed !== null) return;
    marks.typed = performance.now();
    // A prefilled draft or another conversation's field would not count the key as taken where it had to be. The field
    // may take it before the transcript is drawn: what counts is the conversation it belongs to.
    marks.typedOn = event.target.value === ${JSON.stringify(KEY)} ? threadOf(event.target) : null;
  }, true);
  document.addEventListener('focusin', (event) => { if (event.target === field()) marks.focus ??= performance.now(); }, true);
  document.addEventListener('pointerdown', (event) => {
    if (marks.composer === null || marks.focus !== null || event.target === field()) return;
    marks.missed ??= event.target.closest?.('[data-testid]')?.dataset.testid ?? event.target.nodeName;
  }, true);
  // A message of the conversation the user can see: on a phone, not the one kept hidden under the list. Any of them: a tap
  // that reached Retry put an answer of its own at the end.
  const shown = () => [...document.querySelectorAll('[data-testid="timeline"] [data-mid]')].some(node => {
    if (!node.checkVisibility({ visibilityProperty: true })) return false;
    const box = node.getBoundingClientRect();
    return box.bottom > 0 && box.top < innerHeight && box.right > 0 && box.left < innerWidth;
  });
  const listed = () => [...document.querySelectorAll('[data-testid="thread-row"], [data-testid^="mobile-thread-thr_"]')].slice(0, 5).some(node => {
    const box = node.getBoundingClientRect();
    return box.height > 0 && box.bottom > 0 && box.top < innerHeight && box.right > 0 && box.left < innerWidth && node.checkVisibility({ visibilityProperty: true });
  });
  // On a phone the conversation's field is built under the list, and slides in from the side once a row is tapped.
  const reachable = (node) => {
    if (!node?.checkVisibility({ visibilityProperty: true })) return false;
    const box = node.getBoundingClientRect();
    const x = box.left + box.width / 2, y = box.top + box.height / 2;
    return x > 0 && x < innerWidth && y > 0 && y < innerHeight && node.contains(document.elementFromPoint(x, y));
  };
  // Read in each animation frame, where the layout is due anyway, so the probe forces none of its own. A state counts
  // from the start of the first frame that shows it, a paint's few milliseconds before that frame is on screen: a
  // message posted from the frame to time its end waited behind the page's own tasks, 30 ms late on a desktop.
  let drawnAt = null, lastAt = null;
  const frame = () => {
    const now = performance.now();
    if (marks.rows === null && listed()) marks.rows = now;
    if (marks.transcript === null && shown()) marks.transcript = now;
    if (marks.composer === null && reachable(field())) {
      marks.composer = now;
      marks.chip = !!document.querySelector('[data-testid="composer-effort"]')?.checkVisibility();
    }
    if (marks.focus === null && field() && document.activeElement === field()) marks.focus = now;
    const send = document.querySelector('[data-testid="composer-send"]');
    if (marks.typed !== null && marks.send === null && send && !send.disabled && field()?.value) marks.send = now;
    const ready = performance.getEntriesByName('boite:ready')[0];
    if (marks.ready === null && ready) marks.ready = ready.startTime;
    const paint = performance.getEntriesByName('first-contentful-paint')[0];
    if (marks.fcp === null && paint) marks.fcp = paint.startTime;
    // A field that moves once drawn takes a tap aimed at it somewhere else: the row under it changing height, say.
    if (marks.composer !== null) {
      const box = field()?.getBoundingClientRect();
      // A phone's conversation slides in from the side: its field counts from the first frame it stands still.
      if (box && !drawnAt && lastAt && Math.abs(box.left - lastAt.left) < 1) drawnAt = box;
      lastAt = box;
      if (box && drawnAt) marks.jump = Math.max(marks.jump, Math.round(Math.max(Math.abs(box.top - drawnAt.top), Math.abs(box.left - drawnAt.left))));
    }
    for (const task of tasks.splice(0)) {
      marks.held = Math.max(marks.held, task.duration);
      if (marks.send !== null && task.startTime > marks.send) marks.heldLate = Math.max(marks.heldLate, task.duration);
    }
    // On to the end of the run, what follows the key included: a late page can still move the field.
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
})()`;

/** Whether this device holds an encrypted page of `threadId` and a startup list (`lib/thread-snapshots.ts`). */
export const holds = (threadId: string) => `new Promise(resolve => {
  const request = indexedDB.open('boite-thread-snapshots-v1');
  request.onerror = () => resolve(false);
  request.onsuccess = () => {
    const db = request.result;
    if (!db.objectStoreNames.contains('meta')) { db.close(); resolve(false); return; }
    const keys = db.transaction('meta').objectStore('meta').getAllKeys();
    keys.onerror = () => { db.close(); resolve(false); };
    keys.onsuccess = () => {
      db.close();
      const names = keys.result.map(([, key]) => key);
      resolve(names.some(key => key.startsWith('transcript:') && key.endsWith(':${threadId}')) && names.some(key => key.startsWith('startup-list:')));
    };
  };
})`;

/**
 * Whether the browser wrote this device's key to its disk: Chrome keeps `localStorage` in memory for some seconds after
 * the page set it, a clean close included, and a browser closed sooner starts again on a page that asks to be paired.
 */
export function keptOnDisk(profile: string): boolean {
  const directory = join(profile, 'Default', 'Local Storage', 'leveldb');
  try {
    return readdirSync(directory).some((name) => /\.(log|ldb)$/.test(name) && readFileSync(join(directory, name)).includes('boite.core'));
  } catch {
    return false;
  }
}
