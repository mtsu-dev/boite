import { expect, test } from 'bun:test';
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join } from 'node:path';
import { UPLOAD_CHUNK_BYTES, uploadedFile, type FileAttachment } from '@boite/contracts';
import { prepareAttachments } from '../src/attachments.ts';
import { CODEX_MEDIA } from '../src/drivers/codex/protocol.ts';
import { mediaInputsOf } from '../src/drivers/codex/mapping.ts';
import { connect } from '../src/client.ts';
import { openEchoThread, startTestCore, waitFor } from './harness.ts';
import { rejection } from './settle.ts';

const meta = { name: 'dataset.bin', mimeType: 'application/octet-stream' };

test('a chunked upload reaches a turn as one machine-local file, even beyond the inline budget', async () => {
  const h = await startTestCore();
  try {
    const { client, threadId } = await openEchoThread(h);
    const count = process.env['BOITE_TEST_GIB'] === '1' ? 1025 : 11;
    const bytes = count * UPLOAD_CHUNK_BYTES;
    const { id } = await client.call('attachments.begin', { ...meta, bytes });
    const data = Buffer.alloc(UPLOAD_CHUNK_BYTES, 37).toString('base64');
    let file: FileAttachment | undefined;
    for (let offset = 0; offset < bytes; offset += UPLOAD_CHUNK_BYTES) {
      const result = await client.call('attachments.append', { id, data, offset });
      expect(result.offset).toBe(offset + UPLOAD_CHUNK_BYTES);
      file = result.file;
      if (count > 100 && (result.offset === bytes || result.offset % (256 * UPLOAD_CHUNK_BYTES) === 0)) console.log('acknowledged', result.offset);
    }
    expect(uploadedFile(file!.data)).toEqual({ id, bytes });
    const prepared = prepareAttachments(h.dataDir, { prompt: '', attachments: [file!] });
    const line = JSON.parse(prepared.prompt.split('\n').at(-1)!);
    expect(line).toMatchObject({ ...meta, bytes });
    expect(statSync(line.path).size).toBe(bytes);
    if (count < 100) expect(readFileSync(line.path).every(byte => byte === 37)).toBe(true);
    expect(() => prepareAttachments(h.dataDir, { prompt: '', attachments: [{ ...file!, name: 'different' }] })).toThrow(/missing or changed/);
    const finished = client.next('turn.finished', turn => turn.threadId === threadId);
    await client.call('turns.start', { threadId, prompt: 'Check the file', attachments: [file!] });
    await finished;
    const thread = await client.call('threads.get', { threadId });
    expect(JSON.stringify(thread.messages)).toContain(id);
    expect(JSON.stringify(thread.messages).length).toBeLessThan(10000);
  } finally { await h.stop(); }
}, 180000);

test('uploaded WAV and M4A files give Codex the same native audio path as their file line', async () => {
  const h = await startTestCore();
  try {
    const { client, threadId } = await openEchoThread(h);
    for (const [name, mimeType] of [['note.wav', 'audio/wav'], ['note.m4a', 'audio/mp4']] as const) {
      const { id } = await client.call('attachments.begin', { name, mimeType, threadId, bytes: 3 });
      const { file } = await client.call('attachments.append', { id, data: 'YWJj', offset: 0 });
      const input = { prompt: '', attachments: [file!] };
      const prepared = prepareAttachments(h.dataDir, input, undefined, CODEX_MEDIA);
      const line = JSON.parse(prepared.prompt.split('\n').at(-1)!);
      expect(line).toMatchObject({ name, mimeType, bytes: 3, sentAs: 'audio' });
      expect(mediaInputsOf(prepared.media)).toEqual([{ type: 'localAudio', path: line.path }]);
      expect(readFileSync(line.path, 'utf8')).toBe('abc');
      expect(prepareAttachments(h.dataDir, input).prompt).not.toContain('sentAs');
    }
  } finally { await h.stop(); }
});

test('an unfinished upload is connection-bound, ordered, space checked and cancellable', async () => {
  const h = await startTestCore();
  try {
    const a = await h.connect(), b = await h.connect();
    expect(String((await rejection(a.call('attachments.begin', { ...meta, bytes: Number.MAX_SAFE_INTEGER }))).reason)).toContain('free space');
    const { id } = await a.call('attachments.begin', { ...meta, bytes: 8 });
    const part = { id, offset: 0, data: 'YWJj' };
    expect(String((await rejection(b.call('attachments.append', part))).reason)).toContain('connection');
    await a.call('attachments.append', part);
    expect(String((await rejection(a.call('attachments.append', part))).reason)).toContain('offset');
    const partial = () => readdirSync(join(h.dataDir, 'attachment-uploads'), { recursive: true }).some(name => String(name).endsWith('.part'));
    expect(partial()).toBe(true);
    await a.call('attachments.cancel', { id });
    expect(partial()).toBe(false);
  } finally { await h.stop(); }
});

test('a paired phone can stream a file, and disconnect cleans up its next partial file', async () => {
  const h = await startTestCore();
  try {
    const owner = await h.connect();
    const { grant } = await owner.call('pairing.grant', {});
    const session = h.core.sessions.exchange(grant, { name: 'phone', version: 'test' });
    const phone = await connect(h.url, session.token);
    const partial = () => readdirSync(join(h.dataDir, 'attachment-uploads'), { recursive: true }).some(name => String(name).endsWith('.part'));
    try {
      const first = await phone.call('attachments.begin', { ...meta, bytes: 3 });
      const { file } = await phone.call('attachments.append', { id: first.id, offset: 0, data: 'YWJj' });
      expect(uploadedFile(file!.data)?.bytes).toBe(3);
      const next = await phone.call('attachments.begin', { ...meta, bytes: 8 });
      await phone.call('attachments.append', { id: next.id, offset: 0, data: 'YWJj' });
      expect(partial()).toBe(true);
    } finally { phone.close(); }
    await waitFor(() => !partial(), 3000);
  } finally { await h.stop(); }
});
