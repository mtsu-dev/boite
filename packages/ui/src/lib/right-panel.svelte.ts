import { secureId } from './secure-id';
/**
 * The right panel is a strip of surfaces per thread, T3 Code's model: the
 * thread stays in the sidebar and what sits beside it is a tab. Trace, changes,
 * files and tasks are singletons, a browser page is one tab per id and a file
 * one tab per path. Nothing of this reaches the core: the panel is a client's
 * layout, so it lives in `localStorage`.
 */

import type { PanelSurface } from '@boite/contracts';
import { untrack } from 'svelte';
import { SvelteMap, SvelteSet } from 'svelte/reactivity';
import { DEFAULT_BROWSER_PROFILE, featureCompiled } from '@boite/contracts';
import { browserBridge, type BrowserEvent } from './browser-bridge';
import { browserProfiles } from './browser-profiles.svelte';
import { work } from './work-prefs.svelte';
import { ZOOM_STEPS } from './zoom';
import { desktopShell } from './shell-platform';
import { CONTACTS_RAIL_WIDTH, contactsRail } from './contacts-rail.svelte';
import { visibleSidebarWidth, type SidebarPage } from './prefs';
import { isExperimentEnabled } from './experiments';
import { tourRoom } from './onboarding.svelte';
import { FileDocuments, type FileDocument, type FileSaved, type FileWrite } from './file-documents.svelte';

/**
 * `browser` is a page in this desktop's own webview, the user's browser.
 * `agent-browser` watches the headless browser the conversation's agent drives
 * on the machine that runs it, from any client. `screen` is the program the
 * agent runs on a screen of its own, live. `desk` is a persistent
 * agent's desk, beside its own thread: what it does now, its work, routines,
 * memory and day. `council` is the salon of a council the thread started
 * (`docs/internals/council.md`), opened from its card. `plugin` is a tab a plugin's
 * interface script draws (`lib/plugin-ui.svelte.ts`), one per plugin tab.
 */
export type SurfaceKind = 'design' | 'desk' | 'agents' | 'messages' | 'trace' | 'browser' | 'agent-browser' | 'changes' | 'files' | 'file' | 'tasks' | 'device' | 'screen' | 'window' | 'council' | 'plugin' | 'incidents' | 'app';

/** Every kind a stored layout may name, and what `parse` checks a blob against. */
const SURFACE_KINDS: readonly SurfaceKind[] = [
  'design',
  'desk',
  'agents',
  'messages',
  'trace',
  'browser',
  'agent-browser',
  'changes',
  'files',
  'file',
  'tasks',
  'device',
  'screen',
  'window',
  'council',
  'plugin',
  'app',
  'incidents'
];

/**
 * The kinds that get one tab and no more: asking for them again brings the tab
 * that exists forward. Pages, files, plugin tabs and apps can multiply.
 */
const SINGLETON_KINDS: readonly SurfaceKind[] = ['design', 'desk', 'agents', 'messages', 'trace', 'agent-browser', 'changes', 'files', 'tasks', 'device', 'screen', 'window', 'council', 'incidents'];

export interface Surface {
  id: string;
  kind: SurfaceKind;
  /** What the tab reads. A browser tab takes the page title once it has one. */
  title?: string;
  /** A browser tab's current address. */
  url?: string;
  /**
   * The browser profile the tab opened in, for good: its id, or `private`.
   * Absent means `default`, the profile every tab used before there were others.
   */
  profile?: string;
  /** A browser tab's zoom, one rung of `ZOOM_STEPS`. Absent means 1. */
  zoom?: number;
  /**
   * A file tab's own path, the changes tab's selected row and the directory the
   * file tree opens on. Relative to the thread's working directory.
   */
  path?: string;
  /** The line a file tab lands on, when whoever opened it named one. */
  line?: number;
  /** The workflow run the subagents tab is on; absent means its list. */
  runId?: string;
  slug?: string;
  frameId?: string;
  /** The discussion the messages tab shows (`discussionKey`); absent means the list of discussions. */
  peer?: string;
  /** The letter a timeline row opens the discussion on. */
  letterId?: string;
  /** The council the salon tab shows. */
  councilId?: string;
  /** A plugin tab's `<plugin>/<tab>`: what draws it. */
  tab?: string;
  /** An app reference only. The core owns its document, state and permissions. */
  appId?: string;
  projectId?: string;
}

/** What the tab menu, the close button and the close key ask for. */
export type CloseAction = 'close' | 'others' | 'right' | 'all';

/** What one thread remembers about its panel. */
export interface PanelState {
  isOpen: boolean;
  activeSurfaceId: string | null;
  surfaces: Surface[];
}

export const PANEL_STORAGE_KEY = 'boite:right-panel:v1';
export const PANEL_WIDTH_KEY = 'boite:right-panel-width';
const PREVIOUS_WIDTH_KEY = 'boite:right-panel-width:previous';
export const PANEL_VERSION = 1;

export const PANEL_DEFAULT = 420;
export const PANEL_MIN = 300;
/** The chat column never drops under this, whatever the drag asks for. */
const SIBLING_MIN = 360;

const AGENTS_SURFACE_ID = 'agents';

interface Persisted {
  version: number;
  threads: Record<string, PanelState>;
}

function emptyState(): PanelState {
  return { isOpen: false, activeSurfaceId: null, surfaces: [] };
}

function surfaceId(kind: SurfaceKind, path?: string): string {
  // A singleton's id is its kind, so a layout stored before the other kinds
  // existed still names the trace tab the same way.
  if (SINGLETON_KINDS.includes(kind)) return kind;
  if (kind === 'file') return `file:${path ?? ''}`;
  if (kind === 'plugin') return `plugin:${path ?? ''}`;
  if (kind === 'app') return `app:${path ?? ''}`;
  return `browser:${secureId()}`;
}

/** The basename of a path the core wrote, which always uses forward slashes. */
export function baseName(path: string): string {
  const cut = path.split('/');
  return cut[cut.length - 1] || path;
}

/** A stored blob is trusted only when it says version 1 and reads like one. */
function parse(raw: string): Record<string, PanelState> {
  const blob = JSON.parse(raw) as Partial<Persisted>;
  if (blob.version !== PANEL_VERSION) return {};
  const threads = blob.threads;
  if (typeof threads !== 'object' || threads === null) return {};
  const out: Record<string, PanelState> = {};
  for (const [threadId, value] of Object.entries(threads)) {
    if (typeof value !== 'object' || value === null) continue;
    const raws = (value as PanelState).surfaces;
    if (!Array.isArray(raws)) continue;
    const surfaces: Surface[] = [];
    for (const surface of raws) {
      if (typeof surface !== 'object' || surface === null) continue;
      const { title, url, profile, zoom, path, line, runId, slug, frameId, peer, letterId, tab } = surface as Surface;
      // A layout stored while workflows had a tab of their own: that tab is the subagents tab now.
      const merged = (surface as { kind?: unknown }).kind === 'workflow';
      // A layout stored while the salon was a debate's: the same tab, on the same id.
      const renamed = (surface as { kind?: unknown }).kind === 'debate';
      const kind = merged ? 'agents' : renamed ? 'council' : (surface as Surface).kind;
      const id = merged ? AGENTS_SURFACE_ID : renamed ? 'council' : (surface as Surface).id;
      const councilId = renamed ? (surface as { debateId?: unknown }).debateId : (surface as { councilId?: unknown }).councilId;
      if (typeof id !== 'string') continue;
      if (!SURFACE_KINDS.includes(kind)) continue;
      if (kind === 'design' && !isExperimentEnabled('design')) continue;
      // Incidents are an experiment: a layout stored while it was on loses the tab once it is off.
      if (kind === 'incidents' && !isExperimentEnabled('incidents')) continue;
      // A file tab with no path has nothing to read, so it is not a tab.
      if (kind === 'file' && typeof path !== 'string') continue;
      // Nor is a salon tab that names no council.
      if (kind === 'council' && typeof councilId !== 'string') continue;
      // Nor is a plugin tab that names no plugin tab.
      if (kind === 'plugin' && (typeof tab !== 'string' || id !== `plugin:${tab}`)) continue;
      const { appId, projectId } = surface;
      // The machine setting is known only after connection. Its Store checks it then.
      if (kind === 'app' && (!featureCompiled('panel-apps') || typeof appId !== 'string' || !appId ||
          (projectId !== undefined && (typeof projectId !== 'string' || !projectId)) || id !== surfaceId('app', appId))) continue;
      if (surfaces.some((kept) => kept.id === id)) continue;
      // A zoom that is not one of the ladder's rungs is dropped, not clamped:
      // the ladder is the whole vocabulary here.
      const stored = typeof zoom === 'number' && ZOOM_STEPS.includes(zoom) ? { zoom } : {};
      surfaces.push({
        id,
        kind,
        ...(typeof title === 'string' ? { title } : {}),
        ...(typeof url === 'string' ? { url } : {}),
        ...(kind === 'browser' && typeof profile === 'string' && profile !== DEFAULT_BROWSER_PROFILE ? { profile } : {}),
        ...stored,
        ...(typeof path === 'string' ? { path } : {}),
        ...(typeof line === 'number' && Number.isFinite(line) ? { line } : {}),
        ...(typeof slug === 'string' ? { slug } : {}),
        ...(typeof frameId === 'string' ? { frameId } : {}),
        ...(typeof runId === 'string' ? { runId } : {}),
        // A letter only means something inside its discussion: a tab stored before discussions comes back on the list.
        ...(typeof peer === 'string' ? { peer } : {}),
        ...(typeof peer === 'string' && typeof letterId === 'string' ? { letterId } : {}),
        ...(kind === 'council' && typeof councilId === 'string' ? { councilId } : {}),
        ...(kind === 'plugin' && typeof tab === 'string' ? { tab } : {}),
        ...(kind === 'app' ? { appId, ...(projectId ? { projectId } : {}) } : {}),
      });
    }
    const stored = (value as PanelState).activeSurfaceId;
    const active = stored === 'workflow' ? AGENTS_SURFACE_ID : stored === 'debate' ? 'council' : stored;
    out[threadId] = {
      // An open panel with no tab shows its launcher, which is a layout too.
      isOpen: (value as PanelState).isOpen === true,
      activeSurfaceId:
        typeof active === 'string' && surfaces.some((surface) => surface.id === active)
          ? active
          : (surfaces[surfaces.length - 1]?.id ?? null),
      surfaces
    };
  }
  return out;
}

/**
 * What shares the row with the chat and the panel: the thread list on the
 * left, on every page the Mochis one included, and the contacts column on the
 * right, or the guide's card. A phone gives the panel the whole screen.
 */
export function panelSibling(
  layout: { sidebarCollapsed: boolean; sidebarWidth: number; page?: SidebarPage } & Parameters<typeof contactsRail.shown>[0],
  viewport: number
): number {
  if (viewport <= 720) return 0;
  return (layout.sidebarCollapsed ? 0 : visibleSidebarWidth({ sidebarWidth: layout.sidebarWidth })) + (contactsRail.shown(layout) ? CONTACTS_RAIL_WIDTH : 0) + tourRoom(viewport);
}

/** The frame's gaps between the columns on a desktop window, plus the 80 px the left rail once took: the panel's limits did not move when it went. */
const DESK_CHROME = 116;

/**
 * Whether the panel lies over the chat instead of taking a column: always
 * under 981 px, and above that when the thread list and the contacts column
 * leave the chat under its minimum beside the narrowest panel.
 */
export function panelOverChat(viewport: number, sibling: number): boolean {
  return viewport <= 980 || viewport - sibling - DESK_CHROME - PANEL_MIN < SIBLING_MIN;
}

export function clampPanel(width: number, viewport: number, sibling: number): number {
  const room = Math.max(viewport - sibling - DESK_CHROME - SIBLING_MIN, PANEL_MIN);
  const max = Math.max(PANEL_MIN, Math.min(Math.round(viewport * 0.7), room));
  return Math.min(max, Math.max(PANEL_MIN, Math.round(width)));
}

export class RightPanelStore {
  /**
   * One entry per thread id. The empty key is the scratch state of "no thread".
   * Raw: every write replaces the record, so no deep proxy is built, and `save()`
   * serializes plain objects instead of walking one proxy per layout.
   */
  threads = $state.raw<Record<string, PanelState>>({});
  width = $state(PANEL_DEFAULT);
  /**
   * The width a docked panel showed when the room beside it last grew: the
   * chat takes what the window gained and the stored `width` waits for the
   * handle's double click. A narrower room still narrows it. Memory only;
   * null shows `width` within the room.
   */
  hold = $state<number | null>(null);
  /** The width the handle's last double click replaced with the default: the next double click brings it back. */
  #replaced: number | null = null;
  /** The panel over the whole chat column. Deliberately not persisted, like T3's. */
  maximized = $state(false);
  /** A movable panel inside the app, never a separate operating-system window. */
  floating = $state(false);
  /** The panel lies over the chat (`panelOverChat`), a narrow window's or a phone's: set by `RightPanel` while it shows. */
  over = $state(false);

  /**
   * The files the editors show, per thread and path, with the edit over each.
   * Switching tabs, hiding the panel or opening another thread unmounts the
   * editor, and the edit used to go with it. The edit is stored on the device
   * as it is typed, like the layout, so a restart finds it under its tab.
   */
  readonly documents = new FileDocuments(
    (key, path) => this.threads[key]?.surfaces.some((surface) => surface.kind === 'file' && surface.path === path) ?? false,
    true
  );

  /**
   * The threads a phone-width load shut, kept beside the stored layout rather
   * than in it: every write saves the whole map, and a desktop reading the same
   * storage must still find these panels open. Opening one takes it out.
   */
  readonly phoneShut = new SvelteSet<string>();

  /** The tabs an agent asked for while the person was writing, by thread and tab. The one on screen stays as it is: here is what was asked of it. */
  readonly asked = new SvelteMap<string, Surface | null>();

  #bound = new Map<string, BoundPanel>();

  constructor() {
    this.load();
    this.documents.restore();
  }

  load(): void {
    try {
      const raw = window.localStorage.getItem(PANEL_STORAGE_KEY);
      const threads = raw ? parse(raw) : {};
      // On a phone the panel is a sheet over the whole chat: a reload opens on
      // the chat, and the tabs wait for the next open. The stored layout keeps
      // isOpen, so a desktop reading the same storage still finds its panel open.
      // The desktop shell is never that narrow (880 px at least): a narrow
      // reading there is its window not laid out yet, as Linux starts it hidden.
      this.phoneShut.clear();
      if (!desktopShell() && typeof window.matchMedia === 'function' && window.matchMedia('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)').matches) {
        for (const [threadId, state] of Object.entries(threads)) if (state.isOpen) this.phoneShut.add(threadId);
      }
      this.threads = threads;
    } catch {
      this.threads = {};
    }
    this.#replaced = null;
    try {
      const raw = window.localStorage.getItem(PANEL_WIDTH_KEY);
      const width = raw === null ? Number.NaN : Number(raw);
      this.width = Number.isFinite(width) ? Math.max(PANEL_MIN, Math.round(width)) : PANEL_DEFAULT;
      if (width === PANEL_DEFAULT) {
        const previous = Number(window.localStorage.getItem(PREVIOUS_WIDTH_KEY));
        if (Number.isSafeInteger(previous) && previous >= PANEL_MIN) this.#replaced = previous;
      }
    } catch {
      this.width = PANEL_DEFAULT;
    }
  }

  save(): void {
    try {
      const blob: Persisted = { version: PANEL_VERSION, threads: this.threads };
      window.localStorage.setItem(PANEL_STORAGE_KEY, JSON.stringify(blob));
    } catch {
      /* a browser that refuses storage still runs for this session */
    }
  }

  /** The docked width shown in this room: the stored one within it, no wider than a hold. */
  docked(viewport: number, sibling: number): number {
    const fit = clampPanel(this.width, viewport, sibling);
    return this.hold === null ? fit : Math.min(fit, this.hold);
  }

  /**
   * The window or the columns beside the docked panel changed. Grown, the
   * panel keeps the width it showed and the chat takes the rest; shrunk, it
   * narrows, and keeps that narrower width when the room comes back.
   */
  resized(from: { viewport: number; sibling: number }, to: { viewport: number; sibling: number }): void {
    const before = this.docked(from.viewport, from.sibling);
    const now = clampPanel(this.width, to.viewport, to.sibling);
    if (now > before) this.hold = before;
    else if (this.hold !== null) this.hold = now;
    if (this.hold !== null && this.hold >= this.width) this.hold = null;
  }

  /** A width the user set, by a drag or the arrow keys: shown at once, nothing held. */
  setWidth(width: number): void {
    this.width = Math.max(PANEL_MIN, Math.round(width));
    this.hold = null;
  }

  /** The handle's double click: the default width, and on the next one the width it replaced. Saved either way. */
  toggleDefault(): void {
    if (this.#replaced !== null && this.width === PANEL_DEFAULT) {
      this.width = this.#replaced;
      this.#replaced = null;
    } else {
      this.#replaced = this.width === PANEL_DEFAULT ? null : this.width;
      this.width = PANEL_DEFAULT;
    }
    this.hold = null;
    this.saveWidth();
  }

  /** Only a committed resize supersedes a pending restore. Escape cancels a drag. */
  saveWidth(): void {
    if (this.width !== PANEL_DEFAULT) this.#replaced = null;
    try {
      window.localStorage.setItem(PANEL_WIDTH_KEY, String(Math.round(this.width)));
      if (this.#replaced === null) window.localStorage.removeItem(PREVIOUS_WIDTH_KEY);
      else window.localStorage.setItem(PREVIOUS_WIDTH_KEY, String(this.#replaced));
    } catch {
      /* same */
    }
  }

  /** The panel of one thread. The facade is cached, so effects see one identity. */
  for(threadId: string | null): BoundPanel {
    const key = threadId ?? '';
    let bound = this.#bound.get(key);
    if (!bound) {
      bound = new BoundPanel(this, key);
      this.#bound.set(key, bound);
    }
    return bound;
  }

  /** Browser pages keep reporting while their conversation is in the background. */
  browserEvent(event: BrowserEvent): void {
    const entry = Object.entries(this.threads).find(([, state]) => state.surfaces.some(surface => surface.kind === 'browser' && surface.id === event.id));
    if (!entry) return;
    const [key, state] = entry;
    const panel = this.for(key);
    if (event.type === 'new-window') {
      const opener = state.surfaces.find(surface => surface.id === event.id)!;
      const surface = panel.open('browser', event.url, opener.profile ?? DEFAULT_BROWSER_PROFILE);
      browserBridge.create(surface.id, event.url, surface.profile);
    } else if (event.type === 'url' && event.url !== 'about:blank') panel.update(event.id, { url: event.url });
    else if (event.type === 'title') panel.update(event.id, { title: event.title });
    else if (event.type === 'failed') console.warn(`[browser] the surface ${event.id} refused: ${event.reason}`);
  }

  /** A thread that left Boite takes its panel with it, browser views included. */
  forget(threadId: string): void {
    this.#forget([threadId]);
  }

  /**
   * The layouts `stale` names, dropped in one write. The caller decides which
   * keys it may judge: a machine not connected yet must keep its own.
   */
  prune(stale: (key: string) => boolean): void {
    this.#forget([...new Set([...Object.keys(this.threads), ...this.#bound.keys()])].filter((key) => key !== '' && stale(key)));
  }

  /** A disconnected Store can reconnect with the same saved layout. */
  releaseMachine(machineId: string | null): void {
    const prefix = machineId ? JSON.stringify([machineId]).slice(0, -1) + ',' : null;
    for (const key of this.#bound.keys()) {
      if (prefix ? key.startsWith(prefix) : !key.startsWith('["')) this.#bound.delete(key);
    }
  }

  /** A deleted profile's tabs close in every thread, their views with them. */
  closeProfile(profile: string): void {
    const kept: Record<string, PanelState> = {};
    let changed = false;
    for (const [key, state] of Object.entries(this.threads)) {
      const gone = state.surfaces.filter((surface) => surface.kind === 'browser' && surface.profile === profile);
      if (gone.length === 0) { kept[key] = state; continue; }
      changed = true;
      for (const surface of gone) browserBridge.destroy(surface.id);
      const surfaces = state.surfaces.filter((surface) => !gone.includes(surface));
      const active = surfaces.some((surface) => surface.id === state.activeSurfaceId) ? state.activeSurfaceId : (surfaces[surfaces.length - 1]?.id ?? null);
      kept[key] = { isOpen: state.isOpen && surfaces.length > 0, activeSurfaceId: active, surfaces };
    }
    if (!changed) return;
    this.threads = kept;
    this.save();
  }

  #forget(keys: string[]): void {
    const kept = { ...this.threads };
    let changed = false;
    for (const key of keys) {
      this.#bound.delete(key);
      this.documents.forget(key);
      this.phoneShut.delete(key);
      for (const mark of [...this.asked.keys()]) if (mark.startsWith(`${key}\n`)) this.asked.delete(mark);
      const state = kept[key];
      if (!state) continue;
      // The strip goes with the layout, so nothing will ever list these surfaces
      // again: a view not destroyed here outlives the session with no tab to
      // close it. The surface's own teardown only parks it, on purpose.
      for (const surface of state.surfaces) {
        if (surface.kind === 'browser') browserBridge.destroy(surface.id);
      }
      delete kept[key];
      changed = true;
    }
    if (!changed) return;
    this.threads = kept;
    this.save();
  }
}

export class BoundPanel {
  #root: RightPanelStore;
  #key: string;

  constructor(root: RightPanelStore, key: string) {
    this.#root = root;
    this.#key = key;
  }

  get threadId(): string | null {
    return this.#key === '' ? null : this.#key;
  }

  /** The layout as this device shows it: a panel a phone-width load shut reads closed. */
  get state(): PanelState {
    // A conversation nobody opened a panel in keeps it shut: opening a thread never opens the panel.
    const stored = this.#root.threads[this.#key] ?? emptyState();
    return stored.isOpen && this.#root.phoneShut.has(this.#key) ? { ...stored, isOpen: false } : stored;
  }

  get isOpen(): boolean {
    return this.state.isOpen;
  }

  get surfaces(): Surface[] {
    return this.state.surfaces;
  }

  get activeSurfaceId(): string | null {
    return this.state.activeSurfaceId;
  }

  get active(): Surface | null {
    const { activeSurfaceId, surfaces } = this.state;
    return surfaces.find((surface) => surface.id === activeSurfaceId) ?? null;
  }

  #write(next: PanelState): void {
    // A write that leaves a phone-shut panel shut keeps what the desktop stored.
    const stored = this.#root.threads[this.#key];
    // Closing a tab destroys its page even when its panel is not mounted.
    for (const surface of stored?.surfaces ?? []) {
      if (surface.kind === 'browser' && !next.surfaces.some(kept => kept.id === surface.id)) browserBridge.destroy(surface.id);
    }
    if (next.isOpen) this.#root.phoneShut.delete(this.#key);
    else if (this.#root.phoneShut.has(this.#key) && stored?.isOpen && next.surfaces.length > 0) next = { ...next, isOpen: true };
    this.#root.threads = { ...this.#root.threads, [this.#key]: next };
    this.#root.save();
  }

  /**
   * Opens a surface of that kind, or activates the one a singleton kind already
   * has. A browser tab opens in `profile`, else in the default profile.
   */
  open(kind: SurfaceKind, url?: string, profile?: string): Surface {
    const current = this.state;
    if (SINGLETON_KINDS.includes(kind)) {
      const existing = current.surfaces.find((surface) => surface.kind === kind);
      if (existing) return this.#bring(existing);
    }
    const chosen = kind === 'browser' ? (profile ?? browserProfiles.defaultId) : DEFAULT_BROWSER_PROFILE;
    const surface: Surface = {
      id: surfaceId(kind),
      kind,
      ...(url === undefined ? {} : { url }),
      ...(chosen === DEFAULT_BROWSER_PROFILE ? {} : { profile: chosen })
    };
    this.#write({
      isOpen: true,
      activeSurfaceId: surface.id,
      surfaces: [...current.surfaces, surface]
    });
    return surface;
  }

  /**
   * One tab per path. The same file again brings its tab forward and moves it
   * to the new line, which is what an agent asking twice means.
   */
  openFile(path: string, line?: number): Surface {
    const current = this.state;
    const id = surfaceId('file', path);
    const existing = current.surfaces.find((surface) => surface.id === id);
    if (existing) return this.#bring(existing, line === undefined ? undefined : { line });
    const surface: Surface = { id, kind: 'file', path, ...(line === undefined ? {} : { line }) };
    this.#write({ isOpen: true, activeSurfaceId: id, surfaces: [...current.surfaces, surface] });
    return surface;
  }

  /** The changes surface, on one file when a path is named. */
  openChanges(path?: string): Surface {
    const opened = this.open('changes');
    if (path !== undefined) this.update(opened.id, { path });
    return this.state.surfaces.find((surface) => surface.id === opened.id) ?? opened;
  }

  /** The file tree, at a directory when one is named. */
  openFiles(path?: string): Surface {
    const opened = this.open('files');
    if (path !== undefined) this.update(opened.id, { path });
    return this.state.surfaces.find((surface) => surface.id === opened.id) ?? opened;
  }

  openTasks(): Surface {
    return this.open('tasks');
  }

  /** One messages tab per conversation: on one discussion and the letter clicked, or on the list of discussions. */
  openMessages(peer?: string, letterId?: string): Surface {
    const opened = this.open('messages');
    this.update(opened.id, { peer, letterId });
    return this.active!;
  }

  openDesign(slug?: string, frameId?: string): Surface | null {
    if (!isExperimentEnabled('design')) return null;
    const opened = this.open('design');
    if (slug !== undefined) this.update(opened.id, { slug, frameId });
    return this.state.surfaces.find(surface => surface.id === opened.id) ?? opened;
  }

  /** The incidents tab on its list. Null while the experiment is off. */
  openIncidents(): Surface | null {
    if (!isExperimentEnabled('incidents')) return null;
    return this.open('incidents');
  }

  /** The subagents tab, on one workflow run when one is named. */
  openWorkflow(runId?: string): Surface {
    const opened = this.open('agents');
    if (runId !== undefined) this.update(opened.id, { runId });
    return this.state.surfaces.find((surface) => surface.id === opened.id) ?? opened;
  }

  /**
   * The salon of one council: one tab, moved to the council asked for. The tab is titled by the council's request, so
   * once a second council of the thread takes it, the tab says which one it now shows.
   */
  openCouncil(councilId: string, topic?: string): Surface {
    const opened = this.open('council');
    this.update(opened.id, { councilId, title: topic?.trim().slice(0, 120) || undefined });
    return this.state.surfaces.find((surface) => surface.id === opened.id) ?? opened;
  }

  /** One tab per plugin tab, `<plugin>/<tab>`, titled as its script named it. */
  openPluginTab(tab: string, title: string): Surface {
    return this.#openTab({ id: surfaceId('plugin', tab), kind: 'plugin', tab, title });
  }

  openApp(appId: string, projectId: string | undefined, title?: string): Surface {
    return this.#openTab({ id: surfaceId('app', appId), kind: 'app', appId, ...(projectId ? { projectId } : {}), ...(title ? { title } : {}) });
  }

  #openTab(surface: Surface): Surface {
    const current = this.state;
    const { id } = surface;
    const existing = current.surfaces.find((surface) => surface.id === id);
    if (existing) return this.#bring(existing, surface);
    this.#write({ isOpen: true, activeSurfaceId: id, surfaces: [...current.surfaces, surface] });
    return surface;
  }

  /**
   * What the core's `panel.open` asked for, mapped onto this panel. `diff` is
   * the changes surface on one file, `browser` opens the url the way a page
   * asking for a window does.
   */
  showSurface(surface: PanelSurface): void {
    if (surface.kind === 'file') this.openFile(surface.path, surface.line);
    else if (surface.kind === 'files') this.openFiles(surface.path);
    else if (surface.kind === 'diff') this.openChanges(surface.path);
    else if (surface.kind === 'browser') this.open('browser', surface.url);
    else if (surface.kind === 'tasks') this.openTasks();
    else if (surface.kind === 'workflow') this.openWorkflow(surface.runId);
    else if (surface.kind === 'design') { if (isExperimentEnabled('design')) this.openDesign(surface.slug, surface.frameId); }
    else this.open('trace');
  }

  /** Runs `show`. When it has to wait, what the person sees stays as it is, and the tab asked for is marked: then true. */
  offer(show: () => void, waits: boolean): boolean {
    const before = this.state;
    show();
    const asked = this.active;
    if (!waits || !asked) return false;
    const kept = before.isOpen ? before.surfaces.find((surface) => surface.id === before.activeSurfaceId) : undefined;
    if (kept === asked) return true;
    this.#write({ isOpen: before.isOpen, activeSurfaceId: kept?.id ?? asked.id, surfaces: this.surfaces.map((surface) => (surface.id === kept?.id ? kept : surface)) });
    this.#root.asked.set(this.#mark(asked.id), kept?.id === asked.id ? asked : null);
    return true;
  }

  #mark(id: string): string { return `${this.#key}\n${id}`; }

  /** The tabs an agent asked for that nobody looked at yet. */
  get asked(): Surface[] {
    return this.surfaces.filter((surface) => this.#root.asked.has(this.#mark(surface.id)));
  }

  /** The tab comes on screen: one with a mark shows what was asked for. */
  look(id: string): void {
    untrack(() => { if (this.#root.asked.has(this.#mark(id))) this.activate(id); });
  }

  /** The document of a file tab, by its surface id. */
  #file(id: string): FileDocument | undefined {
    return id.startsWith('file:') ? this.#root.documents.get(this.#key, id.slice('file:'.length)) : undefined;
  }

  /** The unsaved text of a file tab, when it has any. */
  draft(id: string): string | undefined {
    return this.#file(id)?.draft ?? undefined;
  }

  /** Held while it differs from the disk; null forgets it, after a save or a discard. */
  keepDraft(id: string, text: string | null): void {
    if (!id.startsWith('file:')) return;
    if (text === null) this.#file(id)?.edit(null);
    else this.#root.documents.hold(this.#key, id.slice('file:'.length)).edit(text);
  }

  /** What the disk holds for a file, as its last read or answered write left it. */
  disk(path: string): string | undefined {
    return this.#root.documents.get(this.#key, path)?.disk ?? undefined;
  }

  /** The text the file's writes leave with last, while one is out or waiting. */
  outgoing(path: string): string | null {
    return this.#root.documents.get(this.#key, path)?.outgoing ?? null;
  }

  /** What is known of the file and of the edit over it, once an editor asked for it. */
  document(path: string): FileDocument | undefined {
    return this.#root.documents.get(this.#key, path);
  }

  /** A read of the file through `fetch`, whose answer the document orders against its other reads and writes. */
  read<T>(path: string, fetch: () => Promise<T>, textOf: (answer: T) => string | null): Promise<T> {
    return this.#root.documents.hold(this.#key, path).read(fetch, textOf);
  }

  /** An editor's text, held as the file's draft until the disk confirms it. */
  edited(path: string, text: string): void {
    this.#root.documents.hold(this.#key, path).edit(text);
  }

  /** A save of the file through `send`, which leaves once the file's write out answered and `look` found the text the edit began from. */
  save(path: string, text: string, send: (text: string) => Promise<FileWrite>, look: () => Promise<{ text: string | null } | null>): Promise<FileSaved> {
    return this.#root.documents.hold(this.#key, path).save(text, send, look);
  }

  /** The ids a close action takes away, so the question asked and the tabs closed agree. */
  closing(action: CloseAction, id: string | null): string[] {
    const ids = this.state.surfaces.map((surface) => surface.id);
    if (action === 'all') return ids;
    const index = id === null ? -1 : ids.indexOf(id);
    if (index < 0) return [];
    if (action === 'close') return [ids[index] as string];
    if (action === 'others') return ids.filter((one) => one !== id);
    return ids.slice(index + 1);
  }

  /** The tabs among these holding an edit that was never saved. */
  unsaved(ids: readonly string[]): Surface[] {
    return this.state.surfaces.filter((surface) => ids.includes(surface.id) && this.#file(surface.id)?.draft != null);
  }

  /** A closed tab's edit goes with it: reopening the file reads the disk again, once nothing of it is out. */
  #drop(ids: readonly string[]): void {
    for (const id of ids) {
      this.#root.asked.delete(this.#mark(id));
      // Only a file tab's path names a file: the changes tab's is its selected row.
      const surface = this.state.surfaces.find((one) => one.id === id);
      if (surface?.kind === 'file' && surface.path !== undefined) this.#root.documents.close(this.#key, surface.path);
    }
  }

  /** Closing the active surface hands the panel to the one on its left. */
  close(id: string): void {
    const current = this.state;
    const index = current.surfaces.findIndex((surface) => surface.id === id);
    if (index < 0) return;
    this.#drop([id]);
    const surfaces = current.surfaces.filter((surface) => surface.id !== id);
    if (surfaces.length === 0) {
      this.#write({ isOpen: false, activeSurfaceId: null, surfaces });
      return;
    }
    const active =
      current.activeSurfaceId === id
        ? (surfaces[Math.max(0, index - 1)]?.id ?? null)
        : current.activeSurfaceId;
    this.#write({ isOpen: current.isOpen, activeSurfaceId: active, surfaces });
  }

  closeOthers(id: string): void {
    const current = this.state;
    const kept = current.surfaces.find((surface) => surface.id === id);
    if (!kept) return;
    this.#drop(this.closing('others', id));
    this.#write({ isOpen: current.isOpen, activeSurfaceId: kept.id, surfaces: [kept] });
  }

  closeToRight(id: string): void {
    const current = this.state;
    const index = current.surfaces.findIndex((surface) => surface.id === id);
    if (index < 0) return;
    const surfaces = current.surfaces.slice(0, index + 1);
    if (surfaces.length === current.surfaces.length) return;
    this.#drop(this.closing('right', id));
    const active = surfaces.some((surface) => surface.id === current.activeSurfaceId)
      ? current.activeSurfaceId
      : id;
    this.#write({ isOpen: current.isOpen, activeSurfaceId: active, surfaces });
  }

  closeAll(): void {
    this.#drop(this.closing('all', null));
    this.#write(emptyState());
  }

  activate(id: string): void {
    const found = this.surfaces.find((surface) => surface.id === id);
    if (found) this.#bring(found);
  }

  /** The tab comes forward as it was asked for while it waited, under what is asked of it now, and its mark goes. */
  #bring(surface: Surface, now?: Partial<Surface>): Surface {
    const { id } = surface, waited = this.#root.asked.get(this.#mark(id)) ?? surface;
    const shown = now ? { ...waited, ...now } : waited;
    this.#root.asked.delete(this.#mark(id));
    this.#write({ surfaces: this.surfaces.map((one) => (one.id === id ? shown : one)), isOpen: true, activeSurfaceId: id });
    return shown;
  }

  /**
   * What a browser tab learns from the page, the zoom the user set, and the row
   * the changes surface has selected.
   */
  update(id: string, patch: Partial<Omit<Surface, 'id' | 'kind'>>): void {
    const current = this.state;
    const index = current.surfaces.findIndex((surface) => surface.id === id);
    if (index < 0) return;
    const surface = current.surfaces[index];
    if (!surface) return;
    const next = { ...surface, ...patch };
    const keys = Object.keys(patch) as (keyof Surface)[];
    if (keys.every((key) => next[key] === surface[key])) return;
    const surfaces = [...current.surfaces];
    surfaces[index] = next;
    this.#write({ ...current, surfaces });
  }

  /**
   * The panel itself, open or shut. An empty panel opens on the surface this
   * device starts with, else on its launcher. Outside a git repository, the
   * drafts included, Changes has nothing to diff and Files takes its place.
   */
  toggle(repository = true): void {
    const current = this.state;
    const start = work.current.panel === 'changes' && !repository ? 'files' : work.current.panel;
    if (!current.isOpen && current.surfaces.length === 0 && start !== 'launcher') {
      this.open(start);
      return;
    }
    this.#write({ ...current, isOpen: !current.isOpen });
  }

  /** Shuts the panel, its surfaces kept: what Back does on a phone. */
  hide(): void {
    const current = this.state;
    if (current.isOpen) this.#write({ ...current, isOpen: false });
  }

  /**
   * One kind's own key: the panel opens on that surface, and shuts when that
   * surface is already the one showing.
   */
  toggleKind(kind: SurfaceKind): void {
    const current = this.state;
    const found = current.surfaces.find((surface) => surface.kind === kind);
    if (current.isOpen && found && current.activeSurfaceId === found.id) {
      this.#write({ ...current, isOpen: false });
      return;
    }
    this.open(kind);
  }

  /** The trace surface's own key, kept by name because the palette asks for it. */
  toggleTrace(): void {
    this.toggleKind('trace');
  }
}

export const rightPanel = new RightPanelStore();
browserBridge.on(event => rightPanel.browserEvent(event));

/** Remember the displayed width only while the panel is docked. */
export function trackDockedWidth(size: () => { viewport: number; sibling: number }): void {
  let room: { viewport: number; sibling: number } | null = null;
  $effect.pre(() => {
    const next = size();
    untrack(() => {
      const was = room;
      room = next;
      if (!was || (was.viewport === next.viewport && was.sibling === next.sibling)) return;
      // Only a width the panel showed docked is kept: over the chat, maximized or floating it had none.
      if (panelOverChat(was.viewport, was.sibling) || rightPanel.floating || rightPanel.maximized) return;
      rightPanel.resized(was, next);
    });
  });
}
