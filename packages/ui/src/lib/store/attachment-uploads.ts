import { uploadedFile, type Attachment } from '@boite/contracts';
import { SvelteMap } from 'svelte/reactivity';
import { decodedBytes } from '../attachments';
import type { Client } from '../client';
import type { StoreContext } from './context';
import { unresolvedAssetId } from '../draft-attachments';

type Upload = { client: Client; generation: number; attachment: Attachment; id: string | null; over: Promise<string | null>; stop: AbortController; going: boolean; selected: boolean; pins: number; released: boolean };
const same = (a: Attachment, b: Attachment) => a.kind === b.kind && a.mimeType === b.mimeType && a.name === b.name && a.data === b.data;

/** Upload leases stay separate from durable drafts, which always retain the original bytes. */
export class AttachmentUploads {
  #entries: Upload[] = [];
  /** The part of each file its machine has, by its content, once it said so. */
  readonly #going = new SvelteMap<string, number>();
  constructor(private readonly ctx: StoreContext) {}

  select(files: Attachment[], supported: boolean): void {
    for (const held of this.#entries) held.selected = false;
    const client = this.ctx.client;
    if (client && supported) for (const attachment of files) {
      if (unresolvedAssetId(attachment) || uploadedFile(attachment.data)) continue;
      const held = this.#held(attachment) ?? this.#begin(client, attachment);
      held.selected = true;
    }
    // One on its way for a box that was only left goes on: it is there when that box is open again.
    for (const entry of this.#entries) if (!entry.selected && !entry.pins && !(entry.going && this.#isKept(entry.attachment))) this.#release(entry);
    this.#entries = this.#entries.filter(entry => !entry.released);
  }

  #held(file: Attachment): Upload | undefined {
    return this.#entries.find(entry => !entry.released && this.ctx.currentClient(entry.client, entry.generation) && same(entry.attachment, file));
  }

  #begin(client: Client, attachment: Attachment): Upload {
    const generation = this.ctx.clientGeneration;
    // The draft saved it on this core already, perhaps before the app was closed.
    const saved = this.ctx.store.core?.features?.sharedUploads ? this.ctx.sync.savedFile(attachment) : undefined;
    const made: Upload = { client, generation, attachment: { ...attachment }, id: saved ?? null, over: Promise.resolve(saved ?? null), stop: new AbortController(), going: !saved, selected: true, pins: 0, released: false };
    this.#entries.push(made);
    const onSent = (sent: number, total: number): void => { this.#going.set(attachment.data, sent / total); };
    if (!saved) made.over = client.call('attachments.upload', { attachment: made.attachment }, { onSent, signal: made.stop.signal }).then(({ id }) => {
      made.id = id;
      if (made.released || !this.ctx.currentClient(client, generation)) this.#release(made);
      return id;
      // The selected entry stays without an id so that typing does not retry; Send keeps the bytes.
    }, () => null).finally(() => { made.going = false; this.#going.delete(attachment.data); });
    return made;
  }

  /** How many bytes of a file are there while it goes up to a machine across a network, which takes it in pieces. */
  going(data: string): { sent: number; total: number } | null {
    const part = this.#going.size ? this.#going.get(data) : undefined;
    if (part === undefined) return null;
    const total = decodedBytes(data);
    return { sent: Math.round(part * total), total };
  }

  /** Until those under way are there: the same bytes sent again would only come behind them. */
  async arrived(files: Attachment[]): Promise<void> {
    await Promise.all(files.map(file => this.#held(file)?.over));
  }

  /**
   * The id under which a draft names a file: of the upload that is or goes up for a prompt, else of one of its own.
   * Null for one that was taken out of its box on the way.
   */
  async draftAsset(client: Client, file: Attachment, incognito: boolean): Promise<string | null> {
    const held = !incognito && this.ctx.store.core?.features?.sharedUploads ? this.#held(file) : undefined;
    const id = await held?.over;
    if (id || !this.#isKept(file)) return id ?? null;
    const { kind, mimeType, data, name } = file;
    return (await client.call('composer.asset.put', { attachment: { kind, mimeType, data, name } as Attachment, ...(incognito ? { incognito: true } : {}) })).assetId;
  }

  /** Whether a box, a waiting message or a draft on this device still holds a file. */
  #isKept(file: Attachment): boolean {
    const boxes = [...Object.values(this.ctx.composer.composerStates), ...Object.values(this.ctx.drafts.saved).map(({ input }) => input)];
    return boxes.some(({ attachments, queued }) => [...attachments, ...queued.flatMap(entry => entry.attachments)].some(one => same(one, file)));
  }

  pin(files: Attachment[]): () => void {
    const entries = this.#entries.filter(entry => !entry.released && files.some(file => same(file, entry.attachment)));
    for (const entry of entries) entry.pins++;
    return () => { for (const entry of entries) { entry.pins--; if (!entry.selected && !entry.pins) this.#release(entry); } };
  }

  payload(files: Attachment[]): { attachments: Attachment[]; attachmentIds?: (string | null)[] } {
    if (this.ctx.store.connection !== 'ready' || !this.ctx.store.core?.features?.attachmentUploads) return { attachments: files };
    const ids = files.map(file => this.#held(file)?.id ?? null);
    return ids.some(Boolean) ? { attachments: files.map((file, i) => ids[i] ? { ...file, data: '' } : file), attachmentIds: ids } : { attachments: files };
  }

  forget(files: Attachment[]): void {
    for (const entry of this.#entries) if (files.some(file => same(file, entry.attachment))) this.#release(entry);
    this.#entries = this.#entries.filter(entry => !entry.released);
  }
  #release(entry: Upload): void {
    entry.released = true;
    if (entry.id) { const id = entry.id; entry.id = null; void entry.client.call('attachments.release', { ids: [id] }).catch(() => undefined); }
    // One taken out of its box goes no further: the next one has the road.
    else entry.stop.abort();
  }
  reset(): void { for (const entry of this.#entries) this.#release(entry); this.#entries = []; }
}
