import type { ServerWebSocket } from 'bun';
import type { Channel, RpcEventName, RpcEvents, ThreadId } from '@boite/contracts';
import { AGENT_REMOTE_ROUTE, AGENT_TRIGGER_WEBHOOK_ROUTE, FILE_ROUTE, RPC_MAX_FRAME_BYTES, RPC_PATH, RpcCloseCode, VIEW_ROUTE, SUBSCRIBED_EVENTS, agentHearsEvent } from '@boite/contracts';
import { timingSafeEqual } from 'node:crypto';
import { existsSync, statSync } from 'node:fs';
import type { BlockList } from 'node:net';
import { networkInterfaces } from 'node:os';
import { dirname, join } from 'node:path';
import { eventThreadId, type BroadcastOptions, type EventPayload } from './bus.ts';
import { mayReceiveEvent } from './access.ts';
import type { Core } from './core.ts';
import { messageOf, RpcFailure } from './errors.ts';
import { JOIN_ROUTE } from './group.ts';
import { CONTACT_JOIN_ROUTE, CONTACT_LINK_ROUTE } from './contacts/store.ts';
import { lanRequestAllowed } from './contacts/lan.ts';
import type { ContactSocketData } from './contacts/link-hello.ts';
import { LAZY_MCP_ROUTE } from './mcp/lazy.ts';
import { tailnetAddress } from './group/addresses.ts';
import { encryptedLink, hostName, isLoopbackAddress, isLoopbackHost, localHealthProbe, RELAYED_LINK_HEADER } from './server/peer.ts';
import { parseRelayPath, RelayHub, type RelaySocketData } from './group/relay.ts';
import { browserStreamMessage, browserStreamOpened, browserStreamRequest, type StreamSocketData } from './server/browser-stream.ts';
import { isAllowedOrigin, readableImage, SHELL_ORIGINS } from './server/origin.ts';
import type { Connection } from './router.ts';
import type { EventFrames, SocketData } from './server/connection.ts';
import { OUTBOUND_MAX_BUFFERED_BYTES, ServerConnection } from './server/connection.ts';
import { summaryRowSender } from './server/load-rows.ts';
import { clientField, logConnectionClosed } from './server/connection-log.ts';
import { handleFrame, isLivenessHello, refuseFrame } from './server/frame.ts';
import { authenticateToken } from './server/hello.ts';
import { FrameQueue } from './server/frame-queue.ts';
import { requiresThreadSubscription } from './server/event-scope.ts';
import { externalAddresses, NetworkWatch, ownerPresent } from './network-watch.ts';
import { extraNetwork } from './server/extra-listeners.ts';
import { staticFile } from './server/static-ui.ts';
import { Refusals } from './server/refusals.ts';
import { forwardedSender, TrustedProxies } from './server/trusted-proxies.ts';
import { ticketedFile, viewPage } from './server/tickets.ts';
export { ServerConnection } from './server/connection.ts';
export { isAllowedOrigin } from './server/origin.ts';
export { encryptedLink, isLoopbackAddress, isLoopbackHost } from './server/peer.ts';

const DEFAULT_HELLO_TIMEOUT_MS = 5000;
/** A hello is a few hundred bytes; nothing larger is parsed from a socket nobody has authenticated. */
const PREAUTH_FRAME_MAX_BYTES = 64 * 1024;
/**
 * Sockets from other machines waiting for their hello at once. A real client
 * spends milliseconds there, so this only bounds a peer opening them by the
 * thousand. The owner's own machine is never counted, so no peer can lock the
 * shell or an agent out of the core by holding every place.
 */
const PREAUTH_SOCKETS_MAX = 32;
/** The same bound per LAN address, so one host cannot hold every place from the others. */
const PREAUTH_SOCKETS_PER_ADDRESS = 8;
/**
 * Seconds an HTTP connection may sit without a byte either way. No route here
 * holds a request open: the coordination POST answers at once, and a ticketed
 * file a paused video stops reading is fetched again by `Range`.
 */
const HTTP_IDLE_TIMEOUT_S = 60;
/** Scheduler snapshots replace each other; turn and message events still go out immediately. */
const SCHEDULER_WINDOW_MS = 16;

/**
 * The UI build. `packages/core/src` and `packages/core/dist` are the same depth,
 * so `../../ui/dist` is `packages/ui/dist` from either; a compiled core has no
 * repository above it and carries the build in a `ui` directory next to itself.
 */
function resolveUiDist(): string {
  const explicit = process.env.BOITE_UI_DIR;
  if (explicit) {
    if (!existsSync(join(explicit, 'index.html'))) throw new Error(`BOITE_UI_DIR must contain index.html: ${explicit}`);
    return explicit;
  }
  const fromModule = join(import.meta.dir, '..', '..', 'ui', 'dist');
  if (existsSync(fromModule)) return fromModule;
  const besideExecutable = join(dirname(process.execPath), 'ui');
  return existsSync(besideExecutable) ? besideExecutable : fromModule;
}

export const UI_DIST = resolveUiDist();

export const PLACEHOLDER_HTML =
  '<!doctype html><meta charset="utf-8"><title>Boite core</title><p>Boite core is running; the UI is not built</p>';

export interface ServerOptions {
  core: Core;
  host?: string;
  port?: number;
  helloTimeoutMs?: number;
  /** How long a relayed client may leave its buffer unread before it is told to reconnect; `OUTBOUND_CONGESTION_TIMEOUT_MS` by default. */
  relayCongestionTimeoutMs?: number;
  /**
   * A core in a group may answer on this machine's tailnet address and its
   * private LAN addresses through listeners of their own
   * (`server/extra-listeners.ts`). `main` turns it on unless `--host` or
   * `--lan` chose the address; a test core never opens a port outside loopback.
   */
  tailnet?: boolean;
  /** The UI build to serve, `UI_DIST` unless a test harness names the one it built. */
  uiDir?: string;
}

export interface RunningServer {
  host: string;
  port: number;
  url: string;
  /** Sockets open now, relayed ones and the ones still saying hello included. */
  connections(): number;
  stop(): Promise<void>;
}

function envTimeout(): number | null {
  const raw = process.env.BOITE_HELLO_TIMEOUT_MS;
  if (raw === undefined || raw === '') return null;
  const parsed = Number(raw);
  return Number.isFinite(parsed) && parsed > 0 ? parsed : null;
}

/** The socket came from a page whose origin names the host it asked for, outside loopback: this machine is served there. */
function servedOrigin(core: Core, origin: string | null, host: string | null): void {
  if (origin === null || host === null || SHELL_ORIGINS.includes(origin)) return;
  try {
    const url = new URL(origin);
    if ((url.protocol !== 'https:' && url.protocol !== 'http:') || url.origin !== origin || url.host !== host.trim().toLowerCase()) return;
    if (isLoopbackHost(url.host)) return;
    core.group.servedFrom(origin);
  } catch {
    // Not an origin: nothing learned.
  }
}

/**
 * `encryptedLink` for a socket being upgraded, from this machine's interfaces
 * read once, now, so a new lease or adapter counts at once. The names it may
 * take as dialled over an encrypted hop: the tailnet address, and the public
 * address once it is HTTPS. The addresses a client reaches here in plain: all
 * of this machine's but the tailnet one, whose hop is WireGuard.
 */
function linkEncrypted(core: Core, address: string | null, headers: Headers): boolean {
  const interfaces = networkInterfaces();
  const tailnet = tailnetAddress(interfaces);
  const hosts = tailnet === null ? [] : [tailnet];
  try {
    const url = new URL(core.settings.get().publicUrl ?? '');
    if (url.protocol === 'https:') hosts.push(hostName(url.host));
  } catch { /* No address, or not one: nothing to trust. */ }
  return encryptedLink(address, headers.get('host'), headers.get('origin'), headers.get(RELAYED_LINK_HEADER), tailnet !== null, hosts, externalAddresses(() => interfaces).filter((own) => own !== tailnet));
}

/**
 * Who a stranger's request to a peer route is counted under, or null for one
 * never counted. Tailscale Funnel hands what it receives from the internet
 * over from loopback, marked `Tailscale-Funnel-Request` and with the sender in
 * `X-Forwarded-For`, both set by tailscaled whatever the sender wrote
 * (`contacts/funnel.ts`): those count under the sender. Other loopback
 * requests are this machine's own.
 *
 * `trusted`: the owner's reverse proxies (`server/trusted-proxies.ts`), passed
 * by the trigger webhook and remote MCP routes only. A request from one counts
 * under the right-most `X-Forwarded-For` entry that is not itself a trusted proxy.
 */
export function strangerAddress(address: string | null, headers: Pick<Headers, 'get'>, trusted: BlockList | null = null): string | null {
  const forwarded = forwardedSender(trusted, address, headers);
  if (forwarded !== null) return forwarded;
  if (address === null || !isLoopbackAddress(address)) return address;
  if (headers.get('tailscale-funnel-request') !== '?1') return null;
  return headers.get('x-forwarded-for')?.split(',').pop()?.trim() || 'funnel';
}

/**
 * What a socket waiting for hello is counted under: null for the owner's own
 * machine, which is never counted, else the peer address. The address comes
 * from the TCP connection and cannot be forged; a local tunnel or proxy
 * connects from loopback too but forwards a public `Host`, so its peers are
 * counted, all under the one loopback address.
 */
export function preauthPeer(address: string | null, host: string | null): string | null {
  if (isLoopbackAddress(address) && isLoopbackHost(host)) return null;
  return address ?? 'unknown';
}

/**
 * Why a socket from `peer` may not wait for its hello beside the `waiting`
 * ones, or null when it may. Peers behind a local tunnel share the loopback
 * address, which says nothing about who they are, so only the total bounds them.
 */
export function preauthRefusal(waiting: Iterable<string>, peer: string): string | null {
  let total = 0;
  let same = 0;
  for (const other of waiting) {
    total += 1;
    if (other === peer) same += 1;
  }
  if (total >= PREAUTH_SOCKETS_MAX) return `${total} sockets from other machines are already waiting for their hello`;
  if (!isLoopbackAddress(peer) && same >= PREAUTH_SOCKETS_PER_ADDRESS) {
    return `${same} sockets from ${peer} are already waiting for their hello`;
  }
  return null;
}

const IMMUTABLE_FOR_A_YEAR = 'public, max-age=31536000, immutable';
/**
 * Fonts and icons keep their names from one build to the next, so they cannot
 * be immutable. A day fresh, then a week served stale while the browser
 * revalidates: a font swapped in a release shows at most a day late, and the
 * revalidation is a 304.
 */
const FRESH_FOR_A_DAY = 'public, max-age=86400, stale-while-revalidate=604800';

/**
 * What the PWA's service worker needs from the host that serves it. Vite's
 * files under `/assets/` carry their content hash in their name, so the name
 * is the version and a phone never fetches one twice. The shell, the worker
 * and the manifest decide what the next load caches, so all three are
 * revalidated every time; `Service-Worker-Allowed` is what lets `/sw.js` claim
 * the whole origin rather than its own directory. Fonts and icons are fresh
 * for a day: a phone on the LAN has no service worker, since plain http is not
 * a secure context, and would otherwise fetch the default faces on every load.
 * Everything else keeps the headers `Bun.file` gives it.
 */
function cacheHeaders(pathname: string): Record<string, string> {
  if (pathname.startsWith('/assets/')) return { 'cache-control': IMMUTABLE_FOR_A_YEAR };
  if (pathname === '/sw.js') return { 'cache-control': 'no-cache', 'service-worker-allowed': '/' };
  if (pathname === '/' || pathname === '/index.html') return { 'cache-control': 'no-cache', ...NO_FOREIGN_FRAMES };
  if (pathname === '/manifest.webmanifest') return { 'cache-control': 'no-cache' };
  if (pathname.startsWith('/fonts/') || pathname.startsWith('/icons/')) return { 'cache-control': FRESH_FOR_A_DAY };
  return {};
}

/**
 * The page is the owner's whole UI, so no other site may frame it and lay a
 * decoy over Allow or Revoke. Ticketed files keep no such header: the panel
 * frames them, from the same origin in a browser.
 */
const NO_FOREIGN_FRAMES = {
  'content-security-policy': "frame-ancestors 'self'",
  'x-frame-options': 'SAMEORIGIN',
} as const;

const ENCODINGS: readonly { token: string; suffix: string }[] = [
  { token: 'br', suffix: '.br' },
  { token: 'gzip', suffix: '.gz' },
];

/** The codings an `Accept-Encoding` value accepts. `br;q=0` names a coding to refuse it, so an entry at zero is not accepted. */
export function acceptedEncodings(acceptEncoding: string | null): string[] {
  return (acceptEncoding ?? '').toLowerCase().split(',').flatMap((entry) => {
    const [token = '', ...params] = entry.split(';').map((piece) => piece.trim());
    const quality = params.find((param) => param.startsWith('q='));
    return quality !== undefined && Number(quality.slice(2)) === 0 ? [] : [token];
  });
}

/**
 * The validators of the exact file sent, read at each request: the size and
 * the modification time, with the coding in the tag so the `.br` and the `.gz`
 * of one file never answer for each other. Stating the file every time costs
 * one system call and means a build replaced under a running core is never
 * answered with a 304 for the old one.
 */
function validators(path: string, coding: string | null): { etag: string; lastModified: string; modifiedSeconds: number } {
  const stats = statSync(path);
  const modifiedSeconds = Math.floor(stats.mtimeMs / 1000);
  return {
    etag: `"${stats.size.toString(36)}-${Math.floor(stats.mtimeMs).toString(36)}${coding === null ? '' : `-${coding}`}"`,
    lastModified: new Date(modifiedSeconds * 1000).toUTCString(),
    modifiedSeconds,
  };
}

/** RFC 9110: `If-None-Match` decides when present (weak comparison), `If-Modified-Since` only without it. */
function notModified(conditions: Pick<Headers, 'get'> | undefined, etag: string, modifiedSeconds: number): boolean {
  if (conditions === undefined) return false;
  const match = conditions.get('if-none-match');
  if (match !== null) {
    return match.split(',').some((tag) => {
      const trimmed = tag.trim();
      return trimmed === '*' || trimmed.replace(/^W\//, '') === etag;
    });
  }
  const since = conditions.get('if-modified-since');
  if (since === null) return false;
  const time = Date.parse(since);
  return Number.isFinite(time) && modifiedSeconds <= Math.floor(time / 1000);
}

/**
 * The UI build compresses its own text files (`packages/ui/vite.config.ts`),
 * so the core never deflates anything: it hands out the file the browser says
 * it can read. A browser only offers `br` on https, so a phone on the LAN gets
 * the `.gz`. `Vary` keeps a cache between the two from mixing them up. Every
 * answer outside `/assets/` carries an `ETag` and a `Last-Modified` of the
 * variant sent, so a revalidation of the shell, the worker or a font is a
 * bodiless 304.
 */
export function staticResponse(file: string, pathname: string, acceptEncoding: string | null, conditions?: Pick<Headers, 'get'>): Response {
  const accepted = acceptedEncodings(acceptEncoding);
  let sent = file;
  let coding: string | null = null;
  for (const { token, suffix } of ENCODINGS) {
    if (!accepted.includes(token)) continue;
    const candidate = file + suffix;
    if (!existsSync(candidate)) continue;
    sent = candidate;
    coding = token;
    break;
  }
  const headers: Record<string, string> = { ...cacheHeaders(pathname), vary: 'accept-encoding' };
  // A hashed asset is immutable, its name is its version: a validator would be about 70 bytes on every one, never used.
  if (!pathname.startsWith('/assets/')) {
    const { etag, lastModified, modifiedSeconds } = validators(sent, coding);
    headers.etag = etag;
    headers['last-modified'] = lastModified;
    if (notModified(conditions, etag, modifiedSeconds)) return new Response(null, { status: 304, headers });
  }
  if (coding === null) return new Response(Bun.file(file), { headers });
  return new Response(Bun.file(sent), { headers: { ...headers, 'content-type': Bun.file(file).type, 'content-encoding': coding } });
}

/**
 * A project's cards go where `todos.list` would answer: the owner, and an agent
 * whose thread belongs to that project. A paired device has no todo method, so
 * it gets no todo event either.
 */
function mayReadTodos(core: Core, connection: Connection, projectId: string): boolean {
  const identity = connection.identity;
  // A paired device reads every todo list as the owner does; a plugin hears todos.updated only with `todos.read`.
  if (identity.principal === 'owner' || identity.principal === 'session' || identity.principal === 'plugin') return true;
  if (identity.principal !== 'agent' || identity.threadId === null) return false;
  try {
    return core.threads.require(identity.threadId).projectId === projectId;
  } catch {
    // The thread went away while its agent was still connected.
    return false;
  }
}

/**
 * `core.shutdown` for a caller with no WebSocket: the desktop shell before it
 * hands its files to the installer, the installer itself, and a shell that
 * found an older core than itself. Only the core token opens it, only through
 * a loopback name, so a proxy on this machine forwarding a public name cannot
 * reach it. The answer is 202: the process drains and exits after it.
 */
export const SHUTDOWN_PATH = '/shutdown';
export const IDLE_SHUTDOWN_PATH = '/shutdown-if-idle';
/** Stops without waiting for idle and hands the running turns to the next core. */
export const HANDOFF_SHUTDOWN_PATH = '/shutdown-for-update';

function sameToken(given: string, expected: string): boolean {
  const a = Buffer.from(given);
  const b = Buffer.from(expected);
  return a.length === b.length && timingSafeEqual(a, b);
}

export function shutdownResponse(core: Core, request: Request, mode: 'now' | 'idle' | 'handoff' = 'now'): Response {
  if (request.method !== 'POST') return new Response('POST only', { status: 405, headers: { allow: 'POST' } });
  if (!isLoopbackHost(request.headers.get('host'))) {
    return new Response('shutdown is only served on a loopback name', { status: 403 });
  }
  const header = request.headers.get('authorization') ?? '';
  const token = header.startsWith('Bearer ') ? header.slice('Bearer '.length) : '';
  if (token === '' || !sameToken(token, core.token)) {
    return new Response('shutdown needs "Authorization: Bearer <core token>" from core.json', { status: 401 });
  }
  if (mode !== 'now' && new URL(request.url).searchParams.get('pid') !== String(process.pid)) {
    return new Response('pid must name this core process', { status: 412 });
  }
  if (mode === 'handoff') {
    if (core.requestHandoffShutdown() === 'unsupported') return new Response('this embedded core has no process to stop', { status: 501 });
  } else if (mode === 'idle') {
    const admission = core.requestIdleShutdown();
    if (admission === 'busy') return new Response('active work prevents installation; retry after it finishes', { status: 409 });
    if (admission === 'unsupported') return new Response('this embedded core has no process to stop', { status: 501 });
  } else if (!core.requestShutdown(true)) return new Response('this embedded core has no process to stop', { status: 501 });
  return Response.json({ ok: true, pid: process.pid }, { status: 202 });
}

/**
 * The ports a core with none of its own tries first, ten per channel so an
 * installed app and a development core sit side by side. They are below
 * 49152: Windows lends 49152 to 65535 to outgoing connections and Hyper-V
 * reserves blocks of it at boot, so a random port from there can be taken by
 * the next start, and every phone paired with the old one is lost.
 */
export const PREFERRED_PORTS: Record<Channel, readonly number[]> = {
  stable: Array.from({ length: 10 }, (_, index) => 7337 + index),
  dev: Array.from({ length: 10 }, (_, index) => 7347 + index),
};

/**
 * The server of a core started from `main.ts`. A `--port` the operator named is
 * the only one tried, and a taken one is a loud error: a reverse proxy points
 * at it. Otherwise the port the previous run of this data directory bound, so a
 * paired phone and an installed PWA keep their origin across a restart, then
 * the channel's preferred ports, then a random one; a move is said in the log.
 */
export function startServerOnStickyPort(
  options: ServerOptions & { explicitPort: boolean; previousPort: number | null; preferredPorts?: readonly number[] },
): RunningServer {
  const { explicitPort, previousPort, preferredPorts = PREFERRED_PORTS[options.core.channel], ...server } = options;
  if (explicitPort) return startServer(server);
  const candidates = [...new Set([...(previousPort === null ? [] : [previousPort]), ...preferredPorts])];
  let last: unknown = null;
  for (const port of candidates) {
    try {
      const started = startServer({ ...server, port });
      if (previousPort !== null && port !== previousPort) server.core.log('warn', `port ${previousPort} of the previous run is taken, listening on ${port}`, { source: 'startup', event: 'startup.port-fallback', data: { previousPort, port } });
      return started;
    } catch (error) {
      last = error;
      if (port === previousPort) server.core.log('warn', `port ${previousPort} of the previous run is taken (${messageOf(error)})`, { source: 'startup', event: 'startup.port-taken', data: { previousPort } });
    }
  }
  // The last refusal is named: a host that cannot be bound fails every port the same way, which "taken" would hide.
  // The bound port is logged, not the 0 asked for; a host no port accepts is logged before it throws.
  let started: RunningServer;
  try { started = startServer({ ...server, port: 0 }); }
  catch (error) {
    server.core.log('warn', `ports ${candidates.join(', ')} refused the server (${messageOf(last)}), and so did any other port`, { source: 'startup', event: 'startup.port-fallback', data: { previousPort, port: null } });
    throw error;
  }
  server.core.log('warn', `ports ${candidates.join(', ')} refused the server (${messageOf(last)}), listening on ${started.port}`, { source: 'startup', event: 'startup.port-fallback', data: { previousPort, port: started.port } });
  return started;
}

export function startServer(options: ServerOptions): RunningServer {
  const core = options.core;
  const host = options.host ?? '127.0.0.1';
  const helloTimeoutMs = options.helloTimeoutMs ?? envTimeout() ?? DEFAULT_HELLO_TIMEOUT_MS;
  const uiDir = options.uiDir ?? UI_DIST;
  const connections = new Set<ServerConnection>();
  const helloTimers = new Map<ServerConnection, ReturnType<typeof setTimeout>>();
  // Owner windows hear when this machine's addresses change, and the group's own addresses and tailnet listener follow at once.
  const network = new NetworkWatch({ live: () => connections.size > 0, wanted: () => ownerPresent(connections), changed: (addresses) => { core.bus.emit('network.changed', { addresses }); core.group.relisten(true); } });
  /** The counted peer of each open socket from another machine, until it closes. */
  const peers = new Map<ServerConnection, string>();
  function* waitingPeers(): Generator<string> {
    for (const [connection, peer] of peers) if (!connection.authenticated) yield peer;
    // A relayed socket waits for its hello under the same bounds.
    yield* relays.waitingPeers();
  }
  const frames = new Set<Promise<void>>();
  const incoming = new FrameQueue((connection, raw, signal) => handleFrame(core, connection, raw, signal), {
    refuse: refuseFrame,
    warn: message => core.logs.record('warn', message, { source: 'rpc', event: 'rpc.detached-refused' }),
  });
  const peerRequests = new Set<Promise<Response>>();
  const refusals = new Refusals();
  const proxies = new TrustedProxies(() => ({ setting: core.settings.get().trustedProxies, env: process.env.BOITE_TRUSTED_PROXIES }), message => core.log('warn', message));
  // A client of this machine carried to another member of its group: its key here, never an agent's, opens the way.
  const relays = new RelayHub(core, (credential) => {
    if (typeof credential !== 'string') {
      // A device of the group carried to another member: its signature for this machine, never one made for another.
      try {
        return { sessionId: core.group.clients.authenticateDevice(credential, { name: 'pwa', version: '' }).sessionId };
      } catch (error) {
        if (error instanceof RpcFailure && (error.data as { reason?: string } | undefined)?.reason === 'device-revoked') return { revocation: error.toError() };
        return null;
      }
    }
    const identity = authenticateToken(core, credential);
    return identity === null || identity.principal === 'agent' || identity.principal === 'plugin' ? null : { sessionId: identity.sessionId };
  }, { helloTimeoutMs, helloMaxBytes: PREAUTH_FRAME_MAX_BYTES, congestionTimeoutMs: options.relayCongestionTimeoutMs });
  core.relays = relays;
  let stopping = false;

  // One set of handlers for every address the core answers on: the sockets,
  // the hello bounds and the broadcast are the core's, not a listener's.
  // `contactsOnly`: a private address opened for a local network contact alone answers its routes, from private addresses only.
  const serve = (hostname: string, bind: number, contactsOnly?: () => boolean) => Bun.serve<SocketData | RelaySocketData | ContactSocketData | StreamSocketData>({
    hostname,
    port: bind,
    // HTTP only: the websocket block below keeps Bun's own 120 s and its pings.
    idleTimeout: HTTP_IDLE_TIMEOUT_S,

    fetch(request, self) {
      if (stopping) return new Response('core stopping', { status: 503 });
      const url = new URL(request.url);
      if (contactsOnly?.() === true && (core.policy.networkOff('lan') || !lanRequestAllowed(url.pathname, self.requestIP(request)?.address ?? null))) return new Response('not found', { status: 404 });
      const webhook = url.pathname.startsWith(AGENT_TRIGGER_WEBHOOK_ROUTE);
      if (webhook || url.pathname.startsWith(AGENT_REMOTE_ROUTE)) {
        if (core.stopping) return new Response('core stopping', { status: 503 });
        const peer = self.requestIP(request)?.address ?? null;
        const stranger = strangerAddress(peer, request.headers, proxies.list());
        const answered = stranger === null ? () => undefined : refusals.begin(stranger);
        if (answered === null) return new Response('too many refused requests from this address', { status: 429 });
        const answer = webhook
          ? core.workforce.triggers.http(request, url.pathname.slice(AGENT_TRIGGER_WEBHOOK_ROUTE.length), stranger ?? peer ?? 'unknown')
          : core.workforce.remote.http(request, url.pathname.slice(AGENT_REMOTE_ROUTE.length));
        const response = answer.then((answer) => {
          answered(answer.status === 400 || answer.status === 401 || answer.status === 404 || answer.status === 405 || answer.status === 408 || answer.status === 413
            ? 403
            : answer.status === 429 && answer.headers.has('retry-after') ? 200 : answer.status);
          return answer;
        }, (error: unknown) => {
          answered(403);
          throw error;
        });
        peerRequests.add(response);
        void response.finally(() => peerRequests.delete(response)).catch(() => undefined);
        return response;
      }

      if (url.pathname === '/agent-messages' || url.pathname === JOIN_ROUTE || url.pathname === CONTACT_JOIN_ROUTE) {
        if (core.stopping) return new Response('core stopping', { status: 503 });
        // A stranger's requests are counted against its address from the moment they arrive, before any body is read.
        const address = strangerAddress(self.requestIP(request)?.address ?? null, request.headers);
        const answered = address === null ? () => undefined : refusals.begin(address);
        if (answered === null) return new Response('too many refused requests from this address', { status: 429 });
        const named = request.headers.get('x-boite-peer') ?? '';
        const response = (url.pathname === JOIN_ROUTE ? core.group.http(request) : url.pathname === CONTACT_JOIN_ROUTE ? core.contacts.http(request) : core.coordination.http(request)).then((answer) => {
          // Served means the signature of the machine the request names was checked: that address is this member's.
          answered(answer.status, named);
          return answer;
        }, (error: unknown) => {
          answered(403);
          throw error;
        });
        peerRequests.add(response);
        void response.finally(() => peerRequests.delete(response)).catch(() => undefined);
        return response;
      }

      // A contact's core keeps this socket open: this core's requests to it go down it (contacts/store.ts).
      if (url.pathname === CONTACT_LINK_ROUTE) {
        if (core.stopping) return new Response('core stopping', { status: 503 });
        const address = strangerAddress(self.requestIP(request)?.address ?? null, request.headers);
        const answered = address === null ? () => undefined : refusals.begin(address);
        if (answered === null) return new Response('too many refused requests from this address', { status: 429 });
        const verdict = core.contacts.hello(request);
        if (verdict instanceof Response) {
          answered(verdict.status);
          return verdict;
        }
        if (self.upgrade(request, { data: { contact: verdict } })) {
          answered(200, verdict.coreId);
          return undefined;
        }
        answered(400);
        return new Response('expected a websocket upgrade', { status: 400 });
      }

      if (url.pathname === '/health') {
        const details = localHealthProbe(self.requestIP(request)?.address ?? null, request.headers) ?
          { version: core.version, pid: process.pid, bundleHash: core.bundleHash } : {};
        return Response.json({ ok: true, ...details }, { headers: { 'cache-control': 'no-store' } });
      }

      if (url.pathname === SHUTDOWN_PATH) return shutdownResponse(core, request);
      if (url.pathname === IDLE_SHUTDOWN_PATH) return shutdownResponse(core, request, 'idle');
      if (url.pathname === HANDOFF_SHUTDOWN_PATH) return shutdownResponse(core, request, 'handoff');

      // An agent session's MCP servers, behind its thread's token (mcp/lazy.ts).
      if (url.pathname.startsWith(LAZY_MCP_ROUTE)) {
        if (core.stopping) return new Response('core stopping', { status: 503 });
        return core.lazyMcp.http(request, url.pathname.slice(LAZY_MCP_ROUTE.length), () => self.timeout(request, 0));
      }

      // What this machine trusts of its own accord: itself, the shell, and the addresses its owner gave it.
      const ownOrigin = (origin: string | null): boolean => isAllowedOrigin(origin, self.port ?? 0, hostname)
        || (origin !== null && (core.settings.get().browserOrigins?.includes(origin) === true || origin === core.settings.get().publicUrl));
      // A page served by one machine of the group opens its socket on the others.
      const allowedOrigin = (origin: string | null): boolean => ownOrigin(origin) || (origin !== null && core.group.allowsOrigin(origin));

      if (url.pathname.startsWith(`${FILE_ROUTE}/`)) {
        if (request.method !== 'GET') return new Response('method not allowed', { status: 405 });
        return ticketedFile(core, url.pathname.slice(FILE_ROUTE.length + 1), request.headers.get('range'))
          .then(response => readableImage(response, request, allowedOrigin));
      }

      if (url.pathname.startsWith(`${VIEW_ROUTE}/`)) {
        if (request.method !== 'GET') return new Response('method not allowed', { status: 405 });
        return viewPage(core, url.pathname.slice(VIEW_ROUTE.length + 1), acceptedEncodings(request.headers.get('accept-encoding')).includes('gzip'));
      }

      const relayed = parseRelayPath(url.pathname);
      if (relayed !== null) {
        if (core.stopping) return new Response('core stopping', { status: 503 });
        return relays.http(request, relayed).then((answer) => {
          if (answer !== null) return relayed.rest.startsWith(`${FILE_ROUTE}/`) ? readableImage(answer, request, allowedOrigin) : answer;
          const origin = request.headers.get('origin');
          if (!allowedOrigin(origin)) {
            core.log('warn', `refused a relayed websocket from origin ${origin === null ? '(none)' : clientField(origin, 100)}`, { source: 'connections', event: 'connection.origin-refused' });
            return new Response('forbidden origin', { status: 403 });
          }
          // A stream of browser frames: the other member checks its ticket, and no socket is upgraded for one it refuses.
          if (relayed.rest !== RPC_PATH) {
            return relays.stream(relayed).then((stream) => {
              if (stream === null) return new Response('not found', { status: 404 });
              if (self.upgrade(request, { data: { relay: stream } })) return undefined;
              stream.close(1000);
              return new Response('expected a websocket upgrade', { status: 400 });
            });
          }
          const peer = preauthPeer(self.requestIP(request)?.address ?? null, request.headers.get('host'));
          const refusal = peer === null ? null : preauthRefusal(waitingPeers(), peer);
          if (refusal !== null) {
            core.log('warn', `refused a relayed websocket: ${refusal}`, { source: 'connections', event: 'connection.preauth-refused' });
            return new Response('too many connections waiting for hello', { status: 503 });
          }
          const encrypted = linkEncrypted(core, self.requestIP(request)?.address ?? null, request.headers);
          const pipe = relays.pipe(relayed.coreId, peer, !isLoopbackHost(request.headers.get('host')), encrypted);
          if (self.upgrade(request, { data: { relay: pipe } })) return undefined;
          pipe.close(1000);
          return new Response('expected a websocket upgrade', { status: 400 });
        });
      }

      // A viewer's browser frames, on a socket of their own (`server/browser-stream.ts`).
      const stream = browserStreamRequest(core, url, request, allowedOrigin);
      if (stream) return stream instanceof Response ? stream : self.upgrade(request, { data: stream }) ? undefined : new Response('expected a websocket upgrade', { status: 400 });
      if (url.pathname === RPC_PATH) {
        const origin = request.headers.get('origin');
        if (!allowedOrigin(origin)) {
          core.log('warn', `refused a websocket from origin ${origin === null ? '(none)' : clientField(origin, 100)}`, { source: 'connections', event: 'connection.origin-refused' });
          return new Response('forbidden origin', { status: 403 });
        }
        const peer = preauthPeer(self.requestIP(request)?.address ?? null, request.headers.get('host'));
        const refusal = peer === null ? null : preauthRefusal(waitingPeers(), peer);
        if (refusal !== null) {
          core.log('warn', `refused a websocket: ${refusal}`, { source: 'connections', event: 'connection.preauth-refused' });
          return new Response('too many connections waiting for hello', { status: 503 });
        }
        // A page of this machine, at an origin it trusts itself and that names the host the socket asked for:
        // this machine is served there, and the others of its group accept that origin from now on. Learned
        // before any hello, so a phone's first page, which holds no key yet, already opens the way to the others.
        const connection = new ServerConnection(core, !isLoopbackHost(request.headers.get('host')));
        connection.encrypted = linkEncrypted(core, self.requestIP(request)?.address ?? null, request.headers);
        if (self.upgrade(request, { data: { connection, peer } })) {
          // A page of this machine, at an origin it trusts itself and that names the host the socket asked for:
          // this machine is served there, and the others of its group accept that origin from now on. Learned at
          // the upgrade, before any hello, so a phone's first page, which holds no key yet, already opens the way.
          if (ownOrigin(origin)) servedOrigin(core, origin, request.headers.get('host'));
          return undefined;
        }
        return new Response('expected a websocket upgrade', { status: 400 });
      }

      const file = staticFile(uiDir, url.pathname);
      if (file !== null) return staticResponse(file, url.pathname, request.headers.get('accept-encoding'), request.headers);
      if (url.pathname === '/') {
        return new Response(PLACEHOLDER_HTML, { headers: { 'content-type': 'text/html; charset=utf-8', ...NO_FOREIGN_FRAMES } });
      }
      return new Response('not found', { status: 404 });
    },

    websocket: {
      // The shared compressor, no window kept between frames. Bun 1.4.2's
      // per-socket window (`dedicated`, or any size) was measured on
      // 2026-09-19 and does no matching inside a frame: a 30 KB `threads.list`
      // left at 20.9 KB, against 1.6 KB here. What a kept window would have
      // saved on small delta frames is won back by pacing them
      // (`ServerConnection.sendEvent`). Whether a frame is deflated at all is
      // the connection's call, in `ServerConnection.write`.
      perMessageDeflate: true,
      // Bun closes the socket on a larger frame before any handler sees it.
      // The contract derives the attachment total of a turn from this number,
      // and the UI refuses a larger frame before sending it.
      maxPayloadLength: RPC_MAX_FRAME_BYTES,
      // Bun drops a frame, and keeps the socket open, once this much waits
      // (16 MiB by default). The connections and relays close at their own
      // 32 MiB budget first, checked before each send, so nothing is dropped
      // below the limit the code enforces.
      backpressureLimit: OUTBOUND_MAX_BUFFERED_BYTES,

      open(socket) {
        if ('contact' in socket.data) {
          core.contacts.attach(socket.data.contact, socket);
          return;
        }
        if ('relay' in socket.data) {
          socket.data.relay.attach(socket as ServerWebSocket<RelaySocketData>);
          return;
        }
        if ('stream' in socket.data) { browserStreamOpened(core, socket as ServerWebSocket<StreamSocketData>); return; }
        const connection = socket.data.connection;
        connection.attach(socket as ServerWebSocket<SocketData>);
        connection.onClose(() => incoming.drop(connection));
        connections.add(connection);
        network.wake();
        if (socket.data.peer !== null) peers.set(connection, socket.data.peer);
        helloTimers.set(connection, setTimeout(() => {
          helloTimers.delete(connection);
          if (connection.authenticated) return;
          connection.close(RpcCloseCode.Unauthorized, 'hello timed out');
        }, helloTimeoutMs));
      },

      message(socket, raw) {
        if (stopping) return;
        if ('contact' in socket.data) {
          core.contacts.frame(socket.data.contact, raw);
          return;
        }
        if ('relay' in socket.data) {
          socket.data.relay.receive(raw);
          return;
        }
        if ('stream' in socket.data) { browserStreamMessage(socket.data, raw); return; }
        const connection = socket.data.connection;
        if (!connection.authenticated && raw.length > PREAUTH_FRAME_MAX_BYTES) {
          connection.close(RpcCloseCode.Unauthorized, 'hello frame too large');
          return;
        }
        const text = typeof raw === 'string' ? raw : raw.toString();
        // Hello remains immediate and bounded by the pre-auth frame limit, the liveness probe too.
        const frame = connection.authenticated && !isLivenessHello(text) ? incoming.enqueue(connection, text) : handleFrame(core, connection, text);
        frames.add(frame);
        void frame.catch((error: unknown) => core.log('error', messageOf(error))).finally(() => frames.delete(frame));
      },

      // Bun answers the pong itself. A guest's ping is its sign of life on a link with nothing to say.
      ping(socket) {
        if ('contact' in socket.data) core.contacts.heard(socket.data.contact, true);
      },

      drain(socket) {
        if ('contact' in socket.data || 'stream' in socket.data) return;
        if ('relay' in socket.data) socket.data.relay.drained();
        else socket.data.connection.drain();
      },

      close(socket, code, reason) {
        if ('contact' in socket.data) {
          core.contacts.detach(socket.data.contact);
          return;
        }
        if ('relay' in socket.data) {
          socket.data.relay.close(1000, 'client closed');
          return;
        }
        if ('stream' in socket.data) { socket.data.stream.handle?.closed(); return; }
        logConnectionClosed(core, socket.data.connection, code, reason);
        core.procs.unwatchResources(socket.data.connection.id);
        core.coordination.bridge.disconnect(socket.data.connection.id);
        core.browser.disconnect(socket.data.connection.id);
        core.terminals.disconnect(socket.data.connection.id);
        core.threads.focus.disconnect(socket.data.connection.id);
        void core.drafts.disconnect(socket.data.connection.id).catch(error => core.log('warn', `draft cleanup failed: ${String(error)}`));
        void core.attachmentUploads.disconnect(socket.data.connection.id).catch(error => core.log('warn', `attachment cleanup failed: ${String(error)}`));
        socket.data.connection.close(1000);
        clearTimeout(helloTimers.get(socket.data.connection));
        helloTimers.delete(socket.data.connection);
        connections.delete(socket.data.connection);
        peers.delete(socket.data.connection);
        core.group.presence.deviceChanged(socket.data.connection.identity.sessionId, false);
      },
    },
  });
  const server = serve(host, options.port ?? 0);

  const port = server.port ?? 0;
  core.setEndpoint(host, port);
  const extra = extraNetwork({
    host, port, enabled: options.tailnet === true, policy: core.policy, serve, stopping: () => stopping,
    log: (level, message) => core.log(level, message),
  });
  core.network = extra;
  // What a restart handed over starts once agents can reach this core. After
  // the caller's own setup: `main` writes `core.json` right behind this call.
  setTimeout(() => {
    if (stopping) return;
    core.scheduler.startupReady();
    core.threads.handoff.resume();
    // Give the installed provider list time to settle before resuming teams,
    // workflows and councils, each of which may use several providers.
    void core.providers.settle().finally(() => {
      if (stopping) return;
      // The children and steps the handoff cut go on with their conversations.
      core.delegation.resumeAfterRestart();
      core.workflows.resumeAfterRestart();
      core.council.resumeAfterRestart();
    });
    // Desktop-app plugins the owner left enabled, now that they have an address to reach.
    core.plugins.startApps();
    // Newer releases of installed recommended plugins, read a minute from now and every six hours.
    core.plugins.startUpdateChecks();
  }, 0);
  core.subscribers = {
    hasSubscribers(threadId: ThreadId): boolean {
      for (const connection of connections) {
        // Only a window counts: an agent or a desktop-app plugin following the
        // thread (B.O.T.S streams every thread at work) shows it to nobody.
        if (!connection.authenticated || connection.identity.principal === 'agent' || connection.identity.principal === 'plugin' || connection.clientName === 'plugin') continue;
        if (connection.subscriptions.has(threadId)) return true;
      }
      return false;
    },
    closeSession(sessionId: string): void {
      const code = core.group.clients.deviceSessionWasRevoked(sessionId) ? RpcCloseCode.DeviceRevoked : RpcCloseCode.Unauthorized;
      for (const connection of connections) {
        if (connection.identity.sessionId === sessionId) connection.close(code, 'session revoked');
      }
      relays.closeSession(sessionId, code === RpcCloseCode.DeviceRevoked);
    },
    sessionConnected: (sessionId: string): boolean => [...connections].some(c => c.authenticated && c.identity.sessionId === sessionId) || relays.hasSession(sessionId),
    closeAgents(threadId: ThreadId): void {
      for (const connection of connections) {
        const identity = connection.identity;
        if (identity.principal === 'agent' && identity.threadId === threadId) {
          connection.close(RpcCloseCode.Unauthorized, 'thread archived or removed');
        }
      }
    },
    closePlugin(pluginId: string): void { for (const c of connections) if (c.identity.principal === 'plugin' && c.identity.pluginId === pluginId) c.close(RpcCloseCode.Unauthorized, 'plugin token revoked'); },
    reveal(target): number {
      // Owner windows only: a paired phone or an agent has no window of the owner's
      // to raise, and a desktop-app plugin, often the caller itself, draws none of Boite's.
      let delivered = 0;
      for (const connection of connections) {
        if (!connection.authenticated || connection.identity.principal !== 'owner' || connection.clientName === 'plugin') continue;
        try { connection.sendEvent('ui.reveal', { target }); delivered += 1; } catch { /* closing */ }
      }
      return delivered;
    },
  };

  const broadcast = (name: RpcEventName, payload: EventPayload, options?: BroadcastOptions): void => {
    // These invalidations belong to explicit association watches, never the global bus.
    if (name === 'sharedProjects.changed') return;
    const scoped = requiresThreadSubscription(name);
    const threadId = eventThreadId(payload);
    // A child's question or permission is also for the windows that have its parent open:
    // children are no sidebar rows, so the parent is where the user meets them.
    const parentId = threadId !== null && (name.startsWith('question.') || name.startsWith('permission.'))
      ? core.journal.getThread(threadId)?.parentThreadId ?? null
      : null;
    // Agent conversations draw their hidden session's cards without opening
    // its transcript. They need both new questions and their resolution.
    const agentQuestion = threadId !== null && name.startsWith('question.') && !!core.journal.getThread(threadId)?.agentSessionId;
    const summaryRow = name === 'thread.load' || name === 'thread.progress' ? summaryRowSender(core, payload as RpcEvents[typeof name]) : null;
    // Serialized once per projection, not once per socket.
    const frames: EventFrames = new Map();
    const revisionFrames: EventFrames | undefined = options?.composerRevision ? new Map() : undefined;
    for (const connection of connections) {
      if (!connection.authenticated || connection.id === options?.excludeConnection) continue;
      if (!mayReceiveEvent(name, connection, payload)) continue;
      if (connection.identity.principal === 'agent' && !agentHearsEvent(name, payload, connection.identity.threadId, id => core.journal.getThread(id)?.projectId ?? null)) continue;
      const templateChange = name === 'workflows.changed' && (payload as RpcEvents['workflows.changed']).templatesProjectId !== undefined;
      if (SUBSCRIBED_EVENTS.has(name) && !templateChange && !connection.subscriptions.has(threadId ?? '')) continue;
      if (scoped && !agentQuestion && (threadId === null || !(connection.subscriptions.has(threadId) || (parentId !== null && connection.subscriptions.has(parentId))))) continue;
      // The whole activity, loop history included, is for the clients that have
      // that thread open; an agent socket still gets its own thread's.
      if (name === 'thread.activity' && connection.identity.principal !== 'agent' && (threadId === null || !connection.subscriptions.has(threadId))) continue;
      if (name === 'todos.updated' && !mayReadTodos(core, connection, (payload as RpcEvents['todos.updated']).projectId)) continue;
      if (name === 'todos.updated' && connection.identity.principal === 'agent' && connection.identity.threadId === null) continue;
      // A shell's bytes go to the windows that attached it. Its exit still goes to every owner window: one
      // that lays the pane out without having attached it, a background tab say, drops the pane then.
      if (name === 'terminal.output' && !core.terminals.watches((payload as RpcEvents['terminal.output']).id, connection.id)) continue;
      if ((name === 'thread.load' || name === 'thread.progress') && summaryRow && !connection.accepts.has(name)) { summaryRow(connection); continue; }
      if (options?.composerRevision && connection.accepts.has('composer.revision') && mayReceiveEvent('composer.revision', connection)) {
        connection.sendEvent('composer.revision', options.composerRevision, revisionFrames);
        continue;
      }
      connection.sendEvent(name, payload, frames);
    }
    if (name === 'terminal.exited') core.terminals.exitSent((payload as RpcEvents['terminal.exited']).id);
  };
  let pendingScheduler: RpcEvents['scheduler.updated'] | null = null;
  let schedulerTimer: ReturnType<typeof setTimeout> | null = null;
  const off = core.bus.onCommitted((name, payload, options) => {
    if (name !== 'scheduler.updated') {
      broadcast(name, payload, options);
      return;
    }
    // A thousand queued turns used to serialize and compress every intermediate
    // queue for every reader. Only the newest snapshot in this window is useful.
    pendingScheduler = payload as RpcEvents['scheduler.updated'];
    schedulerTimer ??= setTimeout(() => {
      schedulerTimer = null;
      const latest = pendingScheduler;
      pendingScheduler = null;
      if (latest !== null) broadcast('scheduler.updated', latest);
    }, SCHEDULER_WINDOW_MS);
  });

  core.group.start();
  core.contacts.start();

  return {
    host,
    port,
    url: core.baseUrl(),
    // Relayed sockets too, those still waiting for their hello included.
    connections: () => connections.size + relays.size,
    async stop(): Promise<void> {
      stopping = true;
      incoming.close();
      off();
      network.sleep();
      if (schedulerTimer !== null) clearTimeout(schedulerTimer);
      schedulerTimer = null;
      pendingScheduler = null;
      for (const timer of helloTimers.values()) clearTimeout(timer);
      helloTimers.clear();
      for (const connection of connections) connection.close(1001, 'core stopping');
      connections.clear();
      relays.closeAll();
      peers.clear();
      // Bun 1.3.11 never resolves server.stop() once a socket has been upgraded,
      // so the listener is closed without waiting on that promise.
      void server.stop(true);
      extra.close();
      await Promise.allSettled([...frames, ...peerRequests]);
    },
  };
}
