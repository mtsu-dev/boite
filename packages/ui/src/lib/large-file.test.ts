import { expect, test, vi } from 'vitest';
import { UPLOAD_CHUNK_BYTES, uploadedFile, type FileAttachment } from '@boite/contracts';
import type { Client } from './client';
import { uploadFile } from './large-file';
import type { DraftAttachment } from './draft-attachments';

const tile = (): DraftAttachment => ({ kind: 'file', name: 'archive.zip', mimeType: 'application/zip', data: '', loading: true });
const id = '21ec2020-3aea-4069-a2dd-08002b30309d';

test('a removal while the machine acknowledges a slice cancels before the next read', async () => {
  const file = new File([new Uint8Array(UPLOAD_CHUNK_BYTES * 2)], 'archive.zip');
  const read = vi.spyOn(file, 'slice');
  let selected = true;
  const call = vi.fn(async (method: string) => {
    if (method === 'attachments.begin') return { id };
    if (method === 'attachments.append') { selected = false; return { offset: UPLOAD_CHUNK_BYTES }; }
    return { ok: true };
  });
  const held = tile();
  expect(await uploadFile({ call } as unknown as Client, file, held, () => selected)).toBeNull();
  expect(call).toHaveBeenLastCalledWith('attachments.cancel', { id });
  expect(read).toHaveBeenCalledTimes(1);
  expect(held.transfer).toEqual({ done: UPLOAD_CHUNK_BYTES, total: file.size });
});

test('the last short slice leaves a reference in the draft and no inline bytes', async () => {
  const file = new File([new Uint8Array(UPLOAD_CHUNK_BYTES + 2)], 'archive.zip', { type: 'application/zip' });
  const offsets: number[] = [];
  const ready: FileAttachment = { kind: 'file', name: file.name, mimeType: file.type, data: `upload:${id}:${file.size}` };
  const call = async (method: string, params: { offset: number; data: string }) => {
    if (method === 'attachments.begin') return { id };
    expect(method).toBe('attachments.append');
    offsets.push(params.offset);
    const offset = params.offset + atob(params.data).length;
    return { offset, ...(offset === file.size ? { file: ready } : {}) };
  };
  const result = await uploadFile({ call } as unknown as Client, file, tile(), () => true);
  expect(offsets).toEqual([0, UPLOAD_CHUNK_BYTES]);
  expect(uploadedFile(result!.data)).toEqual({ id, bytes: file.size });
});
