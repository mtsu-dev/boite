import { expect, test } from 'bun:test';
import { refuseConsolePicture, throwWithoutGoogleClient, withoutGoogleClient } from '../src/browser/google-guard.ts';
import { thrown } from './settle.ts';

/** Made up, in the shape Google's console shows a Desktop client. */
const ID = '123456789012-guardtest0000001.apps.googleusercontent.com';
const SECRET = 'GOCSPX-guard-test-only-000001';

test('a browser reply reaches the agent without a Google client ID or secret, wherever the page put them', () => {
  const reply = {
    ok: true,
    text: `Client ID ${ID}\nClient secret ${SECRET}`,
    tabs: [{ title: 'Credentials', url: `https://console.cloud.google.com/auth/clients/${ID}` }],
    nested: { lines: ['nothing here', SECRET], count: 2, empty: null },
  };
  const shown = withoutGoogleClient(reply);
  const text = JSON.stringify(shown);
  expect(text).not.toContain(SECRET);
  expect(text).not.toContain(ID);
  expect(shown.text).toBe('Client ID [redacted client ID]\nClient secret [redacted client secret]');
  expect(shown.nested).toEqual({ lines: ['nothing here', '[redacted client secret]'], count: 2, empty: null });
  // A reply without one is the same reply.
  expect(withoutGoogleClient({ text: 'Gmail API enabled' })).toEqual({ text: 'Gmail API enabled' });
});

test('a failed command names no client secret, and a picture of the console is refused', async () => {
  let caught: unknown = null;
  try { throwWithoutGoogleClient(new Error(`no element shows ${SECRET}`)); } catch (error) { caught = error; }
  expect((caught as Error).message).toBe('no element shows [redacted client secret]');
  expect(await thrown(Promise.resolve().then(() => refuseConsolePicture('https://console.cloud.google.com/auth/clients')))).toThrow('Google Cloud console');
  expect(await thrown(Promise.resolve().then(() => refuseConsolePicture('https://console.developers.google.com/')))).toThrow('browser snapshot');
  expect(() => refuseConsolePicture('https://mail.google.com/')).not.toThrow();
  expect(() => refuseConsolePicture('not a url')).not.toThrow();
});
