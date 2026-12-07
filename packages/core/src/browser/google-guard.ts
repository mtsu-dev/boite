/*
 * What Google's console shows of an OAuth client never reaches an agent through
 * its browser: every client ID and secret in a reply's texts is replaced, and a
 * picture of a console page is refused, as it could show the secret: a
 * screenshot taken there, and a recording that showed one at any moment. The
 * mochi hands the downloaded client file to the core instead
 * (agents/mail/mailboxes.ts, docs/internals/mochis.md, Mail trigger).
 */
import { refused } from '../errors.ts';
import { googleConsoleHost, holdsGoogleClient, redactGoogleClient } from '../agents/mail/google-text.ts';

const CONSOLE_PICTURE = 'screenshots and recordings of Google Cloud console pages are off, as they can show an OAuth client secret; read the page with browser snapshot';
const CONSOLE_RECORDING = 'the recording was thrown away: its tab showed a Google Cloud console page while it ran, and pictures of the console are off, as they can show an OAuth client secret; record again away from the console, and read the console with browser snapshot';

/** A reply with every Google OAuth client ID and secret in its texts replaced. */
export function withoutGoogleClient<T>(value: T): T {
  if (typeof value === 'string') return (holdsGoogleClient(value) ? redactGoogleClient(value) : value) as T;
  if (Array.isArray(value)) return value.map(withoutGoogleClient) as T;
  if (value === null || typeof value !== 'object') return value;
  const proto = Object.getPrototypeOf(value);
  if (proto !== Object.prototype && proto !== null) return value;
  const out: Record<string, unknown> = {};
  for (const [key, entry] of Object.entries(value)) out[key] = withoutGoogleClient(entry);
  return out as T;
}

/** A failed command's message, without a client ID or secret; rethrown. */
export function throwWithoutGoogleClient(error: unknown): never {
  if (error instanceof Error && holdsGoogleClient(error.message)) error.message = redactGoogleClient(error.message);
  throw error;
}

/** A screenshot or a recording of a Google Cloud console page is refused. */
export function refuseConsolePicture(url: string): void {
  if (googleConsoleHost(url)) throw refused(CONSOLE_PICTURE);
}

/** Whether the page is one no picture may show: a recording that shows it is thrown away (`TabRecorder.withhold`). */
export function consolePage(url: string): boolean {
  return googleConsoleHost(url);
}

/** A recording that showed a console page, thrown away, is refused. */
export function refuseConsoleRecording(): never {
  throw refused(CONSOLE_RECORDING);
}
