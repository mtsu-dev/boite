import { expect } from 'vitest';
import { RpcErrorCode, type SpeechConfig } from '@boite/contracts';
import { test } from '../../test/fake-client';

const API: SpeechConfig = { engine: 'api', language: '', apiProvider: 'groq', fallback: false, executable: '', modelPath: '', model: 'small-q5_1' };

test('as the core, a made-up key is unchecked when saved and leaves the engine not ready once the provider refuses it', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  let status = await client.call('speech.configure', { ...API, groqKey: 'refused-made-up-key' });
  expect(status).toMatchObject({ ready: true, groqKeySet: true, groqKeyState: 'unchecked' });
  await expect(client.call('speech.transcribe', { requestId: 'a', revision: status.revision, audio: '' })).rejects.toMatchObject({ code: RpcErrorCode.Refused, message: expect.stringContaining('refused the key') });
  expect(await client.call('speech.status', {})).toMatchObject({ ready: false, groqKeyState: 'rejected' });
  status = await client.call('speech.configure', { ...API, groqKey: 'fixture-key' });
  expect(status).toMatchObject({ ready: true, groqKeyState: 'unchecked' });
  await client.call('speech.transcribe', { requestId: 'b', revision: status.revision, audio: '' });
  expect(await client.call('speech.status', {})).toMatchObject({ ready: true, groqKeyState: 'working' });
});

test('as the core, a refused key hands the recording to the other provider when Fallback is on', async ({ ready }) => {
  const { client } = await ready({ delayMs: 0 });
  const status = await client.call('speech.configure', { ...API, fallback: true, groqKey: 'refused-made-up-key', openrouterKey: 'fixture-key' });
  expect(await client.call('speech.transcribe', { requestId: 'a', revision: status.revision, audio: '' })).toMatchObject({ text: expect.any(String) });
  expect(await client.call('speech.status', {})).toMatchObject({ ready: true, groqKeyState: 'rejected', openrouterKeyState: 'working' });
});
