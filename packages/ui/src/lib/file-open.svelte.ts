/**
 * What a click on a chat file link does. The path an agent writes belongs to
 * the thread's machine, yet the one reading the chat may be on another: a
 * Windows PC showing a thread on a Linux server, with `N:\` its own NAS. So a
 * link is looked for where it can be (`locate`), then opened there:
 *
 * - on this computer, through the shell: a document or a folder in its app, a
 *   program only once the user confirmed it (`openOnClient`);
 * - in the thread's project: a picture or a video in the viewer, anything else
 *   in the right panel's Files tab;
 * - nowhere: a notice names the machine it was looked for on, with the path to copy.
 */
import { fullPath } from './chat-links';
import { confirm } from './confirm.svelte';
import { absolutePath, baseName, fileKind, foreignPath } from './file-links';
import { clientPathInfo, localFileDirectory, openClientPath, revealClientPath, type ClientPathKind } from './local-files';
import type { MediaItem } from './media-gallery';
import type { MenuItem } from './menu';
import { desktopShell } from './shell-platform';
import type { Store } from './store.svelte';
import { fill, strings } from './strings';
import { relativeTo } from './turn-files';
import { machineName, workspace } from './workspace.svelte';

export type Where =
  /** On the thread's machine, as its core found it: relative to the thread's folder or absolute. */
  | { at: 'thread'; path: string }
  /** On this computer, written as this computer writes it. */
  | { at: 'client'; path: string; kind: Exclude<ClientPathKind, 'missing'> }
  /** Looked for and not found: on this computer when `client`, else on the thread's machine. */
  | { at: 'missing'; client: boolean }
  /** Nothing here may look: a paired phone or a contact reads files but cannot search them. */
  | { at: 'unknown' };

export interface LinkContext {
  store: Store;
  threadId: string;
  /** The desktop switch that opens a file of this computer in its app rather than in Boite. */
  directLinks: boolean;
  /** Shows a picture or a video over the chat. */
  show(item: MediaItem): void;
}

/** A missing file may be written next; a found one stays found for a while. */
const MISSING_MS = 15_000;
const FOUND_MS = 60_000;
const MAX_CHECKS = 512;
const checks = new WeakMap<Store, Map<string, { at: number; answer: Promise<Where> }>>();
/** Each answer, told to the links of that path: a click that finds a missing file gives its links their underline back. */
const located = new EventTarget();
type Located = CustomEvent<{ store: Store; threadId: string; written: string; missing: boolean }>;

function cwdOf(store: Store, threadId: string): string | undefined {
  return store.threads.find(thread => thread.id === threadId)?.cwd;
}

/** The machine's name as the sidebar shows it. */
function machineOf(store: Store): string {
  const machine = workspace.machines.find(item => item.store === store);
  return machine ? machineName(machine) : store.core?.hostname ?? '';
}

function pruneChecks(byStore: Map<string, { at: number; answer: Promise<Where> }>, now: number): void {
  if (byStore.size <= MAX_CHECKS) return;
  for (const [key, entry] of byStore) {
    if (entry.at <= now) byStore.delete(key);
  }
  if (byStore.size <= MAX_CHECKS) return;
  let settled = 0;
  for (const entry of byStore.values()) if (Number.isFinite(entry.at)) settled++;
  for (const [key, entry] of byStore) {
    if (settled <= MAX_CHECKS) break;
    if (!Number.isFinite(entry.at)) continue;
    byStore.delete(key);
    settled--;
  }
}

/**
 * Where a link's file is. A drive letter in a thread on Linux or macOS is
 * never the thread machine's, so only this computer is asked. Any other path
 * is asked of the thread's core first, which also finds a file named by its
 * tail; an absolute one it lacks may still be this computer's. Answers are
 * kept a moment for the links that ask as they scroll in; a click asks again.
 */
export function locate(store: Store, threadId: string, written: string, fresh = false): Promise<Where> {
  const key = `${threadId}\n${written}`;
  const now = Date.now();
  let byStore = checks.get(store);
  if (!byStore) checks.set(store, byStore = new Map());
  const kept = byStore.get(key);
  if (kept && !fresh && now < kept.at) {
    byStore.delete(key);
    byStore.set(key, kept);
    return kept.answer;
  }
  const answer = find(store, threadId, written);
  const entry = { at: Number.POSITIVE_INFINITY, answer };
  byStore.delete(key);
  byStore.set(key, entry);
  pruneChecks(byStore, now);
  answer.then(where => {
    const settledAt = Date.now();
    entry.at = settledAt + (where.at === 'missing' ? MISSING_MS : FOUND_MS);
    // A later look (a click) replaced this one: its answer is the link's, not this older one.
    if (byStore.get(key) !== entry) return;
    byStore.delete(key);
    byStore.set(key, entry);
    pruneChecks(byStore, settledAt);
    located.dispatchEvent(new CustomEvent('located', { detail: { store, threadId, written, missing: where.at === 'missing' } }));
  // A failed look is asked again next time, yet stays the newest until then, so an older one cannot paint over it.
  }, () => { entry.at = 0; pruneChecks(byStore, Date.now()); });
  return answer;
}

function clientKind(path: string): Promise<ClientPathKind> {
  return clientPathInfo(path).catch((): ClientPathKind => 'missing');
}

async function find(store: Store, threadId: string, written: string): Promise<Where> {
  if (!store.owner) return { at: 'unknown' };
  if (!foreignPath(written, store.core?.os)) {
    const found = await store.locateFile(threadId, written);
    if (found.ok && found.value.length > 1) throw new Error(strings.artifacts.ambiguous(written, found.value.join(', ')));
    if (found.ok && found.value.length === 1) return { at: 'thread', path: found.value[0]! };
  }
  // The thread's machine is this computer: it has already answered.
  if (!desktopShell() || store.localCore || !absolutePath(written)) return { at: 'missing', client: false };
  const path = fullPath(written, null);
  const kind = await clientKind(path);
  return kind === 'missing' ? { at: 'missing', client: true } : { at: 'client', path, kind };
}

/** A notice the chat shows for a link it could not open: a title, the path, and Copy path. */
class FileNotice {
  current = $state<{ title: string; path: string; key: number } | null>(null);
  #key = 0;

  show(title: string, path: string): void {
    this.current = { title, path, key: ++this.#key };
  }

  dismiss(): void {
    this.current = null;
  }
}

export const fileNotice = new FileNotice();

/** Opens a file of this computer: a program only after the user said yes. */
async function openOnClient(path: string, kind: ClientPathKind): Promise<void> {
  if (kind === 'missing') return fileNotice.show(strings.chat.fileLink.notFoundHere, path);
  if (kind !== 'program') return openClientPath(path);
  return confirmLaunch(path);
}

/** Both a local link and a downloaded program ask about the exact file on this computer. */
export async function confirmLaunch(path: string): Promise<void> {
  const choice = await confirm.choose({
    title: fill(strings.chat.fileLink.launchTitle, { name: baseName(path) }),
    body: fill(strings.chat.fileLink.launchBody, { path }),
    confirmLabel: strings.chat.fileLink.launch,
    altLabel: strings.chat.fileLink.reveal,
    cancelLabel: strings.common.cancel,
    danger: true
  });
  if (choice === 'confirm') await openClientPath(path, true);
  else if (choice === 'alt') await revealClientPath(path);
}

const VIEWABLE = /\.(png|jpe?g|gif|webp|avif|bmp)$/i;

/** A picture or a video of the project, read when the viewer opens. */
function mediaItem(ctx: LinkContext, path: string): MediaItem | null {
  const kind = fileKind(path);
  if (kind !== 'video' && !(kind === 'image' && VIEWABLE.test(path))) return null;
  const { store, threadId } = ctx;
  const load = async (): Promise<string> => {
    const read = await store.readFile(threadId, path);
    if (!read.ok) throw new Error(read.error);
    if (read.value.kind === 'text') throw new Error(strings.artifacts.mediaFailed);
    return read.value.url;
  };
  return { src: '', name: baseName(path), mimeType: kind === 'video' ? 'video/mp4' : 'image/png', kind, load };
}

/**
 * Whether a path of the project is a folder. A trailing slash says so; any
 * other name may be either (`glossary`, `v1.2`), so its parent's listing
 * decides, and the name's look only when the listing fails.
 */
async function isFolder(ctx: LinkContext, relative: string): Promise<boolean> {
  if (/[\\/]$/.test(relative)) return true;
  const path = relative.replaceAll('\\', '/').replace(/^\.\//, '');
  const slash = path.lastIndexOf('/');
  const listing = await ctx.store.listFiles(ctx.threadId, slash > 0 ? path.slice(0, slash) : undefined);
  if (!listing.ok) return fileKind(relative) === 'folder';
  return listing.value.some(entry => entry.path === path && entry.kind === 'dir');
}

/**
 * A file of the thread's folder, shown in Boite: the viewer for media, else the
 * panel. The panel is the open thread's, so a click whose thread was left while
 * it looked opens nothing in another one.
 */
async function showInProject(ctx: LinkContext, relative: string, line: number | undefined): Promise<void> {
  // A folder may carry a media name (`takes.mp4/`): the listing goes first.
  const folder = await isFolder(ctx, relative);
  if (ctx.store.openThread?.id !== ctx.threadId) return;
  if (folder) { ctx.store.panel.openFiles(relative.replace(/[\\/]$/, '')); return; }
  const item = mediaItem(ctx, relative);
  if (item) return ctx.show(item);
  ctx.store.panel.openFile(relative, line);
}

/** Where a missing file was looked for: this computer when it was, or the thread's runs here. */
function notFoundTitle(store: Store, client: boolean): string {
  return client || store.localCore ? strings.chat.fileLink.notFoundHere : fill(strings.chat.fileLink.notFoundOn, { machine: machineOf(store) });
}

/** A click on a chat file link, or the menu's Open. */
export async function openLink(ctx: LinkContext, written: string, line: number | undefined): Promise<void> {
  const { store, threadId } = ctx;
  const cwd = cwdOf(store, threadId);
  const where = await locate(store, threadId, written, true);
  if (where.at === 'client') return openOnClient(where.path, where.kind);
  if (where.at === 'missing') {
    return fileNotice.show(notFoundTitle(store, where.client), fullPath(written, foreignPath(written, store.core?.os) ? null : cwd));
  }
  const path = where.at === 'thread' ? where.path : written;
  const relative = cwd && !foreignPath(path, store.core?.os) ? relativeTo(cwd, path) : null;
  // The thread runs on this computer: a program asks first, the switch opens documents in their app,
  // and a file outside the project opens there too, since Boite's panel reads only the project.
  if (where.at === 'thread' && localFileDirectory(store, threadId)) {
    const full = fullPath(path, cwd);
    if (fileKind(path) === 'program' || ctx.directLinks || relative === null) return openOnClient(full, await clientKind(full));
  }
  // `relativeTo` drops a trailing slash, the one sure sign of a folder.
  if (relative !== null) return showInProject(ctx, /[\\/]$/.test(path) && !relative.endsWith('/') ? `${relative}/` : relative, line);
  const title = where.at === 'thread' ? fill(strings.chat.fileLink.outside, { machine: machineOf(store) }) : strings.chat.fileLink.elsewhere;
  fileNotice.show(title, fullPath(path, cwd));
}

/** Shows the file in its folder, on this computer: the thread's own when its core runs here. */
async function reveal(ctx: LinkContext, written: string): Promise<void> {
  const { store, threadId } = ctx;
  const where = await locate(store, threadId, written, true);
  if (where.at === 'client') return revealClientPath(where.path);
  const cwd = cwdOf(store, threadId);
  if (where.at === 'thread') {
    const path = fullPath(where.path, cwd);
    if (store.localCore) return revealClientPath(path);
    return fileNotice.show(strings.chat.fileLink.elsewhere, path);
  }
  fileNotice.show(notFoundTitle(store, where.at === 'missing' && where.client), fullPath(written, cwd));
}

/** The path as it goes on the clipboard: the file the core found, whole, or relative to the project. */
async function copied(ctx: LinkContext, written: string, relative: boolean): Promise<string> {
  const { store, threadId } = ctx;
  const cwd = cwdOf(store, threadId);
  const where = await locate(store, threadId, written).catch((): Where => ({ at: 'unknown' }));
  const path = where.at === 'thread' ? where.path : written;
  if (foreignPath(path, store.core?.os)) return fullPath(path, null);
  const whole = fullPath(path, cwd);
  const inside = relative && cwd ? relativeTo(cwd, whole.replaceAll('\\', '/')) : null;
  return inside === null ? whole : cwd!.includes('\\') ? inside.replaceAll('/', '\\') : inside;
}

/**
 * A file link's menu, on a right click or a long press: Open, Show in folder
 * where this computer can reach the file, and the path whole or relative to the project.
 */
export function linkMenu(ctx: LinkContext, written: string, line: number | undefined, copy: (text: Promise<string>) => void, failed: (reason: unknown) => void): { items: MenuItem[]; pick(id: string): void } {
  const { store, threadId } = ctx;
  const cwd = cwdOf(store, threadId);
  const items: MenuItem[] = [{ id: 'open', label: strings.chat.openLink }];
  if (desktopShell() && store.owner && (store.localCore || absolutePath(written))) items.push({ id: 'reveal', label: strings.chat.fileLink.reveal });
  items.push({ id: 'copy', label: strings.chat.copyPath });
  const insideProject = !!cwd && !foreignPath(written, store.core?.os) && (!absolutePath(written) || relativeTo(cwd, written) !== null);
  if (insideProject) items.push({ id: 'copy-relative', label: strings.chat.fileLink.copyRelative });
  return {
    items,
    pick(id) {
      if (id === 'open') void openLink(ctx, written, line).catch(failed);
      else if (id === 'reveal') void reveal(ctx, written).catch(failed);
      else copy(copied(ctx, written, id === 'copy-relative'));
    }
  };
}

/**
 * A path into a folder whose name holds a space, as a Drafts thread's
 * `2026-12-10 Draft-x` does, is cut at that space when the answer is drawn:
 * the link stops inside the folder's name and the rest is plain text or a link
 * of its own. A link that stops inside the thread's own folder takes back what
 * follows it, up to the next space after the folder.
 */
function joinSpacedPath(link: HTMLElement, cwd: string | undefined): void {
  const written = link.dataset.filePath;
  if (!cwd || !written || link.textContent !== written || !cwd.startsWith(written) || !/\s/.test(cwd[written.length] ?? '')) return;
  const pieces: { node: ChildNode; text: string }[] = [];
  let text = written;
  for (let node = link.nextSibling; node && text.length <= cwd.length; node = node.nextSibling) {
    const bare = node instanceof HTMLElement && node.matches('a.file-link') && node.textContent === node.dataset.filePath;
    if (node.nodeType !== Node.TEXT_NODE && !bare) break;
    pieces.push({ node, text: node.textContent ?? '' });
    text += node.textContent ?? '';
  }
  if (!text.startsWith(cwd)) return;
  const rest = /\s/.exec(text.slice(cwd.length));
  const path = text.slice(0, rest ? cwd.length + rest.index : text.length).replace(/[.,;!?]+$/, '');
  // Only text is split: a link the path ends inside leaves the message as written, before anything moved.
  let end = written.length;
  for (const piece of pieces) {
    if (end >= path.length) break;
    if (end + piece.text.length > path.length && piece.node.nodeType !== Node.TEXT_NODE) return;
    end += piece.text.length;
  }
  let at = written.length;
  for (const piece of pieces) {
    if (at >= path.length) break;
    if (at + piece.text.length > path.length) (piece.node as Text).splitText(path.length - at);
    at += piece.text.length;
    piece.node.remove();
  }
  link.textContent = path;
  link.dataset.filePath = path;
  link.dataset.kind = fileKind(path);
}

/**
 * Marks the file links of `node` whose file is nowhere to be found
 * (`data-missing`), each once it scrolls near the screen: such a link drops
 * its underline. Only the owner can look; a phone's links stay as drawn.
 */
export function fileChecks(node: HTMLElement, read: () => { store?: Store; threadId?: string }): { destroy(): void } {
  const seen = new WeakSet<Element>();
  const look = (link: HTMLElement): void => {
    const { store, threadId } = read();
    const written = link.dataset.filePath;
    if (!store?.owner || !threadId || !written) return;
    // A kept answer marks a new link at once; one a newer look (a click) replaced is dropped.
    const answer = locate(store, threadId, written);
    const newest = (): boolean => checks.get(store)?.get(`${threadId}\n${written}`)?.answer === answer;
    void answer.then(where => {
      if (newest()) link.toggleAttribute('data-missing', where.at === 'missing');
    }, () => { if (newest()) link.removeAttribute('data-missing'); });
  };
  const near = typeof IntersectionObserver === 'function'
    ? new IntersectionObserver(entries => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        near?.unobserve(entry.target);
        look(entry.target as HTMLElement);
      }
    }, { rootMargin: '200px' })
    : null;
  let frame = 0;
  const scan = (): void => {
    frame = 0;
    const { store, threadId } = read();
    const cwd = store && threadId ? cwdOf(store, threadId) : undefined;
    for (const link of node.querySelectorAll<HTMLElement>('a.file-link')) {
      if (seen.has(link)) continue;
      seen.add(link);
      if (cwd && /\s/.test(cwd)) joinSpacedPath(link, cwd);
      if (near) near.observe(link); else look(link);
    }
  };
  const heard = (event: Event): void => {
    const { store, threadId, written, missing } = (event as Located).detail;
    const current = read();
    if (current.store !== store || current.threadId !== threadId) return;
    for (const link of node.querySelectorAll<HTMLElement>('a.file-link')) {
      if (link.dataset.filePath === written) link.toggleAttribute('data-missing', missing);
    }
  };
  located.addEventListener('located', heard);
  const later = (): void => { if (!frame) frame = typeof requestAnimationFrame === 'function' ? requestAnimationFrame(scan) : window.setTimeout(scan, 16); };
  const observer = new MutationObserver(later);
  observer.observe(node, { childList: true, subtree: true });
  scan();
  return {
    destroy() {
      observer.disconnect();
      near?.disconnect();
      located.removeEventListener('located', heard);
      if (frame && typeof cancelAnimationFrame === 'function') cancelAnimationFrame(frame);
      else if (frame) clearTimeout(frame);
    }
  };
}
