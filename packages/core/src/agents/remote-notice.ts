import { isIP } from 'node:net';
import type { AgentRemoteOutcome } from '@boite/contracts';
import { publicAddress } from '../public-address.ts';

/** What a notice says: never the reply itself, which the outside agent reads over MCP. */
export interface NoticeBody {
  event: 'reply' | 'notice' | 'test';
  mochi: string;
  access: string;
  requestId?: string;
  cursor: string;
  /** ISO 8601. */
  at: string;
}

const TIMEOUT_MS = 10_000;
/** Waits before each new try after the first: network errors, 429 and 5xx are tried again. */
export const NOTICE_BACKOFF_MS = [1000, 5000, 30_000] as const;
const URL_MAX = 2048;

/**
 * Hosts a notice may reach over plain HTTP or at a private address, from
 * `BOITE_REMOTE_NOTICE_ALLOWED_HOSTS` (a comma list): a local receiver in a
 * test, or one the owner runs on their own network.
 */
export function allowedNoticeHosts(env: NodeJS.ProcessEnv = process.env): ReadonlySet<string> {
  return new Set((env.BOITE_REMOTE_NOTICE_ALLOWED_HOSTS ?? '').split(',').map(host => host.trim().toLowerCase().replace(/^\[|\]$/g, '')).filter(Boolean));
}

const hostOf = (url: URL) => url.hostname.toLowerCase().replace(/^\[|\]$/g, '');

/** The notify URL as saved, or a message naming the field and what it expects. */
export function noticeUrl(raw: string, allowed = allowedNoticeHosts()): string | { problem: string } {
  const problem = { problem: 'value.notifyUrl: expected an HTTPS URL without a user name, password or fragment, up to 2048 characters' };
  if (raw.length > URL_MAX) return problem;
  let url: URL;
  try { url = new URL(raw); }
  catch { return problem; }
  if (url.username || url.password || url.hash || raw.includes('#')) return problem;
  if (url.protocol === 'https:') return url.href;
  if (url.protocol === 'http:' && allowed.has(hostOf(url))) return url.href;
  return problem;
}

/** One POST, answered with what happened. Redirects are not followed. */
async function post(url: URL, header: { name: string; value: string } | null, body: string, idempotencyKey: string, allowed: ReadonlySet<string>, signal: AbortSignal): Promise<AgentRemoteOutcome & { retry: boolean }> {
  const at = Date.now();
  const host = hostOf(url);
  const local = allowed.has(host);
  if (!local && url.protocol !== 'https:') return { at, outcome: 'refused', retry: false };
  let address = host;
  if (!local) {
    const { default: dns } = await import('node:dns/promises');
    let answers: { address: string }[];
    try { answers = isIP(host) ? [{ address: host }] : await dns.lookup(host, { all: true, verbatim: true }); }
    catch { return { at, outcome: 'failed', retry: true }; }
    // Every answer must be public: the request goes to the first, which a later lookup cannot change.
    if (answers.length === 0 || !answers.every(answer => publicAddress(answer.address))) return { at, outcome: 'refused', retry: false };
    address = answers[0]!.address;
  }
  const headers: Record<string, string> = {
    Host: url.host,
    'Content-Type': 'application/json',
    'Content-Length': String(Buffer.byteLength(body)),
    'User-Agent': 'Boite',
    // Scoped by access: two accesses posting to one receiver count their cursors apart.
    'Idempotency-Key': idempotencyKey,
  };
  if (header) headers[header.name] = header.value;
  const secure = url.protocol === 'https:';
  const transport = secure ? (await import('node:https')).default : (await import('node:http')).default;
  const { checkServerIdentity } = await import('node:tls');
  return new Promise(resolve => {
    let settled = false;
    const done = (result: AgentRemoteOutcome & { retry: boolean }) => { if (!settled) { settled = true; resolve(result); } };
    const request = transport.request({
      method: 'POST', hostname: address, port: Number(url.port || (secure ? 443 : 80)), path: url.pathname + url.search,
      agent: false, headers, signal, timeout: TIMEOUT_MS,
      ...(secure ? { servername: isIP(host) ? '' : host, rejectUnauthorized: true, checkServerIdentity: (_: string, cert: import('node:tls').PeerCertificate) => checkServerIdentity(host, cert) } : {}),
    }, response => {
      const status = response.statusCode ?? 0;
      response.resume();
      response.on('error', () => undefined);
      const ok = status >= 200 && status < 300;
      done({ at, outcome: ok ? 'ok' : 'failed', status, retry: status === 429 || status >= 500 });
    });
    request.on('timeout', () => request.destroy(new Error('timed out')));
    request.on('error', () => done({ at, outcome: 'failed', retry: !signal.aborted }));
    request.end(body);
  });
}

/**
 * Posts one notice. `tries` is 1 for Test notice, whose result the owner
 * waits for; other notices try again after each wait of `NOTICE_BACKOFF_MS`.
 * `stillAllowed` is asked before each try: a key or switch turned off since stops it.
 */
export async function sendNotice(rawUrl: string, headerLine: { name: string; value: string } | null, notice: NoticeBody, options: {
  signal: AbortSignal; tries?: number; stillAllowed?: () => boolean; allowed?: ReadonlySet<string>;
}): Promise<AgentRemoteOutcome> {
  const allowed = options.allowed ?? allowedNoticeHosts();
  let url: URL;
  try { url = new URL(rawUrl); }
  catch { return { at: Date.now(), outcome: 'refused' }; }
  const body = JSON.stringify(notice);
  const tries = options.tries ?? NOTICE_BACKOFF_MS.length + 1;
  let last: AgentRemoteOutcome = { at: Date.now(), outcome: 'failed' };
  for (let attempt = 0; attempt < tries; attempt++) {
    if (attempt > 0) {
      const wait = NOTICE_BACKOFF_MS[Math.min(attempt - 1, NOTICE_BACKOFF_MS.length - 1)]!;
      const aborted = await new Promise<boolean>(resolve => {
        if (options.signal.aborted) return resolve(true);
        const timer = setTimeout(() => { options.signal.removeEventListener('abort', stop); resolve(false); }, wait);
        const stop = () => { clearTimeout(timer); resolve(true); };
        options.signal.addEventListener('abort', stop, { once: true });
      });
      if (aborted) return last;
    }
    if (options.signal.aborted || options.stillAllowed?.() === false) return last;
    const { retry, ...outcome } = await post(url, headerLine, body, `${notice.access}:${notice.cursor}`, allowed, options.signal);
    last = outcome;
    if (!retry) return last;
  }
  return last;
}
