import type { Database } from 'bun:sqlite';
import { documentChars, documentStub, TOOL_DOCUMENTS_INLINE_CHARS, TOOL_OUTPUT_INLINE_CHARS, TOOL_OUTPUT_PREVIEW_CHARS } from '@boite/contracts';
import type { Message, MessagePart, ToolDocument } from '@boite/contracts';
import type { ReadAhead } from './read-ahead.ts';
import { runWrite } from './statements.ts';
import { attachmentMetadata, compactAttachment, isAttachment, previewDigests, type AttachmentPreviewOptions } from './attachment-previews.ts';

export { previewDigests } from './attachment-previews.ts';

/**
 * Large values of a message part live in `part_blobs`, one row each, instead
 * of inside the message's `parts` JSON. A turn that read 90 screenshots held
 * 33 MiB in one row, and every write of that streaming message rewrote all of
 * it (about 770 ms each on a busy disk) while one text part grew.
 *
 * The stored part keeps every small field and names the moved ones under
 * `$blob`; reads put them back, so nothing outside the journal sees the
 * difference. Rows written before this keep their values inline and read as
 * they are. Text and thinking stay inline: SQL readers of answers use them. So
 * do the diffs of a tool's documents, which raw readers of a row use; its
 * pictures move, each under `documents.<index>`.
 */
export const BLOB_MIN_CHARS = 32 * 1024;
/**
 * A tool output moves out from this size: outputs of 4 to 32 KiB were 40 % of
 * the bytes of the large `messages` rows (2026-10-17 journal), and no SQL
 * reader looks into a tool output.
 */
const TOOL_OUTPUT_BLOB_MIN_CHARS = 4 * 1024;
/**
 * `codec` of a `part_blobs` row: 0 is the UTF-8 text in `data`, 1 is zstd
 * level 3 of that text, stored as a BLOB in the same column. A value is
 * compressed when that saves at least 5 %: tool outputs holding base64
 * screenshots in JSON came to 73 % of their size, plain tool text to 42 %.
 */
const CODEC_TEXT = 0;
const CODEC_ZSTD = 1;
const ZSTD_LEVEL = 3;
const ZSTD_MAX_SHARE = 0.95;
const MARK = '$blob';
// Text goes in as UTF-8 bytes cast to TEXT: bun:sqlite drops a leading U+FEFF from a string it binds.
const INSERT_BLOB = `INSERT OR REPLACE INTO part_blobs (message_id, part_index, field, thread_id, data, digest, codec, preview, chars)
  VALUES (?1, ?2, ?3, ?4, CASE ?7 WHEN ${CODEC_TEXT} THEN CAST(?5 AS TEXT) ELSE ?5 END, ?6, ?7, CAST(?8 AS TEXT), ?9)`;

type Stored = MessagePart & { [MARK]?: string[] };

const FIELDS: Partial<Record<MessagePart['type'], readonly string[]>> = {
  tool: ['output', 'inputText'],
  file: ['data'],
  image: ['data'],
};

/** Where the picture of a tool's document lives, by the document's place in `documents`. */
const PICTURE = 'documents.';

/** The documents of a stored tool part; anything else reads as none. */
function documentsOf(part: unknown): ToolDocument[] {
  const { type, documents } = (part ?? {}) as { type?: unknown; documents?: unknown };
  return type === 'tool' && Array.isArray(documents) ? documents as ToolDocument[] : [];
}

/** The values of a part that go to `part_blobs`, by the field each is stored under. */
function movedValues(part: MessagePart | null | undefined): Map<string, string> {
  const values = new Map<string, string>();
  if (part === null || part === undefined) return values;
  for (const field of FIELDS[part.type] ?? []) {
    const value = (part as unknown as Record<string, unknown>)[field];
    if (movable(part.type, field, value)) values.set(field, value);
  }
  documentsOf(part).forEach((document, index) => {
    if (document?.kind === 'image' && movable('tool', 'data', document.data)) values.set(`${PICTURE}${index}`, document.data);
  });
  return values;
}

/** Puts one moved value back where `movedValues` took it, on a copy the caller owns. */
function putBack(part: Record<string, unknown>, field: string, value: string): void {
  if (!field.startsWith(PICTURE)) { part[field] = value; return; }
  const documents = [...documentsOf(part)];
  const index = Number(field.slice(PICTURE.length));
  if (documents[index]?.kind !== 'image') return;
  documents[index] = { ...documents[index], data: value };
  part.documents = documents;
}

/** The pictures of a part that lie beside its `documents`, by the name each has in `part_blobs`. */
function strays(part: unknown): string[] {
  return documentsOf(part).flatMap((document, index) => {
    const field = `${PICTURE}${index}`;
    return document?.kind === 'image' && document.data === '' && typeof (part as Record<string, unknown>)[field] === 'string' ? [field] : [];
  });
}

/**
 * The part with its pictures in `documents`. A core older than the ones that
 * move pictures reads them back beside `documents`, and leaves them there when
 * it writes the part again: an app that went back a version and came forward.
 */
function gatherStrays<P>(part: P): P {
  const fields = strays(part);
  if (fields.length === 0) return part;
  const gathered = { ...part } as Record<string, unknown>;
  for (const field of fields) {
    putBack(gathered, field, gathered[field] as string);
    delete gathered[field];
  }
  return gathered as P;
}

/** The size from which `field` of a part of type `type` moves to `part_blobs`. */
function minChars(type: MessagePart['type'] | undefined, field: string): number {
  return type === 'tool' && field === 'output' ? TOOL_OUTPUT_BLOB_MIN_CHARS : BLOB_MIN_CHARS;
}

/**
 * Whether `value` of a `type` part goes to `part_blobs`: long enough, and text
 * that UTF-8 holds as it is. An unpaired surrogate would come back as U+FFFD,
 * while the row's JSON keeps it as an escape, so such a value stays inline.
 */
function movable(type: MessagePart['type'] | undefined, field: string, value: unknown): value is string {
  return typeof value === 'string' && value.length >= minChars(type, field) && (value as unknown as { isWellFormed(): boolean }).isWellFormed();
}

export function createPartBlobs(db: Database): void {
  db.exec(`CREATE TABLE IF NOT EXISTS part_blobs (
      message_id TEXT NOT NULL, part_index INTEGER NOT NULL, field TEXT NOT NULL, thread_id TEXT NOT NULL, data TEXT NOT NULL, digest TEXT NOT NULL,
      PRIMARY KEY (message_id, part_index, field));
    CREATE INDEX IF NOT EXISTS part_blobs_thread ON part_blobs (thread_id);`);
}

/** Schema 36: the codec of `data`, the preview of a compressed tool output, the value's length. */
export function addPartBlobCodecs(db: Database): void {
  db.exec(`ALTER TABLE part_blobs ADD COLUMN codec INTEGER NOT NULL DEFAULT ${CODEC_TEXT};
    ALTER TABLE part_blobs ADD COLUMN preview TEXT;
    ALTER TABLE part_blobs ADD COLUMN chars INTEGER;`);
}

/**
 * Values compressed ahead of a write, off the main thread: the zstd bytes, or
 * null for a value that does not compress. A background pass fills it with
 * `packValues` so that its synchronous part only writes.
 */
export type Packed = Map<string, Uint8Array | null>;

/** What a value is stored as: zstd when that saves bytes, else its UTF-8 text. */
function encodeValue(value: string, packed?: Packed): { data: Uint8Array; codec: number } {
  const ready = packed?.get(value);
  if (ready) return { data: ready, codec: CODEC_ZSTD };
  const bytes = Buffer.from(value, 'utf8');
  if (ready === null) return { data: bytes, codec: CODEC_TEXT };
  const zstd = Bun.zstdCompressSync(bytes, { level: ZSTD_LEVEL });
  return zstd.length <= bytes.length * ZSTD_MAX_SHARE ? { data: zstd, codec: CODEC_ZSTD } : { data: bytes, codec: CODEC_TEXT };
}

/** `encodeValue` for each of `values`, compressed on Bun's thread pool. */
async function packValues(values: Iterable<string>): Promise<Packed> {
  const unique = [...new Set(values)];
  const packed = await Promise.all(unique.map(async value => {
    const bytes = Buffer.from(value, 'utf8');
    const zstd = await Bun.zstdCompress(bytes, { level: ZSTD_LEVEL });
    return zstd.length <= bytes.length * ZSTD_MAX_SHARE ? zstd : null;
  }));
  return new Map(unique.map((value, index) => [value, packed[index]!]));
}

// A value starting with U+FEFF keeps it: the default decoder drops it.
const utf8 = new TextDecoder('utf-8', { ignoreBOM: true });

/** The text of a stored value. */
function decodeValue(data: string | Uint8Array, codec: number): string {
  if (codec !== CODEC_ZSTD) return typeof data === 'string' ? data : utf8.decode(data);
  return utf8.decode(Bun.zstdDecompressSync(data as Uint8Array));
}

function writeBlob(db: Database, message: Pick<Message, 'id' | 'threadId'>, index: number, field: string, value: string, digest: string, packed?: Packed): void {
  const { data, codec } = encodeValue(value, packed);
  const preview = field === 'data' ? JSON.stringify(attachmentMetadata(value))
    : codec === CODEC_ZSTD && field === 'output' ? Buffer.from(value.slice(0, TOOL_OUTPUT_PREVIEW_CHARS), 'utf8') : null;
  runWrite(db, INSERT_BLOB, message.id, index, field, message.threadId, data, digest, codec, preview, value.length);
}

/**
 * The JSON stored for part `index`, after writing its large values to
 * `part_blobs`. Earlier values of that part that are gone or changed are
 * deleted, so a value that shrank leaves nothing behind; a value whose digest
 * matches the stored one is left as it is, not deleted and written again.
 */
export function storePart(db: Database, message: Pick<Message, 'id' | 'threadId'>, index: number, part: MessagePart | undefined, packed?: Packed): string {
  const values = movedValues(part);
  if (values.size === 0) {
    db.query('DELETE FROM part_blobs WHERE message_id = ? AND part_index = ?').run(message.id, index);
    return part === undefined || part === null ? 'null' : JSON.stringify(part);
  }
  // A value is kept only under the same digest and thread: deleting a thread must still find it.
  const kept = new Map((db.query('SELECT field, digest, thread_id AS threadId FROM part_blobs WHERE message_id = ? AND part_index = ?')
    .all(message.id, index) as { field: string; digest: string; threadId: string }[]).map(row => [row.field, `${row.threadId}:${row.digest}`]));
  const remove = db.query('DELETE FROM part_blobs WHERE message_id = ? AND part_index = ? AND field = ?');
  for (const field of kept.keys()) if (!values.has(field)) remove.run(message.id, index, field);
  const stored: Record<string, unknown> = { ...part, [MARK]: [...values.keys()] };
  for (const [field, value] of values) {
    const digest = Bun.hash(value).toString(36);
    if (kept.get(field) !== `${message.threadId}:${digest}`) writeBlob(db, message, index, field, value, digest, packed);
    putBack(stored, field, '');
  }
  return JSON.stringify(stored);
}

/** Every part's stored JSON, in order. */
export function storeParts(db: Database, message: Pick<Message, 'id' | 'threadId' | 'parts'>): string[] {
  // Parts past the end go; storePart replaces or keeps the values of the others.
  db.query('DELETE FROM part_blobs WHERE message_id = ? AND part_index >= ?').run(message.id, message.parts.length);
  return message.parts.map((part, index) => storePart(db, message, index, part));
}

interface BlobRow { partIndex: number; field: string; data: string | Uint8Array | null; digest: string; codec: number; cut: number; meta: string | null; chars: number }
export interface HydrateOptions extends AttachmentPreviewOptions { toolPreviews?: boolean; compactToolParts?: boolean }

/**
 * Puts the moved values back. With `toolPreviews`, a finished tool's output
 * past `TOOL_OUTPUT_INLINE_CHARS` comes back as the bounded preview
 * `previewToolOutputs` would make, read from its `preview` column or from the
 * start of its text, so a page never loads or decompresses the whole
 * screenshot. A shorter one comes back whole, as it would from the row. With
 * `compactToolParts`, the documents `previewToolPart` would leave out come back
 * as its stubs, their pictures unread.
 */
export function hydrate(db: Database, message: Message, options: HydrateOptions | boolean = false): Message {
  const opts = typeof options === 'boolean' ? { toolPreviews: options } : options;
  const { toolPreviews, compactFiles, compactImages, compactToolParts } = opts;
  if (message.parts.some(part => strays(part).length > 0)) message = { ...message, parts: message.parts.map(gatherStrays) };
  const { id, role } = message;
  const compactData = !!(compactFiles || compactImages);
  const hasBlobs = message.parts.some(part => part !== null && typeof part === 'object' && MARK in part);
  if (!hasBlobs && !compactData) return message;
  // `chars` is null on tool outputs from before schema 37, all past the inline size.
  const cut = toolPreviews ? `field = 'output' AND (chars IS NULL OR chars > ${TOOL_OUTPUT_INLINE_CHARS})` : '0';
  const defer = compactData ? "field = 'data' AND preview IS NOT NULL" : '0';
  // Read one by one below, once the part's status and size say the page shows them.
  const pictures = compactToolParts ? `field GLOB '${PICTURE}*'` : '0';
  const rows = hasBlobs ? db.query(`SELECT part_index AS partIndex, field, digest, chars,
      CASE WHEN ${defer} THEN preview END AS meta, (${cut}) AS cut,
      CASE WHEN ${defer} OR ${pictures} THEN NULL WHEN ${cut}
        THEN (CASE codec WHEN ${CODEC_ZSTD} THEN preview ELSE substr(data, 1, ${TOOL_OUTPUT_PREVIEW_CHARS}) END) ELSE data END AS data,
      CASE WHEN ${cut} THEN ${CODEC_TEXT} ELSE codec END AS codec
    FROM part_blobs WHERE message_id = ?`).all(id) as BlobRow[] : [];
  const values = new Map(rows.map(row => [`${row.partIndex}:${row.field}`, row]));
  const text = (row: BlobRow | undefined) => row === undefined || row.data === null ? '' : decodeValue(row.data, row.codec);
  let changed = hasBlobs;
  const parts = message.parts.map((part, index) => {
    const moved = (part as Stored | null)?.[MARK];
    if (!moved) {
      if (!compactData || !isAttachment(part)) return part;
      const projected = compactAttachment(part, id, role, index, opts);
      changed ||= projected !== part;
      return projected;
    }
    const restored: Record<string, unknown> = { ...part };
    delete restored[MARK];
    for (const field of moved) if (!compactToolParts || !field.startsWith(PICTURE)) putBack(restored, field, text(values.get(`${index}:${field}`)));
    const deferred = compactToolParts ? restorePictures(db, id, index, restored, moved, field => values.get(`${index}:${field}`)) : null;
    const current = restored as MessagePart;
    if (compactData && isAttachment(current)) {
      const row = values.get(`${index}:data`);
      if (row?.meta != null) {
        const { digest, chars } = row;
        const projected = compactAttachment(current, id, role, index, opts, {
          metadata: JSON.parse(row.meta), digest,
          source: { chars, read: () => readMatchingData(db, id, index, digest) },
        });
        if (projected !== current) return projected;
        current.data = readValue(db, id, index, 'data');
      } else return compactAttachment(current, id, role, index, opts);
    }
    const output = values.get(`${index}:output`);
    if (toolPreviews && part.type === 'tool' && moved.includes('output') && part.status !== 'running' && output?.cut !== 0) {
      restored.output = (restored.output as string).slice(0, TOOL_OUTPUT_PREVIEW_CHARS);
      restored.outputDeferred = true;
      previewDigests.set(restored, `${output?.digest ?? ''}${deferred ?? ''}`);
      return restored as MessagePart;
    }
    if (deferred !== null) previewDigests.set(restored, deferred);
    if (toolPreviews && part.type === 'tool' && moved.includes('output') && output?.cut !== 0) {
      // A running tool's page keeps its whole output, as previewToolOutputs does.
      restored.output = readValue(db, message.id, index, 'output');
    }
    return restored as MessagePart;
  });
  return changed ? { ...message, parts } : message;
}

/**
 * The pictures of a part a compact page reads: as stubs when `previewToolPart`
 * would leave the documents out, else read back. Returns the digests of the
 * pictures left out, for the resume proof, or null.
 */
function restorePictures(db: Database, id: string, index: number, part: Record<string, unknown>, moved: string[], row: (field: string) => BlobRow | undefined): string | null {
  const fields = moved.filter(field => field.startsWith(PICTURE));
  if (fields.length === 0) return null;
  const documents = documentsOf(part);
  const chars = fields.reduce((total, field) => total + (row(field)?.chars ?? 0), documentChars(documents));
  if (part.status === 'running' || chars <= TOOL_DOCUMENTS_INLINE_CHARS) {
    for (const field of fields) putBack(part, field, readValue(db, id, index, field));
    return null;
  }
  part.documents = documents.map(documentStub);
  part.documentsDeferred = true;
  // The diffs and small pictures the stubs cut are in the row: hashed as they are there.
  return `${fields.map(field => `:${row(field)?.digest ?? ''}`).join('')}:${Bun.hash(JSON.stringify(documents)).toString(36)}`;
}

function readMatchingData(db: Database, id: string, index: number, digest: string): string | null {
  const row = db.query("SELECT data, codec FROM part_blobs WHERE message_id = ? AND part_index = ? AND field = 'data' AND digest = ?")
    .get(id, index, digest) as { data: string | Uint8Array; codec: number } | null;
  return row === null ? null : decodeValue(row.data, row.codec);
}

function readValue(db: Database, messageId: string, index: number, field: string): string {
  const row = db.query('SELECT data, codec FROM part_blobs WHERE message_id = ? AND part_index = ? AND field = ?')
    .get(messageId, index, field) as { data: string | Uint8Array; codec: number } | null;
  return row === null ? '' : decodeValue(row.data, row.codec);
}

/** One stored part with its moved values back, for a reader that took it from `json_each`. */
export function hydratePart(db: Database, messageId: string, index: number, stored: MessagePart): MessagePart {
  const part = gatherStrays(stored);
  const moved = (part as Stored)[MARK];
  if (!moved) return part;
  const restored: Record<string, unknown> = { ...part };
  delete restored[MARK];
  for (const field of moved) putBack(restored, field, readValue(db, messageId, index, field));
  return restored as MessagePart;
}

/** The moved values of `sourceId`, written again for its copy, still encoded. */
export function copyBlobs(db: Database, sourceId: string, copy: Pick<Message, 'id' | 'threadId'>): void {
  db.query(`INSERT INTO part_blobs (message_id, part_index, field, thread_id, data, digest, codec, preview, chars)
    SELECT ?, part_index, field, ?, data, digest, codec, preview, chars FROM part_blobs WHERE message_id = ?`).run(copy.id, copy.threadId, sourceId);
}

type MessageRow = { rowid: number; id: string; threadId: string; parts: string };

/** What one bounded pass did: the last rowid it looked at, null once nothing is left. */
export type PassResult = number | null;

/** What a compaction pass works with besides the journal's connection. */
export interface PassOptions {
  /** Reads a row's pages before the event loop comes to them. */
  ahead?: ReadAhead;
  /** Runs what holds the event loop and tells the stall report what it took. */
  timed?: <T>(label: string, run: () => T) => T;
}

/** Rows `moveInlineValues` looks at per call for the next heavy one, each on a page of its own at worst. */
const SCAN_ROWS = 500;
const SCAN = 'SELECT rowid AS rowid, id, octet_length(parts) AS bytes FROM messages WHERE rowid > ? ORDER BY rowid LIMIT ' + SCAN_ROWS;

/**
 * Moves the large values of one message written before `part_blobs` held
 * them, the first one after `afterRowid` whose row is at least
 * `BLOB_MIN_CHARS` bytes. Returns its rowid, or the last one looked at when
 * `SCAN_ROWS` rows hold none, or null once none is left. A message still
 * streaming is passed over: its row was written in the new shape when it opened
 * (`StreamBuffer.track`), and will be again when it ends.
 *
 * The row is read twice on this thread, to take its values out and, when it is
 * rewritten, to compare it and to free its pages: 5,200 pages for a 10 MB row.
 * `ahead` finds it and reads them all first.
 */
export async function moveInlineValues(db: Database, afterRowid: number, isOpen: (messageId: string) => boolean, { ahead, timed = run }: PassOptions = {}): Promise<PassResult> {
  type Scanned = { rowid: number; id: string; bytes: number };
  const scanned = await ahead?.rows<Scanned>(SCAN, afterRowid) ?? timed(MOVE, () => db.query(SCAN).all(afterRowid) as Scanned[]);
  const next = scanned.find(row => row.bytes >= BLOB_MIN_CHARS);
  if (next === undefined) return scanned.length < SCAN_ROWS ? null : scanned.at(-1)!.rowid;
  if (isOpen(next.id)) return next.rowid;
  await ahead?.rows('SELECT unicode(parts), created_at FROM messages WHERE rowid = ?', next.rowid);
  // Opened again, or the journal closed, while it was read.
  if (isOpen(next.id)) return next.rowid;
  const row = timed(MOVE, () => db.query('SELECT rowid AS rowid, id, thread_id AS threadId, parts FROM messages WHERE rowid = ? AND id = ?').get(next.rowid, next.id) as MessageRow | null);
  if (row === null) return next.rowid;
  const [done] = await moveRows(db, [row], isOpen, timed);
  // Written or opened while its values were compressed: the next tick reads it again.
  return done ? row.rowid : afterRowid;
}

const MOVE = 'journal compaction (message values)', RECODE = 'journal compaction (stored values)';
const run = <T>(_label: string, work: () => T): T => work();

/** The inline values of a stored part that the current rules move out: pictures beside an output that moved earlier too. */
function inlineValues(part: Stored | null): string[] {
  return [...movedValues(gatherStrays(part)).values()];
}

const STALE = new Error('the row changed while its values were compressed');

/**
 * Moves the inline values of `rows` out, compressing them on the thread pool
 * first. A row is written only if it still holds the message read, under the
 * same id, thread and `parts` text, and that message is not open: a write made
 * during the compression wins, and a row a deleted message left free for a
 * copy (SQLite reuses the largest rowid) is never written under the old id.
 * Returns, per row, whether it is done: moved, or nothing to move.
 */
async function moveRows(db: Database, rows: MessageRow[], isOpen: (messageId: string) => boolean, timed: NonNullable<PassOptions['timed']>): Promise<boolean[]> {
  const parsed = rows.map(row => timed(MOVE, () => JSON.parse(row.parts) as (Stored | null)[]));
  const values = parsed.map(parts => parts.flatMap(inlineValues));
  if (values.every(list => list.length === 0)) return rows.map(() => true);
  const packed = await packValues(values.flat());
  let guarded: ReturnType<Database['query']> | undefined;
  return rows.map((row, at) => timed(MOVE, () => {
    if (values[at]!.length === 0) return true;
    // Also true once the journal closed during the compression, before anything is prepared on it.
    if (isOpen(row.id)) return false;
    guarded ??= db.query('UPDATE messages SET parts = ? WHERE rowid = ? AND id = ? AND thread_id = ? AND parts = ?');
    try {
      db.transaction(() => {
        const texts = parsed[at]!.map((part, index) => part === null || (part[MARK] && inlineValues(part).length === 0) ? JSON.stringify(part)
          : storePart(db, { id: row.id, threadId: row.threadId }, index, hydratePart(db, row.id, index, part), packed));
        if (guarded!.run(`[${texts.join(',')}]`, row.rowid, row.id, row.threadId, row.parts).changes !== 1) throw STALE;
      })();
      return true;
    } catch (error) {
      if (error !== STALE) throw error;
      return false;
    }
  }));
}

/**
 * Moves the inline tool outputs of `TOOL_OUTPUT_BLOB_MIN_CHARS` up to
 * `BLOB_MIN_CHARS` out of rows written before schema 37, from the first row
 * after `afterRowid`, reading about `budget` bytes of rows. A message still
 * streaming is passed over, as `moveInlineValues` does.
 */
export async function moveInlineOutputs(db: Database, afterRowid: number, budget: number, isOpen: (messageId: string) => boolean, { timed = run }: PassOptions = {}): Promise<PassResult> {
  const next = db.query(`SELECT rowid AS rowid, id, thread_id AS threadId, parts FROM messages
    WHERE rowid > ? AND octet_length(parts) >= ${TOOL_OUTPUT_BLOB_MIN_CHARS} ORDER BY rowid LIMIT 1`);
  const rows: MessageRow[] = [];
  let cursor = afterRowid, read = 0;
  timed(MOVE, () => {
    while (read < budget) {
      const row = next.get(cursor) as MessageRow | null;
      if (row === null) break;
      // A cheap test first: most rows have no tool output in that range.
      if (row.parts.includes('"output":"') && !isOpen(row.id)) rows.push(row);
      read += row.parts.length;
      cursor = row.rowid;
    }
  });
  if (read === 0) return null;
  const done = await moveRows(db, rows, isOpen, timed);
  // The cursor stops before the first row that could not be written.
  const stuck = done.indexOf(false);
  return stuck === -1 ? cursor : rows[stuck]!.rowid - 1;
}

/**
 * Compresses `part_blobs` rows stored as text, from the first one after
 * `afterRowid`, about `budget` bytes of input, on the thread pool. A row that
 * changed meanwhile (another digest, or already compressed) is left alone.
 * Returns the last rowid looked at, or null once none is left.
 */
export async function recodePartBlobs(db: Database, afterRowid: number, budget: number, isClosed: () => boolean = () => false, { timed = run }: PassOptions = {}): Promise<PassResult> {
  const next = db.query(`SELECT rowid AS rowid, field, data, digest FROM part_blobs WHERE rowid > ? AND codec = ${CODEC_TEXT} ORDER BY rowid LIMIT 1`);
  const rows: { rowid: number; field: string; data: string; digest: string }[] = [];
  let cursor = afterRowid, read = 0;
  timed(RECODE, () => {
    while (read < budget) {
      const row = next.get(cursor) as { rowid: number; field: string; data: string; digest: string } | null;
      if (row === null) break;
      rows.push(row);
      read += row.data.length;
      cursor = row.rowid;
    }
  });
  if (rows.length === 0) return null;
  const packed = await packValues(rows.map(row => row.data));
  if (isClosed()) return afterRowid;
  const update = db.query(`UPDATE part_blobs SET data = ?, codec = ${CODEC_ZSTD}, preview = COALESCE(CAST(? AS TEXT), preview), chars = ? WHERE rowid = ? AND codec = ${CODEC_TEXT} AND digest = ?`);
  const measure = db.query(`UPDATE part_blobs SET chars = ? WHERE rowid = ? AND codec = ${CODEC_TEXT} AND digest = ? AND chars IS NULL`);
  timed(RECODE, db.transaction(() => {
    for (const row of rows) {
      const zstd = packed.get(row.data);
      if (zstd) update.run(zstd, row.field === 'output' ? Buffer.from(row.data.slice(0, TOOL_OUTPUT_PREVIEW_CHARS), 'utf8') : null, row.data.length, row.rowid, row.digest);
      else measure.run(row.data.length, row.rowid, row.digest);
    }
  }));
  return cursor;
}
