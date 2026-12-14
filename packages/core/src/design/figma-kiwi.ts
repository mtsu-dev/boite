/**
 * Pure-TypeScript ZIP + Figma Kiwi (.fig / clipboard) decoder and
 * Figma-node-to-HTML/Flexbox/CSS translator.
 * Loaded lazily by `importers.ts` so core startup pays nothing.
 */
import { inflateRawSync, zstdDecompressSync } from 'node:zlib';
import { DESIGN_FRAMES_MAX, DESIGN_IMPORT_MAX_BYTES, markFeature, slugifyDesignTitle } from '@boite/contracts';

markFeature('boite-feature:design');

const MAX_KIWI_DEFS = 4096;
const MAX_KIWI_FIELDS = 4096;
const MAX_KIWI_ARRAY_LEN = 250_000;
const MAX_KIWI_OPS = 500_000;
const MAX_TREE_DEPTH = 48;
const VALID_TEXT_ALIGNS = new Set(['left', 'right', 'center', 'justify']);

export interface ZipEntry {
  name: string;
  data: Uint8Array;
}

/** Minimal ZIP reader (STORE + DEFLATE) with total-size cap against zip bombs. */
export function readZipEntries(bytes: Uint8Array, maxBytes = DESIGN_IMPORT_MAX_BYTES): ZipEntry[] {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  // Locate End of Central Directory (0x06054b50) scanning backwards.
  let eocd = -1;
  const minOffset = Math.max(0, bytes.length - 65_557);
  for (let i = bytes.length - 22; i >= minOffset; i -= 1) {
    if (view.getUint32(i, true) === 0x06054b50) {
      eocd = i;
      break;
    }
  }
  if (eocd < 0) throw new Error('zip archive is missing end-of-central-directory record');
  const cdCount = view.getUint16(eocd + 10, true);
  const cdOffset = view.getUint32(eocd + 16, true);
  if (cdOffset >= bytes.length) throw new Error('zip central directory offset is out of range');

  const dec = new TextDecoder();
  const entries: ZipEntry[] = [];
  let pos = cdOffset;
  let totalUncompressed = 0;

  for (let i = 0; i < cdCount; i += 1) {
    if (pos + 46 > bytes.length || view.getUint32(pos, true) !== 0x02014b50) {
      throw new Error(`zip central directory header ${i} is corrupt`);
    }
    const method = view.getUint16(pos + 10, true);
    const compressedSize = view.getUint32(pos + 20, true);
    const uncompressedSize = view.getUint32(pos + 24, true);
    const nameLen = view.getUint16(pos + 28, true);
    const extraLen = view.getUint16(pos + 30, true);
    const commentLen = view.getUint16(pos + 32, true);
    const localHeaderOffset = view.getUint32(pos + 42, true);
    if (pos + 46 + nameLen + extraLen + commentLen > bytes.length) {
      throw new Error(`zip central directory entry ${i} extends past end of archive`);
    }
    const name = dec.decode(bytes.subarray(pos + 46, pos + 46 + nameLen));
    pos += 46 + nameLen + extraLen + commentLen;

    if (name.endsWith('/')) continue;
    if (uncompressedSize > maxBytes || totalUncompressed + uncompressedSize > maxBytes) {
      throw new Error(`zip uncompressed size exceeds limit of ${maxBytes} bytes`);
    }
    if (localHeaderOffset + 30 > bytes.length || view.getUint32(localHeaderOffset, true) !== 0x04034b50) {
      throw new Error(`zip local header for ${name} is corrupt`);
    }
    const localNameLen = view.getUint16(localHeaderOffset + 26, true);
    const localExtraLen = view.getUint16(localHeaderOffset + 28, true);
    const dataStart = localHeaderOffset + 30 + localNameLen + localExtraLen;
    if (dataStart + compressedSize > bytes.length) {
      throw new Error(`zip entry ${name} data extends past end of archive`);
    }
    const raw = bytes.subarray(dataStart, dataStart + compressedSize);
    let data: Uint8Array;
    if (method === 0) {
      data = raw.slice();
    } else if (method === 8) {
      data = new Uint8Array(inflateRawSync(raw, { maxOutputLength: maxBytes }));
    } else {
      throw new Error(`zip entry ${name} uses unsupported compression method ${method}`);
    }
    totalUncompressed += data.length;
    if (totalUncompressed > maxBytes) throw new Error(`zip uncompressed size exceeds limit of ${maxBytes} bytes`);
    entries.push({ name, data });
  }
  return entries;
}

// ---------------------------------------------------------------------------
// Evan Wallace Kiwi binary decoder (used by Figma .fig & clipboard buffers)
// ---------------------------------------------------------------------------

interface KiwiField {
  name: string;
  type: number;
  isArray: boolean;
  value: number;
}

interface KiwiDef {
  name: string;
  kind: 0 | 1 | 2; // 0=ENUM, 1=STRUCT, 2=MESSAGE
  fields: KiwiField[];
  fieldByValue: Map<number, KiwiField>;
}

class KiwiReader {
  offset = 0;
  private readonly view: DataView;
  private readonly dec = new TextDecoder();
  private readonly f32Buf = new ArrayBuffer(4);
  private readonly u32View = new Uint32Array(this.f32Buf);
  private readonly f32View = new Float32Array(this.f32Buf);

  constructor(private readonly bytes: Uint8Array) {
    this.view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  }

  readByte(): number {
    if (this.offset >= this.bytes.length) throw new Error('kiwi unexpected EOF');
    return this.bytes[this.offset++]!;
  }

  readVarUint(): number {
    let value = 0;
    let shift = 0;
    for (;;) {
      const b = this.readByte();
      value |= (b & 0x7f) << shift;
      if ((b & 0x80) === 0 || shift >= 35) return value >>> 0;
      shift += 7;
    }
  }

  readVarInt(): number {
    const u = this.readVarUint();
    return (u & 1) ? ~(u >>> 1) : (u >>> 1);
  }

  readVarFloat(): number {
    const first = this.readByte();
    if (first === 0) return 0;
    const b1 = this.readByte();
    const b2 = this.readByte();
    const b3 = this.readByte();
    const bits = (first | (b1 << 8) | (b2 << 16) | (b3 << 24)) >>> 0;
    this.u32View[0] = ((bits << 23) | (bits >>> 9)) >>> 0;
    return this.f32View[0]!;
  }

  readString(): string {
    const start = this.offset;
    while (this.offset < this.bytes.length && this.bytes[this.offset] !== 0) this.offset += 1;
    const text = this.dec.decode(this.bytes.subarray(start, this.offset));
    if (this.offset < this.bytes.length) this.offset += 1;
    return text;
  }

  readUint32(): number {
    if (this.offset + 4 > this.bytes.length) throw new Error('kiwi unexpected EOF');
    const v = this.view.getUint32(this.offset, true);
    this.offset += 4;
    return v;
  }
}

function decodeKiwiSchema(bytes: Uint8Array): KiwiDef[] {
  const r = new KiwiReader(bytes);
  const count = r.readVarUint();
  if (count > MAX_KIWI_DEFS) throw new Error('kiwi schema definition limit exceeded');
  const defs: KiwiDef[] = [];
  let totalFields = 0;
  for (let i = 0; i < count; i += 1) {
    const name = r.readString();
    const kind = r.readByte() as 0 | 1 | 2;
    const fieldCount = r.readVarUint();
    if (fieldCount > MAX_KIWI_FIELDS || totalFields + fieldCount > 50_000) {
      throw new Error('kiwi schema field limit exceeded');
    }
    totalFields += fieldCount;
    const fields: KiwiField[] = [];
    const fieldByValue = new Map<number, KiwiField>();
    for (let j = 0; j < fieldCount; j += 1) {
      const fname = r.readString();
      const type = r.readVarInt();
      const isArray = (r.readByte() & 1) !== 0;
      const value = r.readVarUint();
      const field: KiwiField = { name: fname, type, isArray, value };
      fields.push(field);
      if (!fieldByValue.has(value)) fieldByValue.set(value, field);
    }
    defs.push({ name, kind, fields, fieldByValue });
  }
  return defs;
}

function decodeKiwiValue(
  r: KiwiReader,
  defs: KiwiDef[],
  type: number,
  depth = 0,
  budget: { ops: number } = { ops: 0 },
): unknown {
  if (depth > 48) throw new Error('kiwi recursion limit exceeded');
  budget.ops += 1;
  if (budget.ops > MAX_KIWI_OPS) throw new Error('kiwi element limit exceeded');
  if (type === -1) return r.readByte() !== 0;
  if (type === -2) return r.readByte();
  if (type === -3) return r.readVarInt();
  if (type === -4) return r.readVarUint();
  if (type === -5) return r.readVarFloat();
  if (type === -6) return r.readString();
  const def = defs[type];
  if (!def) throw new Error(`unknown kiwi type ${type}`);
  if (def.kind === 0) {
    const code = r.readVarUint();
    return def.fieldByValue.get(code)?.name ?? code;
  }
  const readArray = (fieldType: number): unknown[] => {
    const len = r.readVarUint();
    if (len > MAX_KIWI_ARRAY_LEN || budget.ops + len > MAX_KIWI_OPS) {
      throw new Error('kiwi array length exceeds limit');
    }
    const arr: unknown[] = [];
    for (let k = 0; k < len; k += 1) arr.push(decodeKiwiValue(r, defs, fieldType, depth + 1, budget));
    return arr;
  };
  if (def.kind === 1) {
    const out: Record<string, unknown> = {};
    for (const f of def.fields) {
      out[f.name] = f.isArray ? readArray(f.type) : decodeKiwiValue(r, defs, f.type, depth + 1, budget);
    }
    return out;
  }
  // MESSAGE
  const out: Record<string, unknown> = {};
  for (;;) {
    const tag = r.readVarUint();
    if (tag === 0) break;
    const f = def.fieldByValue.get(tag);
    if (!f) throw new Error(`unknown kiwi field tag ${tag} on ${def.name}`);
    out[f.name] = f.isArray ? readArray(f.type) : decodeKiwiValue(r, defs, f.type, depth + 1, budget);
  }
  return out;
}

function decompressChunk(chunk: Uint8Array, maxBytes: number): Uint8Array {
  // Zstandard magic: 28 b5 2f fd
  if (chunk.length >= 4 && chunk[0] === 0x28 && chunk[1] === 0xb5 && chunk[2] === 0x2f && chunk[3] === 0xfd) {
    return new Uint8Array(zstdDecompressSync(chunk, { maxOutputLength: maxBytes }));
  }
  try {
    return new Uint8Array(inflateRawSync(chunk, { maxOutputLength: maxBytes }));
  } catch (error) {
    const msg = (error as Error).message ?? '';
    if (/maxOutputLength|larger than/i.test(msg)) throw error;
    return chunk;
  }
}

export interface FigmaNode {
  id: string;
  type: string;
  name: string;
  x: number;
  y: number;
  width: number;
  height: number;
  visible?: boolean;
  layoutMode?: 'HORIZONTAL' | 'VERTICAL' | 'NONE';
  itemSpacing?: number;
  paddingTop?: number;
  paddingRight?: number;
  paddingBottom?: number;
  paddingLeft?: number;
  primaryAxisAlignItems?: string;
  counterAxisAlignItems?: string;
  cornerRadius?: number;
  opacity?: number;
  background?: string;
  strokeColor?: string;
  strokeWeight?: number;
  text?: string;
  fontSize?: number;
  fontWeight?: number;
  fontFamily?: string;
  textColor?: string;
  textAlign?: string;
  imageRef?: string;
  children: FigmaNode[];
}

function rgbaToCss(color: { r?: number; g?: number; b?: number; a?: number } | undefined, opacity = 1): string | undefined {
  if (!color || typeof color.r !== 'number' || typeof color.g !== 'number' || typeof color.b !== 'number') return undefined;
  const r = Math.round(Math.max(0, Math.min(1, color.r)) * 255);
  const g = Math.round(Math.max(0, Math.min(1, color.g)) * 255);
  const b = Math.round(Math.max(0, Math.min(1, color.b)) * 255);
  const a = Math.max(0, Math.min(1, (typeof color.a === 'number' ? color.a : 1) * opacity));
  if (a >= 0.995) {
    return `#${r.toString(16).padStart(2, '0')}${g.toString(16).padStart(2, '0')}${b.toString(16).padStart(2, '0')}`;
  }
  return `rgba(${r}, ${g}, ${b}, ${Number(a.toFixed(3))})`;
}

function finiteNum(v: unknown): v is number {
  return typeof v === 'number' && Number.isFinite(v);
}

function firstPaint(paints: unknown): { color?: string; imageRef?: string } {
  if (!Array.isArray(paints)) return {};
  for (const raw of paints) {
    if (!raw || typeof raw !== 'object') continue;
    const p = raw as Record<string, unknown>;
    if (p.visible === false) continue;
    const opacity = finiteNum(p.opacity) ? p.opacity : 1;
    if ((p.type === 'SOLID' || p.type === undefined) && p.color && typeof p.color === 'object') {
      const color = rgbaToCss(p.color as { r?: number; g?: number; b?: number; a?: number }, opacity);
      if (color) return { color };
    }
    if (p.type === 'IMAGE') {
      const hash = p.image && typeof p.image === 'object' ? (p.image as { hash?: unknown }).hash : undefined;
      const ref = typeof p.imageRef === 'string'
        ? p.imageRef
        : Array.isArray(hash) || ArrayBuffer.isView(hash)
          ? Array.from(hash as ArrayLike<number>).map((b) => Number(b).toString(16).padStart(2, '0')).join('')
          : undefined;
      if (ref) return { imageRef: ref };
    }
  }
  return {};
}

/** Decodes a raw `fig-kiwi` / `fig-jam.` binary buffer into top-level FigmaNode frames. */
export function decodeFigKiwiBuffer(buffer: Uint8Array, maxChunkBytes = DESIGN_IMPORT_MAX_BYTES): FigmaNode[] {
  if (buffer.length < 16) throw new Error('figma kiwi buffer is too short');
  const magic = new TextDecoder().decode(buffer.subarray(0, 8));
  if (magic !== 'fig-kiwi' && magic !== 'fig-jam.') {
    throw new Error(`unexpected figma binary header: ${JSON.stringify(magic)}`);
  }
  const view = new DataView(buffer.buffer, buffer.byteOffset, buffer.byteLength);
  let pos = 12; // 8-byte magic + 4-byte version
  const chunks: Uint8Array[] = [];
  while (pos + 4 <= buffer.length && chunks.length < 2) {
    const len = view.getUint32(pos, true);
    pos += 4;
    if (pos + len > buffer.length) break;
    chunks.push(buffer.subarray(pos, pos + len));
    pos += len;
  }
  if (chunks.length < 2) throw new Error('figma kiwi buffer is missing schema or message chunk');
  const schemaBytes = decompressChunk(chunks[0]!, maxChunkBytes);
  const msgBytes = decompressChunk(chunks[1]!, maxChunkBytes);
  const defs = decodeKiwiSchema(schemaBytes);
  const msgIdx = defs.findIndex((d) => d.name === 'Message');
  if (msgIdx < 0) throw new Error('figma kiwi schema has no Message definition');
  const message = decodeKiwiValue(new KiwiReader(msgBytes), defs, msgIdx) as { nodeChanges?: Record<string, unknown>[] };
  const changes = Array.isArray(message.nodeChanges) ? message.nodeChanges : [];
  return buildTreeFromNodeChanges(changes);
}

function guidKey(guid: unknown): string {
  if (!guid || typeof guid !== 'object') return '';
  const g = guid as { sessionID?: number; localID?: number };
  return `${g.sessionID ?? 0}:${g.localID ?? 0}`;
}

function buildTreeFromNodeChanges(changes: Record<string, unknown>[]): FigmaNode[] {
  const byId = new Map<string, { node: FigmaNode; parentId: string; position: string }>();
  for (const nc of changes) {
    if (!nc || typeof nc !== 'object') continue;
    const id = guidKey(nc.guid);
    if (!id) continue;
    const type = String(nc.type ?? 'FRAME');
    const size = (nc.size as { x?: number; y?: number } | undefined) ?? {};
    const transform = (nc.transform as { m02?: number; m12?: number } | undefined) ?? {};
    const fill = firstPaint(nc.fillPaints);
    const stroke = firstPaint(nc.strokePaints);
    const textData = nc.textData as { characters?: string } | undefined;
    const fontName = nc.fontName as { family?: string; style?: string } | undefined;
    const stackMode = String(nc.stackMode ?? 'NONE');
    const layoutMode: FigmaNode['layoutMode'] = stackMode === 'HORIZONTAL' || stackMode === 'VERTICAL' ? stackMode : 'NONE';
    const node: FigmaNode = {
      id,
      type,
      name: typeof nc.name === 'string' && nc.name.trim() ? nc.name : type,
      x: finiteNum(transform.m02) ? Math.round(transform.m02) : 0,
      y: finiteNum(transform.m12) ? Math.round(transform.m12) : 0,
      width: finiteNum(size.x) && size.x > 0 ? Math.max(1, Math.min(8000, Math.round(size.x))) : 320,
      height: finiteNum(size.y) && size.y > 0 ? Math.max(1, Math.min(12000, Math.round(size.y))) : 120,
      visible: nc.visible !== false,
      layoutMode,
      itemSpacing: finiteNum(nc.stackSpacing) ? nc.stackSpacing : undefined,
      paddingTop: finiteNum(nc.stackVerticalPadding) ? nc.stackVerticalPadding : undefined,
      paddingBottom: finiteNum(nc.stackVerticalPadding) ? nc.stackVerticalPadding : undefined,
      paddingLeft: finiteNum(nc.stackHorizontalPadding) ? nc.stackHorizontalPadding : undefined,
      paddingRight: finiteNum(nc.stackHorizontalPadding) ? nc.stackHorizontalPadding : undefined,
      cornerRadius: finiteNum(nc.cornerRadius) ? nc.cornerRadius : undefined,
      opacity: finiteNum(nc.opacity) ? nc.opacity : undefined,
      background: type === 'TEXT' ? undefined : fill.color,
      textColor: type === 'TEXT' ? fill.color : undefined,
      imageRef: fill.imageRef,
      strokeColor: stroke.color,
      strokeWeight: finiteNum(nc.strokeWeight) ? nc.strokeWeight : undefined,
      text: typeof textData?.characters === 'string' ? textData.characters : undefined,
      fontSize: finiteNum(nc.fontSize) ? nc.fontSize : undefined,
      fontFamily: typeof fontName?.family === 'string' ? fontName.family : undefined,
      fontWeight: typeof fontName?.style === 'string' && /bold|semibold|medium/i.test(fontName.style)
        ? (/bold/i.test(fontName.style) ? 700 : 600)
        : undefined,
      children: [],
    };
    const parentIndex = nc.parentIndex as { guid?: unknown; position?: string } | undefined;
    byId.set(id, { node, parentId: guidKey(parentIndex?.guid), position: typeof parentIndex?.position === 'string' ? parentIndex.position : '' });
  }

  const roots: FigmaNode[] = [];
  const entries = [...byId.values()].sort((a, b) => (a.position < b.position ? -1 : a.position > b.position ? 1 : 0));
  for (const entry of entries) {
    const parent = entry.parentId && entry.parentId !== entry.node.id ? byId.get(entry.parentId) : undefined;
    if (parent) parent.node.children.push(entry.node);
    else roots.push(entry.node);
  }
  return collectTopLevelFrames(roots);
}

/** Converts a Figma REST API JSON node tree (`GET /v1/files/<key>`) into normalized FigmaNode frames. */
export function normalizeFigmaRestDocument(doc: Record<string, unknown>): FigmaNode[] {
  function convert(raw: Record<string, unknown>, parentBox?: { x: number; y: number }, depth = 0): FigmaNode {
    const box = (raw.absoluteBoundingBox as { x?: number; y?: number; width?: number; height?: number } | undefined) ?? {};
    const absX = finiteNum(box.x) ? box.x : 0;
    const absY = finiteNum(box.y) ? box.y : 0;
    const fill = firstPaint(raw.fills);
    const stroke = firstPaint(raw.strokes);
    const style = (raw.style as Record<string, unknown> | undefined) ?? {};
    const type = String(raw.type ?? 'FRAME');
    const mode = String(raw.layoutMode ?? 'NONE');
    const rawAlign = typeof style.textAlignHorizontal === 'string' ? style.textAlignHorizontal.toLowerCase() : undefined;
    const textAlign = rawAlign && VALID_TEXT_ALIGNS.has(rawAlign) ? rawAlign : undefined;
    const node: FigmaNode = {
      id: String(raw.id ?? crypto.randomUUID()),
      type,
      name: typeof raw.name === 'string' && raw.name.trim() ? raw.name : type,
      x: Math.round(parentBox ? absX - parentBox.x : absX),
      y: Math.round(parentBox ? absY - parentBox.y : absY),
      width: Math.max(1, Math.min(8000, Math.round(finiteNum(box.width) && box.width > 0 ? box.width : 320))),
      height: Math.max(1, Math.min(12000, Math.round(finiteNum(box.height) && box.height > 0 ? box.height : 120))),
      visible: raw.visible !== false,
      layoutMode: mode === 'HORIZONTAL' || mode === 'VERTICAL' ? mode : 'NONE',
      itemSpacing: finiteNum(raw.itemSpacing) ? raw.itemSpacing : undefined,
      paddingTop: finiteNum(raw.paddingTop) ? raw.paddingTop : undefined,
      paddingRight: finiteNum(raw.paddingRight) ? raw.paddingRight : undefined,
      paddingBottom: finiteNum(raw.paddingBottom) ? raw.paddingBottom : undefined,
      paddingLeft: finiteNum(raw.paddingLeft) ? raw.paddingLeft : undefined,
      primaryAxisAlignItems: typeof raw.primaryAxisAlignItems === 'string' ? raw.primaryAxisAlignItems : undefined,
      counterAxisAlignItems: typeof raw.counterAxisAlignItems === 'string' ? raw.counterAxisAlignItems : undefined,
      cornerRadius: finiteNum(raw.cornerRadius) ? raw.cornerRadius : undefined,
      opacity: finiteNum(raw.opacity) ? raw.opacity : undefined,
      background: type === 'TEXT' ? undefined : (fill.color ?? rgbaToCss(raw.backgroundColor as { r?: number; g?: number; b?: number; a?: number })),
      textColor: type === 'TEXT' ? fill.color : undefined,
      imageRef: fill.imageRef,
      strokeColor: stroke.color,
      strokeWeight: finiteNum(raw.strokeWeight) ? raw.strokeWeight : undefined,
      text: typeof raw.characters === 'string' ? raw.characters : undefined,
      fontSize: finiteNum(style.fontSize) ? style.fontSize : undefined,
      fontWeight: finiteNum(style.fontWeight) ? style.fontWeight : undefined,
      fontFamily: typeof style.fontFamily === 'string' ? style.fontFamily : undefined,
      textAlign,
      children: [],
    };
    if (depth < MAX_TREE_DEPTH) {
      const kids = Array.isArray(raw.children) ? raw.children : [];
      const currentBox = { x: absX, y: absY };
      for (const child of kids) {
        if (child && typeof child === 'object') {
          node.children.push(convert(child as Record<string, unknown>, currentBox, depth + 1));
        }
      }
    }
    return node;
  }
  const root = convert(doc);
  return collectTopLevelFrames([root]);
}

function collectTopLevelFrames(roots: FigmaNode[]): FigmaNode[] {
  const frames: FigmaNode[] = [];
  for (const root of roots) {
    if (root.type === 'DOCUMENT') {
      for (const page of root.children) {
        if (page.type === 'CANVAS' || page.type === 'PAGE') {
          for (const child of page.children) {
            if (child.visible !== false) frames.push(child);
          }
        } else if (page.visible !== false) {
          frames.push(page);
        }
      }
    } else if (root.type === 'CANVAS' || root.type === 'PAGE') {
      for (const child of root.children) {
        if (child.visible !== false) frames.push(child);
      }
    } else if (root.visible !== false) {
      frames.push(root);
    }
  }
  return frames;
}

export interface RenderedFigmaFrame {
  id: string;
  title: string;
  width: number;
  height: number;
  html: string;
}

function escapeHtml(text: string): string {
  return text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

function mapAlign(value: string | undefined): string | undefined {
  if (value === 'CENTER') return 'center';
  if (value === 'MAX') return 'flex-end';
  if (value === 'SPACE_BETWEEN') return 'space-between';
  if (value === 'MIN') return 'flex-start';
  return undefined;
}

/** Translates normalized Figma frames into clean HTML + Flexbox CSS and deduplicated CSS custom properties. */
export function figmaFramesToHtml(
  frames: FigmaNode[],
  assetMap: ReadonlyMap<string, string> = new Map(),
): { frames: RenderedFigmaFrame[]; tokensCss: string; tokenCount: number; truncatedFrames: number } {
  const colorVars = new Map<string, string>();
  const fontVars = new Map<string, string>();
  let colorIndex = 0;
  let fontIndex = 0;

  const tokenColor = (color: string | undefined): string | undefined => {
    if (!color) return undefined;
    let name = colorVars.get(color);
    if (!name) {
      colorIndex += 1;
      name = `--figma-color-${colorIndex}`;
      colorVars.set(color, name);
    }
    return `var(${name})`;
  };

  const tokenFont = (family: string | undefined): string | undefined => {
    if (!family) return undefined;
    const safeFamily = family.replace(/<\/style/gi, '').replace(/[;{}]/g, '').trim();
    if (!safeFamily) return undefined;
    let name = fontVars.get(safeFamily);
    if (!name) {
      fontIndex += 1;
      name = `--figma-font-${fontIndex}`;
      fontVars.set(safeFamily, name);
    }
    return `var(${name})`;
  };

  const renderNode = (node: FigmaNode, inAutoLayout: boolean, isRoot = false, depth = 0): string => {
    if (node.visible === false || depth > MAX_TREE_DEPTH) return '';
    const styles: string[] = [];
    const safeW = finiteNum(node.width) && node.width > 0 ? Math.max(1, Math.min(8000, Math.round(node.width))) : 320;
    const safeH = finiteNum(node.height) && node.height > 0 ? Math.max(1, Math.min(12000, Math.round(node.height))) : 120;
    const safeX = finiteNum(node.x) ? Math.round(node.x) : 0;
    const safeY = finiteNum(node.y) ? Math.round(node.y) : 0;
    if (isRoot) {
      styles.push('position:relative', 'width:100%', 'min-height:100%', 'box-sizing:border-box');
    } else if (!inAutoLayout) {
      styles.push('position:absolute', `left:${safeX}px`, `top:${safeY}px`, `width:${safeW}px`, `height:${safeH}px`, 'box-sizing:border-box');
    } else {
      styles.push('box-sizing:border-box');
      if (node.type !== 'TEXT') styles.push(`min-width:${Math.min(safeW, 64)}px`);
    }

    const isAuto = node.layoutMode === 'HORIZONTAL' || node.layoutMode === 'VERTICAL';
    if (isAuto) {
      styles.push('display:flex', `flex-direction:${node.layoutMode === 'HORIZONTAL' ? 'row' : 'column'}`);
      if (finiteNum(node.itemSpacing) && node.itemSpacing !== 0) styles.push(`gap:${Math.round(node.itemSpacing)}px`);
      const pt = Math.round(finiteNum(node.paddingTop) ? node.paddingTop : 0);
      const pr = Math.round(finiteNum(node.paddingRight) ? node.paddingRight : 0);
      const pb = Math.round(finiteNum(node.paddingBottom) ? node.paddingBottom : 0);
      const pl = Math.round(finiteNum(node.paddingLeft) ? node.paddingLeft : 0);
      if (pt || pr || pb || pl) styles.push(`padding:${pt}px ${pr}px ${pb}px ${pl}px`);
      const jc = mapAlign(node.primaryAxisAlignItems);
      const ai = mapAlign(node.counterAxisAlignItems);
      if (jc) styles.push(`justify-content:${jc}`);
      if (ai) styles.push(`align-items:${ai}`);
    }

    const bg = tokenColor(node.background);
    if (bg) styles.push(`background:${bg}`);
    if (node.strokeColor && (node.strokeWeight ?? 1) > 0) {
      styles.push(`border:${Math.round(node.strokeWeight ?? 1)}px solid ${tokenColor(node.strokeColor)}`);
    }
    if (finiteNum(node.cornerRadius) && node.cornerRadius > 0) styles.push(`border-radius:${Math.round(node.cornerRadius)}px`);
    if (finiteNum(node.opacity) && node.opacity < 0.995) styles.push(`opacity:${Number(Math.max(0, node.opacity).toFixed(3))}`);

    const label = escapeHtml(node.name);
    if (node.type === 'TEXT') {
      const tc = tokenColor(node.textColor);
      if (tc) styles.push(`color:${tc}`);
      if (finiteNum(node.fontSize) && node.fontSize > 0) styles.push(`font-size:${Math.round(node.fontSize)}px`);
      if (finiteNum(node.fontWeight) && node.fontWeight > 0) styles.push(`font-weight:${Math.round(node.fontWeight)}`);
      const ff = tokenFont(node.fontFamily);
      if (ff) styles.push(`font-family:${ff}, sans-serif`);
      if (node.textAlign && VALID_TEXT_ALIGNS.has(node.textAlign)) styles.push(`text-align:${node.textAlign}`);
      styles.push('line-height:1.35', 'margin:0');
      const tag = (node.fontSize ?? 14) >= 24 ? 'h2' : 'p';
      return `<${tag} data-figma-name="${label}" style="${styles.join(';')}">${escapeHtml(node.text ?? node.name)}</${tag}>`;
    }

    if (node.imageRef && assetMap.has(node.imageRef)) {
      const src = escapeHtml(assetMap.get(node.imageRef)!);
      styles.push('object-fit:cover');
      return `<img data-figma-name="${label}" src="${src}" alt="${label}" style="${styles.join(';')}" />`;
    }

    const inner = depth < MAX_TREE_DEPTH
      ? node.children.map((child) => renderNode(child, isAuto, false, depth + 1)).join('\n')
      : '';
    const tag = isRoot ? 'main' : node.type === 'COMPONENT' || node.type === 'INSTANCE' ? 'section' : 'div';
    return `<${tag} data-figma-name="${label}" style="${styles.join(';')}">${inner}</${tag}>`;
  };

  const usedIds = new Set<string>();
  const capped = frames.slice(0, DESIGN_FRAMES_MAX);
  const truncatedFrames = Math.max(0, frames.length - capped.length);
  const rendered: RenderedFigmaFrame[] = capped.map((frame, index) => {
    const base = slugifyDesignTitle(frame.name) || `frame-${index + 1}`;
    let id = base;
    let suffix = 2;
    while (usedIds.has(id)) {
      id = `${base}-${suffix}`;
      suffix += 1;
    }
    usedIds.add(id);
    const width = Math.max(120, Math.min(8000, finiteNum(frame.width) && frame.width > 0 ? Math.round(frame.width) : 1280));
    const height = Math.max(80, Math.min(12000, finiteNum(frame.height) && frame.height > 0 ? Math.round(frame.height) : 800));
    const body = renderNode(frame, false, true, 0);
    const html = `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <title>${escapeHtml(frame.name)}</title>
  <link rel="stylesheet" href="../tokens.css" />
  <style>
    html, body { margin: 0; padding: 0; width: 100%; height: 100%; font-family: system-ui, sans-serif; }
  </style>
</head>
<body>
${body}
</body>
</html>
`;
    return { id, title: frame.name.slice(0, 120), width, height, html };
  });

  const tokenLines: string[] = [':root {'];
  for (const [value, name] of colorVars) tokenLines.push(`  ${name}: ${value};`);
  for (const [value, name] of fontVars) tokenLines.push(`  ${name}: ${JSON.stringify(value)};`);
  tokenLines.push('}');
  return {
    frames: rendered,
    tokensCss: `${tokenLines.join('\n')}\n`,
    tokenCount: colorVars.size + fontVars.size,
    truncatedFrames,
  };
}
