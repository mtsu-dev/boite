/*
 * A local server that answers as Google's OAuth endpoints and the Gmail API
 * do, for the Mail trigger's tests: no test reaches Google. Only what Boite
 * calls is played: the consent page (which redirects at once, as if the user
 * had agreed), the token and revocation endpoints, and the Gmail profile,
 * history, list and message reads.
 */
import { createHash, randomBytes } from 'node:crypto';
import type { GoogleEndpoints } from '../src/agents/mail/endpoints.ts';

/** A client as Google's console makes one; test values only, shaped as Google's. */
export const TEST_CLIENT = { clientId: '123456789012-abcdefgh12345678.apps.googleusercontent.com', clientSecret: 'GOCSPX-testsecretvalue0123' };
export const TEST_ADDRESS = 'owner@example.invalid';
const SCOPE = 'https://www.googleapis.com/auth/gmail.readonly';

export interface FakeMail {
  from?: string;
  to?: string;
  subject?: string;
  text?: string;
  html?: string;
  labels?: string[];
  headers?: Record<string, string>;
  attachments?: string[];
}

interface Stored { id: string; labelIds: string[]; internalDate: number; mail: FakeMail }

export interface FakeGoogle {
  endpoints: GoogleEndpoints;
  /** A mail lands in the mailbox: its id. */
  deliver(mail: FakeMail): string;
  /** Every access token expires now: the next read refreshes. */
  expireAccess(): void;
  /** The user revoked Boite's access in their Google account. */
  revokeAll(): void;
  /** Google keeps no history before now: a check from an older id lists instead. */
  forgetHistory(): void;
  /** 503 on every Gmail read while true: an outage. */
  down: boolean;
  /** The scope the consent grants; the user may untick Gmail. */
  grantScope: string;
  /** Requests per path, `GET /gmail/profile` and the like. */
  calls: Map<string, number>;
  /** Every request body and query the server received. */
  seen: string[];
  liveRefreshTokens(): number;
  stop(): void;
}

function base64url(text: string): string { return Buffer.from(text, 'utf8').toString('base64url'); }

export function startFakeGoogle(): FakeGoogle {
  const codes = new Map<string, { redirectUri: string; challenge: string }>();
  const refreshTokens = new Map<string, { revoked: boolean }>();
  const accessTokens = new Map<string, { refresh: string; expiresAt: number }>();
  const messages = new Map<string, Stored>();
  const history: { id: number; message: string }[] = [];
  let historyId = 1000;
  let oldestHistory = 0;
  let nextMessage = 1;
  const calls = new Map<string, number>();
  const seen: string[] = [];
  const token = () => randomBytes(18).toString('base64url');

  const json = (body: unknown, status = 200) => Response.json(body, { status });
  const count = (key: string) => calls.set(key, (calls.get(key) ?? 0) + 1);
  const access = (request: Request): boolean => {
    const bearer = request.headers.get('authorization')?.replace(/^Bearer /, '') ?? '';
    const held = accessTokens.get(bearer);
    return held !== undefined && held.expiresAt > Date.now() && refreshTokens.get(held.refresh)?.revoked === false;
  };
  const issue = (refresh: string) => {
    const accessToken = token();
    accessTokens.set(accessToken, { refresh, expiresAt: Date.now() + 3_600_000 });
    return accessToken;
  };
  const messageJson = (stored: Stored) => {
    const { mail } = stored;
    const headers = Object.entries({
      From: mail.from ?? 'Sender <sender@example.invalid>', To: mail.to ?? TEST_ADDRESS, Subject: mail.subject ?? 'Hello', ...mail.headers,
    }).map(([name, value]) => ({ name, value }));
    const parts: unknown[] = [];
    if (mail.text !== undefined) parts.push({ mimeType: 'text/plain', body: { data: base64url(mail.text) } });
    if (mail.html !== undefined) parts.push({ mimeType: 'text/html', body: { data: base64url(mail.html) } });
    for (const name of mail.attachments ?? []) parts.push({ mimeType: 'application/pdf', filename: name, body: { attachmentId: `att-${name}`, size: 10 } });
    return { id: stored.id, threadId: stored.id, labelIds: stored.labelIds, internalDate: String(stored.internalDate), payload: { mimeType: 'multipart/mixed', headers, parts } };
  };

  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    async fetch(request) {
      const url = new URL(request.url);
      const body = request.method === 'POST' ? await request.text() : '';
      seen.push(`${request.method} ${url.pathname}?${url.searchParams} ${body}`);
      const form = new URLSearchParams(body);
      if (url.pathname === '/auth') {
        count('GET /auth');
        if (url.searchParams.get('client_id') !== TEST_CLIENT.clientId) return new Response('unknown client', { status: 400 });
        const code = token();
        codes.set(code, { redirectUri: url.searchParams.get('redirect_uri') ?? '', challenge: url.searchParams.get('code_challenge') ?? '' });
        const back = new URL(url.searchParams.get('redirect_uri')!);
        back.searchParams.set('code', code);
        back.searchParams.set('state', url.searchParams.get('state') ?? '');
        back.searchParams.set('scope', SCOPE);
        return new Response(null, { status: 302, headers: { location: back.href } });
      }
      if (url.pathname === '/token') {
        count(`POST /token ${form.get('grant_type')}`);
        if (form.get('client_id') !== TEST_CLIENT.clientId || form.get('client_secret') !== TEST_CLIENT.clientSecret) return json({ error: 'invalid_client' }, 401);
        if (form.get('grant_type') === 'authorization_code') {
          const held = codes.get(form.get('code') ?? '');
          codes.delete(form.get('code') ?? '');
          const verifier = form.get('code_verifier') ?? '';
          if (!held || held.redirectUri !== form.get('redirect_uri') || createHash('sha256').update(verifier).digest('base64url') !== held.challenge) return json({ error: 'invalid_grant' }, 400);
          const refresh = token();
          refreshTokens.set(refresh, { revoked: false });
          return json({ access_token: issue(refresh), refresh_token: refresh, expires_in: 3599, scope: fake.grantScope, token_type: 'Bearer' });
        }
        if (form.get('grant_type') === 'refresh_token') {
          const refresh = form.get('refresh_token') ?? '';
          if (refreshTokens.get(refresh)?.revoked !== false) return json({ error: 'invalid_grant', error_description: 'Token has been expired or revoked.' }, 400);
          return json({ access_token: issue(refresh), expires_in: 3599, scope: fake.grantScope, token_type: 'Bearer' });
        }
        return json({ error: 'unsupported_grant_type' }, 400);
      }
      if (url.pathname === '/revoke') {
        count('POST /revoke');
        const held = refreshTokens.get(form.get('token') ?? '');
        if (held) held.revoked = true;
        return new Response(null, { status: 200 });
      }
      if (url.pathname.startsWith('/gmail/')) {
        const path = url.pathname.slice('/gmail'.length);
        count(`GET /gmail${path.startsWith('/messages/') ? '/messages/:id' : path}`);
        if (fake.down) return new Response('unavailable', { status: 503 });
        if (!access(request)) return json({ error: { code: 401 } }, 401);
        if (path === '/profile') return json({ emailAddress: TEST_ADDRESS, messagesTotal: messages.size, threadsTotal: messages.size, historyId: String(historyId) });
        if (path === '/history') {
          const start = Number(url.searchParams.get('startHistoryId'));
          if (start < oldestHistory) return json({ error: { code: 404 } }, 404);
          const added = history.filter(entry => entry.id > start).map(entry => ({ id: String(entry.id), messagesAdded: [{ message: { id: entry.message, threadId: entry.message, labelIds: messages.get(entry.message)?.labelIds ?? [] } }] }));
          return json({ ...(added.length ? { history: added } : {}), historyId: String(historyId) });
        }
        if (path === '/messages') {
          const after = Number(/after:(\d+)/.exec(url.searchParams.get('q') ?? '')?.[1] ?? '0') * 1000;
          const listed = [...messages.values()].filter(stored => stored.internalDate >= after && !stored.labelIds.some(label => ['SPAM', 'TRASH', 'DRAFT', 'SENT', 'CHAT'].includes(label)));
          return json({ messages: listed.reverse().map(stored => ({ id: stored.id, threadId: stored.id })), resultSizeEstimate: listed.length });
        }
        const stored = messages.get(decodeURIComponent(path.slice('/messages/'.length)));
        return stored ? json(messageJson(stored)) : json({ error: { code: 404 } }, 404);
      }
      return new Response('not found', { status: 404 });
    },
  });
  const origin = `http://127.0.0.1:${server.port}`;
  const fake: FakeGoogle = {
    endpoints: { issuer: 'https://accounts.google.com', authorize: `${origin}/auth`, token: `${origin}/token`, revoke: `${origin}/revoke`, gmail: `${origin}/gmail` },
    deliver(mail) {
      const id = `m${(nextMessage++).toString(16).padStart(8, '0')}`;
      messages.set(id, { id, labelIds: mail.labels ?? ['INBOX', 'UNREAD', 'CATEGORY_PERSONAL'], internalDate: Date.now(), mail });
      historyId += 1;
      history.push({ id: historyId, message: id });
      return id;
    },
    expireAccess() { for (const held of accessTokens.values()) held.expiresAt = 0; },
    revokeAll() { for (const held of refreshTokens.values()) held.revoked = true; },
    forgetHistory() { oldestHistory = historyId + 1; },
    down: false,
    grantScope: SCOPE,
    calls,
    seen,
    liveRefreshTokens: () => [...refreshTokens.values()].filter(held => !held.revoked).length,
    stop: () => { void server.stop(true); },
  };
  return fake;
}
