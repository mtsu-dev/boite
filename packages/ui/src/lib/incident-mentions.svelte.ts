import type { Incident } from '@boite/contracts';
import type { Store } from './store.svelte';
import { mentionIds, splitMentions } from './incidents';
import { rightPanel } from './right-panel.svelte';
import './incident-mentions.css';

/**
 * The `!123` links in a conversation. A number means something only in its
 * thread's project, so it is read through `incidents.list { threadId, ids }`
 * on the Store that owns the thread, never by a project id from elsewhere.
 * Every message of a thread asks within one tick, so a thread costs one call,
 * not one per message; the answers stay until the switch goes off or the
 * Store says an incident changed.
 */

interface ThreadEntry {
  /** An id read: the incident, or null when the project has no such number. */
  known: Map<number, Incident | null>;
  /** Ids asked by this tick's messages, sent together. */
  wanted: Set<number>;
  flush: Promise<void> | null;
}

interface StoreEntry {
  threads: Map<string, ThreadEntry>;
  off: (() => void) | null;
}

let caches = new WeakMap<Store, StoreEntry>();
/** Every Store a cache was made for, so the switch going off can drop their listeners. */
const listening = new Set<StoreEntry>();

function storeEntry(store: Store): StoreEntry {
  let entry = caches.get(store);
  if (entry) return entry;
  const made: StoreEntry = { threads: new Map(), off: null };
  entry = made;
  caches.set(store, made);
  const client = store.client;
  if (client) {
    made.off = client.on('incidents.changed', (event) => noteIncident(store, event.incident));
    listening.add(made);
  }
  return made;
}

function threadEntry(store: Store, threadId: string): ThreadEntry {
  const threads = storeEntry(store).threads;
  let entry = threads.get(threadId);
  if (!entry) threads.set(threadId, (entry = { known: new Map(), wanted: new Set(), flush: null }));
  return entry;
}

/**
 * The incidents among `ids` the thread's project holds. Ids not read yet are
 * gathered with the other messages' of this tick and asked in one call.
 */
export async function resolveMentions(store: Store, threadId: string, ids: readonly number[]): Promise<Incident[]> {
  if (!ids.length) return [];
  const entry = threadEntry(store, threadId);
  const missing = ids.filter((id) => !entry.known.has(id));
  if (missing.length) {
    for (const id of missing) entry.wanted.add(id);
    entry.flush ??= Promise.resolve().then(() => ask(store, threadId, entry));
    await entry.flush;
  }
  return ids.flatMap((id) => {
    const incident = entry.known.get(id);
    return incident ? [incident] : [];
  });
}

async function ask(store: Store, threadId: string, entry: ThreadEntry): Promise<void> {
  const ids = [...entry.wanted];
  entry.wanted.clear();
  entry.flush = null;
  const client = store.client;
  if (!client || !ids.length) return;
  try {
    const { incidents } = await client.call('incidents.list', { threadId, ids });
    for (const id of ids) entry.known.set(id, incidents.find((incident) => incident.id === id) ?? null);
  } catch {
    // The switch off on that machine, or the core away: the numbers stay plain text until the next look.
  }
}

/**
 * An incident the Store announced: a cached mention of it follows, and a
 * number read as unknown in its project is read again (it may be new).
 */
export function noteIncident(store: Store, incident: Incident): void {
  const entry = caches.get(store);
  if (!entry) return;
  for (const thread of entry.threads.values()) {
    const held = thread.known.get(incident.id);
    if (held === undefined) continue;
    if (held === null) thread.known.delete(incident.id);
    else if (held.projectId === incident.projectId) thread.known.set(incident.id, incident);
  }
}

/** The switch went off: nothing read stays, and no Store keeps a listener for it. */
export function forgetIncidents(): void {
  for (const entry of listening) entry.off?.();
  listening.clear();
  caches = new WeakMap();
}

/**
 * Opens incident `id` of the thread's project in that thread's panel, on the
 * Store that owns it (`panel-api`: null and nothing opened when the switch is off).
 */
export function openIncident(store: Store, threadId: string, id: number): void {
  rightPanel.for(store.threadKey(threadId)).openIncident(id);
}

/** Where a `!123` is never a link: code, links and buttons already there, and the drawn blocks. */
const SKIP = 'pre, code, kbd, a, button, img, textarea, [contenteditable], .md-math, .md-mermaid, .md-view, .md-native, .incident-link';

/**
 * The text nodes a mention may sit in: inside the rendered Markdown of a
 * block (`.paragraph`, drawn with `{@html}`), never one of its top nodes and
 * never text Svelte keeps itself (the paragraph being written, a card).
 */
function readable(node: Node): boolean {
  const parent = node.parentElement;
  if (!parent || !node.nodeValue?.includes('!') || parent.closest(SKIP)) return false;
  const block = parent.closest(BLOCK);
  return !!block && block !== parent;
}

const BLOCK = '.paragraph';

function mentionNodes(root: HTMLElement): Text[] {
  const found: Text[] = [];
  const walker = root.ownerDocument.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
    acceptNode: (node) => (readable(node) ? NodeFilter.FILTER_ACCEPT : NodeFilter.FILTER_REJECT)
  });
  for (let node = walker.nextNode(); node; node = walker.nextNode()) found.push(node as Text);
  return found;
}

function linkFor(document: Document, incident: Incident, text: string): HTMLButtonElement {
  const link = document.createElement('button');
  link.type = 'button';
  link.className = 'incident-link';
  link.dataset.incidentId = String(incident.id);
  link.dataset.status = incident.status;
  link.dataset.testid = 'incident-link';
  link.title = `${incident.priority} · ${incident.title}`;
  link.textContent = text;
  return link;
}

/** The links go back to the text they were, the switch being off. */
function unlink(root: HTMLElement): void {
  for (const link of root.querySelectorAll<HTMLElement>('.incident-link')) {
    const parent = link.parentNode;
    link.replaceWith(link.ownerDocument.createTextNode(link.textContent ?? ''));
    parent?.normalize();
  }
}

export interface IncidentLinksOptions {
  store?: Store;
  threadId?: string;
  /** `experimentOn('incidents')`, read by the caller so the switch redraws it. */
  on: boolean;
}

/**
 * Turns the known `!123` in a message into buttons that open the incident in
 * the panel. Only numbers the thread's project answered for become links;
 * the rest stays the text the message wrote. Rescans when the text changes.
 */
export function incidentLinks(node: HTMLElement, initial: IncidentLinksOptions): { update(next: IncidentLinksOptions): void; destroy(): void } {
  let options = initial;
  let frame = 0;
  let round = 0;

  const scan = (): void => {
    frame = 0;
    const { store, threadId, on } = options;
    if (!on || !store || !threadId) return;
    const nodes = mentionNodes(node);
    const ids = [...new Set(nodes.flatMap((text) => mentionIds(text.nodeValue ?? '')))];
    if (!ids.length) return;
    const mine = ++round;
    void resolveMentions(store, threadId, ids).then((known) => {
      if (mine !== round || !options.on || options.store !== store || options.threadId !== threadId || !known.length) return;
      const projectId = known[0]!.projectId;
      for (const text of nodes) {
        if (!text.isConnected || !readable(text)) continue;
        const parts = splitMentions(text.nodeValue ?? '', known, projectId);
        if (!parts.some((part) => 'incident' in part)) continue;
        const fragment = node.ownerDocument.createDocumentFragment();
        for (const part of parts) fragment.append('incident' in part ? linkFor(node.ownerDocument, part.incident, part.text) : part.text);
        text.replaceWith(fragment);
      }
    });
  };
  const later = (): void => {
    if (!frame) frame = typeof requestAnimationFrame === 'function' ? requestAnimationFrame(scan) : window.setTimeout(scan, 16);
  };
  const open = (event: Event): void => {
    const link = event.target instanceof Element ? event.target.closest<HTMLElement>('.incident-link') : null;
    const { store, threadId, on } = options;
    if (!link || !node.contains(link) || !on || !store || !threadId) return;
    event.preventDefault();
    event.stopPropagation();
    openIncident(store, threadId, Number(link.dataset.incidentId));
  };
  const observer = new MutationObserver((records) => {
    // Our own links going in are no new text to read.
    if (records.every((record) => [...record.addedNodes].every((added) => added instanceof HTMLElement && added.classList.contains('incident-link')))) return;
    later();
  });
  observer.observe(node, { childList: true, subtree: true, characterData: true });
  node.addEventListener('click', open);
  scan();
  return {
    update(next) {
      const was = options;
      options = next;
      if (!next.on && was.on) {
        round++;
        unlink(node);
        forgetIncidents();
        return;
      }
      if (next.on !== was.on || next.store !== was.store || next.threadId !== was.threadId) {
        round++;
        if (next.store !== was.store || next.threadId !== was.threadId) unlink(node);
        later();
      }
    },
    destroy() {
      round++;
      observer.disconnect();
      node.removeEventListener('click', open);
      if (frame && typeof cancelAnimationFrame === 'function') cancelAnimationFrame(frame);
      else if (frame) clearTimeout(frame);
    }
  };
}
