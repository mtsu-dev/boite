/**
 * The MessagePack subset the Dexter protocol uses (desktop/pointer/protocol.ts):
 * nil, booleans, integers, float64, UTF-8 strings, binary, arrays and maps
 * with string keys. Python's `msgpack.packb` writes the same: floats as
 * float64, integers in their smallest form, `bytes` as bin. Extensions and
 * timestamps are refused.
 */

export type Packed = null | boolean | number | string | Uint8Array | Packed[] | { [key: string]: Packed };

const encoder = new TextEncoder();
const decoder = new TextDecoder('utf-8', { fatal: true });

class Writer {
  #bytes = new Uint8Array(256);
  #view = new DataView(this.#bytes.buffer);
  length = 0;

  #room(more: number): void {
    if (this.length + more <= this.#bytes.length) return;
    const bigger = new Uint8Array(Math.max(this.#bytes.length * 2, this.length + more));
    bigger.set(this.#bytes.subarray(0, this.length));
    this.#bytes = bigger;
    this.#view = new DataView(bigger.buffer);
  }

  byte(value: number): void { this.#room(1); this.#bytes[this.length++] = value; }
  u16(value: number): void { this.#room(2); this.#view.setUint16(this.length, value); this.length += 2; }
  u32(value: number): void { this.#room(4); this.#view.setUint32(this.length, value); this.length += 4; }
  i64(value: number): void { this.#room(8); this.#view.setBigInt64(this.length, BigInt(value)); this.length += 8; }
  u64(value: number): void { this.#room(8); this.#view.setBigUint64(this.length, BigInt(value)); this.length += 8; }
  f64(value: number): void { this.#room(8); this.#view.setFloat64(this.length, value); this.length += 8; }
  raw(bytes: Uint8Array): void { this.#room(bytes.length); this.#bytes.set(bytes, this.length); this.length += bytes.length; }
  done(): Uint8Array { return this.#bytes.slice(0, this.length); }
}

function head(out: Writer, length: number, fix: number | null, fixMax: number, codes: [number, number, number]): void {
  if (fix !== null && length <= fixMax) out.byte(fix | length);
  else if (length <= 0xff && codes[0] !== 0) { out.byte(codes[0]); out.byte(length); }
  else if (length <= 0xffff) { out.byte(codes[1]); out.u16(length); }
  else { out.byte(codes[2]); out.u32(length); }
}

function write(out: Writer, value: Packed): void {
  if (value === null) out.byte(0xc0);
  else if (value === false) out.byte(0xc2);
  else if (value === true) out.byte(0xc3);
  else if (typeof value === 'number') {
    if (!Number.isFinite(value)) throw new Error(`msgpack: ${value} is not a finite number`);
    if (!Number.isSafeInteger(value)) { out.byte(0xcb); out.f64(value); }
    else if (value >= 0) {
      if (value < 0x80) out.byte(value);
      else if (value <= 0xff) { out.byte(0xcc); out.byte(value); }
      else if (value <= 0xffff) { out.byte(0xcd); out.u16(value); }
      else if (value <= 0xffff_ffff) { out.byte(0xce); out.u32(value); }
      else { out.byte(0xcf); out.u64(value); }
    } else if (value >= -32) out.byte(value & 0xff);
    else { out.byte(0xd3); out.i64(value); }
  } else if (typeof value === 'string') {
    const bytes = encoder.encode(value);
    head(out, bytes.length, 0xa0, 31, [0xd9, 0xda, 0xdb]);
    out.raw(bytes);
  } else if (value instanceof Uint8Array) {
    head(out, value.length, null, 0, [0xc4, 0xc5, 0xc6]);
    out.raw(value);
  } else if (Array.isArray(value)) {
    head(out, value.length, 0x90, 15, [0, 0xdc, 0xdd]);
    for (const item of value) write(out, item);
  } else {
    const entries = Object.entries(value).filter(([, item]) => item !== undefined);
    head(out, entries.length, 0x80, 15, [0, 0xde, 0xdf]);
    for (const [key, item] of entries) { write(out, key); write(out, item); }
  }
}

/** One value as MessagePack. The server reads an integer where it wants a float, as Python's msgpack does. */
export function pack(value: Packed): Uint8Array {
  const out = new Writer();
  write(out, value);
  return out.done();
}

class Reader {
  readonly #view: DataView;
  at = 0;
  constructor(readonly bytes: Uint8Array) { this.#view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength); }

  #need(count: number): void {
    if (this.at + count > this.bytes.length) throw new Error('msgpack: the message ends early');
  }

  u8(): number { this.#need(1); return this.bytes[this.at++]!; }
  u16(): number { this.#need(2); const v = this.#view.getUint16(this.at); this.at += 2; return v; }
  u32(): number { this.#need(4); const v = this.#view.getUint32(this.at); this.at += 4; return v; }
  take(count: number): Uint8Array { this.#need(count); const v = this.bytes.slice(this.at, this.at + count); this.at += count; return v; }

  value(depth = 0): Packed {
    if (depth > 32) throw new Error('msgpack: nested too deep');
    const code = this.u8();
    if (code < 0x80) return code;
    if (code >= 0xe0) return code - 0x100;
    if (code >= 0x80 && code <= 0x8f) return this.map(code & 0x0f, depth);
    if (code >= 0x90 && code <= 0x9f) return this.array(code & 0x0f, depth);
    if (code >= 0xa0 && code <= 0xbf) return this.text(code & 0x1f);
    const view = () => this.#view;
    switch (code) {
      case 0xc0: return null;
      case 0xc2: return false;
      case 0xc3: return true;
      case 0xc4: return this.take(this.u8());
      case 0xc5: return this.take(this.u16());
      case 0xc6: return this.take(this.u32());
      case 0xca: { this.#need(4); const v = view().getFloat32(this.at); this.at += 4; return v; }
      case 0xcb: { this.#need(8); const v = view().getFloat64(this.at); this.at += 8; return v; }
      case 0xcc: return this.u8();
      case 0xcd: return this.u16();
      case 0xce: return this.u32();
      case 0xcf: { this.#need(8); const v = view().getBigUint64(this.at); this.at += 8; return safe(v); }
      case 0xd0: { this.#need(1); const v = view().getInt8(this.at); this.at += 1; return v; }
      case 0xd1: { this.#need(2); const v = view().getInt16(this.at); this.at += 2; return v; }
      case 0xd2: { this.#need(4); const v = view().getInt32(this.at); this.at += 4; return v; }
      case 0xd3: { this.#need(8); const v = view().getBigInt64(this.at); this.at += 8; return safe(v); }
      case 0xd9: return this.text(this.u8());
      case 0xda: return this.text(this.u16());
      case 0xdb: return this.text(this.u32());
      case 0xdc: return this.array(this.u16(), depth);
      case 0xdd: return this.array(this.u32(), depth);
      case 0xde: return this.map(this.u16(), depth);
      case 0xdf: return this.map(this.u32(), depth);
      default: throw new Error(`msgpack: type 0x${code.toString(16)} is not used by this protocol`);
    }
  }

  text(length: number): string { return decoder.decode(this.take(length)); }

  array(length: number, depth: number): Packed[] {
    const items: Packed[] = [];
    for (let i = 0; i < length; i++) items.push(this.value(depth + 1));
    return items;
  }

  map(length: number, depth: number): { [key: string]: Packed } {
    const out: { [key: string]: Packed } = Object.create(null) as { [key: string]: Packed };
    for (let i = 0; i < length; i++) {
      const key = this.value(depth + 1);
      if (typeof key !== 'string') throw new Error('msgpack: a map key is not a string');
      out[key] = this.value(depth + 1);
    }
    return out;
  }
}

function safe(value: bigint): number {
  const number = Number(value);
  if (!Number.isSafeInteger(number)) throw new Error(`msgpack: integer ${value} is out of range`);
  return number;
}

export function unpack(bytes: Uint8Array): Packed {
  const reader = new Reader(bytes);
  const value = reader.value();
  if (reader.at !== bytes.length) throw new Error('msgpack: bytes left after the message');
  return value;
}
