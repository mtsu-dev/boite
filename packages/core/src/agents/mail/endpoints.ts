/*
 * Google's addresses, and what a Google OAuth client looks like in a text:
 * read by the browser's replies (browser.ts) without loading the sign-in
 * code (google.ts).
 */

/** Where Google answers; tests point them at a local server (`CoreOptions.mail`). */
export interface GoogleEndpoints {
  issuer: string;
  authorize: string;
  token: string;
  revoke: string;
  /** The Gmail API of the signed-in user. */
  gmail: string;
}

export const GOOGLE_ENDPOINTS: GoogleEndpoints = {
  issuer: 'https://accounts.google.com',
  authorize: 'https://accounts.google.com/o/oauth2/v2/auth',
  token: 'https://oauth2.googleapis.com/token',
  revoke: 'https://oauth2.googleapis.com/revoke',
  gmail: 'https://gmail.googleapis.com/gmail/v1/users/me',
};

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
