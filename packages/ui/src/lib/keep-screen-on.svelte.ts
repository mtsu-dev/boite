/**
 * Keep the screen on while the open conversation works: a switch of this
 * device, off until turned on (Settings, General, In the conversation). The
 * machine that runs the agents has its own hold (`packages/core/src/keep-awake.ts`),
 * which keeps that machine awake but never this screen.
 *
 * The app says what it shows (`want`): true while it is in front, connected to
 * the open conversation's machine, shows that conversation, and the
 * conversation or one of its delegated agents works (`conversationWorks`).
 * The hold is taken on the first true and given back on the first false, so a
 * burst of status events asks nothing more.
 *
 * Two locks: the Android app sets its window's keep-screen-on flag through a
 * port only its main frame gets (`KeepScreen.kt`, `window.BoiteScreen`), since
 * Android's WebView grants no screen wake lock; a browser or an installed web
 * app on a secure page uses the Screen Wake Lock API. The desktop app holds
 * nothing: its own machine already has the hold above.
 *
 * A device may refuse (battery saver, a low battery, a policy): the switch
 * then says so, and nothing asks again until the app wants the hold anew, when
 * work starts or the app comes back in front. A browser lets the lock go by
 * itself when the page hides; it is taken again on the page's return. One
 * that takes it back from a visible page (battery saver turned on meanwhile)
 * reads as a refusal.
 *
 * A delegated agent stopped on a card or only watching a PR lets the screen sleep. A machine whose core
 * predates `WorkingChildren.blocked` reports its children without it: they
 * then count as working, and the screen stays lit while they wait.
 */
import type { ThreadId, ThreadSummary, WorkingChildren } from '@boite/contracts';
import { desktopShell, mobileApp } from './shell-platform';

export const KEEP_SCREEN_ON_STORAGE_KEY = 'boite.keepScreenOn';

/** Why the device let a hold go: the page hid, or it took the hold back from a visible page. */
export type ScreenLoss = 'hidden' | 'taken';

/** One way to hold the screen lit: `acquire` resolves with what gives it back, rejects when the device refuses, and calls `lost` when the device lets it go by itself. */
export interface ScreenLock {
  acquire(lost: (why: ScreenLoss) => void): Promise<() => void>;
}

/** What `KeepScreen.kt` serves as `window.BoiteScreen`: a port the app's main frame alone gets, which takes `on` and `off`. */
export type AndroidScreenPort = { postMessage(message: string): void };

export function androidScreenLock(port: AndroidScreenPort): ScreenLock {
  // The flag is the window's and outlives a reload: a new page starts by clearing what the page before it may have left on.
  port.postMessage('off');
  return {
    async acquire() {
      port.postMessage('on');
      return () => port.postMessage('off');
    }
  };
}

export function webScreenLock(wakeLock: WakeLock): ScreenLock {
  return {
    async acquire(lost) {
      const sentinel = await wakeLock.request('screen');
      let ours = true;
      sentinel.addEventListener('release', () => {
        if (!ours) return;
        ours = false;
        lost(document.visibilityState === 'hidden' ? 'hidden' : 'taken');
      }, { once: true });
      return () => {
        if (!ours) return;
        ours = false;
        void sentinel.release().catch(() => {});
      };
    }
  };
}

/** The lock this device has, or null: the desktop app, an Android app without the port (an older APK or WebView), a plain `http:` page or a browser without the API. */
export function deviceScreenLock(): ScreenLock | null {
  if (typeof window === 'undefined' || desktopShell()) return null;
  if (mobileApp()) {
    const port = (window as { BoiteScreen?: AndroidScreenPort }).BoiteScreen;
    return typeof port?.postMessage === 'function' ? androidScreenLock(port) : null;
  }
  const wakeLock = window.isSecureContext ? navigator.wakeLock : undefined;
  return typeof wakeLock?.request === 'function' ? webScreenLock(wakeLock) : null;
}

/**
 * Whether the open conversation works: its turn runs or waits for a slot, its
 * wake after background work is due, or one of its delegated agents is at
 * work. A card waiting for the user, on it or on a child, is the user's turn:
 * the screen may sleep, as the machine may (`keep-awake.ts`). An agent that
 * asks without stopping still works.
 */
export function conversationWorks(thread: Pick<ThreadSummary, 'status'> & Partial<Pick<ThreadSummary, 'backgroundWait'>> | null, children: WorkingChildren | null): boolean {
  if (thread === null) return false;
  return thread.status === 'running' || thread.status === 'queued' || thread.backgroundWait?.state === 'waiting'
    || (children !== null && children.count - (children.blocked ?? 0) - (children.watching ?? 0) > 0);
}

/** `conversationWorks` for the conversation a machine's Store has open, its delegated agents counted. */
export function openConversationWorks(store: { readonly openThread: (Pick<ThreadSummary, 'id'> & NonNullable<Parameters<typeof conversationWorks>[0]>) | null; subagents(threadId: ThreadId): WorkingChildren | null }): boolean {
  const thread = store.openThread;
  return thread !== null && conversationWorks(thread, store.subagents(thread.id));
}

/** Whether the Agents page has a conversation on screen: no form or sheet over it, no phone list in its place (`AgentsPage.svelte`). */
export const agentsChat = $state({ shown: false });

/**
 * How many things cover the conversation and are not pages of their own: a page or picture of the chat
 * opened full screen (`InlineView.svelte`, `ImageViewer.svelte`), a dialog over the chat that `modal` in
 * `App.svelte` does not track (`AgentShapeDialog.svelte`, `SharedDialog.svelte`, `TeamDialog.svelte`).
 */
export const chatCovers = $state({ open: 0 });

/** Counts the caller in `chatCovers` until the returned function runs: `onMount(coverChat)`. */
export function coverChat(): () => void {
  chatCovers.open++;
  let done = false;
  return () => { if (!done) { done = true; chatCovers.open--; } };
}

/**
 * A page element the browser shows full screen, a video by its own button or
 * Safari's player on an iPhone, covers the chat like a viewer of the app does.
 * The page itself full screen (`documentElement`) still shows the chat.
 */
export function coverOnFullscreen(doc: Document = document): () => void {
  let uncover: (() => void) | null = null;
  const cover = (covered: boolean) => {
    if (covered && !uncover) uncover = coverChat();
    else if (!covered && uncover) { uncover(); uncover = null; }
  };
  const changed = () => cover(doc.fullscreenElement != null && doc.fullscreenElement !== doc.documentElement);
  const begin = () => cover(true);
  const end = () => cover(false);
  doc.addEventListener('fullscreenchange', changed);
  // Safari's video events do not bubble: the capture phase still reaches the document.
  doc.addEventListener('webkitbeginfullscreen', begin, true);
  doc.addEventListener('webkitendfullscreen', end, true);
  return () => {
    doc.removeEventListener('fullscreenchange', changed);
    doc.removeEventListener('webkitbeginfullscreen', begin, true);
    doc.removeEventListener('webkitendfullscreen', end, true);
    cover(false);
  };
}

/** The stored switch: off when nothing is stored or storage is refused. */
export function readKeepScreenOn(): boolean {
  try {
    return window.localStorage.getItem(KEEP_SCREEN_ON_STORAGE_KEY) === 'on';
  } catch {
    return false;
  }
}

export type KeepScreenOnState = 'off' | 'held' | 'refused';

export class KeepScreenOn {
  enabled = $state(false);
  /** `refused` stays until a later hold succeeds or the switch goes off, so Settings can say why the screen slept. */
  state = $state<KeepScreenOnState>('off');
  readonly #lock: ScreenLock | null;
  #wanted = false;
  #release: (() => void) | null = null;
  #asking = false;
  /** Refused or let go since the app last started wanting the hold: no new request until it wants it anew. */
  #blocked = false;
  /** Counts each start of wanting, so an answer to a request of an earlier one blocks nothing. */
  #period = 0;

  constructor(lock: ScreenLock | null, enabled = false) {
    this.#lock = lock;
    this.enabled = enabled;
  }

  get available(): boolean { return this.#lock !== null; }

  /** Turns the switch on or off on this device; off leaves no key behind. */
  set(on: boolean): void {
    this.enabled = on;
    this.#blocked = false;
    this.#period++;
    if (!on && this.state === 'refused') this.state = 'off';
    try {
      if (on) window.localStorage.setItem(KEEP_SCREEN_ON_STORAGE_KEY, 'on');
      else window.localStorage.removeItem(KEEP_SCREEN_ON_STORAGE_KEY);
    } catch {
      /* a browser that refuses storage keeps the choice for this session */
    }
    this.#apply();
  }

  /** Reads storage again, after another window of this device wrote it. */
  load(): void {
    const on = readKeepScreenOn();
    if (on !== this.enabled) this.set(on);
  }

  /** Whether the app shows the open conversation at work, in front and connected; the switch is checked here. */
  want(wanted: boolean): void {
    if (wanted === this.#wanted) return;
    this.#wanted = wanted;
    // Each new start of wanting may ask once, whatever was refused before.
    if (wanted) { this.#blocked = false; this.#period++; }
    this.#apply();
  }

  #desired(): boolean {
    return this.enabled && this.#wanted && this.#lock !== null;
  }

  #apply(): void {
    if (!this.#desired()) {
      this.#giveBack();
      return;
    }
    if (this.#release !== null || this.#asking || this.#blocked) return;
    this.#asking = true;
    // This request's own hold: the device may let it go before the grant is heard, or after a newer one replaced it.
    const attempt: { release: (() => void) | null; lost: ScreenLoss | null; period: number } = { release: null, lost: null, period: this.#period };
    this.#lock!.acquire((why) => {
      attempt.lost = why;
      if (attempt.release === null || this.#release !== attempt.release) return;
      this.#lost(why);
    }).then((release) => {
      this.#asking = false;
      // A grant to an earlier start of wanting is given back and asked anew: the page hid since, and its lock may go any moment.
      if (!this.#desired() || attempt.lost !== null || attempt.period !== this.#period) {
        release();
        // Let go before its grant was heard: lost for this start of wanting.
        if (attempt.lost !== null && this.#desired() && attempt.period === this.#period) this.#lost(attempt.lost);
        else this.#apply();
        return;
      }
      attempt.release = release;
      this.#release = release;
      this.state = 'held';
    }, () => {
      this.#asking = false;
      // Refused while still wanted: battery saver or a policy. Refused after the page hid, even if it is back since: no news.
      if (!this.#desired() || attempt.period !== this.#period) {
        this.#apply();
        return;
      }
      this.#blocked = true;
      this.state = 'refused';
    });
  }

  /** The device let go: the page hid, or the system took it back from a visible page, which Settings shows as a refusal. The next start of wanting asks again, never this one in a loop. */
  #lost(why: ScreenLoss): void {
    this.#release = null;
    this.#blocked = true;
    this.state = why === 'taken' ? 'refused' : 'off';
  }

  #giveBack(): void {
    const release = this.#release;
    this.#release = null;
    if (this.state === 'held') this.state = 'off';
    release?.();
  }
}

export const keepScreenOn = new KeepScreenOn(deviceScreenLock(), readKeepScreenOn());

// Switched in another window of this device: the switch and the hold follow.
if (typeof window !== 'undefined') {
  window.addEventListener('storage', (event) => {
    if (event.key === KEEP_SCREEN_ON_STORAGE_KEY || event.key === null) keepScreenOn.load();
  });
}
