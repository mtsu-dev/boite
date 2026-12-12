import { ATTACHMENT_MAX_BYTES, ATTACHMENTS_PER_TURN, ATTACHMENTS_TOTAL_MAX_BYTES, IMAGE_MIME_TYPES } from './attachment-limits.ts';
import type { MediaInput, ModelInfo, ProviderDescriptor } from './index.ts';

export const UPLOAD_CHUNK_BYTES = 1024 * 1024;

/** The opaque body survives draft sync, retries, history and rewinds exactly like inline data.
 * The colon is outside the base64 alphabet. Never accept a path from the sender. */
export function uploadedFile(data: string): { id: string; bytes: number } | null {
  if (typeof data !== 'string' || !data.startsWith('upload:')) return null;
  const match = /^upload:([a-f0-9]{8}-[a-f0-9]{4}-4[a-f0-9]{3}-[89ab][a-f0-9]{3}-[a-f0-9]{12}):([1-9]\d{0,15})$/.exec(data);
  return match && Number.isSafeInteger(Number(match[2])) ? { id: match[1]!, bytes: Number(match[2]) } : null;
}

export function uploadChunkBytes(data: string): number {
  if (typeof data !== 'string' || data.length > 4 * Math.ceil(UPLOAD_CHUNK_BYTES / 3) || data.length % 4 || !BASE64.test(data)) return 0;
  const bytes = decodedBytes(data);
  return bytes <= UPLOAD_CHUNK_BYTES ? bytes : 0;
}

const BASE64 = /^[A-Za-z0-9+/]+={0,2}$/;
type Refusal = { message: string; data?: Record<string, unknown> };
function refused(message: string, data?: Record<string, unknown>): Refusal { return { message, ...(data ? { data } : {}) }; }
/** Bytes carried inline. A machine-local reference never consumes the inline budget. */
export function decodedBytes(data: string): number {
  if (uploadedFile(data)) return 0;
  const padding = data.endsWith('==') ? 2 : data.endsWith('=') ? 1 : 0;
  return Math.floor(data.length * 3 / 4) - padding;
}

/** The media input a file of this MIME type is, or null for any other file. */
export function mediaInputOf(mimeType: string): MediaInput | null {
  const type = mimeType.trim().toLowerCase();
  return type.startsWith('audio/') ? 'audio' : type.startsWith('video/') ? 'video' : null;
}

type AttachmentProvider = Pick<ProviderDescriptor, 'id' | 'name' | 'capabilities'>;

/** The agent or model whose image input is unavailable. */
export function imageAttachmentBlocker(provider: AttachmentProvider, model?: ModelInfo | null): { name: string; modelId?: string } | null {
  if (!provider.capabilities.images) return { name: provider.name };
  if (model?.images === false) return { name: model.name, modelId: model.id };
  return null;
}

/** Pure validation shared by the core and its in-memory client. */
export function attachmentError(attachments: unknown, provider: AttachmentProvider, model?: ModelInfo | null): Refusal | null {
  if (!Array.isArray(attachments)) return refused('attachments must be an array');
  for (const [index, attachment] of attachments.entries()) {
    if (!attachment || typeof attachment !== 'object') return refused(`attachment ${index + 1}: expected an object`);
  }
  if (attachments.length === 0) return null;
  const blocker = imageAttachmentBlocker(provider, model);
  if (blocker && attachments.some(a => a.kind === 'image')) {
    return refused(`${blocker.name} takes no images: send the prompt without them`, {
      providerId: provider.id, ...(blocker.modelId === undefined ? {} : { model: blocker.modelId }),
    });
  }
  return shapeError(attachments);
}

/**
 * The files of a question's answer. They reach the agent as paths on the
 * core's machine, whatever its protocol, so no provider capability gates an
 * image here; the caps are a turn's.
 */
export function answerAttachmentError(attachments: unknown): Refusal | null {
  if (!Array.isArray(attachments)) return refused('attachments must be an array');
  for (const [index, attachment] of attachments.entries()) {
    if (!attachment || typeof attachment !== 'object') return refused(`attachment ${index + 1}: expected an object`);
  }
  return shapeError(attachments);
}

function shapeError(attachments: Record<string, unknown>[]): Refusal | null {
  if (attachments.length > ATTACHMENTS_PER_TURN) {
    return refused(`a turn carries at most ${ATTACHMENTS_PER_TURN} attachments, this one has ${attachments.length}`, {
      count: attachments.length,
      max: ATTACHMENTS_PER_TURN,
    });
  }
  let total = 0;
  for (const [index, attachment] of attachments.entries()) {
    if (attachment.name !== null && (typeof attachment.name !== 'string' || attachment.name.length > 255)) return refused(`attachment ${index + 1}: name must be null or a string of at most 255 characters`);
    const label = (attachment.name as string | null) ?? `attachment ${index + 1}`;
    if (attachment.kind !== 'image' && attachment.kind !== 'file') {
      return refused(`${label}: expected an image or file attachment`, { index });
    }
    if (typeof attachment.mimeType !== 'string' || !/^[\w.+-]+\/[\w.+-]+$/.test(attachment.mimeType) || attachment.mimeType.length > 128) return refused(`${label}: mimeType must be a media type such as application/pdf`, { index });
    if (attachment.kind === 'image' && !(IMAGE_MIME_TYPES as readonly string[]).includes(attachment.mimeType)) {
      return refused(`${label}: ${attachment.mimeType} is not an image format an agent reads (${IMAGE_MIME_TYPES.join(', ')})`, {
        index,
        mimeType: attachment.mimeType,
      });
    }
    if (attachment.kind === 'file' && typeof attachment.data === 'string' && uploadedFile(attachment.data)) continue;
    if (typeof attachment.data !== 'string' || (attachment.kind === 'image' && attachment.data.length === 0) || attachment.data.length % 4 !== 0 || (attachment.data !== '' && !BASE64.test(attachment.data))) {
      return refused(`${label}: the attachment data is not base64 (no data: prefix, no line breaks)`, { index });
    }
    const bytes = decodedBytes(attachment.data);
    if (bytes > ATTACHMENT_MAX_BYTES) {
      return refused(`${label}: ${(bytes / 1048576).toFixed(1)} MB is over the ${ATTACHMENT_MAX_BYTES / 1048576} MB a file may weigh`, {
        index,
        bytes,
        max: ATTACHMENT_MAX_BYTES,
      });
    }
    total += bytes;
  }
  if (total > ATTACHMENTS_TOTAL_MAX_BYTES) {
    return refused(`the attachments weigh ${(total / 1048576).toFixed(1)} MB together, over the ${ATTACHMENTS_TOTAL_MAX_BYTES / 1048576} MB one turn may carry`, {
      bytes: total,
      max: ATTACHMENTS_TOTAL_MAX_BYTES,
    });
  }
  return null;
}
