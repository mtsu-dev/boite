/** In-memory Design RPC implementation for FakeClient, tests and visual demos. */
import {
  DESIGN_ANNOTATIONS_MAX,
  DESIGN_FRAMES_MAX,
  DESIGN_HTML_MAX_BYTES,
  DESIGN_VERSION,
  designDocumentError,
  experimentRefusal,
  safeDesignFramePath,
  slugifyDesignTitle,
  validDesignId,
  validDesignSlug,
  type DesignAnnotation,
  type DesignAnnotationAuthor,
  type DesignBundle,
  type DesignDocument,
  type DesignFrame,
  type DesignSummary,
} from '@boite/contracts';
import type { FakeContext, FakeMethods } from './context';
import { refusal, T0 } from './shared';

/** Strips reactive Svelte proxies just like JSON-RPC over WebSocket does. */
function plain<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

function utf8Bytes(str: string): number {
  return new TextEncoder().encode(str).byteLength;
}

export interface FakeDesignRecord {
  document: DesignDocument;
  tokensCss: string;
  frames: Record<string, string>;
  assetUrls: Record<string, string>;
}

const DEMO_TOKENS = `:root {
  --bg: #0f1115;
  --surface: #171a21;
  --surface-2: #1f2430;
  --text: #f3f4f6;
  --muted: #9ca3af;
  --accent: #3b82f6;
  --border: #2a3140;
  --radius: 14px;
  --font-sans: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
}
`;

const DEMO_DESKTOP_HTML = `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <style>
    * { box-sizing: border-box; }
    body {
      margin: 0;
      min-height: 100vh;
      font-family: var(--font-sans, system-ui, sans-serif);
      background: var(--bg, #0f1115);
      color: var(--text, #f3f4f6);
      padding: 40px;
      display: flex;
      flex-direction: column;
      gap: 28px;
    }
    header { display: flex; justify-content: space-between; align-items: center; }
    .brand { font-weight: 700; font-size: 18px; letter-spacing: -0.02em; }
    .nav { display: flex; gap: 16px; color: var(--muted, #9ca3af); font-size: 14px; }
    .hero {
      padding: 36px;
      border-radius: var(--radius, 14px);
      background: var(--surface, #171a21);
      border: 1px solid var(--border, #2a3140);
      display: flex;
      flex-direction: column;
      gap: 14px;
    }
    .badge {
      align-self: flex-start;
      padding: 4px 10px;
      border-radius: 999px;
      background: color-mix(in srgb, var(--accent, #3b82f6) 18%, transparent);
      color: var(--accent, #3b82f6);
      font-size: 12px;
      font-weight: 600;
    }
    h1 { margin: 0; font-size: 32px; letter-spacing: -0.03em; }
    p { margin: 0; color: var(--muted, #9ca3af); font-size: 15px; line-height: 1.55; max-width: 540px; }
    .actions { display: flex; gap: 12px; margin-top: 8px; }
    .btn {
      padding: 11px 20px;
      border-radius: var(--radius, 14px);
      font-weight: 600;
      font-size: 14px;
      border: 1px solid var(--border, #2a3140);
      background: var(--surface-2, #1f2430);
      color: var(--text, #f3f4f6);
    }
    .btn-primary { background: var(--accent, #3b82f6); border-color: transparent; color: #fff; }
    .grid { display: grid; grid-template-columns: repeat(3, 1fr); gap: 16px; }
    .card {
      padding: 20px;
      border-radius: var(--radius, 14px);
      background: var(--surface, #171a21);
      border: 1px solid var(--border, #2a3140);
    }
    .card h3 { margin: 0 0 6px; font-size: 15px; }
    .card p { font-size: 13px; }
  </style>
</head>
<body>
  <header>
    <div class="brand">Boite Studio</div>
    <nav class="nav"><span>Canvas</span><span>Tokens</span><span>Import</span></nav>
  </header>
  <section class="hero">
    <span class="badge">Design to Code</span>
    <h1>Design directly inside your repository</h1>
    <p>Import Figma files or Claude Design exports, tweak tokens live, pin feedback and let any agent apply changes to real code.</p>
    <div class="actions">
      <button class="btn btn-primary" type="button">Create artboard</button>
      <button class="btn" type="button">Import .fig</button>
    </div>
  </section>
  <section class="grid">
    <article class="card"><h3>Git-first files</h3><p>Plain HTML artboards and CSS tokens stored in .boite/designs/.</p></article>
    <article class="card"><h3>Live tweaks</h3><p>Adjust radii, spacing and colors at 60 fps across every frame.</p></article>
    <article class="card"><h3>Agent native</h3><p>Point at elements, drop pins and resolve feedback from CLI.</p></article>
  </section>
</body>
</html>
`;

const DEMO_MOBILE_HTML = `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <style>
    * { box-sizing: border-box; }
    body {
      margin: 0;
      min-height: 100vh;
      font-family: var(--font-sans, system-ui, sans-serif);
      background: var(--bg, #0f1115);
      color: var(--text, #f3f4f6);
      padding: 24px 20px;
      display: flex;
      flex-direction: column;
      gap: 18px;
    }
    .bar { display: flex; justify-content: space-between; align-items: center; font-weight: 700; }
    .card {
      padding: 22px;
      border-radius: var(--radius, 14px);
      background: var(--surface, #171a21);
      border: 1px solid var(--border, #2a3140);
      display: flex;
      flex-direction: column;
      gap: 12px;
    }
    h1 { margin: 0; font-size: 22px; }
    p { margin: 0; color: var(--muted, #9ca3af); font-size: 14px; line-height: 1.5; }
    .cta {
      width: 100%;
      padding: 12px 16px;
      border-radius: var(--radius, 14px);
      background: var(--accent, #3b82f6);
      color: #fff;
      border: none;
      font-weight: 600;
      font-size: 14px;
    }
  </style>
</head>
<body>
  <div class="bar"><span>Boite Studio</span><span>v2</span></div>
  <section class="card">
    <h1>Review on mobile</h1>
    <p>Swipe between artboards, tap to drop a pin, and send feedback to your agent from anywhere.</p>
    <button class="cta" type="button">Approve design</button>
  </section>
</body>
</html>
`;

export function seedDesigns(): Map<string, FakeDesignRecord> {
  const doc: DesignDocument = {
    version: DESIGN_VERSION,
    slug: 'onboarding-flow',
    title: 'Onboarding Flow',
    description: 'Desktop and mobile entry screens with shared tokens.',
    tokensFile: 'tokens.css',
    frames: [
      { id: 'desktop', title: 'Desktop Hero', file: 'frames/desktop.html', x: 0, y: 0, width: 960, height: 640, device: 'desktop' },
      { id: 'mobile', title: 'Mobile Review', file: 'frames/mobile.html', x: 1040, y: 0, width: 390, height: 640, device: 'mobile' },
    ],
    edges: [
      { id: 'e_desktop_mobile', from: 'desktop', to: 'mobile', fromSide: 'right', toSide: 'left', label: 'Responsive' },
    ],
    tweaks: [
      { id: 'tw_accent', label: 'Accent', variable: '--accent', kind: 'color', value: '#3b82f6' },
      { id: 'tw_surface', label: 'Surface', variable: '--surface', kind: 'color', value: '#171a21' },
      { id: 'tw_radius', label: 'Radius', variable: '--radius', kind: 'range', value: '14px', min: 0, max: 32, step: 1, unit: 'px' },
    ],
    annotations: [
      {
        id: 'pin_1',
        frameId: 'desktop',
        x: 168,
        y: 288,
        selector: '.btn-primary',
        elementText: 'Create artboard',
        text: 'Increase contrast on the primary CTA hover state.',
        author: 'user',
        createdAt: T0,
      },
    ],
    source: { kind: 'boite', importedAt: T0 },
    updatedAt: T0,
  };
  return new Map([
    [
      doc.slug,
      {
        document: doc,
        tokensCss: DEMO_TOKENS,
        frames: { desktop: DEMO_DESKTOP_HTML, mobile: DEMO_MOBILE_HTML },
        assetUrls: {},
      },
    ],
  ]);
}

export function designMethods(ctx: FakeContext) {
  function checkExperiment(): void {
    const denied = experimentRefusal('design', ctx.core.version);
    if (denied !== null) throw refusal(denied);
  }

  function callerAuthor(): DesignAnnotationAuthor {
    if (ctx.bus.principal === 'agent') return 'agent';
    if (ctx.bus.principal === 'session') return 'device';
    return 'user';
  }

  function forThread(threadId: string) {
    checkExperiment();
    const { cwd } = ctx.thread(threadId);
    let designs = ctx.designs.get(cwd);
    if (!designs) {
      designs = seedDesigns();
      ctx.designs.set(cwd, designs);
    }
    return designs;
  }

  return {
    'design.list': async (params) => {
      const designs = forThread(params.threadId);
      const list: DesignSummary[] = [...designs.values()].map(({ document }) => ({
        slug: document.slug,
        title: document.title,
        ...(document.description ? { description: document.description } : {}),
        frameCount: document.frames.length,
        openAnnotations: document.annotations.filter((a) => !a.resolved).length,
        ...(document.source ? { sourceKind: document.source.kind } : {}),
        updatedAt: document.updatedAt,
      }));
      return structuredClone(list.sort((a, b) => b.updatedAt - a.updatedAt));
    },
    'design.get': async (params) => {
      const designs = forThread(params.threadId);
      const found = designs.get(params.slug);
      if (!found) throw ctx.notFound('design', params.slug);
      const bundle: DesignBundle = {
        document: found.document,
        tokensCss: found.tokensCss,
        frames: found.frames,
        assetUrls: found.assetUrls,
      };
      return structuredClone(bundle);
    },
    'design.create': async (rawParams) => {
      const params = plain(rawParams);
      const designs = forThread(params.threadId);
      const title = typeof params.title === 'string' ? params.title.trim() : '';
      if (!title || title.length > 160) throw refusal('design.create title must be 1 to 160 characters');
      let slug = params.slug?.trim() || slugifyDesignTitle(title);
      if (!validDesignSlug(slug)) throw refusal(`invalid design slug: ${slug}`);
      if (!params.slug) {
        let n = 2;
        while (designs.has(slug)) slug = `${slugifyDesignTitle(title).slice(0, 40)}-${n++}`;
      } else if (designs.has(slug)) {
        throw refusal(`design "${slug}" already exists`);
      }
      const tokensCss = params.tokensCss ?? DEMO_TOKENS;
      if (typeof tokensCss !== 'string' || utf8Bytes(tokensCss) > DESIGN_HTML_MAX_BYTES) {
        throw refusal('design.create tokensCss is too large or invalid');
      }
      const now = ctx.now();
      const doc: DesignDocument = {
        version: DESIGN_VERSION,
        slug,
        title,
        ...(params.description ? { description: params.description } : {}),
        tokensFile: 'tokens.css',
        frames: [{ id: 'home', title: 'Main', file: 'frames/home.html', x: 0, y: 0, width: 1280, height: 800, device: 'desktop' }],
        edges: [],
        tweaks: [
          { id: 'tw_accent', label: 'Accent', variable: '--accent', kind: 'color', value: '#3b82f6' },
          { id: 'tw_radius', label: 'Radius', variable: '--radius', kind: 'range', value: '12px', min: 0, max: 32, step: 1, unit: 'px' },
        ],
        annotations: [],
        source: { kind: 'boite', importedAt: now },
        updatedAt: now,
      };
      const err = designDocumentError(doc);
      if (err !== null) throw refusal(`invalid design document: ${err}`);
      designs.set(slug, {
        document: doc,
        tokensCss,
        frames: { home: DEMO_DESKTOP_HTML.replace('Design directly inside your repository', title) },
        assetUrls: {},
      });
      ctx.emitToThread(params.threadId, 'design.updated', { threadId: params.threadId, slug, at: now });
      return structuredClone(doc);
    },
    'design.save': async (rawParams) => {
      const params = plain(rawParams);
      const designs = forThread(params.threadId);
      if (!validDesignSlug(params.slug)) throw refusal(`invalid design slug: ${params.slug}`);
      if (params.document.slug !== params.slug) {
        throw refusal(`design.save slug mismatch: ${params.slug} vs ${params.document.slug}`);
      }
      const found = designs.get(params.slug);
      if (!found) throw ctx.notFound('design', params.slug);
      const now = Math.max(ctx.now(), found.document.updatedAt + 1);
      const nextDoc: DesignDocument = { ...params.document, updatedAt: now };
      const err = designDocumentError(nextDoc);
      if (err !== null) throw refusal(`invalid design document: ${err}`);
      if (params.document.updatedAt !== found.document.updatedAt) {
        throw refusal('design changed since it was opened. Reload and retry the edit.');
      }
      if (params.tokensCss !== undefined) {
        if (typeof params.tokensCss !== 'string' || utf8Bytes(params.tokensCss) > DESIGN_HTML_MAX_BYTES) {
          throw refusal('design.save tokensCss is too large or invalid');
        }
        found.tokensCss = params.tokensCss;
      }
      found.document = nextDoc;
      ctx.emitToThread(params.threadId, 'design.updated', { threadId: params.threadId, slug: params.slug, at: now });
      return structuredClone(found.document);
    },
    'design.frame.write': async (rawParams) => {
      const params = plain(rawParams);
      const designs = forThread(params.threadId);
      const found = designs.get(params.slug);
      if (!found) throw ctx.notFound('design', params.slug);
      if (!validDesignId(params.frame.id)) throw refusal(`invalid frame id: ${params.frame.id}`);
      if (!safeDesignFramePath(params.frame.file) || params.frame.file === found.document.tokensFile) {
        throw refusal(`invalid frame file path: ${params.frame.file}`);
      }
      const now = Math.max(ctx.now(), found.document.updatedAt + 1);
      const idx = found.document.frames.findIndex((f) => f.id === params.frame.id);
      if (idx < 0 && found.document.frames.length >= DESIGN_FRAMES_MAX) {
        throw refusal(`design "${params.slug}" already has the maximum of ${DESIGN_FRAMES_MAX} frames`);
      }
      if (params.html !== undefined) {
        if (typeof params.html !== 'string' || utf8Bytes(params.html) > DESIGN_HTML_MAX_BYTES) {
          throw refusal(`frame html exceeds ${DESIGN_HTML_MAX_BYTES} bytes`);
        }
      }
      let frame: DesignFrame = { ...params.frame };
      if (idx < 0 && frame.x === 0 && frame.y === 0 && found.document.frames.length > 0) {
        const right = Math.max(...found.document.frames.map((f) => f.x + f.width));
        frame = { ...frame, x: right + 64, y: 0 };
      }
      const nextDoc: DesignDocument = {
        ...found.document,
        frames: idx >= 0
          ? found.document.frames.map((f, i) => (i === idx ? frame : f))
          : [...found.document.frames, frame],
        updatedAt: now,
      };
      const err = designDocumentError(nextDoc);
      if (err !== null) throw refusal(`invalid design document: ${err}`);
      found.document = nextDoc;
      if (params.html !== undefined) found.frames[frame.id] = params.html;
      ctx.emitToThread(params.threadId, 'design.updated', { threadId: params.threadId, slug: params.slug, at: now });
      return structuredClone(found.document);
    },
    'design.frame.remove': async (params) => {
      const designs = forThread(params.threadId);
      const found = designs.get(params.slug);
      if (!found) throw ctx.notFound('design', params.slug);
      if (!found.document.frames.some((f) => f.id === params.frameId)) {
        throw refusal(`frame "${params.frameId}" not found in "${params.slug}"`);
      }
      const now = Math.max(ctx.now(), found.document.updatedAt + 1);
      found.document = {
        ...found.document,
        frames: found.document.frames.filter((f) => f.id !== params.frameId),
        edges: found.document.edges.filter((e) => e.from !== params.frameId && e.to !== params.frameId),
        annotations: found.document.annotations.filter((a) => a.frameId !== params.frameId),
        updatedAt: now,
      };
      delete found.frames[params.frameId];
      ctx.emitToThread(params.threadId, 'design.updated', { threadId: params.threadId, slug: params.slug, at: now });
      return structuredClone(found.document);
    },
    'design.annotate': async (rawParams) => {
      const params = plain(rawParams);
      const designs = forThread(params.threadId);
      const found = designs.get(params.slug);
      if (!found) throw ctx.notFound('design', params.slug);
      const author = callerAuthor();
      if (author === 'device' && (params.removeId || params.resolveId)) {
        throw refusal('Paired devices may only add design pins; only the owner can resolve or remove them.');
      }
      const now = Math.max(ctx.now(), found.document.updatedAt + 1);
      let annotations = [...found.document.annotations];
      if (params.removeId) annotations = annotations.filter((a) => a.id !== params.removeId);
      if (params.resolveId) {
        if (!annotations.some((a) => a.id === params.resolveId)) {
          throw refusal(`annotation "${params.resolveId}" not found in "${params.slug}"`);
        }
        annotations = annotations.map((a) => (a.id === params.resolveId ? { ...a, resolved: params.resolved ?? true } : a));
      }
      if (params.annotation) {
        if (!found.document.frames.some((f) => f.id === params.annotation!.frameId)) {
          throw refusal(`unknown frameId "${params.annotation.frameId}"`);
        }
        const id = params.annotation.id && validDesignId(params.annotation.id)
          ? params.annotation.id
          : `pin_${++ctx.seq}`;
        const idx = annotations.findIndex((a) => a.id === id);
        if (author === 'device' && idx >= 0) {
          throw refusal('Paired devices may only add new design pins.');
        }
        const nextItem: DesignAnnotation = {
          id,
          frameId: params.annotation.frameId,
          x: params.annotation.x,
          y: params.annotation.y,
          ...(params.annotation.selector ? { selector: params.annotation.selector } : {}),
          ...(params.annotation.elementText ? { elementText: params.annotation.elementText } : {}),
          text: params.annotation.text,
          ...(params.annotation.stroke ? { stroke: params.annotation.stroke } : {}),
          ...(author !== 'device' && params.annotation.resolved !== undefined ? { resolved: params.annotation.resolved } : {}),
          author,
          createdAt: idx >= 0 ? annotations[idx]!.createdAt : now,
        };
        if (idx >= 0) {
          annotations[idx] = nextItem;
        } else {
          if (annotations.length >= DESIGN_ANNOTATIONS_MAX) {
            throw refusal(`design "${params.slug}" reached the limit of ${DESIGN_ANNOTATIONS_MAX} annotations`);
          }
          annotations.push(nextItem);
        }
      }
      const nextDoc: DesignDocument = { ...found.document, annotations, updatedAt: now };
      const err = designDocumentError(nextDoc);
      if (err !== null) throw refusal(`invalid design document: ${err}`);
      found.document = nextDoc;
      ctx.emitToThread(params.threadId, 'design.updated', { threadId: params.threadId, slug: params.slug, at: now });
      return structuredClone(found.document);
    },
    'design.import': async (rawParams) => {
      const params = plain(rawParams);
      const designs = forThread(params.threadId);
      const now = ctx.now();
      if (params.source.kind === 'figma-api' && ctx.policy.values.previews?.remoteResources === false) {
        throw refusal('Figma URL imports are disabled by previews.remoteResources');
      }
      const title = params.title?.trim() || `Imported (${params.source.kind})`;
      const explicitSlug = params.slug?.trim();
      if (explicitSlug !== undefined) {
        if (!validDesignSlug(explicitSlug)) throw refusal(`invalid design slug: ${explicitSlug}`);
        if (designs.has(explicitSlug)) throw refusal(`design "${explicitSlug}" already exists`);
      }
      let slug = explicitSlug || slugifyDesignTitle(title);
      if (!validDesignSlug(slug)) throw refusal(`invalid design slug: ${slug}`);
      if (!explicitSlug) {
        let n = 2;
        while (designs.has(slug)) slug = `${slugifyDesignTitle(title).slice(0, 40)}-${n++}`;
      }
      const html = 'html' in params.source && params.source.html ? params.source.html : DEMO_DESKTOP_HTML;
      if (utf8Bytes(html) > DESIGN_HTML_MAX_BYTES) {
        throw refusal(`imported frame exceeds ${DESIGN_HTML_MAX_BYTES} bytes`);
      }
      const doc: DesignDocument = {
        version: DESIGN_VERSION,
        slug,
        title,
        tokensFile: 'tokens.css',
        frames: [{ id: 'imported-1', title, file: 'frames/imported-1.html', x: 0, y: 0, width: 960, height: 640, device: 'desktop' }],
        edges: [],
        tweaks: [{ id: 'tw_accent', label: 'Accent', variable: '--accent', kind: 'color', value: '#3b82f6' }],
        annotations: [],
        source: { kind: params.source.kind, importedAt: now },
        updatedAt: now,
      };
      const err = designDocumentError(doc);
      if (err !== null) throw refusal(`invalid design document: ${err}`);
      designs.set(slug, { document: doc, tokensCss: DEMO_TOKENS, frames: { 'imported-1': html }, assetUrls: {} });
      ctx.emitToThread(params.threadId, 'design.updated', { threadId: params.threadId, slug, at: now });
      return { document: structuredClone(doc), framesImported: 1, tokensExtracted: 9, assetsImported: 0, warnings: [] };
    },
    'design.extractSystem': async (params) => {
      const designs = forThread(params.threadId);
      if (params.slug) {
        const found = designs.get(params.slug);
        if (!found) throw ctx.notFound('design', params.slug);
        found.tokensCss = DEMO_TOKENS;
        found.document.updatedAt = Math.max(ctx.now(), found.document.updatedAt + 1);
        ctx.emitToThread(params.threadId, 'design.updated', { threadId: params.threadId, slug: params.slug, at: found.document.updatedAt });
      }
      return {
        tokensCss: DEMO_TOKENS,
        summary: 'Extracted 9 CSS custom properties from packages/ui/src/app.css.',
        sources: ['packages/ui/src/app.css'],
        tokenCount: 9,
      };
    },
    'design.delete': async (params) => {
      const designs = forThread(params.threadId);
      const deleted = designs.delete(params.slug);
      if (deleted) ctx.emitToThread(params.threadId, 'design.updated', { threadId: params.threadId, slug: params.slug, at: ctx.now() });
      return { deleted };
    },
  } satisfies Partial<FakeMethods>;
}
