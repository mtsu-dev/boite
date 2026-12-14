import { createHash, randomUUID } from 'node:crypto';
import { lstatSync, renameSync } from 'node:fs';
import { appendFile, lstat, mkdir, readdir, rm, statfs } from 'node:fs/promises';
import type { Database } from 'bun:sqlite';
import { join } from 'node:path';
import { answerAttachmentError, ATTACHMENTS_PER_TURN, uploadChunkBytes, uploadedFile, type RpcParams, type RpcResult } from '@boite/contracts';
import type { AttachmentUploadInstances } from './attachment-upload-instances.ts';
import { refused } from './errors.ts';

type Metadata = RpcParams<'attachments.begin'>;
type Incoming = Metadata & {
  id: string; owner: string; offset: number; expires: number; temp: string; writing?: Promise<void>;
};

// Bind the original metadata to the capability. No user-supplied path, even on a replay.
function location(root: string, id: string, file: Metadata) {
  const digest = createHash('sha256').update(JSON.stringify([file.name, file.mimeType, file.bytes])).digest('hex');
  const directory = join(root, 'attachments', 'large', id, digest);
  const name = file.name.replace(/[^\p{L}\p{N}._ -]/gu, '_').slice(-72).replace(/[. ]+$/, '') || 'attachment';
  return { directory, path: join(directory, 'file-' + name) };
}

export function uploadedCopy(root: string, file: { name: string | null; mimeType: string; data: string }, required = true) {
  const ref = uploadedFile(file.data);
  if (!ref) return null;
  const { path } = location(root, ref.id, { name: file.name ?? '', mimeType: file.mimeType, bytes: ref.bytes });
  const stat = lstatSync(path, { throwIfNoEntry: false });
  if (!stat?.isFile() || stat.size !== ref.bytes) {
    if (!required) return { path: null, bytes: ref.bytes };
    throw refused(`${file.name}: missing or changed upload on this machine. Attach the file again.`);
  }
  return { path, bytes: ref.bytes };
}

/** One bounded write in flight per file. Only a complete, atomically published file survives disconnect. */
export class LargeUploads {
  readonly #files = new Map<string, Incoming>();
  readonly #published = new Map<string, { owner: string; expires: number }>();
  #closed = false;
  constructor(private readonly root: string, private readonly instance: AttachmentUploadInstances, private readonly ttl: number, private readonly db?: Database) {}

  async begin(owner: string, params: Metadata) {
    const { name, mimeType, bytes } = params;
    const error = answerAttachmentError([{ name, mimeType, kind: 'file', data: '' }]);
    if (error || !name) throw refused(error?.message ?? 'name: expected a file name');
    if (!Number.isSafeInteger(bytes) || bytes <= 0) throw refused('bytes: expected a positive safe integer');
    if (this.#closed || this.#files.size >= ATTACHMENTS_PER_TURN) throw refused('Cannot start another upload now.');
    const id = randomUUID();
    const entry: Incoming = { id, owner, name, mimeType, bytes, offset: 0, temp: join(this.instance.directory, id + '.part'), expires: Date.now() + this.ttl };
    this.#files.set(id, entry);
    try {
      await this.instance.own();
      const { bavail, bsize } = await statfs(this.instance.directory);
      const reserved = [...this.#files.values()].reduce((sum, item) => sum + item.bytes - item.offset, 0);
      if (reserved > bavail * bsize - 64 * 1024 * 1024) throw refused(`${name}: not enough free space for ${bytes} bytes on this machine`);
      this.#require(owner, id);
      return { id };
    } catch (error) {
      this.#files.delete(id);
      throw error;
    }
  }

  #require(owner: string, id: string) {
    const item = this.#files.get(id);
    if (!item || item.owner !== owner || item.expires <= Date.now()) throw refused('id: expected an active upload on this connection');
    return item;
  }

  async append(owner: string, { id, offset, data }: RpcParams<'attachments.append'>): Promise<RpcResult<'attachments.append'>> {
    const item = this.#require(owner, id);
    if (offset !== item.offset || item.writing) throw refused(`offset: expected ${item.offset} and no pending write`);
    const bytes = uploadChunkBytes(data);
    if (!bytes || bytes > item.bytes - offset) throw refused('data: expected a nonempty base64 chunk within the remaining size and 1 MiB');
    item.expires = Date.now() + this.ttl;
    const complete = offset + bytes === item.bytes;
    const { name, mimeType } = item;
    try {
      item.writing = (async () => {
        await appendFile(item.temp, Buffer.from(data, 'base64'), { flag: offset ? 'a' : 'wx', mode: 0o600 });
        if (complete) {
          const { directory, path } = location(this.root, id, item);
          await mkdir(directory, { recursive: true, mode: 0o700 });
          this.#require(owner, id);
          // Publish in the same tick as the final ownership check. Cancel cannot interleave.
          renameSync(item.temp, path);
        }
      })();
      await item.writing;
      this.#require(owner, id);
      item.offset += bytes;
      if (!complete) return { offset: item.offset };
      this.#files.delete(id);
      this.#published.set(id, { owner, expires: Date.now() + this.ttl });
      return { offset: item.offset, file: { kind: 'file', name, mimeType, data: `upload:${id}:${item.bytes}` } };
    } catch (error) {
      await this.#remove(item);
      throw error;
    } finally { item.writing = undefined; }
  }

  async #remove(item: Incoming) {
    this.#files.delete(item.id);
    await item.writing?.catch(() => undefined);
    await rm(item.temp, { force: true });
  }
  async cancel(owner: string, id: string) {
    if (this.#published.get(id)?.owner !== owner) return this.#remove(this.#require(owner, id));
    this.#published.delete(id);
    await this.#discard([id]);
  }

  async #discard(ids: string[]) {
    if (!ids.length || this.#closed || !this.db) return;
    // No await between checking the durable owners and moving orphans out of reach.
    const retained = retainedUploads(this.db);
    const removed: Promise<void>[] = [];
    for (const id of ids) {
      if (retained.has(id) || this.#files.has(id)) continue;
      const path = join(this.root, 'attachments', 'large', id);
      const trash = join(this.instance.directory, id + '.discard');
      try { renameSync(path, trash); }
      catch (error) {
        if ((error as NodeJS.ErrnoException).code === 'ENOENT') continue;
        throw error;
      }
      removed.push(rm(trash, { recursive: true, force: true }));
    }
    await Promise.all(removed);
  }

  async #sweep() {
    const directory = join(this.root, 'attachments', 'large');
    const stale: string[] = [];
    try {
      if (!(await lstat(directory)).isDirectory()) return;
      for (const item of await readdir(directory, { withFileTypes: true })) {
        if (!item.isDirectory() || !uploadedFile('upload:' + item.name + ':1')) continue;
        const stat = await lstat(join(directory, item.name)).catch(error => {
          if (error.code !== 'ENOENT') throw error;
          return null;
        });
        if (stat?.isDirectory() && stat.mtimeMs + this.ttl <= Date.now()) stale.push(item.name);
      }
    } catch (error) {
      if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error;
    }
    if (stale.length && !this.#closed) { await this.instance.own(); await this.#discard(stale); }
  }
  async cleanup(owner?: string) {
    for (const [id, file] of this.#published) {
      if (this.#closed || file.owner === owner || file.expires <= Date.now()) this.#published.delete(id);
    }
    if (owner === undefined && !this.#closed) await this.#sweep();
    await Promise.all([...this.#files.values()].filter(item => this.#closed || (owner === undefined ? item.expires <= Date.now() : item.owner === owner)).map(item => this.#remove(item)));
  }
  close() { this.#closed = true; return this.cleanup(); }
}

// A composer asset on its own may be an abandoned put. Only live drafts and queues keep it.
function retainedUploads(db: Database): Set<string> {
  const ids = new Set<string>();
  const references = db.query<{ data: string }, []>(`
    SELECT json_extract(p.value, '$.data') AS data
    FROM message_uploads u CROSS JOIN messages m ON m.id = u.message_id, json_each(m.parts) p
    WHERE instr(m.parts, '"upload:') > 0 AND json_extract(p.value, '$.type') = 'file'
    UNION ALL SELECT json_extract(attachment, '$.data') FROM composer_assets WHERE bytes = 0 AND id IN (
      SELECT json_extract(a.value, '$.assetId') FROM composer_records r, json_each(r.value, '$.input.attachments') a
      UNION ALL SELECT json_extract(a.value, '$.assetId') FROM composer_records r, json_each(r.value, '$.input.queued') q, json_each(q.value, '$.attachments') a
    )`);
  for (const { data } of references.iterate()) {
    const ref = uploadedFile(data);
    if (ref) ids.add(ref.id);
  }
  for (const { id } of db.query<{ id: string }, []>(`
    SELECT json_extract(a.value, '$.uploadId') AS id FROM events e INDEXED BY events_questions_answered,
      json_each(e.payload, '$.answer.attachments') a WHERE e.type = 'question.answered'`).iterate()) ids.add(id);
  return ids;
}
