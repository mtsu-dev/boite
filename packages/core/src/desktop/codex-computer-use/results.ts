/*
 * A broker's answer as `boite desktop` gives it: the text blocks joined, and
 * every image written as a file in the conversation's folder and named by its
 * path, never handed to the agent as base64 text. On Windows the official
 * JavaScript values first become the MCP-shaped content the macOS broker
 * answers with (`windowsResultContent`).
 *
 * `windowsResultContent` is ported from codex-computer-use-mcp
 * (https://github.com/jellyfish-p/codex-computer-use-mcp, a fork of
 * https://github.com/tmustier/codex-computer-use-mcp), `src/windows-sky-broker.ts`.
 * MIT License, Copyright (c) 2026 Thomas Mustier; see THIRD_PARTY_NOTICES.md.
 * Boite checks the shapes by hand instead of with zod.
 */
import type { CodexComputerUseImage, CodexComputerUsePlatform, CodexComputerUseResult } from '@boite/contracts';
import { createHash, randomBytes } from 'node:crypto';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { BrokerToolResult } from './app-server.ts';

/** At most this many images per answer are written; the rest are dropped with a note. */
export const IMAGES_PER_RESULT = 16;
/** The largest image written, decoded. */
export const IMAGE_BYTES_MAX = 32 * 1024 * 1024;

const DATA_URL = /^data:([a-z]+\/[a-z0-9.+-]+);base64,([A-Za-z0-9+/=]+)$/i;
const BASE64 = /^[A-Za-z0-9+/=\s]+$/;

const isObject = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null && !Array.isArray(value);
const text = (value: unknown): string | undefined => typeof value === 'string' ? value : undefined;
const number = (value: unknown): number | undefined => typeof value === 'number' && Number.isFinite(value) ? value : undefined;

interface Window { app: string; id: number; title?: string }

function windowOf(value: unknown): Window | null {
  if (!isObject(value) || typeof value['app'] !== 'string' || typeof value['id'] !== 'number') return null;
  return value as unknown as Window;
}

function windowLine(window: Window): string {
  return `${window.id} - ${window.app}${window.title === undefined ? '' : ` - ${JSON.stringify(window.title)}`}`;
}

function imageBlock(url: unknown): Record<string, unknown> | null {
  const match = typeof url === 'string' ? DATA_URL.exec(url) : null;
  return match ? { type: 'image', data: match[2], mimeType: match[1] } : null;
}

/** Windows: the official JavaScript result of `tool` as MCP content, the structured result the official value. */
export function windowsResultContent(tool: string, result: unknown): Pick<BrokerToolResult, 'content' | 'structuredContent'> {
  const value = result === undefined ? null : result;
  switch (tool) {
    case 'list_apps': {
      if (!Array.isArray(value) || !value.every(app => isObject(app) && typeof app['id'] === 'string')) break;
      const lines = (value as Record<string, unknown>[]).map((app) => {
        const name = text(app['displayName']);
        const summary = `${name === undefined ? '' : `${name} - `}${String(app['id'])}${app['isRunning'] === true ? ' [running]' : ''}`;
        const windows = Array.isArray(app['windows']) ? app['windows'].map(windowOf).filter((window): window is Window => window !== null) : [];
        return windows.length > 0 ? `${summary} - windows: ${windows.map(windowLine).join('; ')}` : summary;
      });
      return { content: [{ type: 'text', text: lines.join('\n') }], structuredContent: { apps: value } };
    }
    case 'list_windows': {
      if (!Array.isArray(value)) break;
      const windows = value.map(windowOf);
      if (windows.some(window => window === null)) break;
      return { content: [{ type: 'text', text: (windows as Window[]).map(windowLine).join('\n') }], structuredContent: { windows: value } };
    }
    case 'get_window': {
      const window = windowOf(value);
      if (!window) break;
      return { content: [{ type: 'text', text: windowLine(window) }], structuredContent: { window: value } };
    }
    case 'get_window_state': {
      if (!isObject(value)) break;
      const window = windowOf(value['window']);
      if (!window) break;
      const accessibility = isObject(value['accessibility']) ? value['accessibility'] : null;
      const lines = [`window: ${windowLine(window)}`];
      const images: Record<string, unknown>[] = [];
      const screenshots: Record<string, unknown>[] = [];
      for (const shot of Array.isArray(value['screenshots']) ? value['screenshots'] : []) {
        if (!isObject(shot)) continue;
        const { url, ...metadata } = shot;
        const image = imageBlock(url);
        if (image) images.push(image);
        screenshots.push({ ...metadata, image });
        const width = number(metadata['width']), height = number(metadata['height']);
        const x = number(metadata['originX']), y = number(metadata['originY']);
        const size = width === undefined || height === undefined ? '' : ` ${width}x${height}`;
        const origin = x === undefined || y === undefined ? '' : ` at (${x}, ${y})`;
        lines.push(`screenshot ${text(metadata['id']) ?? ''}:${size}${origin} z=${number(metadata['zIndex']) ?? 0}`);
      }
      if (accessibility) {
        for (const key of ['focused_element', 'selected_text', 'document_text']) {
          const value = text(accessibility[key]);
          if (value !== undefined) lines.push(`${key}: ${value}`);
        }
        const selected = accessibility['selected_elements'];
        if (Array.isArray(selected) && selected.length > 0) lines.push(`selected_elements:\n${selected.map(String).join('\n')}`);
        const tree = text(accessibility['tree']);
        if (tree !== undefined) lines.push(`accessibility tree:\n${tree}`);
      }
      return {
        content: [{ type: 'text', text: lines.join('\n') }, ...images],
        structuredContent: { window: value['window'], accessibility, screenshots },
      };
    }
    default:
      return { content: [{ type: 'text', text: 'ok' }] };
  }
  // An unrecognised official result still reaches the caller, unchanged.
  return { content: [{ type: 'text', text: JSON.stringify(value) }], structuredContent: value };
}

const EXTENSIONS: Record<string, string> = { 'image/png': 'png', 'image/jpeg': 'jpg', 'image/jpg': 'jpg', 'image/webp': 'webp', 'image/gif': 'gif' };

/** Writes images into `dir` (which the caller made private), each once however often the answer repeats it. */
class ImageWriter {
  readonly images: CodexComputerUseImage[] = [];
  readonly #byHash = new Map<string, string>();
  dropped = 0;

  constructor(private readonly dir: string, private readonly tool: string) {}

  /** The path an image was written to, or null when it is not one or was dropped. */
  write(data: string, mimeType: string): string | null {
    if (!BASE64.test(data)) return null;
    const hash = createHash('sha256').update(data).digest('hex');
    const known = this.#byHash.get(hash);
    if (known !== undefined) return known;
    const bytes = Buffer.from(data, 'base64');
    if (bytes.length === 0) return null;
    if (this.images.length >= IMAGES_PER_RESULT || bytes.length > IMAGE_BYTES_MAX) { this.dropped++; return null; }
    const type = mimeType.toLowerCase();
    const path = join(this.dir, `${Date.now()}-${this.tool.replaceAll('_', '-')}-${randomBytes(3).toString('hex')}.${EXTENSIONS[type] ?? 'bin'}`);
    writeFileSync(path, bytes, { mode: 0o600, flag: 'wx' });
    this.#byHash.set(hash, path);
    this.images.push({ path, mimeType: type, bytes: bytes.length });
    return path;
  }
}

/** The structured answer with every image (a block or a data URL) written and replaced by its path. */
function withoutImages(value: unknown, writer: ImageWriter, depth = 0): unknown {
  if (depth > 32) return null;
  if (typeof value === 'string') {
    const match = DATA_URL.exec(value);
    if (!match) return value;
    return writer.write(match[2]!, match[1]!) ?? '(image dropped)';
  }
  if (Array.isArray(value)) return value.map(item => withoutImages(item, writer, depth + 1));
  if (!isObject(value)) return value;
  if (value['type'] === 'image' && typeof value['data'] === 'string') {
    const path = writer.write(value['data'], typeof value['mimeType'] === 'string' ? value['mimeType'] : 'image/png');
    return path === null ? { type: 'image', dropped: true } : { type: 'image', path };
  }
  return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, withoutImages(item, writer, depth + 1)]));
}

/** The answer for the agent: text, image files in `dir`, the structured value without base64. */
export function brokerResult(tool: string, platform: CodexComputerUsePlatform, result: BrokerToolResult, dir: string, approvals: number): CodexComputerUseResult {
  const writer = new ImageWriter(dir, tool);
  const texts: string[] = [];
  for (const block of result.content) {
    if (block['type'] === 'text' && typeof block['text'] === 'string') texts.push(block['text']);
    else if (block['type'] === 'image' && typeof block['data'] === 'string') writer.write(block['data'], typeof block['mimeType'] === 'string' ? block['mimeType'] : 'image/png');
  }
  const structured = result.structuredContent === undefined ? undefined : withoutImages(result.structuredContent, writer);
  if (writer.dropped > 0) texts.push(`(${writer.dropped} image${writer.dropped === 1 ? '' : 's'} not saved: at most ${IMAGES_PER_RESULT} per answer, each under ${IMAGE_BYTES_MAX / 1024 / 1024} MB)`);
  return {
    tool,
    platform,
    isError: result.isError,
    text: texts.join('\n\n'),
    images: writer.images,
    ...(structured === undefined ? {} : { structured }),
    approvals,
  };
}
