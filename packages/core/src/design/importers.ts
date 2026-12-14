/**
 * Design importers: Figma (.fig offline, REST API, clipboard), Claude Design
 * (.zip & .html exports), and standalone HTML.
 * Heavy binary decoders (`figma-kiwi.ts`) are loaded lazily on demand.
 */
import { readFile } from 'node:fs/promises';
import { basename, extname } from 'node:path';
import {
  DESIGN_FRAMES_MAX,
  DESIGN_HTML_MAX_BYTES,
  DESIGN_IMPORT_MAX_BYTES,
  DESIGN_VERSION,
  markFeature,
  slugifyDesignTitle,
} from '@boite/contracts';
import type {
  DesignDevice,
  DesignDocument,
  DesignFrame,
  DesignImportSource,
  DesignTweak,
} from '@boite/contracts';
import { refused } from '../errors.ts';
import { existingInside } from '../workdir.ts';

markFeature('boite-feature:design');

const MAX_CSS_SCAN_CHARS = 512 * 1024;

export interface ImportedDesignData {
  document: DesignDocument;
  tokensCss: string;
  frames: Record<string, string>;
  assets: Record<string, Uint8Array>;
  tokensExtracted: number;
  warnings: string[];
}

interface RawFrame {
  id: string;
  title: string;
  width: number;
  height: number;
  html: string;
  device?: DesignDevice;
}

const FRAME_GAP = 64;

function escapeHtml(text: string): string {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

function clampDims(width: number, height: number): { width: number; height: number } {
  return {
    width: Math.max(120, Math.min(8000, Math.round(Number.isFinite(width) ? width : 1280))),
    height: Math.max(80, Math.min(12000, Math.round(Number.isFinite(height) ? height : 800))),
  };
}

function guessDevice(width: number): DesignDevice {
  if (width <= 460) return 'mobile';
  if (width <= 960) return 'tablet';
  return 'desktop';
}

function sniffImageExt(bytes: Uint8Array, fallbackName = ''): string {
  const existing = extname(fallbackName).toLowerCase().replace('.', '');
  if (['png', 'jpg', 'jpeg', 'webp', 'gif', 'svg', 'avif'].includes(existing)) return existing;
  if (bytes.length >= 4 && bytes[0] === 0x89 && bytes[1] === 0x50 && bytes[2] === 0x4e && bytes[3] === 0x47) return 'png';
  if (bytes.length >= 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff) return 'jpg';
  if (bytes.length >= 4 && bytes[0] === 0x52 && bytes[1] === 0x49 && bytes[2] === 0x46 && bytes[3] === 0x46) return 'webp';
  const head = new TextDecoder().decode(bytes.subarray(0, 64)).trimStart();
  if (head.startsWith('<svg') || head.startsWith('<?xml')) return 'svg';
  return 'png';
}

function sanitizeAssetName(raw: string): string {
  const clean = raw
    .replace(/^(\.\/|\/)+/, '')
    .replace(/\\/g, '/')
    .split('/')
    .filter((part) => part.length > 0 && part !== '.' && part !== '..')
    .map((part) => part.replace(/[^A-Za-z0-9._-]/g, '-'))
    .join('-');
  return clean || 'asset.bin';
}

function decodeBase64(b64: string, what: string): Uint8Array {
  const trimmed = b64.includes(',') && b64.startsWith('data:') ? b64.slice(b64.indexOf(',') + 1) : b64;
  const buf = Buffer.from(trimmed.replace(/\s+/g, ''), 'base64');
  if (buf.length === 0) throw refused(`${what} is empty`, { what });
  if (buf.length > DESIGN_IMPORT_MAX_BYTES) {
    throw refused(`${what} exceeds ${DESIGN_IMPORT_MAX_BYTES} bytes`, { what, bytes: buf.length });
  }
  return new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength);
}

function isZipBytes(bytes: Uint8Array): boolean {
  return bytes.length >= 4 && bytes[0] === 0x50 && bytes[1] === 0x4b && (bytes[2] === 0x03 || bytes[2] === 0x05);
}

/** Extracts `--var: value;` declarations from CSS or `<style>` blocks in HTML. */
export function extractCssVariables(text: string): { tokensCss: string; vars: Array<{ name: string; value: string }> } {
  const vars = new Map<string, string>();
  const styles: string[] = [];
  const bounded = text.length > MAX_CSS_SCAN_CHARS ? text.slice(0, MAX_CSS_SCAN_CHARS) : text;
  if (bounded.includes('<style')) {
    const re = /<style\b[^>]*>([\s\S]*?)<\/style>/gi;
    let m: RegExpExecArray | null;
    while ((m = re.exec(bounded)) !== null) styles.push(m[1] ?? '');
  } else {
    styles.push(bounded);
  }
  const propRe = /(--[A-Za-z0-9_-]{1,64})\s*:\s*([^;{}]+?)(?:;|(?=\s*\}))/g;
  let scanned = 0;
  for (const rawCss of styles) {
    const remaining = MAX_CSS_SCAN_CHARS - scanned;
    if (remaining <= 0) break;
    const slice = rawCss.length > remaining ? rawCss.slice(0, remaining) : rawCss;
    scanned += slice.length;
    const css = slice.replace(/\/\*[\s\S]*?\*\//g, '');
    let m: RegExpExecArray | null;
    while ((m = propRe.exec(css)) !== null) {
      const name = m[1]!;
      const value = m[2]!.trim();
      if (value.length > 0 && value.length <= 180 && !/<\/style/i.test(value) && !vars.has(name)) {
        vars.set(name, value);
      }
    }
  }
  const list = [...vars.entries()].map(([name, value]) => ({ name, value }));
  const tokensCss = list.length > 0
    ? `:root {\n${list.map((v) => `  ${v.name}: ${v.value};`).join('\n')}\n}\n`
    : ':root {\n}\n';
  return { tokensCss, vars: list };
}

/** Builds up to 12 live Tweaks from extracted CSS color and length variables. */
export function deriveTweaks(vars: Array<{ name: string; value: string }>): DesignTweak[] {
  const tweaks: DesignTweak[] = [];
  const used = new Set<string>();
  for (const { name, value } of vars) {
    if (tweaks.length >= 12) break;
    const label = name
      .replace(/^--(figma-|color-|radius-|space-)?/, '')
      .replace(/[-_]+/g, ' ')
      .replace(/\b\w/g, (c) => c.toUpperCase())
      .slice(0, 60);
    const id = `tw_${name.replace(/[^A-Za-z0-9]/g, '_').replace(/^_+/, '').slice(0, 48)}`;
    if (!id || used.has(id)) continue;

    if (/^#[0-9a-fA-F]{3,8}$/.test(value)) {
      used.add(id);
      tweaks.push({ id, label: label || name, variable: name, kind: 'color', value });
      continue;
    }
    const px = /^(-?\d+(?:\.\d+)?)(px|rem)$/.exec(value);
    if (px && /(radius|gap|space|pad|font|size)/i.test(name)) {
      const num = Number(px[1]);
      const unit = px[2]!;
      used.add(id);
      tweaks.push({
        id,
        label: label || name,
        variable: name,
        kind: 'range',
        value,
        min: 0,
        max: unit === 'rem' ? Math.max(4, Math.ceil(num * 2)) : Math.max(32, Math.ceil(num * 2)),
        step: unit === 'rem' ? 0.125 : 1,
        unit,
      });
    }
  }
  return tweaks;
}

function titleFromHtml(html: string, fallback: string): string {
  const m = /<title\b[^>]*>([\s\S]*?)<\/title>/i.exec(html);
  const raw = m?.[1]?.replace(/\s+/g, ' ').trim();
  return raw && raw.length > 0 ? raw.slice(0, 120) : fallback;
}

function splitArtboardsFromHtml(html: string, fallbackTitle: string): RawFrame[] {
  const headStyles: string[] = [];
  const styleRe = /<style\b[^>]*>[\s\S]*?<\/style>/gi;
  let sm: RegExpExecArray | null;
  while ((sm = styleRe.exec(html)) !== null) headStyles.push(sm[0]);
  const sharedHead = headStyles.join('\n');

  // Mark the inner boundaries of each outermost artboard. The parser pairs
  // tags even when the frame contains nested sections or script text.
  const marker = crypto.randomUUID();
  const found: RawFrame[] = [];
  let inside = false;
  const marked = new HTMLRewriter().on('section, article, div', {
    element(el) {
      if (inside || found.length >= DESIGN_FRAMES_MAX) return;
      const classes = el.getAttribute('class') ?? '';
      if (!el.hasAttribute('data-artboard') && !el.hasAttribute('data-frame') &&
          !/(?:^|\s)(?:artboard|slide|design-frame)(?:\s|$)/i.test(classes)) return;
      const index = found.length + 1;
      const name = ['data-title', 'data-artboard', 'data-name', 'aria-label']
        .map(key => el.getAttribute(key)?.trim()).find(Boolean);
      const title = (name || `${fallbackTitle} ${index}`).slice(0, 120);
      const style = el.getAttribute('style') ?? '';
      const { width, height } = clampDims(
        Number(el.getAttribute('data-width') ?? /\bwidth:\s*(\d+)px/i.exec(style)?.[1] ?? 1280),
        Number(el.getAttribute('data-height') ?? /\bheight:\s*(\d+)px/i.exec(style)?.[1] ?? 800),
      );
      const id = `${slugifyDesignTitle(title).slice(0, 40)}-${index}`;
      inside = true;
      el.prepend(marker);
      el.onEndTag(tag => {
        tag.before(marker);
        inside = false;
        found.push({ id, title, width, height, html: '', device: guessDevice(width) });
      });
    },
  }).transform(html);
  const parts = marked.split(marker);
  for (const [i, frame] of found.entries()) {
    frame.html = `<!doctype html>\n<html><head><meta charset="utf-8"><link rel="stylesheet" href="../tokens.css">${sharedHead}</head><body>${parts[2 * i + 1]}</body></html>`;
  }
  if (found.length > 0) return found;

  const title = titleFromHtml(html, fallbackTitle);
  const w = /viewport[^>]*width=(\d+)/i.exec(html);
  const dims = clampDims(w ? Number(w[1]) : 1280, 800);
  return [{
    id: slugifyDesignTitle(title).slice(0, 48) || 'frame-1',
    title,
    width: dims.width,
    height: dims.height,
    html,
    device: guessDevice(dims.width),
  }];
}

function rewriteAssetRefs(html: string, assetPaths: Map<string, string>): string {
  if (assetPaths.size === 0) return html;
  let out = html;
  for (const [original, target] of assetPaths) {
    const escaped = original.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
    out = out.replace(new RegExp(`(["'(])(?:\\./)?${escaped}(["')])`, 'g'), `$1${target}$2`);
    out = out.replace(new RegExp(`(\\b(?:src|href|poster)=)(?:\\./)?${escaped}(?=[\\s>])`, 'gi'), `$1${target}`);
  }
  return out;
}

function layoutImportedFrames(
  rawFrames: RawFrame[],
  warnings: string[],
): { frames: DesignFrame[]; htmlById: Record<string, string> } {
  const frames: DesignFrame[] = [];
  const htmlById: Record<string, string> = {};
  const usedIds = new Set<string>();
  let cursorX = 0;
  let cursorY = 0;
  let rowHeight = 0;
  const maxRowWidth = 4200;

  if (rawFrames.length > DESIGN_FRAMES_MAX) {
    warnings.push(`Imported the first ${DESIGN_FRAMES_MAX} of ${rawFrames.length} frames.`);
  }
  const multiFrame = rawFrames.length > 1;

  for (const [index, raw] of rawFrames.slice(0, DESIGN_FRAMES_MAX).entries()) {
    if (multiFrame && Buffer.byteLength(raw.html, 'utf8') > DESIGN_HTML_MAX_BYTES) {
      warnings.push(
        `Skipped frame "${(raw.title || `Frame ${index + 1}`).slice(0, 80)}" because its HTML exceeds ${Math.round(DESIGN_HTML_MAX_BYTES / 1024)} KB.`,
      );
      continue;
    }
    let id = slugifyDesignTitle(raw.id || raw.title || `frame-${index + 1}`).slice(0, 48);
    if (!id) id = `frame-${index + 1}`;
    let unique = id;
    let suffix = 2;
    while (usedIds.has(unique)) {
      unique = `${id.slice(0, 40)}-${suffix++}`;
    }
    usedIds.add(unique);

    const dims = clampDims(raw.width, raw.height);
    if (cursorX > 0 && cursorX + dims.width > maxRowWidth) {
      cursorX = 0;
      cursorY += rowHeight + FRAME_GAP;
      rowHeight = 0;
    }
    frames.push({
      id: unique,
      title: (raw.title || `Frame ${index + 1}`).slice(0, 120),
      file: `frames/${unique}.html`,
      x: cursorX,
      y: cursorY,
      width: dims.width,
      height: dims.height,
      device: raw.device ?? guessDevice(dims.width),
    });
    htmlById[unique] = raw.html;
    cursorX += dims.width + FRAME_GAP;
    rowHeight = Math.max(rowHeight, dims.height);
  }
  if (multiFrame && frames.length === 0) {
    throw refused(`all imported frames exceed ${DESIGN_HTML_MAX_BYTES} bytes`, {});
  }
  return { frames, htmlById };
}

function buildDocument(
  slug: string,
  title: string,
  sourceKind: DesignDocument['source'] extends infer S ? (S extends { kind: infer K } ? K : never) : never,
  origin: string | undefined,
  rawFrames: RawFrame[],
  tokensCss: string,
  vars: Array<{ name: string; value: string }>,
  assets: Record<string, Uint8Array>,
  warnings: string[],
): ImportedDesignData {
  const { frames, htmlById } = layoutImportedFrames(rawFrames, warnings);
  const now = Date.now();
  const document: DesignDocument = {
    version: DESIGN_VERSION,
    slug,
    title: title.slice(0, 160),
    tokensFile: 'tokens.css',
    frames,
    edges: [],
    tweaks: deriveTweaks(vars),
    annotations: [],
    source: {
      kind: sourceKind,
      ...(origin ? { origin } : {}),
      importedAt: now,
    },
    updatedAt: now,
  };
  return {
    document,
    tokensCss,
    frames: htmlById,
    assets,
    tokensExtracted: vars.length,
    warnings,
  };
}

async function importClaudeDesign(
  cwd: string,
  source: Extract<DesignImportSource, { kind: 'claude-design' }>,
  slugOpt?: string,
  titleOpt?: string,
): Promise<ImportedDesignData> {
  const warnings: string[] = [];
  const assets: Record<string, Uint8Array> = {};
  const assetMap = new Map<string, string>();
  let bytes: Uint8Array | null = null;
  let inlineHtml = source.html;
  let origin = source.fileName ?? source.path;

  if (source.path) {
    const found = existingInside(cwd, source.path, 'file', 'design.import path');
    if (found.stats.size > DESIGN_IMPORT_MAX_BYTES) {
      throw refused(`design.import file exceeds ${DESIGN_IMPORT_MAX_BYTES} bytes`, { path: source.path });
    }
    bytes = new Uint8Array(await readFile(found.absolute));
    origin = found.relative;
  } else if (source.zipBase64) {
    bytes = decodeBase64(source.zipBase64, 'claude-design zipBase64');
  }

  const fallbackTitle = titleOpt?.trim() || (origin ? basename(origin, extname(origin)) : 'Claude Design Import');
  const slug = slugOpt?.trim() || slugifyDesignTitle(fallbackTitle);

  if (bytes && isZipBytes(bytes)) {
    const { readZipEntries } = await import('./figma-kiwi.ts');
    const entries = readZipEntries(bytes, DESIGN_IMPORT_MAX_BYTES);
    const dec = new TextDecoder();
    const cssParts: string[] = [];
    const htmlEntries: Array<{ name: string; text: string }> = [];
    const bareNameOwner = new Map<string, string>();
    const ambiguousBareNames = new Set<string>();

    for (const entry of entries) {
      if (entry.name.startsWith('__MACOSX/') || entry.name.endsWith('.DS_Store')) continue;
      const ext = extname(entry.name).toLowerCase();
      if (ext === '.html' || ext === '.htm') {
        htmlEntries.push({ name: entry.name, text: dec.decode(entry.data) });
      } else if (ext === '.css') {
        cssParts.push(dec.decode(entry.data));
      } else if (['.png', '.jpg', '.jpeg', '.webp', '.gif', '.svg', '.avif', '.woff', '.woff2'].includes(ext)) {
        const baseSanitized = sanitizeAssetName(entry.name);
        let assetRel = `assets/${baseSanitized}`;
        if (Object.prototype.hasOwnProperty.call(assets, assetRel)) {
          const extPart = extname(baseSanitized);
          const stem = extPart ? baseSanitized.slice(0, -extPart.length) : baseSanitized;
          let n = 2;
          while (Object.prototype.hasOwnProperty.call(assets, `assets/${stem}-${n}${extPart}`)) n += 1;
          assetRel = `assets/${stem}-${n}${extPart}`;
          warnings.push(`Renamed colliding asset "${entry.name}" to "${assetRel}".`);
        }
        assets[assetRel] = entry.data;
        assetMap.set(entry.name, `../${assetRel}`);
        const bare = basename(entry.name);
        if (!ambiguousBareNames.has(bare)) {
          const prev = bareNameOwner.get(bare);
          if (prev && prev !== assetRel) {
            ambiguousBareNames.add(bare);
            assetMap.delete(bare);
          } else {
            bareNameOwner.set(bare, assetRel);
            assetMap.set(bare, `../${assetRel}`);
          }
        }
      }
    }

    if (htmlEntries.length === 0) {
      throw refused('claude-design archive contains no .html artboard files', { origin });
    }
    const rawFrames: RawFrame[] = [];
    for (const item of htmlEntries) {
      const cleaned = rewriteAssetRefs(item.text, assetMap);
      const itemTitle = basename(item.name, extname(item.name));
      rawFrames.push(...splitArtboardsFromHtml(cleaned, itemTitle));
    }
    const cssSource = [cssParts.join('\n'), ...htmlEntries.map((h) => h.text)].join('\n');
    const { tokensCss, vars } = extractCssVariables(cssSource);
    const mergedCss = cssParts.length > 0 ? `${tokensCss}\n${cssParts.join('\n')}` : tokensCss;
    return buildDocument(slug, fallbackTitle, 'claude-design', origin, rawFrames, mergedCss, vars, assets, warnings);
  }

  if (bytes && !inlineHtml) {
    inlineHtml = new TextDecoder().decode(bytes);
  }
  if (!inlineHtml || inlineHtml.trim().length === 0) {
    throw refused('claude-design import needs a path, zipBase64, or html', {});
  }
  const { tokensCss, vars } = extractCssVariables(inlineHtml);
  const rawFrames = splitArtboardsFromHtml(inlineHtml, fallbackTitle);
  return buildDocument(slug, fallbackTitle, 'claude-design', origin, rawFrames, tokensCss, vars, assets, warnings);
}

async function importFigmaFile(
  cwd: string,
  source: Extract<DesignImportSource, { kind: 'figma-file' }>,
  slugOpt?: string,
  titleOpt?: string,
): Promise<ImportedDesignData> {
  let bytes: Uint8Array;
  let origin = source.fileName ?? source.path;
  if (source.path) {
    const found = existingInside(cwd, source.path, 'file', 'design.import path');
    if (found.stats.size > DESIGN_IMPORT_MAX_BYTES) {
      throw refused(`design.import file exceeds ${DESIGN_IMPORT_MAX_BYTES} bytes`, { path: source.path });
    }
    bytes = new Uint8Array(await readFile(found.absolute));
    origin = found.relative;
  } else if (source.bytesBase64) {
    bytes = decodeBase64(source.bytesBase64, 'figma-file bytesBase64');
  } else {
    throw refused('figma-file import needs path or bytesBase64', {});
  }

  const { readZipEntries, decodeFigKiwiBuffer, figmaFramesToHtml } = await import('./figma-kiwi.ts');
  const warnings: string[] = [];
  const assets: Record<string, Uint8Array> = {};
  const assetMap = new Map<string, string>();
  let canvasBytes: Uint8Array | null = null;
  let metaTitle: string | undefined;
  let thumbnailPath: string | undefined;

  if (isZipBytes(bytes)) {
    const entries = readZipEntries(bytes, DESIGN_IMPORT_MAX_BYTES);
    for (const entry of entries) {
      if (entry.name === 'canvas.fig' || (canvasBytes === null && entry.name.endsWith('.fig'))) {
        canvasBytes = entry.data;
      } else if (entry.name === 'meta.json') {
        try {
          const meta = JSON.parse(new TextDecoder().decode(entry.data)) as Record<string, unknown>;
          if (meta && typeof meta === 'object') {
            if (typeof meta.file_name === 'string' && meta.file_name.trim()) {
              metaTitle = meta.file_name.trim();
            } else if (typeof meta.name === 'string' && meta.name.trim()) {
              metaTitle = meta.name.trim();
            }
          }
        } catch {
          // Ignore unreadable metadata.
        }
      } else if (entry.name.startsWith('images/')) {
        const hash = basename(entry.name, extname(entry.name));
        const ext = sniffImageExt(entry.data, entry.name);
        const rel = `assets/figma-${sanitizeAssetName(hash)}.${ext}`;
        assets[rel] = entry.data;
        assetMap.set(hash, `../${rel}`);
      } else if (entry.name === 'thumbnail.png') {
        assets['assets/figma-thumbnail.png'] = entry.data;
        thumbnailPath = '../assets/figma-thumbnail.png';
      }
    }
  } else {
    canvasBytes = bytes;
  }

  const title = titleOpt?.trim() || metaTitle || (origin ? basename(origin, extname(origin)) : 'Figma Import');
  const slug = slugOpt?.trim() || slugifyDesignTitle(title);

  let rawFrames: RawFrame[] = [];
  let tokensCss = ':root {\n}\n';
  let vars: Array<{ name: string; value: string }> = [];

  if (canvasBytes) {
    try {
      const nodes = decodeFigKiwiBuffer(canvasBytes);
      const rendered = figmaFramesToHtml(nodes, assetMap);
      if (rendered.truncatedFrames > 0) {
        warnings.push(`Imported the first ${DESIGN_FRAMES_MAX} of ${DESIGN_FRAMES_MAX + rendered.truncatedFrames} frames.`);
      }
      tokensCss = rendered.tokensCss;
      vars = extractCssVariables(tokensCss).vars;
      rawFrames = rendered.frames.map((f) => ({
        id: f.id,
        title: f.title,
        width: f.width,
        height: f.height,
        html: f.html,
        device: guessDevice(f.width),
      }));
    } catch (error) {
      warnings.push(`Figma canvas kiwi decode fell back to preview: ${(error as Error).message}`);
    }
  }

  if (rawFrames.length === 0) {
    if (thumbnailPath) {
      warnings.push('No editable vector frames decoded; showing .fig thumbnail preview.');
      rawFrames.push({
        id: 'thumbnail',
        title: `${title} (Preview)`,
        width: 1280,
        height: 800,
        html: `<!doctype html>\n<html><head><meta charset="utf-8"><style>body{margin:0;display:grid;place-items:center;min-height:100vh;background:#111}img{max-width:100%;height:auto}</style></head><body><img src="${thumbnailPath}" alt="${escapeHtml(title)}"></body></html>`,
        device: 'desktop',
      });
    } else {
      throw refused('could not decode any frames from this .fig file', { origin });
    }
  }

  return buildDocument(slug, title, 'figma-file', origin, rawFrames, tokensCss, vars, assets, warnings);
}

export function parseFigmaUrl(rawUrl: string): { fileKey: string; nodeId?: string } {
  let parsed: URL;
  try {
    parsed = new URL(rawUrl);
  } catch {
    throw refused(`invalid Figma URL: ${rawUrl}`, { url: rawUrl });
  }
  if (parsed.protocol !== 'https:' || !/(^|\.)figma\.com$/i.test(parsed.hostname)) {
    throw refused(`expected a figma.com URL, got ${parsed.hostname}`, { url: rawUrl });
  }
  const match = /^\/(design|file|proto)\/([A-Za-z0-9_-]+)/.exec(parsed.pathname);
  if (!match?.[2]) {
    throw refused('Figma URL must be of the form https://www.figma.com/design/<fileKey>/...', { url: rawUrl });
  }
  const rawNode = parsed.searchParams.get('node-id');
  const nodeId = rawNode ? rawNode.replace(/-/g, ':') : undefined;
  return { fileKey: match[2], ...(nodeId ? { nodeId } : {}) };
}

async function importFigmaApi(
  source: Extract<DesignImportSource, { kind: 'figma-api' }>,
  slugOpt?: string,
  titleOpt?: string,
): Promise<ImportedDesignData> {
  const { fileKey, nodeId } = parseFigmaUrl(source.url);
  const token = source.token?.trim() || process.env.FIGMA_TOKEN?.trim();
  if (!token) {
    throw refused('figma-api import requires a Figma personal access token (pass token or set FIGMA_TOKEN)', {
      url: source.url,
    });
  }
  const endpoint = nodeId
    ? `https://api.figma.com/v1/files/${encodeURIComponent(fileKey)}/nodes?ids=${encodeURIComponent(nodeId)}`
    : `https://api.figma.com/v1/files/${encodeURIComponent(fileKey)}`;
  const res = await fetch(endpoint, {
    headers: { 'X-Figma-Token': token }, signal: AbortSignal.timeout(30_000), redirect: 'error',
  });
  if (!res.ok) {
    throw refused(`Figma API returned HTTP ${res.status}`, { status: res.status, fileKey });
  }
  let payload: {
    name?: unknown;
    document?: Record<string, unknown>;
    nodes?: Record<string, { document?: Record<string, unknown> }>;
  };
  try {
    const { readCapped } = await import('../announcements/service.ts');
    payload = JSON.parse(await readCapped(res, DESIGN_IMPORT_MAX_BYTES)) as typeof payload;
  } catch (error) {
    throw refused(`Figma API response was not valid JSON: ${(error as Error).message}`, { fileKey });
  }

  const { normalizeFigmaRestDocument, figmaFramesToHtml } = await import('./figma-kiwi.ts');
  const rootDoc = nodeId
    ? payload?.nodes?.[nodeId]?.document ?? Object.values(payload?.nodes ?? {})[0]?.document
    : payload?.document;
  if (!rootDoc || typeof rootDoc !== 'object') {
    throw refused('Figma API response contained no document nodes', { fileKey, nodeId });
  }

  let nodes: ReturnType<typeof normalizeFigmaRestDocument>;
  let rendered: ReturnType<typeof figmaFramesToHtml>;
  try {
    nodes = normalizeFigmaRestDocument(rootDoc);
    if (nodes.length === 0) throw refused('Figma file contains no visible top-level frames', { fileKey });
    rendered = figmaFramesToHtml(nodes);
  } catch (error) {
    if (error && typeof error === 'object' && 'code' in error) throw error;
    throw refused(`Failed to convert Figma API document: ${(error as Error).message}`, { fileKey });
  }

  const warnings: string[] = [];
  if (rendered.truncatedFrames > 0) {
    warnings.push(`Imported the first ${DESIGN_FRAMES_MAX} of ${DESIGN_FRAMES_MAX + rendered.truncatedFrames} frames.`);
  }
  const payloadName = typeof payload.name === 'string' ? payload.name.trim() : '';
  const title = titleOpt?.trim() || payloadName || `Figma ${fileKey}`;
  const slug = slugOpt?.trim() || slugifyDesignTitle(title);
  const vars = extractCssVariables(rendered.tokensCss).vars;
  const rawFrames: RawFrame[] = rendered.frames.map((f) => ({
    id: f.id,
    title: f.title,
    width: f.width,
    height: f.height,
    html: f.html,
    device: guessDevice(f.width),
  }));
  const origin = new URL(`https://www.figma.com/design/${fileKey}`);
  if (nodeId) origin.searchParams.set('node-id', nodeId);
  return buildDocument(slug, title, 'figma-api', origin.href, rawFrames, rendered.tokensCss, vars, {}, warnings);
}

async function importFigmaClipboard(
  source: Extract<DesignImportSource, { kind: 'figma-clipboard' }>,
  slugOpt?: string,
  titleOpt?: string,
): Promise<ImportedDesignData> {
  const html = source.html ?? '';
  if (!html.trim()) throw refused('figma-clipboard payload is empty', {});
  const warnings: string[] = [];
  const title = titleOpt?.trim() || 'Figma Paste';
  const slug = slugOpt?.trim() || slugifyDesignTitle(title);

  // Figma clipboard HTML carries `<!--(figma)...(/figma)-->` or `data-buffer="<base64>"`.
  const attrMatch = /data-buffer=(["'])([^"']+)\1/.exec(html);
  const commentMatch = attrMatch ? null : /<!--\(figma\)([\s\S]*?)\(\/figma\)-->/.exec(html);
  const rawBuffer = attrMatch?.[2] ?? commentMatch?.[1];
  if (rawBuffer !== undefined) {
    try {
      const { decodeFigKiwiBuffer, figmaFramesToHtml } = await import('./figma-kiwi.ts');
      const bytes = decodeBase64(rawBuffer, 'figma-clipboard buffer');
      const nodes = decodeFigKiwiBuffer(bytes);
      const rendered = figmaFramesToHtml(nodes);
      if (rendered.truncatedFrames > 0) {
        warnings.push(`Imported the first ${DESIGN_FRAMES_MAX} of ${DESIGN_FRAMES_MAX + rendered.truncatedFrames} frames.`);
      }
      if (rendered.frames.length > 0) {
        const vars = extractCssVariables(rendered.tokensCss).vars;
        const rawFrames = rendered.frames.map((f) => ({
          id: f.id,
          title: f.title,
          width: f.width,
          height: f.height,
          html: f.html,
          device: guessDevice(f.width),
        }));
        return buildDocument(slug, title, 'figma-clipboard', 'clipboard', rawFrames, rendered.tokensCss, vars, {}, warnings);
      }
    } catch (error) {
      warnings.push(`Figma clipboard binary decode fell back to HTML/SVG: ${(error as Error).message}`);
    }
  }

  const svgMatch = /<svg\b[\s\S]*?<\/svg>/i.exec(html);
  const bodyHtml = svgMatch
    ? `<!doctype html>\n<html><head><meta charset="utf-8"><style>body{margin:0;padding:24px;display:grid;place-items:center;min-height:100vh;background:#fff;box-sizing:border-box}</style></head><body>${svgMatch[0]}</body></html>`
    : html;
  const { tokensCss, vars } = extractCssVariables(bodyHtml);
  const rawFrames = splitArtboardsFromHtml(bodyHtml, title);
  return buildDocument(slug, title, 'figma-clipboard', 'clipboard', rawFrames, tokensCss, vars, {}, warnings);
}

async function importStandaloneHtml(
  cwd: string,
  source: Extract<DesignImportSource, { kind: 'html' }>,
  slugOpt?: string,
  titleOpt?: string,
): Promise<ImportedDesignData> {
  let html = source.html;
  let origin: string | undefined;
  if (source.path) {
    const found = existingInside(cwd, source.path, 'file', 'design.import path');
    if (found.stats.size > DESIGN_HTML_MAX_BYTES) {
      throw refused(`design.import html file exceeds ${DESIGN_HTML_MAX_BYTES} bytes`, { path: source.path });
    }
    html = await readFile(found.absolute, 'utf8');
    origin = found.relative;
  }
  if (!html || !html.trim()) throw refused('html import needs path or html content', {});
  const title = titleOpt?.trim() || source.title?.trim() || (origin ? basename(origin, extname(origin)) : titleFromHtml(html, 'HTML Design'));
  const slug = slugOpt?.trim() || slugifyDesignTitle(title);
  const { tokensCss, vars } = extractCssVariables(html);
  const rawFrames = splitArtboardsFromHtml(html, title).map((frame) => ({
    ...frame,
    width: source.width ?? frame.width,
    height: source.height ?? frame.height,
  }));
  return buildDocument(slug, title, 'html', origin, rawFrames, tokensCss, vars, {}, []);
}

export async function importDesignSource(
  cwd: string,
  source: DesignImportSource,
  slug?: string,
  title?: string,
): Promise<ImportedDesignData> {
  if (!source || typeof source !== 'object') throw refused('design.import requires a source object', {});
  switch (source.kind) {
    case 'claude-design':
      return importClaudeDesign(cwd, source, slug, title);
    case 'figma-file':
      return importFigmaFile(cwd, source, slug, title);
    case 'figma-api':
      return importFigmaApi(source, slug, title);
    case 'figma-clipboard':
      return importFigmaClipboard(source, slug, title);
    case 'html':
      return importStandaloneHtml(cwd, source, slug, title);
    default:
      throw refused(`unknown design.import source kind: ${String((source as { kind?: unknown }).kind)}`, {});
  }
}
