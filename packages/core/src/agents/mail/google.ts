/*
 * Google, the first mail provider: the user's own OAuth client (a Desktop
 * client of their Google Cloud project), PKCE on a loopback address, the
 * read-only Gmail scope, and the Gmail API read by polling. Loaded on the
 * first sign-in or check, never at core startup (mailboxes.ts).
 *
 * Every error here names a status or an OAuth error code, never a value the
 * provider or the client file sent: a client secret or a token must not
 * reach a log, a card or an answer.
 */
import { AGENT_MAIL_TEXT_MAX, GOOGLE_MAIL_SCOPE, type AgentMailItem } from '@boite/contracts';
import { callbackCode, exchangeCode, OAuthError, pkce, randomState, refresh, revoke, type OAuthClient, type OAuthTokens } from '../../mcp/oauth-protocol.ts';
import type { GoogleEndpoints } from './endpoints.ts';

export { OAuthError };

export interface GoogleClient { clientId: string; clientSecret: string }

const CLIENT_ID = /^[0-9]{4,40}-[a-z0-9]{8,64}\.apps\.googleusercontent\.com$/;
const CLIENT_SECRET = /^[\x21-\x7e]{8,256}$/;
const TIMEOUT_MS = 20_000;
/** A message in `full` format carries its text parts, never attachment bodies; a newsletter's HTML stays well under this. */
const BODY_MAX = 8 * 1024 * 1024;
const ATTACHMENTS_MAX = 20;
const NAME_MAX = 200;
const ADDRESSES_MAX = 20;
const HISTORY_PAGES_MAX = 10;
/** Labels whose mails never wake a mochi: spam, trash, drafts, chats and what the mailbox sent. */
const NEVER = ['SPAM', 'TRASH', 'DRAFT', 'SENT', 'CHAT'];

/** A client ID and secret as the owner pasted them, or as a client file holds them; the error quotes neither. */
export function checkGoogleClient(clientId: unknown, clientSecret: unknown): GoogleClient {
  const id = typeof clientId === 'string' ? clientId.trim() : '';
  const secret = typeof clientSecret === 'string' ? clientSecret.trim() : '';
  if (!CLIENT_ID.test(id)) throw new OAuthError('client.clientId: expected the client ID Google shows, ending in .apps.googleusercontent.com');
  if (!CLIENT_SECRET.test(secret)) throw new OAuthError('client.clientSecret: expected the client secret Google shows with it');
  return { clientId: id, clientSecret: secret };
}

/** The client file Google's console downloads for a Desktop client (`installed`), or why not; nothing of it is quoted. */
export function googleClientFile(bytes: Uint8Array): GoogleClient {
  let document: unknown;
  try { document = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(bytes)); }
  catch { throw new OAuthError('the download is not a JSON file: expected the client file Google\'s console downloads (Download JSON)'); }
  const installed = (document as { installed?: { client_id?: unknown; client_secret?: unknown } } | null)?.installed;
  if (installed === undefined || installed === null || typeof installed !== 'object') {
    throw new OAuthError('the download is not a Desktop client file: expected the JSON of an OAuth client of type Desktop app');
  }
  return checkGoogleClient(installed.client_id, installed.client_secret);
}

function oauthClient(client: GoogleClient): OAuthClient {
  return { clientId: client.clientId, clientSecret: client.clientSecret, authMethod: 'client_secret_post', source: 'user' };
}

export interface GoogleSignIn { url: string; state: string; verifier: string }

/** The consent page: offline access so a refresh token comes back, and the consent asked again so it always does. */
export function googleSignIn(endpoints: GoogleEndpoints, client: GoogleClient, redirectUri: string): GoogleSignIn {
  const { verifier, challenge } = pkce();
  const state = randomState();
  const url = new URL(endpoints.authorize);
  url.searchParams.set('response_type', 'code');
  url.searchParams.set('client_id', client.clientId);
  url.searchParams.set('redirect_uri', redirectUri);
  url.searchParams.set('scope', GOOGLE_MAIL_SCOPE);
  url.searchParams.set('code_challenge', challenge);
  url.searchParams.set('code_challenge_method', 'S256');
  url.searchParams.set('state', state);
  url.searchParams.set('access_type', 'offline');
  url.searchParams.set('prompt', 'consent');
  return { url: url.href, state, verifier };
}

/** The code Google came back with, exchanged; refused unless the read-only Gmail scope was granted with a refresh token. */
export async function googleTokens(endpoints: GoogleEndpoints, client: GoogleClient, sign: GoogleSignIn, callback: URL, redirectUri: string, signal: AbortSignal): Promise<OAuthTokens & { refreshToken: string }> {
  const code = callbackCode(callback, { state: sign.state, issuer: endpoints.issuer, issParameter: false });
  const tokens = await exchangeCode(endpoints.token, oauthClient(client), { code, redirectUri, verifier: sign.verifier }, signal);
  if (tokens.scope !== undefined && !tokens.scope.split(' ').includes(GOOGLE_MAIL_SCOPE)) {
    await revoke(endpoints.revoke, oauthClient(client), tokens.refreshToken ?? tokens.accessToken, tokens.refreshToken ? 'refresh_token' : 'access_token');
    throw new OAuthError('Google did not grant read access to Gmail: tick the box for it on Google\'s page', 'scope');
  }
  if (tokens.refreshToken === undefined) throw new OAuthError('Google sent no refresh token', 'refresh');
  return { ...tokens, refreshToken: tokens.refreshToken };
}

export function googleRefresh(endpoints: GoogleEndpoints, client: GoogleClient, refreshToken: string, signal: AbortSignal): Promise<OAuthTokens> {
  return refresh(endpoints.token, oauthClient(client), refreshToken, undefined, signal);
}

export function googleRevoke(endpoints: GoogleEndpoints, client: GoogleClient, refreshToken: string): Promise<void> {
  return revoke(endpoints.revoke, oauthClient(client), refreshToken, 'refresh_token');
}

/** Why a Gmail request failed: `auth` asks for a new access token, `gone` for the message or history asked, `refused` for the access. */
export class GmailError extends Error {
  constructor(readonly kind: 'auth' | 'refused' | 'gone' | 'busy' | 'network', message: string) { super(message); }
}

async function gmail<T>(endpoints: GoogleEndpoints, accessToken: string, path: string, signal: AbortSignal): Promise<T> {
  let response: Response;
  try {
    response = await fetch(endpoints.gmail + path, {
      redirect: 'error',
      headers: { authorization: `Bearer ${accessToken}`, accept: 'application/json' },
      signal: AbortSignal.any([signal, AbortSignal.timeout(TIMEOUT_MS)]),
    });
  } catch (error) {
    signal.throwIfAborted();
    throw new GmailError('network', `Gmail did not answer (${error instanceof Error ? error.name : 'error'})`);
  }
  if (!response.ok) {
    await response.body?.cancel().catch(() => undefined);
    const status = response.status;
    if (status === 401) throw new GmailError('auth', 'Gmail refused the access token (HTTP 401)');
    if (status === 403) throw new GmailError(response.headers.get('retry-after') ? 'busy' : 'refused', `Gmail refused the request (HTTP ${status})`);
    if (status === 404) throw new GmailError('gone', 'Gmail has no such item (HTTP 404)');
    throw new GmailError('busy', `Gmail answered HTTP ${status}`);
  }
  const length = Number(response.headers.get('content-length') ?? '0');
  if (length > BODY_MAX) {
    await response.body?.cancel().catch(() => undefined);
    throw new GmailError('gone', 'Gmail sent an oversized answer');
  }
  const body = await response.text();
  if (body.length > BODY_MAX) throw new GmailError('gone', 'Gmail sent an oversized answer');
  try { return JSON.parse(body) as T; }
  catch { throw new GmailError('busy', 'Gmail sent an answer that is not JSON'); }
}

export interface GmailProfile { address: string; historyId: string }

export async function gmailProfile(endpoints: GoogleEndpoints, accessToken: string, signal: AbortSignal): Promise<GmailProfile> {
  const profile = await gmail<{ emailAddress?: unknown; historyId?: unknown }>(endpoints, accessToken, '/profile', signal);
  if (typeof profile.emailAddress !== 'string' || typeof profile.historyId !== 'string' || !/^\d{1,30}$/.test(profile.historyId)) {
    throw new GmailError('busy', 'Gmail sent a profile without an address or history id');
  }
  return { address: profile.emailAddress.slice(0, 320), historyId: profile.historyId };
}

/** A message the mailbox received, by id, with the labels it was added with. */
export interface GmailAdded { id: string; labelIds: string[] }

/**
 * The messages added since `historyId`, oldest first, and the history id to
 * read from next. `null`: Google no longer holds that history (kept "at least
 * a week"), and the caller lists the mailbox since its last check instead.
 */
export async function gmailHistory(endpoints: GoogleEndpoints, accessToken: string, historyId: string, signal: AbortSignal): Promise<{ added: GmailAdded[]; historyId: string } | null> {
  const added: GmailAdded[] = [];
  let next = historyId;
  let pageToken: string | undefined;
  for (let page = 0; page < HISTORY_PAGES_MAX; page += 1) {
    const query = new URLSearchParams({ startHistoryId: historyId, historyTypes: 'messageAdded', maxResults: '500' });
    if (pageToken) query.set('pageToken', pageToken);
    let answer: { history?: { messagesAdded?: { message?: { id?: unknown; labelIds?: unknown } }[] }[]; historyId?: unknown; nextPageToken?: unknown };
    try { answer = await gmail(endpoints, accessToken, `/history?${query}`, signal); }
    catch (error) {
      if (error instanceof GmailError && error.kind === 'gone') return null;
      throw error;
    }
    for (const record of answer.history ?? []) {
      for (const entry of record.messagesAdded ?? []) {
        const id = entry.message?.id;
        if (typeof id !== 'string' || !/^[0-9a-zA-Z]{1,64}$/.test(id)) continue;
        const labelIds = Array.isArray(entry.message?.labelIds) ? entry.message.labelIds.filter((label): label is string => typeof label === 'string') : [];
        added.push({ id, labelIds });
      }
    }
    if (typeof answer.historyId === 'string' && /^\d{1,30}$/.test(answer.historyId)) next = answer.historyId;
    if (typeof answer.nextPageToken !== 'string') return { added, historyId: next };
    pageToken = answer.nextPageToken;
  }
  return { added, historyId: next };
}

/** The mails received since `after` (ms), for a history Google no longer holds; labels come with each message. */
export async function gmailSince(endpoints: GoogleEndpoints, accessToken: string, after: number, signal: AbortSignal): Promise<GmailAdded[]> {
  const query = new URLSearchParams({ q: `after:${Math.floor(after / 1000)} -in:spam -in:trash -in:drafts -in:sent -in:chats`, maxResults: '100' });
  const answer = await gmail<{ messages?: { id?: unknown }[] }>(endpoints, accessToken, `/messages?${query}`, signal);
  return (answer.messages ?? []).flatMap(message => typeof message.id === 'string' && /^[0-9a-zA-Z]{1,64}$/.test(message.id) ? [{ id: message.id, labelIds: [] }] : []).reverse();
}

/** A mail never delivered whatever the trigger's filter: spam, trash, a draft, a chat, or one the mailbox sent. */
export function neverDelivered(labelIds: readonly string[]): boolean {
  return labelIds.some(label => NEVER.includes(label));
}

interface Part { mimeType?: string; filename?: string; headers?: { name?: string; value?: string }[]; body?: { data?: string }; parts?: Part[] }
interface Message { id?: string; labelIds?: string[]; internalDate?: string; payload?: Part }

export interface GmailMail {
  item: AgentMailItem;
  labelIds: string[];
  /** A promotion or a newsletter: the `no-bulk` filter leaves it out. */
  bulk: boolean;
}

export async function gmailMessage(endpoints: GoogleEndpoints, accessToken: string, id: string, address: string, signal: AbortSignal): Promise<GmailMail> {
  const message = await gmail<Message>(endpoints, accessToken, `/messages/${encodeURIComponent(id)}?format=full`, signal);
  return parseGmailMessage(message, id, address);
}

function decode(data: string | undefined): string {
  if (!data) return '';
  try { return Buffer.from(data, 'base64url').toString('utf8'); } catch { return ''; }
}

const ENTITIES: Record<string, string> = { amp: '&', lt: '<', gt: '>', quot: '"', apos: '\'', nbsp: ' ' };

/** The words of an HTML mail, without its markup, styles or scripts. */
export function htmlText(html: string): string {
  return html
    .replace(/<(style|script|head)\b[\s\S]*?<\/\1\s*>/gi, ' ')
    .replace(/<br\s*\/?>|<\/(p|div|li|tr|h[1-6])\s*>/gi, '\n')
    .replace(/<[^>]*>/g, ' ')
    .replace(/&(#x[0-9a-f]+|#\d+|[a-z]+);/gi, (whole, name: string) => {
      if (name[0] === '#') {
        const code = name[1] === 'x' || name[1] === 'X' ? Number.parseInt(name.slice(2), 16) : Number.parseInt(name.slice(1), 10);
        return Number.isFinite(code) && code > 0 && code < 0x110000 ? String.fromCodePoint(code) : ' ';
      }
      return ENTITIES[name.toLowerCase()] ?? whole;
    })
    .replace(/[ \t\f\v ]+/g, ' ')
    .replace(/ *\n */g, '\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

/** Addresses of a header, split on the commas outside quotes and angle brackets. */
function addresses(value: string | undefined): string[] {
  if (!value) return [];
  const list: string[] = [];
  let current = '', quoted = false, angle = false;
  for (const char of value) {
    if (char === '"') quoted = !quoted;
    else if (char === '<' && !quoted) angle = true;
    else if (char === '>' && !quoted) angle = false;
    if (char === ',' && !quoted && !angle) { if (current.trim()) list.push(current.trim()); current = ''; continue; }
    current += char;
  }
  if (current.trim()) list.push(current.trim());
  return list.slice(0, ADDRESSES_MAX).map(address => address.slice(0, NAME_MAX));
}

export function parseGmailMessage(message: Message, id: string, address: string): GmailMail {
  const payload = message.payload ?? {};
  const headers = new Map<string, string>();
  for (const header of payload.headers ?? []) {
    if (typeof header.name === 'string' && typeof header.value === 'string' && !headers.has(header.name.toLowerCase())) headers.set(header.name.toLowerCase(), header.value);
  }
  let plain: string | null = null, html: string | null = null;
  const attachments: string[] = [];
  const visit = (part: Part, depth: number): void => {
    if (depth > 20) return;
    if (part.filename) { if (attachments.length < ATTACHMENTS_MAX) attachments.push(part.filename.slice(0, NAME_MAX)); }
    else if (part.mimeType === 'text/plain' && plain === null && part.body?.data) plain = decode(part.body.data);
    else if (part.mimeType === 'text/html' && html === null && part.body?.data) html = decode(part.body.data);
    for (const child of part.parts ?? []) visit(child, depth + 1);
  };
  visit(payload, 0);
  const whole = (plain ?? (html === null ? '' : htmlText(html))).replace(/\r\n/g, '\n').trim();
  const truncated = whole.length > AGENT_MAIL_TEXT_MAX;
  const labelIds = Array.isArray(message.labelIds) ? message.labelIds.filter(label => typeof label === 'string') : [];
  const received = Number(message.internalDate);
  const cc = addresses(headers.get('cc'));
  const precedence = (headers.get('precedence') ?? '').trim().toLowerCase();
  return {
    item: {
      id,
      from: (headers.get('from') ?? '').slice(0, NAME_MAX),
      to: addresses(headers.get('to')),
      ...(cc.length ? { cc } : {}),
      subject: (headers.get('subject') ?? '').slice(0, 500),
      date: new Date(Number.isFinite(received) && received > 0 ? received : Date.now()).toISOString(),
      text: truncated ? whole.slice(0, AGENT_MAIL_TEXT_MAX) : whole,
      ...(truncated ? { truncated: true as const } : {}),
      attachments,
      link: `https://mail.google.com/mail/?authuser=${encodeURIComponent(address)}#all/${encodeURIComponent(id)}`,
    },
    labelIds,
    bulk: labelIds.includes('CATEGORY_PROMOTIONS') || headers.has('list-unsubscribe') || ['bulk', 'list', 'junk'].includes(precedence),
  };
}
