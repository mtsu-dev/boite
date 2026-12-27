import { ATTENTION_IDLE_MS } from '@boite/contracts';
import { REST_BEAT_MS } from './beat';
import { desktopShell } from './shell-platform';

/**
 * What the desktop shell knows and a page cannot: how long the whole system
 * has gone without a key or a mouse move (null where the OS does not say), and
 * whether the Boite window is the one in front. A webview's own focus and
 * visibility can stay true behind other windows or on a locked screen.
 */
export interface Presence { idleMs: number | null; foreground: boolean }
export type PresenceSource = () => Promise<Presence>;

/** How often the shell is asked while somebody looks at the page. */
export const PRESENCE_POLL_MS = 5_000;

/** What the desktop shell emits when its window gains or loses the focus. */
export const WINDOW_FOCUS_EVENT = 'window://focus';

const POINTER_THROTTLE_MS = 250;
const focusListeners = new Set<(focused: boolean) => void>();
let focusUnlisten: (() => void) | undefined;
let focusStarting = false;

export function watchShellFocus(focus: (focused: boolean) => void): () => void {
  focusListeners.add(focus);
  if (!focusUnlisten && !focusStarting) {
    focusStarting = true;
    void import('@tauri-apps/api/event')
      .then(({ listen }) => listen<boolean>(WINDOW_FOCUS_EVENT, ({ payload }) => {
        for (const listener of [...focusListeners]) listener(payload);
      }))
      .then((stop) => {
        focusStarting = false;
        if (focusListeners.size === 0) stop();
        else focusUnlisten = stop;
      }, () => { focusStarting = false; });
  }
  return () => {
    focusListeners.delete(focus);
    if (focusListeners.size === 0 && focusUnlisten) {
      const stop = focusUnlisten;
      focusUnlisten = undefined;
      stop();
    }
  };
}

const readShellPresence: PresenceSource = async () => {
  const { invoke } = await import('@tauri-apps/api/core');
  return invoke<Presence>('user_presence');
};

export function shellPresence(): PresenceSource | null {
  if (typeof window === 'undefined' || !desktopShell()) return null;
  return readShellPresence;
}

interface Subscriber {
  idleMs: number;
  report: (attentive: boolean) => void;
  active: (at: number) => void;
  current: boolean | null;
  timer: ReturnType<typeof setTimeout> | undefined;
}

interface AttentionHub {
  add(sub: Subscriber): () => void;
}

const sourceHubs = new WeakMap<PresenceSource, AttentionHub>();
let pageHub: AttentionHub | null = null;

function createHub(initialSource: PresenceSource | null, onEmpty: () => void): AttentionHub {
  const subscribers = new Set<Subscriber>();
  let usedAt = Date.now();
  let native: Presence | null = null;
  let source = initialSource;
  let poll: ReturnType<typeof setInterval> | undefined;
  let pace = 0;
  let settle: ReturnType<typeof setTimeout> | undefined;
  let askGen = 0;
  let stopped = false;

  const set = (sub: Subscriber, attentive: boolean) => {
    if (attentive !== sub.current) {
      sub.current = attentive;
      sub.report(attentive);
      keepPoll();
    }
  };

  const checkOne = (sub: Subscriber) => {
    clearTimeout(sub.timer);
    sub.timer = undefined;
    const idle = Date.now() - usedAt;
    const front = native ? native.foreground : document.hasFocus();
    const attentive = document.visibilityState === 'visible' && front && idle < sub.idleMs;
    if (attentive) sub.timer = setTimeout(() => checkOne(sub), sub.idleMs - idle);
    set(sub, attentive);
  };

  const checkAll = () => {
    for (const sub of [...subscribers]) checkOne(sub);
    keepPoll();
  };

  const allAttentive = () => {
    for (const sub of subscribers) if (!sub.current) return false;
    return subscribers.size > 0;
  };

  // Cheap while attentive: the idle timer reads the time of the latest use.
  const use = (at: number) => {
    usedAt = Math.max(usedAt, at);
    for (const sub of [...subscribers]) {
      if (!sub.current) checkOne(sub);
      if (sub.current) sub.active(usedAt);
    }
  };
  const used = (event: Event) => {
    // A key or a press reached a page the shell last saw behind another window: it has come in front since. The
    // wheel says nothing of it, Windows turns it for the window under the pointer.
    if (native && !native.foreground && event.type !== 'wheel') ask();
    use(Date.now());
  };
  // WebKit sends a pointermove to a resting pointer whenever the page moves under it (a clock's tick, a
  // scroll): only a pointer that left its place is use, or a PC left alone over the window never rests.
  let pointer = '';
  const moved = (event: Event) => {
    const { screenX, screenY } = event as MouseEvent;
    const at = `${screenX},${screenY}`;
    if (at === pointer) return;
    pointer = at;
    const now = Date.now();
    if (now - usedAt < POINTER_THROTTLE_MS && allAttentive()) return;
    use(now);
  };

  const stopPoll = () => {
    clearInterval(poll);
    pace = 0;
  };
  // The window's focus events and the page's own input tell of a return at once; the poll only covers what neither says.
  const keepPoll = () => {
    if (!source || document.visibilityState !== 'visible') return stopPoll();
    const next = [...subscribers].some((sub) => sub.current) ? PRESENCE_POLL_MS : REST_BEAT_MS;
    if (next === pace) return;
    clearInterval(poll);
    pace = next;
    poll = setInterval(ask, pace);
  };

  // Leaving the page may give no visibility change before iOS suspends it.
  const leaving = () => {
    clearTimeout(settle);
    settle = undefined;
    for (const sub of [...subscribers]) {
      clearTimeout(sub.timer);
      sub.timer = undefined;
      set(sub, false);
    }
    stopPoll();
  };

  const ask = () => {
    if (!source || document.visibilityState !== 'visible') return;
    const req = ++askGen;
    source().then((value) => {
      if (stopped || req !== askGen) return;
      native = value;
      // The system's last input covers the page's own, and can be older than the last poll thought.
      if (value.idleMs !== null) usedAt = Date.now() - value.idleMs;
      for (const sub of [...subscribers]) {
        checkOne(sub);
        if (sub.current) sub.active(usedAt);
      }
    }, () => {
      if (stopped || req !== askGen) return;
      // An older shell without the command: the page's own signals stand.
      source = null;
      native = null;
      clearTimeout(settle);
      settle = undefined;
      checkAll();
    });
  };

  const shown = () => {
    checkAll();
    if (document.visibilityState === 'visible') ask();
    else {
      clearTimeout(settle);
      settle = undefined;
    }
  };

  const activated = () => {
    clearTimeout(settle);
    settle = undefined;
    if (native) native = { ...native, foreground: true };
    shown();
  };

  // The system may still name this window in front while the switch runs.
  const deactivated = () => {
    shown();
    clearTimeout(settle);
    settle = source && document.visibilityState === 'visible' ? setTimeout(ask, 400) : undefined;
  };

  const inputs = ['pointerdown', 'keydown', 'wheel', 'touchstart'] as const;
  const stopFocus = source ? watchShellFocus((focused) => { if (focused) activated(); else deactivated(); }) : undefined;
  document.addEventListener('visibilitychange', shown);
  document.addEventListener('resume', checkAll);
  document.addEventListener('freeze', leaving);
  window.addEventListener('focus', activated);
  window.addEventListener('blur', deactivated);
  window.addEventListener('pageshow', shown);
  for (const name of inputs) window.addEventListener(name, used, { capture: true, passive: true });
  window.addEventListener('pointermove', moved, { capture: true, passive: true });
  window.addEventListener('pagehide', leaving);
  ask();

  const destroy = () => {
    if (stopped) return;
    stopped = true;
    clearTimeout(settle);
    stopPoll();
    stopFocus?.();
    document.removeEventListener('visibilitychange', shown);
    document.removeEventListener('resume', checkAll);
    document.removeEventListener('freeze', leaving);
    window.removeEventListener('focus', activated);
    window.removeEventListener('blur', deactivated);
    window.removeEventListener('pageshow', shown);
    for (const name of inputs) window.removeEventListener(name, used, { capture: true });
    window.removeEventListener('pointermove', moved, { capture: true });
    window.removeEventListener('pagehide', leaving);
    onEmpty();
  };

  return {
    add(sub) {
      subscribers.add(sub);
      checkOne(sub);
      let removed = false;
      return () => {
        if (removed) return;
        removed = true;
        clearTimeout(sub.timer);
        sub.timer = undefined;
        subscribers.delete(sub);
        if (subscribers.size === 0) destroy();
      };
    },
  };
}

/**
 * Whether the user is looking at this page now: shown, in front and used in
 * the last `ATTENTION_IDLE_MS`. A phone app in the background or locked, a
 * desktop window behind another one and a PC nobody touches all say no; in the
 * desktop shell, use means any key or mouse move on the system. The core holds
 * back push about the conversation an attentive page shows (`threads.focus`).
 * Calls `report` with the first answer and each change, and `active` with the
 * time of each use while attentive; returns the way to stop. `idleMs` is how
 * long without use ends the attention.
 *
 * The shell's window events (`WINDOW_FOCUS_EVENT`) and the page's focus ask
 * the shell again at once: a window brought to front counts as in front until
 * the answer says otherwise, so what waits on attention resumes with no lag;
 * one sent behind is asked again once the switch is over.
 */
export function watchAttention(
  report: (attentive: boolean) => void,
  active: (at: number) => void = () => {},
  presence: PresenceSource | null = shellPresence(),
  idleMs: number = ATTENTION_IDLE_MS,
): () => void {
  let hub: AttentionHub;
  if (presence) {
    const existing = sourceHubs.get(presence);
    if (existing) hub = existing;
    else {
      hub = createHub(presence, () => { if (sourceHubs.get(presence) === hub) sourceHubs.delete(presence); });
      sourceHubs.set(presence, hub);
    }
  } else {
    hub = pageHub ?? (pageHub = createHub(null, () => { if (pageHub === hub) pageHub = null; }));
  }
  return hub.add({ idleMs, report, active, current: null, timer: undefined });
}
