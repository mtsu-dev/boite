/**
 * The threads kept open side by side in the chat, as tabs above it. A client's
 * layout, like the right panel: nothing reaches the core, it lives in
 * `localStorage`. Each tab names a thread on a machine, since thread ids can
 * collide across machines.
 *
 * A browser's rules: a thread opened the usual way (a row, a link, the palette)
 * takes the place of the tab on screen; "Open in a new tab" puts one beside it
 * without leaving the thread you read; a thread started from a new draft joins
 * the tabs beside the one you left. The strip shows from two tabs on: down to
 * one, the tabs are forgotten and the chat reads as before.
 */

export interface ThreadTab {
  /** The machine's id in the workspace (`Machine.id`). */
  machine: string;
  thread: string;
}

export const THREAD_TABS_KEY = 'boite:thread-tabs:v1';
/** More than a strip can show at any width: the oldest beyond go. */
export const THREAD_TABS_MAX = 24;

export function sameTab(a: ThreadTab | null | undefined, b: ThreadTab | null | undefined): boolean {
  return Boolean(a && b && a.machine === b.machine && a.thread === b.thread);
}

function parse(raw: string | null): { tabs: ThreadTab[]; last: ThreadTab | null } {
  if (!raw) return { tabs: [], last: null };
  try {
    const saved = JSON.parse(raw) as { tabs?: unknown; last?: unknown };
    const valid = (entry: unknown): entry is ThreadTab => typeof entry === 'object' && entry !== null
      && typeof (entry as ThreadTab).machine === 'string' && typeof (entry as ThreadTab).thread === 'string';
    const tabs: ThreadTab[] = [];
    for (const entry of Array.isArray(saved.tabs) ? saved.tabs : []) {
      if (valid(entry) && !tabs.some(tab => sameTab(tab, entry))) tabs.push({ machine: entry.machine, thread: entry.thread });
    }
    const last = valid(saved.last) ? { machine: saved.last.machine, thread: saved.last.thread } : null;
    return { tabs: tabs.length > 1 ? tabs.slice(-THREAD_TABS_MAX) : [], last };
  } catch {
    return { tabs: [], last: null };
  }
}

export class ThreadTabs {
  tabs = $state<ThreadTab[]>([]);
  /** The thread on screen, or the last one before a draft or another page took its place. */
  #last: ThreadTab | null = null;
  /** The screen holds no thread now (a draft, an incognito conversation): what opens next did not come from a tab. */
  #away = false;

  constructor(private readonly storage: Pick<Storage, 'getItem' | 'setItem' | 'removeItem'> | null = globalThis.localStorage ?? null) {
    let raw: string | null = null;
    try { raw = this.storage?.getItem(THREAD_TABS_KEY) ?? null; } catch { /* The strip starts empty. */ }
    const { tabs, last } = parse(raw);
    this.tabs = tabs;
    this.#last = last;
  }

  /** The strip shows from two tabs on. */
  get shown(): boolean { return this.tabs.length > 1; }

  has(tab: ThreadTab): boolean { return this.tabs.some(entry => sameTab(entry, tab)); }

  /**
   * The thread on screen changed to `tab`, or to none. A tab already there
   * just lights up; another thread takes the place of the tab it was opened
   * from, unless it came from a draft, then it joins beside it.
   */
  follow(tab: ThreadTab | null): void {
    if (!tab) {
      this.#away = true;
      return;
    }
    const from = this.#last;
    const away = this.#away;
    this.#away = false;
    this.#last = tab;
    if (!this.has(tab) && this.shown && !sameTab(from, tab)) {
      const at = from ? this.tabs.findIndex(entry => sameTab(entry, from)) : -1;
      if (at < 0) this.tabs = [...this.tabs, tab];
      else if (away) this.tabs = [...this.tabs.slice(0, at + 1), tab, ...this.tabs.slice(at + 1)];
      else this.tabs = this.tabs.map((entry, index) => index === at ? tab : entry);
      if (this.tabs.length > THREAD_TABS_MAX) this.tabs = this.#trim(this.tabs, from, tab);
    }
    this.#save();
  }

  /**
   * `tab` opens beside the thread on screen, which stays: the first time,
   * the thread on screen becomes the first tab. False when it was there already.
   */
  openBeside(current: ThreadTab | null, tab: ThreadTab): boolean {
    if (this.has(tab) || sameTab(current, tab)) return false;
    let tabs = this.tabs;
    if (current && !tabs.some(entry => sameTab(entry, current))) tabs = [...tabs, current];
    const at = current ? tabs.findIndex(entry => sameTab(entry, current)) : tabs.length - 1;
    tabs = [...tabs.slice(0, at + 1), tab, ...tabs.slice(at + 1)];
    if (tabs.length > THREAD_TABS_MAX) tabs = this.#trim(tabs, current, tab);
    this.tabs = tabs;
    if (current) this.#last = current;
    this.#save();
    return true;
  }

  /**
   * Closes `tab`. Closing the one on screen returns the tab to show in its
   * place, the next one or else the one before; null otherwise. Down to one
   * tab, the strip goes.
   */
  close(tab: ThreadTab, current: ThreadTab | null): ThreadTab | null {
    const at = this.tabs.findIndex(entry => sameTab(entry, tab));
    if (at < 0) return null;
    const rest = this.tabs.filter((_, index) => index !== at);
    const next = sameTab(tab, current) ? rest[Math.min(at, rest.length - 1)] ?? null : null;
    this.tabs = rest.length > 1 ? rest : [];
    if (next) this.#last = next;
    this.#save();
    return next;
  }

  /** Tabs whose thread is gone (archived, deleted, its machine removed) leave; `gone` answers for each. */
  prune(gone: (tab: ThreadTab) => boolean): void {
    const rest = this.tabs.filter(tab => !gone(tab));
    if (rest.length === this.tabs.length) return;
    this.tabs = rest.length > 1 ? rest : [];
    this.#save();
  }

  #trim(tabs: ThreadTab[], current: ThreadTab | null, tab: ThreadTab): ThreadTab[] {
    const kept = [...tabs];
    while (kept.length > THREAD_TABS_MAX) {
      const oldest = kept.findIndex(entry => !sameTab(entry, current) && !sameTab(entry, tab));
      if (oldest < 0) break;
      kept.splice(oldest, 1);
    }
    return kept;
  }

  #save(): void {
    try {
      if (!this.tabs.length && !this.#last) this.storage?.removeItem(THREAD_TABS_KEY);
      else this.storage?.setItem(THREAD_TABS_KEY, JSON.stringify({ tabs: this.tabs, last: this.#last }));
    } catch { /* The tabs hold for this session. */ }
  }
}

export const threadTabs = new ThreadTabs();
