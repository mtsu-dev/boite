import { UPLOAD_CHUNK_BYTES, type FileAttachment } from '@boite/contracts';
import { stripDataPrefix } from './attachments';
import type { DraftAttachment } from './draft-attachments';
import { droppedSlice } from './native-drop';
import type { Client } from './client';
import { shortFileName } from './format';
import { fill, strings } from './strings';

function base64(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(reader.error);
    reader.onload = () => resolve(stripDataPrefix(String(reader.result)));
    reader.readAsDataURL(blob);
  });
}

/** Read the next slice only after the owning machine acknowledges the last one. */
export async function uploadFile(client: Client, file: File, tile: DraftAttachment, selected: () => boolean, threadId?: string): Promise<FileAttachment | null> {
  if (!selected()) return null;
  const meta = { ...(threadId ? { threadId } : {}), name: file.name, mimeType: file.type || 'application/octet-stream', bytes: file.size };
  tile.transfer = { done: 0, total: file.size };
  const { id } = await client.call('attachments.begin', meta);
  let complete = false;
  try {
    let offset = 0;
    while (selected() && offset < file.size) {
      const end = Math.min(file.size, offset + UPLOAD_CHUNK_BYTES);
      const slice = await droppedSlice(file, offset, end);
      if (slice.size !== end - offset) throw new Error(fill(strings.composer.attachReadError, { name: shortFileName(file.name) }));
      const data = await base64(slice);
      if (!selected()) break;
      const result = await client.call('attachments.append', { id, offset, data });
      if (result.offset !== end) throw new Error(fill(strings.composer.attachReadError, { name: shortFileName(file.name) }));
      offset = end;
      tile.transfer.done = offset;
      if (result.file && offset === file.size) {
        complete = selected();
        return complete ? result.file : null;
      }
    }
    if (selected()) throw new Error(fill(strings.composer.attachReadError, { name: shortFileName(file.name) }));
    return null;
  } finally {
    if (!complete) await client.call('attachments.cancel', { id }).catch(() => undefined);
  }
}
