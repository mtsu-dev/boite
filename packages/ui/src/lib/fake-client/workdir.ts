/** A thread's working directory: files, git, the panel and published artifacts. */
import { ARTIFACT_MAX_BYTES, browserTabFor, ATTACHMENT_MAX_BYTES, DEVICE_SECRET_DIRS, DEVICE_SECRET_FILE, PANEL_SURFACE_KINDS, experimentRefusal, validDesignId, validDesignSlug, ProofInputError, RpcErrorCode, VIEW_BLOCK_MAX_BYTES, VIEW_DEFAULT_HEIGHT,
  VIEW_MAX_BYTES, VIEW_TITLE_MAX, chatPreviewSizeProblem, deviceBound, proofMessage, proofPart, viewDocument, viewTitleOf,
  type FileContent, type FileEntry, type GitChange, type GitDiff, type GitStatus, type Message, type MessagePart, type PanelSurface, type Thread, type ToolDocument } from '@boite/contracts';
import { RpcFailure } from '../client';
import { FAKE_CHANGES, FAKE_DIFFS, FAKE_MEDIA, FAKE_MEDIA_PATHS, fakeBytes, fakeLanguage } from './files';
import { seededArtifact } from './agents-demo';
import { DATA_DIR, fakeWorktreeRoot, refusal, T0 } from './shared';
import type { FakeContext, FakeMethods } from './context';
import { fakeSharedFile } from './shared-access';
import { inFakeCredentialStore, inFakeDataFolder } from './projects';
import { pathKey } from './checks';

/** A stable time per path, so two runs of a capture read the same tree. */
function fileTime(ctx: FakeContext, path: string): number {
  const index = [...ctx.files.keys(), ...FAKE_MEDIA_PATHS].indexOf(path);
  return T0 - Math.max(0, index) * 3_600_000;
}

/** One directory of the fixture tree, directories first, then files by name. */
function listDir(ctx: FakeContext, path: string): FileEntry[] {
  const prefix = path === '' ? '' : `${path.replace(/[\\/]+$/, '')}/`;
  const dirs = new Set<string>();
  const files: FileEntry[] = [];
  for (const full of [...ctx.files.keys(), ...FAKE_MEDIA_PATHS]) {
    if (!full.startsWith(prefix)) continue;
    const rest = full.slice(prefix.length);
    const cut = rest.indexOf('/');
    if (cut >= 0) {
      dirs.add(rest.slice(0, cut));
      continue;
    }
    files.push({
      name: rest,
      path: full,
      kind: 'file',
      bytes: fakeBytes(full, ctx.files.get(full)),
      modifiedAt: fileTime(ctx, full)
    });
  }
  const byName = (a: FileEntry, b: FileEntry): number => a.name.localeCompare(b.name);
  return [
    ...[...dirs]
      .map((name): FileEntry => ({ name, path: `${prefix}${name}`, kind: 'dir', bytes: null, modifiedAt: T0 }))
      .sort(byName),
    ...files.sort(byName)
  ];
}

function isDirPath(ctx: FakeContext, path: string): boolean {
  if (path === '') return true;
  const prefix = `${path}/`;
  return [...ctx.files.keys(), ...FAKE_MEDIA_PATHS].some((full) => full.startsWith(prefix));
}

/** The core refuses Git reads in a folder outside a repository: the drafts folder, a project that is no repository. */
function outsideGit(ctx: FakeContext, thread: Thread): void {
  const project = ctx.projects.find(project => project.id === thread.projectId);
  if (project && (project.kind === 'drafts' || project.repository === false)) {
    throw refusal(`the working directory of thread ${thread.id} is not inside a git repository`, { reason: 'not-a-repository', threadId: thread.id });
  }
}

function lineCount(text: string): number {
  return text === '' ? 0 : text.replace(/\n$/, '').split('\n').length;
}

type DiffDocument = Extract<ToolDocument, { kind: 'diff' }>;

/**
 * The core's `files.changes` reads every finished call; the fake reads their
 * diff documents only: per file inside the directory, its first and last.
 */
function agentWrites(ctx: FakeContext, thread: Thread): Map<string, { path: string; first: DiffDocument; last: DiffDocument }> {
  const writes = new Map<string, { path: string; first: DiffDocument; last: DiffDocument }>();
  for (const message of thread.messages) {
    if (message.role !== 'assistant') continue;
    for (const part of message.parts) {
      if (part.type !== 'tool' || part.status !== 'done') continue;
      for (const doc of part.documents ?? []) {
        if (doc.kind !== 'diff') continue;
        let path: string;
        try { path = inside(ctx, thread, doc.path, 'path'); } catch { continue; }
        if (!path) continue;
        const seen = writes.get(path);
        writes.set(path, { path, first: seen?.first ?? doc, last: doc });
      }
    }
  }
  return writes;
}

/**
 * The core's `resolveInside`, and `existingInside` when `expect` is given,
 * over the fake tree: a path relative to the thread's directory or absolute
 * inside it, never out of it, answered in the relative form with forward
 * slashes the core answers with.
 */
function inside(ctx: FakeContext, thread: Thread, path: unknown, what: string, expect?: 'file' | 'dir'): string {
  if (typeof path !== 'string') throw refusal(`${what} must be a path, got ${typeof path}`);
  const root = thread.cwd.replace(/[\\/]+$/, '').replace(/\\/g, '/');
  let rest = path.replace(/\\/g, '/');
  if (/^([a-z]:)?\//i.test(rest)) {
    if (rest.toLowerCase() !== root.toLowerCase() && !rest.toLowerCase().startsWith(`${root.toLowerCase()}/`)) {
      throw refusal(`${what} leaves the thread's working directory: ${path}`);
    }
    rest = rest.slice(root.length);
  }
  const parts: string[] = [];
  for (const part of rest.split('/')) {
    if (part === '' || part === '.') continue;
    if (part !== '..') parts.push(part);
    else if (parts.pop() === undefined) throw refusal(`${what} leaves the thread's working directory: ${path}`, what === 'git.diff path' ? { says: 'diff-outside', what, path } : undefined);
  }
  const relative = parts.join('/');
  if (deviceBound(ctx.bus.principal)) {
    const target = relative ? `${root}/${relative}` : root;
    if (inFakeDataFolder(target)) {
      const project = ctx.projects.find(project => project.id === thread.projectId);
      const roots = project ? [project.path, fakeWorktreeRoot(project.path, ctx.settings.worktreeStorage, project.id)] : [];
      const key = pathKey(target), data = pathKey(DATA_DIR);
      if (!roots.map(pathKey).some(root => root.startsWith(`${data}/`) && (key === root || key.startsWith(`${root}/`)))) {
        throw refusal(`a paired device does not read boite's data folder: ${path}`);
      }
    }
    if (inFakeCredentialStore(target) || parts.some(part => DEVICE_SECRET_DIRS.has(part.toLowerCase()))
      || DEVICE_SECRET_FILE.test(target.split('/').at(-1) ?? '')) {
      throw refusal(`a paired device does not read credential files; open ${path} on the owner's machine`);
    }
  }
  if (expect === undefined) return relative;
  const isFile = ctx.files.has(relative) || FAKE_MEDIA[relative] !== undefined;
  const isDir = isDirPath(ctx, relative);
  if (!isFile && !isDir) throw refusal(`${what} does not exist: ${path}`);
  if (expect === 'file' && !isFile) throw refusal(`${what} is not a file: ${path}`);
  if (expect === 'dir' && !isDir) throw refusal(`${what} is not a directory: ${path}`);
  return relative;
}

/**
 * The core's `checkSurface` in `agent.ts`: a file that is there, a directory
 * that is, a diff path inside the directory, an http or https url, and the
 * relative path every client compares tabs by.
 */
export function checkSurface(ctx: FakeContext, thread: Thread, surface: PanelSurface): PanelSurface {
  const kind = (surface as { kind?: unknown } | null | undefined)?.kind;
  if (typeof kind !== 'string' || !(PANEL_SURFACE_KINDS as readonly string[]).includes(kind)) {
    throw refusal(`panel.open does not know the surface ${String(kind)}`);
  }
  const path = (surface as { path?: unknown }).path;
  if (kind === 'file') {
    if (typeof path !== 'string' || path.length === 0) throw refusal('panel.open file needs a path');
    const found = inside(ctx, thread, path, 'panel.open file path', 'file');
    const line = (surface as { line?: unknown }).line;
    if (line === undefined || line === null) return { kind, path: found };
    if (typeof line !== 'number' || !Number.isInteger(line) || line < 1) {
      throw refusal(`panel.open line must be a line number, got ${String(line)}`);
    }
    return { kind, path: found, line };
  }
  if (kind === 'files') {
    if (path === undefined || path === null) return { kind };
    return { kind, path: inside(ctx, thread, path, 'panel.open files path', 'dir') };
  }
  if (kind === 'diff') {
    // A diff names a file that may be gone from the working tree.
    if (path === undefined || path === null) return { kind };
    return { kind, path: inside(ctx, thread, path, 'panel.open diff path') };
  }
  if (kind === 'browser') {
    const url = (surface as { url?: unknown }).url;
    let parsed: URL;
    try {
      parsed = new URL(String(url));
    } catch {
      throw refusal(`panel.open browser needs a url, got ${String(url)}`);
    }
    if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
      throw refusal(`panel.open browser takes http or https, not ${parsed.protocol.replace(':', '')}`);
    }
    return { kind, url: parsed.href };
  }
  if (kind === 'design') {
    const denied = experimentRefusal('design', ctx.core.version);
    if (denied !== null) throw refusal(denied);
    const slug = (surface as { slug?: unknown }).slug;
    const frameId = (surface as { frameId?: unknown }).frameId;
    if (slug !== undefined && slug !== null && !validDesignSlug(slug)) {
      throw refusal(`panel.open design slug is invalid: ${String(slug)}`);
    }
    if (frameId !== undefined && frameId !== null && !validDesignId(frameId)) {
      throw refusal(`panel.open design frameId is invalid: ${String(frameId)}`);
    }
    return {
      kind,
      ...(typeof slug === 'string' ? { slug } : {}),
      ...(typeof frameId === 'string' ? { frameId } : {}),
    };
  }
  return { kind: kind as 'trace' | 'tasks' };
}

export function workdirMethods(ctx: FakeContext, all: () => Pick<FakeMethods, 'browser.command' | 'browser.remoteStatus'>) {
  const snapshots = ctx.artifacts;
  /** The tab Open showed for each question, as the core keeps it. */
  const pageTabs = new Map<string, string>();
  async function publish(threadId: string, source: string | undefined, parts: MessagePart[]): Promise<Message> {
    const method = parts.length ? 'artifacts.prove' : 'artifacts.publish';
    const thread = ctx.thread(threadId);
    if (thread.archived) throw refusal(`${method} needs an active thread`);
    const turn = thread.turns.at(-1);
    if (!turn) throw refusal(`${method} needs a thread with a turn`);
    if (source === undefined && !parts.length) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'artifacts.publish.path: expected a file path', data: { field: 'path' } });
    if (source !== undefined) {
      const path = inside(ctx, thread, source, 'artifacts.publish path', 'file');
      const media = FAKE_MEDIA[path];
      const body = media ? new Uint8Array(await (await fetch(media.url())).arrayBuffer()) : new TextEncoder().encode(ctx.files.get(path) ?? '');
      if (body.length > ARTIFACT_MAX_BYTES) throw refusal('artifacts.publish file must be at most 512 MB');
      if (thread.archived) throw refusal(`${method} needs an active thread`);
      const name = path.split('/').at(-1) ?? path;
      const mimeType = media?.mime ?? 'application/octet-stream';
      if (body.length > ATTACHMENT_MAX_BYTES) {
        const id = `artifact-${++ctx.seq}`;
        const url = URL.createObjectURL(new Blob([body], { type: mimeType }));
        ctx.artifactUrls.add(url);
        snapshots.set(id, { name, mimeType, url, bytes: body.length });
        parts.push({ type: 'artifact', id, name, mimeType, bytes: body.length, source: path });
      } else {
        let binary = '';
        for (const byte of body) binary += String.fromCharCode(byte);
        parts.push({ type: 'file', name, mimeType, data: btoa(binary), source: path });
      }
    }
    const message: Message = { id: `m-${++ctx.seq}`, threadId, turnId: turn.id, role: 'assistant', state: 'complete', createdAt: ctx.now(), parts };
    thread.messages.push(message);
    ctx.emitToThread(thread.id, 'message.started', structuredClone(message));
    ctx.emitToThread(thread.id, 'message.completed', { threadId, messageId: message.id, state: 'complete' });
    return structuredClone(message);
  }
  /** Each block's page by its HTML, so a block drawn again keeps its address, as the core's ticket does. */
  const viewBlocks = new Map<string, string>();
  return {
    'artifacts.preview': async ({ threadId, path }) => {
      const thread = ctx.thread(threadId);
      if (thread.archived) throw refusal('artifacts.preview needs an active thread');
      const relative = inside(ctx, thread, path, 'artifacts.preview path', 'file');
      if (!/\.html?$/i.test(relative)) throw refusal('artifacts.preview path must be an HTML file');
      const url = `http://preview.invalid/${encodeURIComponent(threadId)}/${encodeURIComponent(relative)}`;
      ctx.emitToThread(threadId, 'panel.requested', { threadId, surface: { kind: 'browser', url }, at: ctx.now() });
      return { url, shown: ctx.bus.subscribed.has(threadId) };
    },
    'artifacts.previewClose': async ({ threadId, path }) => {
      const thread = ctx.thread(threadId);
      inside(ctx, thread, path, 'artifacts.previewClose path');
      return { ok: true as const };
    },
    'artifacts.read': async ({ threadId, messageId, artifactId, view, previewMax }) => {
      const problem = chatPreviewSizeProblem(previewMax);
      if (problem) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `artifacts.read.previewMax: expected one of ${problem.expected}`, data: problem });
      const message = ctx.thread(threadId).messages.find(m => m.id === messageId);
      const value = snapshots.get(artifactId) ?? seededArtifact(ctx, artifactId);
      const part = message?.parts.find(p => p.type === 'artifact' && p.id === artifactId);
      if (!value || part?.type !== 'artifact') throw refusal('artifacts.read needs an artifact from this message and thread');
      if (previewMax !== undefined) {
        const key = JSON.stringify([threadId, messageId, artifactId, previewMax]);
        const copy = await ctx.imagePreviews.read(key, previewMax, async () => {
          const response = await fetch(value.url);
          return response.ok ? response.blob() : null;
        });
        if (!copy) return { ...value, url: '', mimeType: 'image/webp' };
        return { ...value, url: `data:${copy.mimeType};base64,${copy.data}`, mimeType: copy.mimeType };
      }
      if (view && !part.view) throw refusal('artifacts.read view needs an artifact published with boite view');
      return { ...value };
    },
    'artifacts.viewCheck': async (params) => {
      const thread = ctx.thread(params.threadId);
      if (thread.archived) throw refusal('artifacts.viewCheck needs an active thread');
      if (!thread.turns.at(-1)) throw refusal('artifacts.viewCheck needs a thread with a turn');
      if (params.script !== undefined && typeof params.script !== 'string') throw refusal('artifacts.viewCheck script must be JavaScript text');
      if (params.scheme !== undefined && params.scheme !== 'dark' && params.scheme !== 'light') throw refusal('artifacts.viewCheck scheme must be dark or light');
      fakeSharedFile(ctx, params.threadId, params.path, 'publish');
      const path = inside(ctx, thread, params.path, 'artifacts.viewCheck path', 'file');
      if (!/\.html?$/i.test(path)) throw refusal('artifacts.viewCheck path must be an HTML file');
      const source = ctx.files.get(path) ?? '';
      if (!source.trim()) throw refusal('artifacts.viewCheck page is empty');
      if (new TextEncoder().encode(viewDocument(source)).length > VIEW_MAX_BYTES) throw refusal('artifacts.viewCheck page must be at most 4 MB');
      const remote = /<(?:script|link|img|iframe)\b[^>]*\s(?:src|href)\s*=\s*["']?((?:https?:)?\/\/[^"'\s>]+)/i.exec(source);
      if (remote) throw refusal(`artifacts.viewCheck page is not ready to show. Fix the file and run the command again:\n- ${remote[1]} is remote, and a view loads nothing remote.`);
      // The in-memory client has no isolated browser. Never pretend it captured or executed a page.
      return { checked: false, errors: ['the draft could not be checked: this client has no available browser'], advice: [], captures: [] };
    },
    'artifacts.viewBlock': async ({ html }) => {
      if (typeof html !== 'string' || !html.trim()) throw refusal('artifacts.viewBlock html must be the HTML of a view block');
      if (new TextEncoder().encode(html).length > VIEW_BLOCK_MAX_BYTES) throw refusal(`artifacts.viewBlock html must be at most ${VIEW_BLOCK_MAX_BYTES / 1024} KB`);
      let url = viewBlocks.get(html);
      if (!url) {
        url = URL.createObjectURL(new Blob([viewDocument(html)], { type: 'text/html' }));
        ctx.artifactUrls.add(url);
        viewBlocks.set(html, url);
      }
      return { url };
    },
    // The real core embeds local files and loads the page in a headless browser; here the page is stored as written.
    'artifacts.view': async (params) => {
      const thread = ctx.thread(params.threadId);
      if (thread.archived) throw refusal('artifacts.view needs an active thread');
      const turn = thread.turns.at(-1);
      if (!turn) throw refusal('artifacts.view needs a thread with a turn');
      const path = inside(ctx, thread, params.path, 'artifacts.view path', 'file');
      if (!/\.html?$/i.test(path)) throw refusal('artifacts.view path must be an HTML file');
      const source = ctx.files.get(path) ?? '';
      if (!source.trim()) throw refusal('artifacts.view page is empty');
      const remote = /<(?:script|link|img|iframe)\b[^>]*\s(?:src|href)\s*=\s*["']?((?:https?:)?\/\/[^"'\s>]+)/i.exec(source);
      if (remote) throw refusal(`artifacts.view page is not ready to show. Fix the file and run the command again:\n- ${remote[1]} is remote, and a view loads nothing remote.`);
      const body = new TextEncoder().encode(viewDocument(source));
      const id = `artifact-${++ctx.seq}`;
      const name = path.split('/').at(-1) ?? path;
      const url = URL.createObjectURL(new Blob([body], { type: 'text/html' }));
      ctx.artifactUrls.add(url);
      snapshots.set(id, { name, mimeType: 'text/html', url, bytes: body.length });
      const title = (params.title?.replace(/\s+/g, ' ').trim() || viewTitleOf(source) || name.replace(/\.html?$/i, '')).slice(0, VIEW_TITLE_MAX);
      const message: Message = {
        id: `m-${++ctx.seq}`, threadId: thread.id, turnId: turn.id, role: 'assistant', state: 'complete', createdAt: ctx.now(),
        parts: [{ type: 'artifact', id, name, mimeType: 'text/html', bytes: body.length, view: { title, height: VIEW_DEFAULT_HEIGHT, source: path } }],
      };
      thread.messages.push(message);
      ctx.emitToThread(thread.id, 'message.started', structuredClone(message));
      ctx.emitToThread(thread.id, 'message.completed', { threadId: thread.id, messageId: message.id, state: 'complete' });
      return { message: structuredClone(message), checked: false, advice: [] };
    },
    'artifacts.publish': params => publish(params.threadId, params.path, []),
    'artifacts.prove': async (params) => {
      const { threadId, messageId } = params;
      const messages = ctx.thread(threadId).messages;
      let proof: MessagePart;
      try {
        // As the core: without a message ID, the newest message whose command output holds the line.
        const message = messageId === undefined ? proofMessage(params.line, [...messages].reverse()) : messages.find(entry => entry.id === messageId);
        if (!message) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `message ${messageId} is not a message of thread ${threadId}`, data: { messageId } });
        proof = proofPart({ ...params, messageId: message.id }, message.parts, { latest: messageId === undefined });
      } catch (error) {
        if (error instanceof ProofInputError) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: error.message, data: { field: error.field } });
        throw error;
      }
      return publish(params.threadId, params.path, [proof]);
    },
    'panel.open': async (params) => {
      const thread = ctx.thread(params.threadId);
      const surface = checkSurface(ctx, thread, params.surface);
      // The core sends this to every client subscribed to the thread, and
      // `shown` says whether there was one to receive it.
      const shown = ctx.bus.subscribed.has(thread.id);
      // As the core does: a page is a new tab of the conversation's browser.
      if (surface.kind === 'browser') {
        const { tabId } = await all()['browser.command']({ threadId: thread.id, action: { kind: 'open', url: surface.url, manual: true } });
        await all()['browser.command']({ threadId: thread.id, tabId, action: { kind: 'show' } });
      } else ctx.emitToThread(thread.id, 'panel.requested', { threadId: thread.id, surface, at: ctx.now() });
      return { shown };
    },
    'questions.openPage': async ({ threadId, questionId }) => {
      const thread = ctx.thread(threadId);
      const question = ctx.pendingQuestions.get(questionId)?.request;
      // As the core: a decision card's Review opens a page as a tab, a file or the changes on the panel.
      const target = question?.threadId !== thread.id ? undefined : question.open !== undefined ? { kind: 'browser' as const, url: question.open.url } : question.decision?.review;
      if (target === undefined) throw refusal(`questions.openPage: ${questionId} is not a pending question with a page`);
      const surface = checkSurface(ctx, thread, target);
      if (surface.kind !== 'browser') {
        ctx.emitToThread(thread.id, 'panel.requested', { threadId: thread.id, surface, at: ctx.now() });
        return { ok: true as const };
      }
      // As the core: the tab Open showed before, wherever its sign-in led it; else the agent's tab already on that page; else a new tab.
      const key = `${thread.id}:${questionId}`, tabs = (await all()['browser.remoteStatus']({ threadId: thread.id })).tabs;
      const found = tabs.find((tab) => tab.tabId === pageTabs.get(key)) ?? browserTabFor(tabs, surface.url);
      if (found) {
        await all()['browser.command']({ threadId: thread.id, tabId: found.tabId, action: { kind: 'activate' } });
        pageTabs.set(key, found.tabId);
        return { ok: true as const, tabId: found.tabId };
      }
      const { tabId } = await all()['browser.command']({ threadId: thread.id, action: { kind: 'open', url: surface.url, manual: true } });
      if (tabId) pageTabs.set(key, tabId); else pageTabs.delete(key);
      return { ok: true as const, ...(tabId ? { tabId } : {}) };
    },
    'git.status': async (params) => {
      const thread = ctx.thread(params.threadId);
      outsideGit(ctx, thread);
      const branch = thread.branch ?? 'main';
      const status: GitStatus = {
        branch,
        upstream: `origin/${branch}`,
        ahead: 2,
        behind: 1,
        changes: structuredClone(FAKE_CHANGES)
      };
      return status;
    },
    'git.diff': async (params) => {
      const thread = ctx.thread(params.threadId);
      outsideGit(ctx, thread);
      const path = inside(ctx, thread, params.path, 'git.diff path');
      const change = FAKE_CHANGES.find((one) => one.path === path);
      if (!change) throw ctx.notFound('change', path);
      // The origin the status gave is checked like the path; the fixture already knows it.
      if (params.oldPath !== undefined && params.oldPath !== null) inside(ctx, thread, params.oldPath, 'git.diff oldPath');
      const sides = FAKE_DIFFS[path] ?? {
        // A row with no fixture of its own still opens on two readable sides.
        oldText: `// ${path}
const ready = false;
`,
        newText: `// ${path}
const ready = true;
`,
        binary: false,
        truncated: false
      };
      const diff: GitDiff = { path: change.path, oldPath: change.oldPath, status: change.status, ...sides };
      return diff;
    },
    'files.changes': async (params) => {
      const thread = ctx.thread(params.threadId);
      const changes = [...agentWrites(ctx, thread).values()].map(({ path, first, last }): GitChange => {
        const added = first.oldText === '';
        return { path, status: added ? 'added' : 'modified', oldPath: null, staged: false, additions: added ? lineCount(last.newText) : null, deletions: added ? 0 : null };
      });
      return { changes: changes.sort((a, b) => a.path < b.path ? -1 : a.path > b.path ? 1 : 0) };
    },
    'files.changeDiff': async (params) => {
      const thread = ctx.thread(params.threadId);
      const path = inside(ctx, thread, params.path, 'files.changeDiff path');
      const write = agentWrites(ctx, thread).get(path);
      if (!write) throw refusal(`files.changeDiff: no call of this thread changed ${params.path}`, { field: 'path', path: params.path, expected: 'a path files.changes lists' });
      const added = write.first.oldText === '';
      return { path, oldPath: null, status: added ? 'added' : 'modified', oldText: added ? null : write.first.oldText, newText: write.last.newText, binary: false, truncated: false, partial: false };
    },
    'files.list': async (params) => {
      const thread = ctx.thread(params.threadId);
      fakeSharedFile(ctx,params.threadId,params.path||'.');
      return listDir(ctx, inside(ctx, thread, params.path ?? '', 'files.list path', 'dir')).filter(entry=>{try{fakeSharedFile(ctx,params.threadId,entry.path,'read',true);return true;}catch{return false;}});
    },
    'files.read': async (params) => {
      fakeSharedFile(ctx,params.threadId,params.path);
      const path = inside(ctx, ctx.thread(params.threadId), params.path, 'files.read path', 'file');
      // A picture, a sound and anything else binary answer as a url, the way
      // the core hands out a ticket, except that these carry their own bytes.
      const media = FAKE_MEDIA[path];
      if (media) {
        const url = media.url();
        const blob: FileContent = {
          kind: media.kind,
          path,
          bytes: fakeBytes(path, undefined),
          modifiedAt: fileTime(ctx, path),
          mime: media.mime,
          url,
          // A PDF carries its bytes for the panel's preview, as the core's does.
          ...(media.mime === 'application/pdf' ? { data: url.slice(url.indexOf(',') + 1) } : {})
        };
        return blob;
      }
      const text = ctx.files.get(path) ?? '';
      const content: FileContent = {
        kind: 'text',
        path,
        bytes: text.length,
        modifiedAt: fileTime(ctx, path),
        text,
        truncated: false,
        language: fakeLanguage(path),
        // The fixture keeps no bytes: a text with the sign of an unread byte stands for a file in Latin-1.
        ...(text.includes('\u{fffd}') ? { lossy: true as const, url: `data:application/octet-stream,${encodeURIComponent(text).replaceAll('%EF%BF%BD', '%E9')}` } : {})
      };
      return content;
    },
    'files.locate': async (params) => {
      fakeSharedFile(ctx,params.threadId,params.path);
      const thread = ctx.thread(params.threadId);
      if (typeof params.path !== 'string' || params.path.length === 0) throw refusal(`files.locate path: expected a file path, got ${JSON.stringify(params.path)}`);
      try {
        inside(ctx, thread, params.path, 'files.locate path', 'file');
        return [params.path];
      } catch { /* Not there as written: look for it by its tail, as the core does. */ }
      const tail = params.path.replace(/\\/g, '/').split('/').filter((part) => part !== '' && part !== '.').join('/').toLowerCase();
      if (tail === '' || /^([a-z]:)?\//i.test(params.path) || tail.split('/').includes('..')) return [];
      const found = [...ctx.files.keys(), ...FAKE_MEDIA_PATHS].filter((path) => path.toLowerCase() === tail || path.toLowerCase().endsWith(`/${tail}`));
      const depth = Math.min(...found.map((path) => path.split('/').length));
      return found.filter((path) => path.split('/').length === depth).sort();
    },
    'files.write': async (params) => {
      const thread = ctx.thread(params.threadId);
      const path = inside(ctx, thread, params.path, 'files.write path');
      // The file may be new, its directory may not, and what is there already has to be a file.
      inside(ctx, thread, path.includes('/') ? path.slice(0, path.lastIndexOf('/')) : '', 'files.write path directory', 'dir');
      if (isDirPath(ctx, path)) throw refusal(`files.write path is not a file: ${params.path}`);
      if (FAKE_MEDIA[path]) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'this file is not text' });
      }
      ctx.files.set(path, params.text);
      return { bytes: params.text.length, modifiedAt: ctx.now() };
    },
  } satisfies Partial<FakeMethods>;
}
