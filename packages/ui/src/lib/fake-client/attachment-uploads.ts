import { uploadChunkBytes, uploadedFile, answerAttachmentError, ATTACHMENTS_PER_TURN, ATTACHMENTS_TOTAL_MAX_BYTES, RpcErrorCode, type Attachment, type RpcParams } from '@boite/contracts';
import { RpcFailure } from '../client';
import { decodedBytes } from '../attachments';
import type { FakeContext, FakeMethods } from './context';
import { contactHistory, contactToolsHeld } from './contact-hold';
import { sharedState } from './shared-state';

type Upload = { attachment: Attachment; bytes: number; expires: number };
const refuse = (message: string, data?: Record<string, unknown>) => new RpcFailure({ code: RpcErrorCode.Refused, message, data });
const expired = () => refuse('the attachment upload expired: send its bytes again', { reason: 'attachment-upload-expired' });

/** The fake enforces the same connection lease budget and attachment validation as the core. */
export class FakeAttachmentUploads {
  #large = new Map<string, RpcParams<'attachments.begin'> & { offset: number; expires: number }>();
  #complete = new Map<string, Attachment>();
  #entries = new Map<string, Upload>();
  constructor(private readonly ctx: FakeContext) {}
  clear(): void { this.#large.clear(); this.#entries.clear(); }
  #expire(): void { for (const [id, entry] of this.#entries) if (entry.expires <= Date.now()) this.#entries.delete(id); }
  #require(id: string): Pick<Upload, 'attachment'> {
    const attachment = this.#entries.get(id)?.attachment ?? this.ctx.composer.assets.get(id);
    if (!attachment) throw expired();
    return { attachment };
  }

  #checkDestination(threadId: string): void {
    const thread = this.ctx.thread(threadId);
    if (thread.incognito || (thread.parentThreadId && this.ctx.threads.get(thread.parentThreadId)?.incognito)) {
      throw refuse('incognito conversations require inline files', { inlineOnly: 'incognito' });
    }
    const { workerScopes } = sharedState(this.ctx);
    if (contactHistory(this.ctx, threadId).some(id => workerScopes.has(id) || contactToolsHeld(this.ctx, id))) {
      throw refuse('shared file policy requires inline files for inspection', { inlineOnly: 'shared' });
    }
  }

  methods(): Pick<FakeMethods, 'attachments.begin' | 'attachments.append' | 'attachments.cancel' | 'attachments.upload' | 'attachments.release'> {
    return {
      'attachments.begin': async ({ name, mimeType, bytes, threadId }) => {
        if (threadId !== undefined) this.#checkDestination(threadId);
        for (const [id, file] of this.#large) if (file.expires <= Date.now()) this.#large.delete(id);
        const error = answerAttachmentError([{ name, mimeType, kind: 'file', data: '' }]);
        if (error || !name) throw refuse(error?.message ?? 'name: expected a file name');
        if (!Number.isSafeInteger(bytes) || bytes <= 0) throw refuse('bytes: expected a positive safe integer');
        if (this.#large.size >= ATTACHMENTS_PER_TURN) throw refuse('Cannot start another upload now.');
        const id = crypto.randomUUID();
        this.#large.set(id, { name, mimeType, bytes, offset: 0, expires: Date.now() + 600000 });
        return { id };
      },
      'attachments.cancel': async ({ id }) => {
        if (!this.#large.delete(id)) {
          const file = this.#complete.get(id);
          if (!file) throw expired();
          const sent = [...this.ctx.threads.values()].some(thread => thread.messages.some(message =>
            message.parts.some(part => part.type === 'file' && part.data === file.data)));
          if (!sent && ![...this.ctx.composer.assets.values()].some(asset => asset.data === file.data)) this.#complete.delete(id);
        }
        return { ok: true };
      },
      'attachments.append': async ({ id, offset, data }) => {
        const item = this.#large.get(id);
        if (!item || item.expires <= Date.now()) throw expired();
        const length = uploadChunkBytes(data);
        if (offset !== item.offset || !length || length > item.bytes - offset) throw refuse('Expected an ordered base64 chunk within the declared size');
        item.offset += length;
        item.expires = Date.now() + 600000;
        if (item.offset < item.bytes) return { offset: item.offset };
        this.#large.delete(id);
        const file = { kind: 'file' as const, name: item.name, mimeType: item.mimeType, data: `upload:${id}:${item.bytes}` };
        this.#complete.set(id, file);
        return { offset: item.offset, file };
      },
      'attachments.upload': async ({ attachment }) => {
        if (uploadedFile(attachment?.data)) throw refuse('attachment.data: expected inline bytes');
        const error = answerAttachmentError([attachment]);
        if (error) throw refuse(error.message, error.data);
        this.#expire();
        const bytes = decodedBytes(attachment.data);
        const total = [...this.#entries.values()].reduce((sum, entry) => sum + entry.bytes, bytes);
        if (this.#entries.size >= ATTACHMENTS_PER_TURN) throw refuse(`a connection holds at most ${ATTACHMENTS_PER_TURN} attachment uploads`, { count: this.#entries.size + 1, max: ATTACHMENTS_PER_TURN });
        if (total > ATTACHMENTS_TOTAL_MAX_BYTES) throw refuse('the connection attachment uploads exceed the byte budget', { bytes: total, max: ATTACHMENTS_TOTAL_MAX_BYTES });
        const id = `upload-${++this.ctx.seq}`;
        this.#entries.set(id, { attachment: structuredClone(attachment), bytes, expires: Date.now() + 10 * 60_000 });
        this.ctx.composer.assets.set(id, structuredClone(attachment));
        return { id };
      },
      'attachments.release': async ({ ids }) => {
        if (!Array.isArray(ids) || ids.some(id => typeof id !== 'string' || !id)) throw refuse('attachment upload IDs must be an array of nonempty strings');
        if (ids.length > ATTACHMENTS_PER_TURN) throw refuse(`release at most ${ATTACHMENTS_PER_TURN} attachment uploads at once`);
        this.#expire();
        for (const id of ids) this.#require(id);
        for (const id of ids) this.#entries.delete(id);
        return { ok: true };
      }
    };
  }

  resolve(params: RpcParams<'turns.start'>): RpcParams<'turns.start'> {
    if (Array.isArray(params.attachments)) for (const attachment of params.attachments) {
      const ref = uploadedFile(attachment?.data);
      if (!ref) continue;
      this.#checkDestination(params.threadId);
      const file = this.#complete.get(ref.id);
      if (!file || file.name !== attachment.name || file.data !== attachment.data || file.mimeType !== attachment.mimeType) throw expired();
    }
    const ids = params.attachmentIds;
    if (ids === undefined) return params;
    const files = params.attachments ?? [];
    if (!Array.isArray(files)) throw refuse('attachments must be an array');
    if (files.length > ATTACHMENTS_PER_TURN) throw refuse(`a turn carries at most ${ATTACHMENTS_PER_TURN} attachments`);
    if (!Array.isArray(ids) || ids.length !== files.length || ids.some(id => id !== null && (typeof id !== 'string' || !id))) throw refuse('attachment upload IDs must align with attachments: expected a string or null for every attachment');
    this.#expire();
    const attachments = files.map((attachment, index) => {
      const id = ids[index]!;
      if (id === null) return attachment;
      const entry = this.#require(id);
      if (!attachment || attachment.kind !== entry.attachment.kind || attachment.name !== entry.attachment.name || attachment.mimeType !== entry.attachment.mimeType || attachment.data !== '') throw refuse(`attachment ${index + 1}: upload metadata must match the original kind, name and mimeType, with empty data`, { index });
      return { ...attachment, data: entry.attachment.data };
    });
    const error = answerAttachmentError(attachments);
    if (error) throw refuse(error.message, error.data);
    return { ...params, attachments, attachmentIds: undefined };
  }
}
