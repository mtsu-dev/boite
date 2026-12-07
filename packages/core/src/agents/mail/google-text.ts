/*
 * What a Google OAuth client looks like in a text: the browser's replies
 * (browser/google-guard.ts, browser/downloads.ts) mask it, so a client secret
 * shown once in Google's console never reaches a mochi.
 */
const SECRET = /GOCSPX-[A-Za-z0-9_-]{8,}/g;
const CLIENT_ID = /[0-9]{4,40}-[a-z0-9]{8,64}\.apps\.googleusercontent\.com/g;

/** Whether a text holds what a Google client file or Google's console shows: a client secret or a client ID. */
export function holdsGoogleClient(text: string): boolean {
  SECRET.lastIndex = 0;
  CLIENT_ID.lastIndex = 0;
  return SECRET.test(text) || CLIENT_ID.test(text);
}

/** Every Google client secret and client ID in a text, replaced. */
export function redactGoogleClient(text: string): string {
  return text.replace(SECRET, '[redacted client secret]').replace(CLIENT_ID, '[redacted client ID]');
}

/** Google Cloud console's hosts, where a client secret shows once. */
export function googleConsoleHost(url: string): boolean {
  try {
    const host = new URL(url).hostname;
    return host === 'console.cloud.google.com' || host === 'console.developers.google.com';
  } catch { return false; }
}
