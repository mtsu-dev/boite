/*
 * Gmail read through Google's Gmail MCP server, the connector the owner signed
 * in under MCP Servers (mcp/oauth.ts holds its client and tokens, read-only
 * scope alone): `search_threads` lists recent mail, `get_message` reads one.
 * Loaded on the first check, never at core startup (mailboxes.ts).
 *
 * Errors name an HTTP status, a JSON-RPC code or a tool, never a value the
 * server sent: a mail's words must not reach a log as an error.
 */
import { AGENT_MAIL_TEXT_MAX, type AgentMailItem } from '@boite/contracts';
import { closeHttpMcp, mcpEventData, mcpFetch, McpSignInNeeded, readMcpBody, readMcpEvents } from '../../mcp/http.ts';
import type { HttpServer } from '../../mcp/registry.ts';

const PROTOCOL_VERSION = '2025-11-25';
const TIMEOUT_MS = 30_000;
/** Threads per page: the most `search_threads` gives. */
const PAGE_SIZE = 50;
const NAME_MAX = 200;
const ADDRESSES_MAX = 20;
const ATTACHMENTS_MAX = 20;
const ID = /^[0-9A-Za-z_-]{1,128}$/;
/** Labels whose mails never wake a mochi: spam, trash, drafts, chats and what the mailbox sent. */
const NEVER = ['SPAM', 'TRASH', 'DRAFT', 'SENT', 'CHAT'];

/**
 * `signIn`: the connector has no token to send; `busy`: rate limited, a
 * server error or no answer, worth a later try; `gone`: the mail is no more;
 * `failed`: anything else, tried again later too.
 */
export class GmailMcpError extends Error {
  constructor(readonly kind: 'signIn' | 'busy' | 'gone' | 'failed', message: string) {
    super(message);
    this.name = 'GmailMcpError';
  }
}

export interface GmailMail {
  item: AgentMailItem;
  labelIds: string[];
  /** In Gmail's Promotions: the `no-bulk` filter leaves it out. */
  bulk: boolean;
  /** When the mailbox received it, in ms since the epoch. */
  received: number;
}

/** A message a search listed: its id, its labels, and its date when the search gave one. */
export interface GmailListed { id: string; labelIds: string[]; date: number | null }

export interface GmailSearch {
  messages: GmailListed[];
  /** What Google withheld from the answer (`omittedContent`), by reason. */
  withheld: Record<string, number>;
}

/** A mail never delivered whatever the trigger's filter: spam, trash, a draft, a chat, or one the mailbox sent. */
export function neverDelivered(labelIds: readonly string[]): boolean {
  return labelIds.some(label => NEVER.includes(label));
}

function object(value: unknown): Record<string, unknown> {
  return value !== null && typeof value === 'object' && !Array.isArray(value) ? value as Record<string, unknown> : {};
}

function array(value: unknown): unknown[] { return Array.isArray(value) ? value : []; }

function strings(value: unknown): string[] { return array(value).filter((entry): entry is string => typeof entry === 'string'); }

function epoch(value: unknown): number | null {
  const number = typeof value === 'string' && /^\d{1,16}$/.test(value) ? Number(value) : typeof value === 'number' ? value : NaN;
  return Number.isFinite(number) && number > 0 ? number : null;
}

function dateOf(value: unknown): number | null {
  if (typeof value !== 'string') return null;
  const at = Date.parse(value);
  return Number.isFinite(at) ? at : null;
}

/** The JSON-RPC answer to `id` in a response, whether JSON or a stream of events. */
async function answerOf(response: Response, id: number): Promise<Record<string, unknown>> {
  const type = response.headers.get('content-type') ?? '';
  const pick = (value: unknown) => object(value).id === id ? object(value) : undefined;
  if (type.includes('application/json')) {
    const found = pick(JSON.parse(await readMcpBody(response)));
    if (found !== undefined) return found;
  } else if (type.includes('text/event-stream') && response.body) {
    const reader = readMcpEvents(response.body).getReader();
    try {
      while (true) {
        const next = await reader.read();
        if (next.done) break;
        const data = mcpEventData(next.value);
        const found = data ? pick(JSON.parse(data)) : undefined;
        if (found !== undefined) return found;
      }
    } finally { await reader.cancel().catch(() => undefined); }
  } else await response.body?.cancel().catch(() => undefined);
  throw new GmailMcpError('failed', 'the Gmail MCP server returned no JSON-RPC answer');
}

/** A tool's answer: its structured content, else the JSON of its first text. */
function toolData(result: Record<string, unknown>): Record<string, unknown> {
  if (Object.keys(object(result.structuredContent)).length > 0) return object(result.structuredContent);
  const first = array(result.content).map(object).find(part => part.type === 'text' && typeof part.text === 'string');
  if (first === undefined) return {};
  try { return object(JSON.parse(first.text as string)); } catch { return {}; }
}

/**
 * What a refusal's words say, read and never quoted: busy (try later), gone,
 * or `otherwise`. A tool that read one mail and refused it otherwise refuses
 * that mail for good, which then counts as gone rather than holding the queue.
 */
function refusalKind(text: string, otherwise: 'gone' | 'failed'): 'gone' | 'busy' | 'failed' {
  const words = text.slice(0, 2000);
  if (/RESOURCE_EXHAUSTED|UNAVAILABLE|DEADLINE_EXCEEDED|rate limit|quota|\b(429|500|502|503|504)\b/i.test(words)) return 'busy';
  return /NOT_FOUND|not found|\b404\b/i.test(words) ? 'gone' : otherwise;
}

/** One MCP session with the connector, opened on the first call and opened again after it ends. */
export class GmailMcp {
  #headers = new Headers();
  #ready: Promise<void> | null = null;
  #id = 0;

  constructor(readonly server: HttpServer, readonly signal: AbortSignal) {}

  async #rpc(method: string, params?: Record<string, unknown>): Promise<Record<string, unknown>> {
    const id = method.startsWith('notifications/') ? undefined : ++this.#id;
    const body = JSON.stringify({ jsonrpc: '2.0', ...(id !== undefined ? { id } : {}), method, ...(params !== undefined ? { params } : {}) });
    let response: Response;
    try {
      response = await mcpFetch(this.server, 'POST', this.#headers, AbortSignal.any([this.signal, AbortSignal.timeout(TIMEOUT_MS)]), body);
    } catch (error) {
      if (error instanceof McpSignInNeeded) throw new GmailMcpError('signIn', 'the Gmail connector has no access to send; its owner signs it in again');
      this.signal.throwIfAborted();
      throw new GmailMcpError('busy', `could not reach the Gmail MCP server (${error instanceof Error ? error.name : 'error'})`);
    }
    if (!response.ok) {
      await response.body?.cancel().catch(() => undefined);
      if (response.status === 404 && this.#headers.has('mcp-session-id')) {
        this.reset();
        throw new GmailMcpError('busy', 'the Gmail MCP session ended');
      }
      const hint = response.status === 403 ? ': the Gmail MCP API may be off in the Google Cloud project, or the access lacks the read scope' : '';
      throw new GmailMcpError(response.status === 429 || response.status >= 500 ? 'busy' : 'failed', `the Gmail MCP server answered HTTP ${response.status}${hint}`);
    }
    if (id === undefined) {
      await response.body?.cancel().catch(() => undefined);
      return {};
    }
    const session = response.headers.get('mcp-session-id');
    if (session !== null) this.#headers.set('mcp-session-id', session);
    let answer: Record<string, unknown>;
    try { answer = await answerOf(response, id); }
    catch (error) {
      if (error instanceof GmailMcpError) throw error;
      this.signal.throwIfAborted();
      throw new GmailMcpError('busy', `the Gmail MCP server's answer to ${method} did not arrive whole`);
    }
    if (answer.error !== undefined) {
      const error = object(answer.error);
      const kind = refusalKind(typeof error.message === 'string' ? error.message : '', 'failed');
      throw new GmailMcpError(kind, `the Gmail MCP server refused ${method} (JSON-RPC ${typeof error.code === 'number' ? error.code : 'error'}${kind === 'failed' ? '' : `, ${kind}`})`);
    }
    return object(answer.result);
  }

  #open(): Promise<void> {
    this.#ready ??= (async () => {
      const init = await this.#rpc('initialize', { protocolVersion: PROTOCOL_VERSION, capabilities: {}, clientInfo: { name: 'Boite', version: '1' } });
      if (typeof init.protocolVersion === 'string') this.#headers.set('mcp-protocol-version', init.protocolVersion);
      await this.#rpc('notifications/initialized');
    })().catch(error => {
      this.reset();
      throw error;
    });
    return this.#ready;
  }

  async #tool(name: string, args: Record<string, unknown>, otherwise: 'gone' | 'failed'): Promise<Record<string, unknown>> {
    await this.#open();
    let result: Record<string, unknown>;
    try { result = await this.#rpc('tools/call', { name, arguments: args }); }
    catch (error) {
      // A JSON-RPC refusal of this one call, not of the session: as the tool's own error.
      if (error instanceof GmailMcpError && error.kind === 'failed' && error.message.includes('JSON-RPC') && otherwise === 'gone') throw new GmailMcpError('gone', `${name} refused this mail`);
      throw error;
    }
    if (result.isError === true) {
      const kind = refusalKind(array(result.content).map(object).map(part => typeof part.text === 'string' ? part.text : '').join(' '), otherwise);
      throw new GmailMcpError(kind, `${name} answered an error (${kind})`);
    }
    return toolData(result);
  }

  /** The messages of the threads the query finds, at most `pages` pages, with what Google withheld. */
  async search(query: string, pages: number): Promise<GmailSearch> {
    const messages: GmailListed[] = [];
    const withheld: Record<string, number> = {};
    let pageToken: string | undefined;
    for (let page = 0; page < pages; page++) {
      const data = await this.#tool('search_threads', { query, pageSize: PAGE_SIZE, view: 'THREAD_VIEW_METADATA_ONLY', ...(pageToken !== undefined ? { pageToken } : {}) }, 'failed');
      for (const thread of array(data.threads)) {
        for (const entry of array(object(thread).messages).map(object)) {
          if (typeof entry.id === 'string' && ID.test(entry.id)) messages.push({ id: entry.id, labelIds: strings(entry.labelIds), date: dateOf(entry.date) });
        }
      }
      for (const entry of array(object(data.omittedContent).omittedReasonCounts).map(object)) {
        const count = entry.omittedCount;
        if (typeof count !== 'number' || !Number.isInteger(count) || count <= 0) continue;
        const reason = typeof entry.reason === 'string' && /^[A-Z_]{1,60}$/.test(entry.reason) ? entry.reason : 'OMISSION_REASON_UNSPECIFIED';
        withheld[reason] = (withheld[reason] ?? 0) + count;
      }
      pageToken = typeof data.nextPageToken === 'string' && data.nextPageToken !== '' ? data.nextPageToken : undefined;
      if (pageToken === undefined) break;
    }
    return { messages, withheld };
  }

  /** One mail, its text as Google gives it (the HTML turned to text when it has no plain part). */
  async message(id: string): Promise<GmailMail> {
    const data = await this.#tool('get_message', { messageId: id, messageFormat: 'PLAIN_TEXT' }, 'gone');
    return parseGmailMessage(data, id);
  }

  reset(): void {
    this.#ready = null;
    this.#headers = new Headers();
  }

  /** Ends the session upstream, best effort. */
  close(): void {
    if (this.#headers.has('mcp-session-id')) closeHttpMcp(this.server, this.#headers);
    this.reset();
  }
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
    .replace(/[ \t\f\v ]+/g, ' ')
    .replace(/ *\n */g, '\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

/** An address with the display name Google gives for it, as a header shows it. */
function named(address: string, names: Map<string, string>): string {
  const name = names.get(address.toLowerCase());
  const shown = name && name !== address ? `${name.replace(/["\\]/g, '')} <${address}>` : address;
  return shown.slice(0, NAME_MAX);
}

/** A mail of `get_message`, as a wake quotes it. */
export function parseGmailMessage(data: Record<string, unknown>, id: string): GmailMail {
  const names = new Map<string, string>();
  for (const entry of array(data.addressDisplayNames).map(object)) {
    if (typeof entry.emailAddress === 'string' && typeof entry.displayName === 'string' && entry.displayName.trim()) names.set(entry.emailAddress.toLowerCase(), entry.displayName.trim());
  }
  const list = (value: unknown) => strings(value).slice(0, ADDRESSES_MAX).map(address => named(address, names));
  const plain = typeof data.plaintextBody === 'string' ? data.plaintextBody : '';
  const html = typeof data.htmlBody === 'string' ? data.htmlBody : '';
  const whole = (plain.trim() ? plain : html ? htmlText(html) : '').replace(/\r\n/g, '\n').trim();
  const truncated = whole.length > AGENT_MAIL_TEXT_MAX;
  const labelIds = strings(data.labelIds);
  const received = epoch(data.internalDate) ?? dateOf(data.date) ?? Date.now();
  const cc = list(data.ccRecipients);
  const view = typeof data.viewUrl === 'string' && data.viewUrl.startsWith('https://mail.google.com/') ? data.viewUrl : `https://mail.google.com/mail/#all/${encodeURIComponent(id)}`;
  return {
    item: {
      id,
      from: typeof data.sender === 'string' ? named(data.sender, names) : '',
      to: list(data.toRecipients),
      ...(cc.length ? { cc } : {}),
      subject: (typeof data.subject === 'string' ? data.subject : '').slice(0, 500),
      date: new Date(received).toISOString(),
      text: truncated ? whole.slice(0, AGENT_MAIL_TEXT_MAX) : whole,
      ...(truncated ? { truncated: true as const } : {}),
      attachments: array(data.attachments).map(object).flatMap(entry => typeof entry.filename === 'string' && entry.filename ? [entry.filename.slice(0, NAME_MAX)] : []).slice(0, ATTACHMENTS_MAX),
      link: view.slice(0, 2000),
    },
    labelIds,
    bulk: labelIds.includes('CATEGORY_PROMOTIONS'),
    received,
  };
}
