/**
 * Git-first Design store living under `.boite/designs/<slug>/` in each thread's
 * working directory. Watches `.boite/designs/` so edits made directly by an
 * agent on disk live-reload the canvas via `design.updated`.
 */
import { existsSync, statSync, watch, type FSWatcher } from 'node:fs';
import { mkdir, readdir, readFile, rm, writeFile } from 'node:fs/promises';
import { dirname } from 'node:path';
import {
  DESIGN_ANNOTATIONS_MAX,
  DESIGN_DOC_MAX_BYTES,
  DESIGN_FRAMES_MAX,
  DESIGN_HTML_MAX_BYTES,
  DESIGN_ROOT,
  DESIGN_VERSION,
  FILE_ROUTE,
  deviceBound,
  designDocumentError,
  safeDesignFramePath,
  safeDesignRelativePath,
  slugifyDesignTitle,
  validDesignId,
  validDesignSlug,
} from '@boite/contracts';
import type {
  DesignAnnotation,
  DesignBundle,
  DesignDocument,
  DesignFrame,
  DesignImportResult,
  DesignImportSource,
  DesignSummary,
  DesignSystemExtraction,
  RpcParams,
  ThreadId,
} from '@boite/contracts';
import type { RpcContext } from '../router.ts';
import type { Core } from '../core.ts';
import { refused } from '../errors.ts';
import { assertDeviceReadable, assertDeviceFile, existingInside, mediaOf, resolveInside, threadCwd, writeLandsInside } from '../workdir.ts';
import type { ImportedDesignData } from './importers.ts';
import { extractProjectDesignSystem } from './extract-system.ts';

const FRAME_GAP = 64;
const WATCH_DEBOUNCE_MS = 120;

const DEFAULT_TOKENS_CSS = `:root {
  --bg: #ffffff;
  --surface: #f6f7f9;
  --text: #111827;
  --muted: #6b7280;
  --accent: #2563eb;
  --border: #e5e7eb;
  --radius: 12px;
  --font-sans: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
}
`;

const STARTER_FRAME_HTML = (title: string): string => `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <link rel="stylesheet" href="../tokens.css" />
  <style>
    * { box-sizing: border-box; }
    body {
      margin: 0;
      min-height: 100vh;
      font-family: var(--font-sans, system-ui, sans-serif);
      background: var(--bg, #fff);
      color: var(--text, #111);
      padding: 40px;
      display: flex;
      flex-direction: column;
      gap: 24px;
    }
    .hero {
      padding: 32px;
      border-radius: var(--radius, 12px);
      background: var(--surface, #f6f7f9);
      border: 1px solid var(--border, #e5e7eb);
    }
    h1 { margin: 0 0 8px; font-size: 28px; }
    p { margin: 0; color: var(--muted, #6b7280); font-size: 15px; line-height: 1.5; }
    .cta {
      margin-top: 20px;
      display: inline-flex;
      align-items: center;
      padding: 10px 18px;
      border-radius: var(--radius, 12px);
      background: var(--accent, #2563eb);
      color: #fff;
      font-weight: 600;
      border: none;
    }
  </style>
</head>
<body>
  <section class="hero">
    <h1>${title.replace(/[<>&]/g, '')}</h1>
    <p>Edit this artboard HTML directly or ask an agent to iterate on it.</p>
    <button class="cta" type="button">Primary action</button>
  </section>
</body>
</html>
`;

/** Finds a non-overlapping canvas coordinate for a new artboard (shelf placement). */
export function findOpenSpot(frames: readonly DesignFrame[], width: number, height: number): { x: number; y: number } {
  if (frames.length === 0) return { x: 0, y: 0 };
  let rightMost = 0;
  let minY = frames[0]!.y;
  for (const frame of frames) {
    rightMost = Math.max(rightMost, frame.x + frame.width);
    minY = Math.min(minY, frame.y);
  }
  const candidate = { x: rightMost + FRAME_GAP, y: minY };
  const overlaps = (x: number, y: number): boolean =>
    frames.some(
      (f) =>
        x < f.x + f.width + FRAME_GAP / 2 &&
        x + width + FRAME_GAP / 2 > f.x &&
        y < f.y + f.height + FRAME_GAP / 2 &&
        y + height + FRAME_GAP / 2 > f.y,
    );
  if (!overlaps(candidate.x, candidate.y)) return candidate;
  let maxBottom = 0;
  for (const frame of frames) maxBottom = Math.max(maxBottom, frame.y + frame.height);
  return { x: 0, y: maxBottom + FRAME_GAP };
}

interface WatchEntry {
  identity: string;
  watcher: FSWatcher;
  threads: Set<ThreadId>;
  timers: Map<string, ReturnType<typeof setTimeout>>;
}

export class DesignStore {
  private readonly watchers = new Map<string, WatchEntry>();

  constructor(private readonly core: Core) {}

  private designDir(cwd: string, slug: string): { absolute: string; relative: string } {
    if (!validDesignSlug(slug)) throw refused(`invalid design slug: ${String(slug)}`, { slug });
    return resolveInside(cwd, `${DESIGN_ROOT}/${slug}`, 'design directory');
  }

  // Multiple threads and devices can share one design on disk. Reserve the
  // directory before yielding and release the next writer even after failure.
  private readonly writes = new Map<string, Promise<void>>();

  private async mutate<T>(cwd: string, slug: string, write: () => Promise<T>): Promise<T> {
    const key = this.designDir(cwd, slug).absolute;
    const previous = this.writes.get(key);
    const { promise, resolve } = Promise.withResolvers<void>();
    this.writes.set(key, promise);
    try {
      await previous;
      return await write();
    } finally {
      if (this.writes.get(key) === promise) this.writes.delete(key);
      resolve();
    }
  }

  private insert<T>(cwd: string, base: string, explicit: boolean, write: (slug: string) => Promise<T>): Promise<T> {
    let slug = base;
    let suffix = 2;
    const exists = () => existsSync(resolveInside(cwd, `${DESIGN_ROOT}/${slug}/design.json`, 'design').absolute);
    if (!explicit) {
      while (this.writes.has(this.designDir(cwd, slug).absolute) || exists()) {
        slug = `${base.slice(0, 40)}-${suffix++}`;
      }
    }
    return this.mutate(cwd, slug, async () => {
      if (exists()) throw refused(`design "${slug}" already exists`, { slug });
      return write(slug);
    });
  }

  private async ensureWritePath(cwd: string, relPath: string): Promise<string> {
    const resolved = resolveInside(cwd, relPath, 'design file');
    if (!writeLandsInside(cwd, resolved.relative)) {
      throw refused(`design path leaves working directory: ${relPath}`, { path: relPath });
    }
    await mkdir(dirname(resolved.absolute), { recursive: true });
    return resolved.absolute;
  }

  private watchDir(cwd: string, threadId: ThreadId): void {
    const root = resolveInside(cwd, DESIGN_ROOT, 'design root');
    let identity: string;
    try {
      // A folder recreated in place can immediately reuse its predecessor's inode.
      const stat = statSync(root.absolute, { bigint: true });
      identity = `${stat.dev}:${stat.ino}:${stat.birthtimeNs}`;
    } catch {
      return;
    }
    const existing = this.watchers.get(root.absolute);
    if (existing) {
      if (existing.identity === identity) {
        existing.threads.add(threadId);
        return;
      }
      // Directory was deleted and recreated; preserve subscribers and re-arm.
      const prevThreads = new Set(existing.threads);
      this.unwatch(root.absolute);
      prevThreads.add(threadId);
      this.armWatcher(root.absolute, identity, prevThreads);
      return;
    }
    this.armWatcher(root.absolute, identity, new Set([threadId]));
  }

  private armWatcher(rootAbs: string, identity: string, threads: Set<ThreadId>): void {
    try {
      const entry: WatchEntry = {
        identity,
        threads,
        timers: new Map(),
        watcher: watch(rootAbs, { recursive: true }, (_event, filename) => {
          if (this.watchers.get(rootAbs) !== entry || typeof filename !== 'string') return;
          const slug = filename.replace(/\\/g, '/').split('/')[0] ?? '';
          if (!validDesignSlug(slug)) return;
          const prev = entry.timers.get(slug);
          if (prev) clearTimeout(prev);
          const timer = setTimeout(() => {
            entry.timers.delete(slug);
            const at = Date.now();
            for (const tid of entry.threads) {
              this.core.bus.emit('design.updated', { threadId: tid, slug, at, disk: true });
            }
          }, WATCH_DEBOUNCE_MS);
          timer.unref?.();
          entry.timers.set(slug, timer);
        }),
      };
      entry.watcher.on('error', () => {
        if (this.watchers.get(rootAbs) === entry) this.unwatch(rootAbs);
      });
      this.watchers.set(rootAbs, entry);
    } catch {
      // Recursive fs.watch is best-effort on platforms/filesystems without support.
    }
  }

  private unwatch(key: string): void {
    const entry = this.watchers.get(key);
    if (!entry) return;
    this.watchers.delete(key);
    for (const timer of entry.timers.values()) clearTimeout(timer);
    try {
      entry.watcher.close();
    } catch {
      // Already closed.
    }
  }

  unwatchThread(threadId: ThreadId): void {
    for (const [key, entry] of [...this.watchers.entries()]) {
      entry.threads.delete(threadId);
      if (entry.threads.size === 0) this.unwatch(key);
    }
  }

  close(): void {
    for (const key of [...this.watchers.keys()]) this.unwatch(key);
  }

  private emitUpdated(cwd: string, threadId: ThreadId, slug: string, at = Date.now()): void {
    // Cancel only notifications already queued by this write. A subsequent
    // edit from an editor or agent must arrive even in the same millisecond.
    const root = resolveInside(cwd, DESIGN_ROOT, 'design root');
    const entry = this.watchers.get(root.absolute);
    const pending = entry?.timers.get(slug);
    if (pending) {
      clearTimeout(pending);
      entry?.timers.delete(slug);
    }
    const threads = new Set(entry?.threads);
    threads.add(threadId);
    for (const id of threads) this.core.bus.emit('design.updated', { threadId: id, slug, at });
  }

  private async readDocument(cwd: string, slug: string): Promise<DesignDocument> {
    const dir = this.designDir(cwd, slug);
    const file = existingInside(cwd, `${dir.relative}/design.json`, 'file', 'design.json');
    if (file.stats.size > DESIGN_DOC_MAX_BYTES) {
      throw refused(`design.json for ${slug} exceeds ${DESIGN_DOC_MAX_BYTES} bytes`, { slug });
    }
    let parsed: unknown;
    try {
      parsed = JSON.parse(await readFile(file.absolute, 'utf8'));
    } catch (error) {
      throw refused(`design.json for ${slug} is not valid JSON: ${(error as Error).message}`, { slug });
    }
    const err = designDocumentError(parsed);
    if (err !== null) throw refused(`invalid design.json for ${slug}: ${err}`, { slug });
    const doc = parsed as DesignDocument;
    if (doc.slug !== slug) throw refused(`design.json slug must match directory ${slug}`, { slug });
    return doc;
  }

  private async writeDocument(cwd: string, doc: DesignDocument): Promise<DesignDocument> {
    const stamped: DesignDocument = { ...doc, updatedAt: Math.max(Date.now(), (doc.updatedAt ?? 0) + 1) };
    const err = designDocumentError(stamped);
    if (err !== null) throw refused(`invalid design document: ${err}`, { slug: doc.slug });
    const serialized = `${JSON.stringify(stamped, null, 2)}\n`;
    if (Buffer.byteLength(serialized, 'utf8') > DESIGN_DOC_MAX_BYTES) {
      throw refused(`design.json exceeds ${DESIGN_DOC_MAX_BYTES} bytes`, { slug: doc.slug });
    }
    const path = await this.ensureWritePath(cwd, `${DESIGN_ROOT}/${stamped.slug}/design.json`);
    await writeFile(path, serialized, 'utf8');
    return stamped;
  }

  async list(threadId: ThreadId): Promise<DesignSummary[]> {
    const cwd = threadCwd(this.core, threadId);
    const root = resolveInside(cwd, DESIGN_ROOT, 'design root');
    if (!existsSync(root.absolute)) return [];
    this.watchDir(cwd, threadId);
    const entries = await readdir(root.absolute, { withFileTypes: true });
    const summaries: DesignSummary[] = [];
    for (const entry of entries) {
      if (!entry.isDirectory() || !validDesignSlug(entry.name)) continue;
      try {
        const doc = await this.readDocument(cwd, entry.name);
        summaries.push({
          slug: doc.slug,
          title: doc.title,
          ...(doc.description ? { description: doc.description } : {}),
          frameCount: doc.frames.length,
          openAnnotations: doc.annotations.filter((a) => !a.resolved).length,
          ...(doc.source ? { sourceKind: doc.source.kind } : {}),
          updatedAt: doc.updatedAt,
        });
      } catch {
        // Ignore incomplete or unreadable folders.
      }
    }
    return summaries.sort((a, b) => b.updatedAt - a.updatedAt);
  }

  async get(threadId: ThreadId, slug: string, paired = false): Promise<DesignBundle> {
    const cwd = threadCwd(this.core, threadId);
    const document = await this.readDocument(cwd, slug);
    this.watchDir(cwd, threadId);

    const baseRel = `${DESIGN_ROOT}/${slug}`;
    let tokensCss = '';
    if (safeDesignRelativePath(document.tokensFile) && document.tokensFile !== 'design.json') {
      try {
        const tokFile = existingInside(cwd, `${baseRel}/${document.tokensFile}`, 'file', 'design tokens');
        if (paired) assertDeviceFile(this.core, threadId, cwd, tokFile.relative);
        if (tokFile.stats.size <= DESIGN_HTML_MAX_BYTES) {
          tokensCss = await readFile(tokFile.absolute, 'utf8');
        }
      } catch {
        tokensCss = '';
      }
    }

    const frames: Record<string, string> = {};
    for (const frame of document.frames) {
      if (!safeDesignFramePath(frame.file)) continue;
      try {
        const htmlFile = existingInside(cwd, `${baseRel}/${frame.file}`, 'file', 'design frame');
        if (paired) assertDeviceFile(this.core, threadId, cwd, htmlFile.relative);
        if (htmlFile.stats.size <= DESIGN_HTML_MAX_BYTES) {
          frames[frame.id] = await readFile(htmlFile.absolute, 'utf8');
        }
      } catch {
        frames[frame.id] = '';
      }
    }

    const assetUrls: Record<string, string> = {};
    const assetsDir = resolveInside(cwd, `${baseRel}/assets`, 'design assets');
    if (existsSync(assetsDir.absolute)) {
      try {
        const files = await readdir(assetsDir.absolute, { withFileTypes: true });
        for (const item of files) {
          if (!item.isFile()) continue;
          const rel = `assets/${item.name}`;
          const found = existingInside(cwd, `${baseRel}/${rel}`, 'file', 'design asset');
          if (paired) assertDeviceFile(this.core, threadId, cwd, found.relative);
          const media = mediaOf(found.relative);
          const ticket = this.core.fileTickets.mint(found.absolute, media.mime);
          assetUrls[rel] = `${FILE_ROUTE}/${ticket}`;
        }
      } catch {
        // Ignore unreadable asset directory.
      }
    }

    return { document, tokensCss, frames, assetUrls };
  }

  async create(params: RpcParams<'design.create'>): Promise<DesignDocument> {
    const cwd = threadCwd(this.core, params.threadId);
    const title = typeof params.title === 'string' ? params.title.trim() : '';
    if (!title || title.length > 160) throw refused('design.create title must be 1 to 160 characters', {});

    const base = params.slug?.trim() ?? slugifyDesignTitle(title);
    return this.insert(cwd, base, params.slug !== undefined, slug => this.createDesign(cwd, slug, title, params));
  }

  private async createDesign(cwd: string, slug: string, title: string, params: RpcParams<'design.create'>): Promise<DesignDocument> {
    let tokensCss = params.tokensCss ?? DEFAULT_TOKENS_CSS;
    if (typeof tokensCss !== 'string' || Buffer.byteLength(tokensCss, 'utf8') > DESIGN_HTML_MAX_BYTES) {
      throw refused('design.create tokensCss is too large or invalid', { slug });
    }
    if (params.fromProjectTokens) {
      const extracted = await extractProjectDesignSystem(cwd);
      if (extracted.tokenCount > 0) tokensCss = extracted.tokensCss;
    }

    const frameId = 'home';
    const doc: DesignDocument = {
      version: DESIGN_VERSION,
      slug,
      title,
      ...(params.description ? { description: params.description } : {}),
      tokensFile: 'tokens.css',
      frames: [
        {
          id: frameId,
          title: 'Main',
          file: `frames/${frameId}.html`,
          x: 0,
          y: 0,
          width: 1280,
          height: 800,
          device: 'desktop',
        },
      ],
      edges: [],
      tweaks: [
        { id: 'tw_accent', label: 'Accent', variable: '--accent', kind: 'color', value: '#2563eb' },
        { id: 'tw_radius', label: 'Radius', variable: '--radius', kind: 'range', value: '12px', min: 0, max: 32, step: 1, unit: 'px' },
      ],
      annotations: [],
      source: { kind: 'boite', importedAt: Date.now() },
      updatedAt: Date.now(),
    };

    const err = designDocumentError(doc);
    if (err !== null) throw refused(`invalid design document: ${err}`, { slug });

    const tokPath = await this.ensureWritePath(cwd, `${DESIGN_ROOT}/${slug}/tokens.css`);
    await writeFile(tokPath, tokensCss, 'utf8');
    const framePath = await this.ensureWritePath(cwd, `${DESIGN_ROOT}/${slug}/frames/${frameId}.html`);
    await writeFile(framePath, STARTER_FRAME_HTML(title), 'utf8');
    const saved = await this.writeDocument(cwd, doc);
    this.watchDir(cwd, params.threadId);
    this.emitUpdated(cwd, params.threadId, slug, saved.updatedAt);
    return saved;
  }

  async save(params: RpcParams<'design.save'>): Promise<DesignDocument> {
    const cwd = threadCwd(this.core, params.threadId);
    return this.mutate(cwd, params.slug, () => this.saveLocked(cwd, params));
  }

  private async saveLocked(cwd: string, params: RpcParams<'design.save'>): Promise<DesignDocument> {
    if (params.document.slug !== params.slug) {
      throw refused(`design.save slug mismatch: ${params.slug} vs ${params.document.slug}`, { slug: params.slug });
    }
    const err = designDocumentError({ ...params.document, updatedAt: Date.now() });
    if (err !== null) throw refused(`invalid design document: ${err}`, { slug: params.slug });

    const current = await this.readDocument(cwd, params.slug);
    if (params.document.updatedAt !== current.updatedAt) {
      throw refused('design changed since it was opened. Reload and retry the edit.', { slug: params.slug });
    }
    if (params.tokensCss !== undefined) {
      if (typeof params.tokensCss !== 'string' || Buffer.byteLength(params.tokensCss, 'utf8') > DESIGN_HTML_MAX_BYTES) {
        throw refused('design.save tokensCss is too large or invalid', { slug: params.slug });
      }
      const tokRel = params.document.tokensFile;
      if (!safeDesignRelativePath(tokRel) || tokRel === 'design.json') {
        throw refused(`invalid tokensFile path: ${String(tokRel)}`, { slug: params.slug });
      }
      const tokPath = await this.ensureWritePath(cwd, `${DESIGN_ROOT}/${params.slug}/${tokRel}`);
      await writeFile(tokPath, params.tokensCss, 'utf8');
    }
    const saved = await this.writeDocument(cwd, params.document);
    this.emitUpdated(cwd, params.threadId, params.slug, saved.updatedAt);
    return saved;
  }

  async writeFrame(params: RpcParams<'design.frame.write'>): Promise<DesignDocument> {
    const cwd = threadCwd(this.core, params.threadId);
    return this.mutate(cwd, params.slug, () => this.writeFrameLocked(cwd, params));
  }

  private async writeFrameLocked(cwd: string, params: RpcParams<'design.frame.write'>): Promise<DesignDocument> {
    const doc = await this.readDocument(cwd, params.slug);
    const incoming = params.frame;
    if (!validDesignId(incoming.id)) throw refused(`invalid frame id: ${String(incoming.id)}`, { id: incoming.id });
    if (!safeDesignFramePath(incoming.file) || incoming.file === doc.tokensFile) {
      throw refused(`invalid frame file path: ${String(incoming.file)} (must be under frames/)`, { file: incoming.file });
    }

    const idx = doc.frames.findIndex((f) => f.id === incoming.id);
    if (idx < 0 && doc.frames.length >= DESIGN_FRAMES_MAX) {
      throw refused(`design "${params.slug}" already has the maximum of ${DESIGN_FRAMES_MAX} frames`, { slug: params.slug });
    }

    let nextFrame = { ...incoming };
    if (idx < 0 && incoming.x === 0 && incoming.y === 0 && doc.frames.length > 0) {
      const spot = findOpenSpot(doc.frames, incoming.width, incoming.height);
      nextFrame = { ...nextFrame, x: spot.x, y: spot.y };
    }

    let nextHtml = params.html;
    if (params.htmlFile !== undefined) {
      const found = existingInside(cwd, params.htmlFile, 'file', 'design frame source');
      if (found.stats.size > DESIGN_HTML_MAX_BYTES) {
        throw refused(`frame htmlFile exceeds ${DESIGN_HTML_MAX_BYTES} bytes`, { path: params.htmlFile });
      }
      nextHtml = await readFile(found.absolute, 'utf8');
    }
    if (nextHtml !== undefined) {
      if (typeof nextHtml !== 'string' || Buffer.byteLength(nextHtml, 'utf8') > DESIGN_HTML_MAX_BYTES) {
        throw refused(`frame html exceeds ${DESIGN_HTML_MAX_BYTES} bytes`, { frameId: incoming.id });
      }
    }

    const frames = idx >= 0
      ? doc.frames.map((f, i) => (i === idx ? nextFrame : f))
      : [...doc.frames, nextFrame];
    const candidateDoc: DesignDocument = { ...doc, frames };
    const err = designDocumentError(candidateDoc);
    if (err !== null) throw refused(`invalid design document: ${err}`, { slug: params.slug });

    if (nextHtml !== undefined) {
      const htmlPath = await this.ensureWritePath(cwd, `${DESIGN_ROOT}/${params.slug}/${nextFrame.file}`);
      await writeFile(htmlPath, nextHtml, 'utf8');
    }

    const saved = await this.writeDocument(cwd, candidateDoc);
    this.emitUpdated(cwd, params.threadId, params.slug, saved.updatedAt);
    return saved;
  }

  async removeFrame(params: RpcParams<'design.frame.remove'>): Promise<DesignDocument> {
    const cwd = threadCwd(this.core, params.threadId);
    return this.mutate(cwd, params.slug, () => this.removeFrameLocked(cwd, params));
  }

  private async removeFrameLocked(cwd: string, params: RpcParams<'design.frame.remove'>): Promise<DesignDocument> {
    const doc = await this.readDocument(cwd, params.slug);
    const existing = doc.frames.find((f) => f.id === params.frameId);
    if (!existing) throw refused(`frame "${params.frameId}" not found in "${params.slug}"`, { frameId: params.frameId });

    const frames = doc.frames.filter((f) => f.id !== params.frameId);
    const edges = doc.edges.filter((e) => e.from !== params.frameId && e.to !== params.frameId);
    const annotations = doc.annotations.filter((a) => a.frameId !== params.frameId);
    const saved = await this.writeDocument(cwd, { ...doc, frames, edges, annotations });

    // Remove the HTML file only if it lives under frames/, is not design.json/tokensFile, and isn't shared.
    if (
      !frames.some((f) => f.file === existing.file) &&
      safeDesignFramePath(existing.file) &&
      existing.file !== 'design.json' &&
      existing.file !== doc.tokensFile
    ) {
      const target = resolveInside(cwd, `${DESIGN_ROOT}/${params.slug}/${existing.file}`, 'frame file');
      if (existsSync(target.absolute)) await rm(target.absolute, { force: true });
    }
    this.emitUpdated(cwd, params.threadId, params.slug, saved.updatedAt);
    return saved;
  }

  async annotate(params: RpcParams<'design.annotate'>): Promise<DesignDocument> {
    const cwd = threadCwd(this.core, params.threadId);
    return this.mutate(cwd, params.slug, () => this.annotateLocked(cwd, params));
  }

  private async annotateLocked(cwd: string, params: RpcParams<'design.annotate'>): Promise<DesignDocument> {
    const doc = await this.readDocument(cwd, params.slug);
    let annotations = [...doc.annotations];

    if (params.removeId) {
      annotations = annotations.filter((a) => a.id !== params.removeId);
    }
    if (params.resolveId) {
      if (!annotations.some((a) => a.id === params.resolveId)) {
        throw refused(`annotation "${params.resolveId}" not found in "${params.slug}"`, {
          slug: params.slug,
          resolveId: params.resolveId,
        });
      }
      annotations = annotations.map((a) =>
        a.id === params.resolveId ? { ...a, resolved: params.resolved ?? true } : a,
      );
    }
    if (params.annotation) {
      const incoming = params.annotation;
      if (!doc.frames.some((f) => f.id === incoming.frameId)) {
        throw refused(`unknown frameId "${incoming.frameId}"`, { frameId: incoming.frameId });
      }
      const id = incoming.id && validDesignId(incoming.id) ? incoming.id : `pin_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 6)}`;
      const existingIdx = annotations.findIndex((a) => a.id === id);
      const nextItem: DesignAnnotation = {
        id,
        frameId: incoming.frameId,
        x: incoming.x,
        y: incoming.y,
        ...(incoming.selector ? { selector: incoming.selector } : {}),
        ...(incoming.elementText ? { elementText: incoming.elementText } : {}),
        text: incoming.text,
        ...(incoming.stroke ? { stroke: incoming.stroke } : {}),
        ...(incoming.resolved !== undefined ? { resolved: incoming.resolved } : {}),
        createdAt: existingIdx >= 0 ? annotations[existingIdx]!.createdAt : Date.now(),
      };
      if (existingIdx >= 0) {
        annotations[existingIdx] = nextItem;
      } else {
        if (annotations.length >= DESIGN_ANNOTATIONS_MAX) {
          throw refused(`design "${params.slug}" reached the limit of ${DESIGN_ANNOTATIONS_MAX} annotations`, {});
        }
        annotations.push(nextItem);
      }
    }

    const saved = await this.writeDocument(cwd, { ...doc, annotations });
    this.emitUpdated(cwd, params.threadId, params.slug, saved.updatedAt);
    return saved;
  }

  async importDesign(params: RpcParams<'design.import'>): Promise<DesignImportResult> {
    const cwd = threadCwd(this.core, params.threadId);
    const explicitSlug = params.slug?.trim();
    if (explicitSlug !== undefined) {
      if (!validDesignSlug(explicitSlug)) {
        throw refused(`invalid design slug: ${explicitSlug}`, { slug: explicitSlug });
      }
      if (existsSync(resolveInside(cwd, `${DESIGN_ROOT}/${explicitSlug}/design.json`, 'design').absolute)) {
        throw refused(`design "${explicitSlug}" already exists`, { slug: explicitSlug });
      }
    }

    if (params.source?.kind === 'figma-api' && this.core.policy.remotePreviewResourcesOff()) {
      throw refused('Figma URL imports are disabled by previews.remoteResources', {});
    }
    const { importDesignSource } = await import('./importers.ts');
    const imported = await importDesignSource(cwd, params.source as DesignImportSource, explicitSlug, params.title);

    return this.insert(cwd, explicitSlug ?? imported.document.slug, explicitSlug !== undefined,
      slug => this.writeImport(cwd, slug, params.threadId, imported));
  }

  private async writeImport(cwd: string, slug: string, threadId: ThreadId, imported: ImportedDesignData): Promise<DesignImportResult> {
    const doc: DesignDocument = { ...imported.document, slug };

    // Validate the entire document and all output paths/sizes BEFORE touching disk.
    const docErr = designDocumentError(doc);
    if (docErr !== null) throw refused(`invalid design document: ${docErr}`, { slug });
    if (Buffer.byteLength(imported.tokensCss, 'utf8') > DESIGN_HTML_MAX_BYTES) {
      throw refused(`imported tokens.css exceeds ${DESIGN_HTML_MAX_BYTES} bytes`, { slug });
    }
    if (!safeDesignRelativePath(doc.tokensFile) || doc.tokensFile === 'design.json') {
      throw refused(`invalid tokensFile path: ${doc.tokensFile}`, { slug });
    }
    for (const frame of doc.frames) {
      if (!safeDesignFramePath(frame.file) || frame.file === doc.tokensFile) {
        throw refused(`invalid frame file path: ${frame.file}`, { slug, frameId: frame.id });
      }
      const html = imported.frames[frame.id] ?? '';
      if (Buffer.byteLength(html, 'utf8') > DESIGN_HTML_MAX_BYTES) {
        throw refused(`imported frame "${frame.id}" exceeds ${DESIGN_HTML_MAX_BYTES} bytes`, { slug });
      }
    }

    const tokPath = await this.ensureWritePath(cwd, `${DESIGN_ROOT}/${slug}/${doc.tokensFile}`);
    await writeFile(tokPath, imported.tokensCss, 'utf8');

    for (const frame of doc.frames) {
      const html = imported.frames[frame.id] ?? '';
      const framePath = await this.ensureWritePath(cwd, `${DESIGN_ROOT}/${slug}/${frame.file}`);
      await writeFile(framePath, html, 'utf8');
    }

    let assetsImported = 0;
    for (const [rel, data] of Object.entries(imported.assets)) {
      if (!safeDesignRelativePath(rel) || rel === 'design.json' || rel === doc.tokensFile) continue;
      const assetPath = await this.ensureWritePath(cwd, `${DESIGN_ROOT}/${slug}/${rel}`);
      await writeFile(assetPath, data);
      assetsImported += 1;
    }

    const saved = await this.writeDocument(cwd, doc);
    this.watchDir(cwd, threadId);
    this.emitUpdated(cwd, threadId, slug, saved.updatedAt);
    return {
      document: saved,
      framesImported: saved.frames.length,
      tokensExtracted: imported.tokensExtracted,
      assetsImported,
      warnings: imported.warnings,
    };
  }

  async extractSystem(params: RpcParams<'design.extractSystem'>): Promise<DesignSystemExtraction> {
    const cwd = threadCwd(this.core, params.threadId);
    const result = await extractProjectDesignSystem(cwd);
    const slug = params.slug;
    if (!slug || !result.tokenCount) return result;
    await this.mutate(cwd, slug, async () => {
      const doc = await this.readDocument(cwd, slug);
      const tokPath = await this.ensureWritePath(cwd, `${DESIGN_ROOT}/${slug}/${doc.tokensFile}`);
      await writeFile(tokPath, result.tokensCss, 'utf8');
      const saved = await this.writeDocument(cwd, doc);
      this.emitUpdated(cwd, params.threadId, slug, saved.updatedAt);
    });
    return result;
  }

  async delete(params: RpcParams<'design.delete'>): Promise<{ deleted: boolean }> {
    const cwd = threadCwd(this.core, params.threadId);
    return this.mutate(cwd, params.slug, () => this.deleteLocked(cwd, params));
  }

  private async deleteLocked(cwd: string, params: RpcParams<'design.delete'>): Promise<{ deleted: boolean }> {
    const dir = this.designDir(cwd, params.slug);
    if (!existsSync(dir.absolute)) return { deleted: false };
    existingInside(cwd, dir.relative, 'dir', 'design directory');
    await rm(dir.absolute, { recursive: true, force: true });
    this.emitUpdated(cwd, params.threadId, params.slug);
    return { deleted: true };
  }
}

export function registerDesignMethods(core: Core): void {
  function checkReader(threadId: ThreadId, ctx: RpcContext, slug?: string): boolean {
    if (!deviceBound(ctx.connection.identity.principal)) return false;
    assertDeviceReadable(core, threadId);
    const path = validDesignSlug(slug) ? `${DESIGN_ROOT}/${slug}/design.json` : DESIGN_ROOT;
    assertDeviceFile(core, threadId, threadCwd(core, threadId), path);
    return true;
  }
  core.router.register('design.list', (params, ctx) => {
    checkReader(params.threadId, ctx);
    return core.designs.list(params.threadId);
  });
  core.router.register('design.get', (params, ctx) =>
    core.designs.get(params.threadId, params.slug, checkReader(params.threadId, ctx, params.slug)));
  core.router.register('design.create', (params) => core.designs.create(params));
  core.router.register('design.save', (params) => core.designs.save(params));
  core.router.register('design.frame.write', (params) => core.designs.writeFrame(params));
  core.router.register('design.frame.remove', (params) => core.designs.removeFrame(params));
  core.router.register('design.annotate', (params, ctx) => {
    checkReader(params.threadId, ctx, params.slug);
    return core.designs.annotate(params);
  });
  core.router.register('design.import', (params) => core.designs.importDesign(params));
  core.router.register('design.extractSystem', (params) => core.designs.extractSystem(params));
  core.router.register('design.delete', (params) => core.designs.delete(params));
}
