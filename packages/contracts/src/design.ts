/**
 * Design canvas contracts: artboard documents stored under `.boite/designs/<slug>/`
 * in a thread's working directory, shared by core, CLI, UI and the in-memory fake.
 */
import type { ThreadId, Timestamp } from './index.ts';

export const DESIGN_ROOT = '.boite/designs';
export const DESIGN_VERSION = 1;
export const DESIGN_FRAMES_MAX = 64;
export const DESIGN_EDGES_MAX = 128;
export const DESIGN_TWEAKS_MAX = 48;
export const DESIGN_ANNOTATIONS_MAX = 200;
export const DESIGN_HTML_MAX_BYTES = 1024 * 1024;
export const DESIGN_DOC_MAX_BYTES = 2 * 1024 * 1024;
export const DESIGN_IMPORT_MAX_BYTES = 25 * 1024 * 1024;
export const DESIGN_SELECTOR_MAX_CHARS = 1000;
export const DESIGN_ELEMENT_TEXT_MAX_CHARS = 1000;

export type DesignSide = 'top' | 'right' | 'bottom' | 'left';
export type DesignDevice = 'desktop' | 'tablet' | 'mobile' | 'none';
export type DesignTweakKind = 'range' | 'color' | 'choice' | 'toggle';
export type DesignSourceKind = 'boite' | 'claude-design' | 'figma-file' | 'figma-api' | 'figma-clipboard' | 'html';

export interface DesignFrame {
  id: string;
  title: string;
  /** Path relative to `.boite/designs/<slug>/`, e.g. `frames/home.html`. */
  file: string;
  /** Optional local dev-server URL (http://localhost:...) for live component frames. */
  url?: string;
  x: number;
  y: number;
  width: number;
  height: number;
  device?: DesignDevice;
  variant?: string;
  locked?: boolean;
}

export interface DesignEdge {
  id: string;
  from: string;
  to: string;
  fromSide?: DesignSide;
  toSide?: DesignSide;
  label?: string;
}

export interface DesignTweak {
  id: string;
  label: string;
  /** CSS custom property name, e.g. `--radius` or `--accent`. */
  variable: string;
  kind: DesignTweakKind;
  value: string;
  min?: number;
  max?: number;
  step?: number;
  unit?: string;
  options?: string[];
}

export interface DesignStrokePoint {
  x: number;
  y: number;
}

export type DesignAnnotationAuthor = 'user' | 'agent' | 'device';

export interface DesignAnnotation {
  id: string;
  frameId: string;
  /** Coordinates relative to the frame's top-left corner, in frame CSS pixels. */
  x: number;
  y: number;
  selector?: string;
  elementText?: string;
  text: string;
  /** Optional freehand sketch path drawn over the artboard. */
  stroke?: DesignStrokePoint[];
  /** Recorded server-side from the caller principal; missing or non-user pins are treated as untrusted data. */
  author?: DesignAnnotationAuthor;
  resolved?: boolean;
  createdAt: Timestamp;
}

export interface DesignSourceInfo {
  kind: DesignSourceKind;
  origin?: string;
  importedAt: Timestamp;
}

export interface DesignDocument {
  version: 1;
  slug: string;
  title: string;
  description?: string;
  tokensFile: string;
  frames: DesignFrame[];
  edges: DesignEdge[];
  tweaks: DesignTweak[];
  annotations: DesignAnnotation[];
  source?: DesignSourceInfo;
  updatedAt: Timestamp;
}

export interface DesignSummary {
  slug: string;
  title: string;
  description?: string;
  frameCount: number;
  openAnnotations: number;
  sourceKind?: DesignSourceKind;
  updatedAt: Timestamp;
}

export interface DesignBundle {
  document: DesignDocument;
  tokensCss: string;
  /** Frame HTML keyed by frame id. */
  frames: Record<string, string>;
  /** Ticketed or inline URLs for assets relative to the design directory. */
  assetUrls: Record<string, string>;
}

export type DesignImportSource =
  | { kind: 'claude-design'; path?: string; html?: string; zipBase64?: string; fileName?: string }
  | { kind: 'figma-file'; path?: string; bytesBase64?: string; fileName?: string }
  | { kind: 'figma-api'; url: string; token?: string }
  | { kind: 'figma-clipboard'; html: string }
  | { kind: 'html'; path?: string; html?: string; title?: string; width?: number; height?: number };

export interface DesignImportResult {
  document: DesignDocument;
  framesImported: number;
  tokensExtracted: number;
  assetsImported: number;
  warnings: string[];
}

export interface DesignSystemExtraction {
  tokensCss: string;
  summary: string;
  sources: string[];
  tokenCount: number;
}

export interface DesignRpcMethods {
  'design.list': { params: { threadId: ThreadId }; result: DesignSummary[] };
  'design.get': { params: { threadId: ThreadId; slug: string }; result: DesignBundle };
  'design.create': {
    params: {
      threadId: ThreadId;
      slug?: string;
      title: string;
      description?: string;
      tokensCss?: string;
      fromProjectTokens?: boolean;
    };
    result: DesignDocument;
  };
  /** Pass back the document's updatedAt unchanged. Stale snapshots are refused. */
  'design.save': {
    params: { threadId: ThreadId; slug: string; document: DesignDocument; tokensCss?: string };
    result: DesignDocument;
  };
  'design.frame.write': {
    params: { threadId: ThreadId; slug: string; frame: DesignFrame; html?: string; htmlFile?: string };
    result: DesignDocument;
  };
  'design.frame.remove': {
    params: { threadId: ThreadId; slug: string; frameId: string };
    result: DesignDocument;
  };
  'design.annotate': {
    params: {
      threadId: ThreadId;
      slug: string;
      annotation?: Omit<DesignAnnotation, 'id' | 'createdAt' | 'author'> & { id?: string };
      removeId?: string;
      resolveId?: string;
      resolved?: boolean;
    };
    result: DesignDocument;
  };
  'design.import': {
    params: { threadId: ThreadId; source: DesignImportSource; slug?: string; title?: string };
    result: DesignImportResult;
  };
  'design.extractSystem': {
    params: { threadId: ThreadId; slug?: string };
    result: DesignSystemExtraction;
  };
  'design.delete': {
    params: { threadId: ThreadId; slug: string };
    result: { deleted: boolean };
  };
}

export interface DesignRpcEvents {
  /** Subscribed threads only: files or metadata of a design changed on disk or via RPC. */
  'design.updated': { threadId: ThreadId; slug: string; at: Timestamp; disk?: boolean };
}

const SLUG_RE = /^[a-z0-9][a-z0-9_-]{0,63}$/;
const ID_RE = /^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$/;
const VAR_RE = /^--[A-Za-z0-9_-]{1,64}$/;
const SIDES: readonly DesignSide[] = ['top', 'right', 'bottom', 'left'];
const DEVICES: readonly DesignDevice[] = ['desktop', 'tablet', 'mobile', 'none'];
const TWEAK_KINDS: readonly DesignTweakKind[] = ['range', 'color', 'choice', 'toggle'];
const AUTHORS: readonly DesignAnnotationAuthor[] = ['user', 'agent', 'device'];

export function validDesignSlug(slug: unknown): slug is string {
  return typeof slug === 'string' && SLUG_RE.test(slug);
}

export function validDesignId(id: unknown): id is string {
  return typeof id === 'string' && ID_RE.test(id);
}

export function slugifyDesignTitle(title: string): string {
  const clean = title
    .toLowerCase()
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 48);
  return clean || 'untitled';
}

export function safeDesignRelativePath(path: unknown): path is string {
  if (typeof path !== 'string' || path.length === 0 || path.length > 240) return false;
  if (path.includes('\u0000')) return false;
  if (path.startsWith('/') || path.startsWith('\\') || /^[A-Za-z]:/.test(path)) return false;
  const parts = path.split('/');
  return parts.every((part) => part.length > 0 && part !== '.' && part !== '..' && !part.includes('\\'));
}

export function safeDesignFramePath(path: unknown): path is string {
  return safeDesignRelativePath(path) && path.startsWith('frames/') && path !== 'design.json';
}

export function designDocumentError(doc: unknown): string | null {
  if (!doc || typeof doc !== 'object') return 'design document must be an object';
  const d = doc as Partial<DesignDocument>;
  if (d.version !== DESIGN_VERSION) return `design.version must be ${DESIGN_VERSION}`;
  if (!validDesignSlug(d.slug)) return `design.slug must match ${SLUG_RE}`;
  if (typeof d.title !== 'string' || d.title.trim().length === 0 || d.title.length > 160) {
    return 'design.title must be 1 to 160 characters';
  }
  if (d.description !== undefined && (typeof d.description !== 'string' || d.description.length > 2000)) {
    return 'design.description must be at most 2000 characters';
  }
  if (!safeDesignRelativePath(d.tokensFile) || d.tokensFile === 'design.json') {
    return 'design.tokensFile must be a safe relative path';
  }
  if (!Array.isArray(d.frames) || d.frames.length > DESIGN_FRAMES_MAX) {
    return `design.frames must be an array of at most ${DESIGN_FRAMES_MAX} frames`;
  }
  const frameIds = new Set<string>();
  const frameFiles = new Set<string>();
  for (const [i, frame] of d.frames.entries()) {
    if (!frame || typeof frame !== 'object') return `design.frames[${i}] must be an object`;
    if (!validDesignId(frame.id) || frameIds.has(frame.id)) return `design.frames[${i}].id must be a unique id`;
    frameIds.add(frame.id);
    if (typeof frame.title !== 'string' || frame.title.trim().length === 0 || frame.title.length > 120) {
      return `design.frames[${i}].title must be 1 to 120 characters`;
    }
    if (!safeDesignFramePath(frame.file) || frame.file.toLowerCase() === d.tokensFile.toLowerCase()) {
      return `design.frames[${i}].file must be a safe path under frames/`;
    }
    const fileKey = frame.file.toLowerCase();
    if (frameFiles.has(fileKey)) return `design.frames[${i}].file must be unique`;
    frameFiles.add(fileKey);
    if (frame.url !== undefined && (typeof frame.url !== 'string' || !/^https?:\/\//.test(frame.url))) {
      return `design.frames[${i}].url must start with http:// or https://`;
    }
    for (const key of ['x', 'y', 'width', 'height'] as const) {
      const value = frame[key];
      if (typeof value !== 'number' || !Number.isFinite(value)) return `design.frames[${i}].${key} must be a finite number`;
    }
    if (frame.width < 120 || frame.width > 8000 || frame.height < 80 || frame.height > 12000) {
      return `design.frames[${i}] dimensions must be 120..8000 x 80..12000`;
    }
    if (frame.device !== undefined && !DEVICES.includes(frame.device)) {
      return `design.frames[${i}].device must be one of ${DEVICES.join(', ')}`;
    }
  }
  if (!Array.isArray(d.edges) || d.edges.length > DESIGN_EDGES_MAX) {
    return `design.edges must be an array of at most ${DESIGN_EDGES_MAX} edges`;
  }
  const edgeIds = new Set<string>();
  for (const [i, edge] of d.edges.entries()) {
    if (!edge || typeof edge !== 'object') return `design.edges[${i}] must be an object`;
    if (!validDesignId(edge.id) || edgeIds.has(edge.id)) return `design.edges[${i}].id must be a unique id`;
    edgeIds.add(edge.id);
    if (!frameIds.has(edge.from) || !frameIds.has(edge.to)) return `design.edges[${i}] references an unknown frame`;
    if (edge.fromSide !== undefined && !SIDES.includes(edge.fromSide)) return `design.edges[${i}].fromSide is invalid`;
    if (edge.toSide !== undefined && !SIDES.includes(edge.toSide)) return `design.edges[${i}].toSide is invalid`;
  }
  if (!Array.isArray(d.tweaks) || d.tweaks.length > DESIGN_TWEAKS_MAX) {
    return `design.tweaks must be an array of at most ${DESIGN_TWEAKS_MAX} tweaks`;
  }
  const tweakIds = new Set<string>();
  for (const [i, tweak] of d.tweaks.entries()) {
    if (!tweak || typeof tweak !== 'object') return `design.tweaks[${i}] must be an object`;
    if (!validDesignId(tweak.id) || tweakIds.has(tweak.id)) return `design.tweaks[${i}].id must be a unique id`;
    tweakIds.add(tweak.id);
    if (typeof tweak.label !== 'string' || tweak.label.trim().length === 0 || tweak.label.length > 80) {
      return `design.tweaks[${i}].label must be 1 to 80 characters`;
    }
    if (typeof tweak.variable !== 'string' || !VAR_RE.test(tweak.variable)) {
      return `design.tweaks[${i}].variable must be a CSS custom property like --radius`;
    }
    for (const key of ['min', 'max', 'step'] as const) {
      if (tweak[key] !== undefined && !Number.isFinite(tweak[key])) return `design.tweaks[${i}].${key} must be finite`;
    }
    if (tweak.step !== undefined && tweak.step <= 0) return `design.tweaks[${i}].step must be positive`;
    if (tweak.min !== undefined && tweak.max !== undefined && tweak.min > tweak.max) {
      return `design.tweaks[${i}].min cannot exceed max`;
    }
    if (tweak.unit !== undefined && (typeof tweak.unit !== 'string' || tweak.unit.length > 16 || /[;{}<>]/.test(tweak.unit))) {
      return `design.tweaks[${i}].unit must be a CSS unit of at most 16 characters`;
    }
    const options = tweak.options;
    if (options !== undefined && (!Array.isArray(options) || options.length > 100 || new Set(options).size !== options.length ||
      options.some((v: unknown) => typeof v !== 'string' || v.length > 200 || /[;{}]|<\/style/i.test(v)))) {
      return `design.tweaks[${i}].options must contain at most 100 unique CSS values of at most 200 characters`;
    }
    if (!TWEAK_KINDS.includes(tweak.kind)) return `design.tweaks[${i}].kind is invalid`;
    if (
      typeof tweak.value !== 'string' ||
      tweak.value.length > 200 ||
      /<\/style/i.test(tweak.value) ||
      /[;{}]/.test(tweak.value)
    ) {
      return `design.tweaks[${i}].value is invalid`;
    }
  }
  if (!Array.isArray(d.annotations) || d.annotations.length > DESIGN_ANNOTATIONS_MAX) {
    return `design.annotations must be an array of at most ${DESIGN_ANNOTATIONS_MAX} annotations`;
  }
  const annotationIds = new Set<string>();
  for (const [i, ann] of d.annotations.entries()) {
    if (!ann || typeof ann !== 'object') return `design.annotations[${i}] must be an object`;
    if (!validDesignId(ann.id) || annotationIds.has(ann.id)) return `design.annotations[${i}].id must be a unique id`;
    annotationIds.add(ann.id);
    if (!frameIds.has(ann.frameId)) return `design.annotations[${i}].frameId references an unknown frame`;
    if (typeof ann.x !== 'number' || !Number.isFinite(ann.x) || typeof ann.y !== 'number' || !Number.isFinite(ann.y)) {
      return `design.annotations[${i}] coordinates must be finite numbers`;
    }
    if (typeof ann.text !== 'string' || ann.text.length > 2000) return `design.annotations[${i}].text must be at most 2000 characters`;
    if (ann.selector !== undefined && (typeof ann.selector !== 'string' || ann.selector.length > DESIGN_SELECTOR_MAX_CHARS)) {
      return `design.annotations[${i}].selector must be a string of at most ${DESIGN_SELECTOR_MAX_CHARS} characters`;
    }
    if (ann.elementText !== undefined && (typeof ann.elementText !== 'string' || ann.elementText.length > DESIGN_ELEMENT_TEXT_MAX_CHARS)) {
      return `design.annotations[${i}].elementText must be a string of at most ${DESIGN_ELEMENT_TEXT_MAX_CHARS} characters`;
    }
    if (ann.author !== undefined && !AUTHORS.includes(ann.author)) {
      return `design.annotations[${i}].author must be one of ${AUTHORS.join(', ')}`;
    }
    if (ann.stroke !== undefined) {
      if (!Array.isArray(ann.stroke) || ann.stroke.length > 400) return `design.annotations[${i}].stroke is invalid`;
      for (const pt of ann.stroke) {
        if (!pt || typeof pt.x !== 'number' || typeof pt.y !== 'number' || !Number.isFinite(pt.x) || !Number.isFinite(pt.y)) {
          return `design.annotations[${i}].stroke contains an invalid point`;
        }
      }
    }
  }
  return null;
}
