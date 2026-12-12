/*
 * The Google OAuth client the owner makes in Google's console for the Gmail
 * connector: pasted, or downloaded by a mochi in Boite's browser and read by
 * the core. Every error names the field or the file, never a value of it.
 */

export interface GoogleClient { clientId: string; clientSecret: string }

const CLIENT_ID = /^[0-9]{4,40}-[a-z0-9]{8,64}\.apps\.googleusercontent\.com$/;
const CLIENT_SECRET = /^[\x21-\x7e]{8,256}$/;

/** A client ID and secret as the owner pasted them, or as a client file holds them; the error quotes neither. */
export function checkGoogleClient(clientId: unknown, clientSecret: unknown): GoogleClient {
  const id = typeof clientId === 'string' ? clientId.trim() : '';
  const secret = typeof clientSecret === 'string' ? clientSecret.trim() : '';
  if (!CLIENT_ID.test(id)) throw new Error('client.clientId: expected the client ID Google shows, ending in .apps.googleusercontent.com');
  if (!CLIENT_SECRET.test(secret)) throw new Error('client.clientSecret: expected the client secret Google shows with it');
  return { clientId: id, clientSecret: secret };
}

/**
 * The client file Google's console downloads (Download JSON): a Web
 * application client (`web`), as Google's Gmail MCP guide recommends, or a
 * Desktop one (`installed`). Nothing of it is quoted.
 */
export function googleClientFile(bytes: Uint8Array): GoogleClient {
  let document: unknown;
  try { document = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes)); }
  catch { throw new Error('the download is not a JSON file: expected the client file Google\'s console downloads (Download JSON)'); }
  const root = document !== null && typeof document === 'object' ? document as { web?: unknown; installed?: unknown } : {};
  const client = root.web ?? root.installed;
  if (client === undefined || client === null || typeof client !== 'object') {
    throw new Error('the download is not an OAuth client file: expected the JSON of a Google OAuth client of type Web application');
  }
  const { client_id: id, client_secret: secret } = client as { client_id?: unknown; client_secret?: unknown };
  return checkGoogleClient(id, secret);
}
