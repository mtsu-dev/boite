/*
 * A fake Gmail MCP server for the Mail trigger tests, on the OAuth fixture:
 * Google's way of signing in (no registration: the owner's own client, with a
 * secret), and the tools Boite calls, `search_threads` and `get_message`, over
 * a mailbox held in memory. `send_message` stands for every tool the
 * read-only scope does not cover: refused with insufficient_scope. No real
 * account or service is involved.
 */
import { startOAuthFixture, type OAuthFixture } from './fixtures/oauth-mcp.ts';

export const TEST_CLIENT = { clientId: '123456789012-abcdefgh12345678.apps.googleusercontent.com', clientSecret: 'GOCSPX-testsecretvalue0123' };
export const READ_ONLY = 'https://www.googleapis.com/auth/gmail.readonly';

export interface FakeMail {
  id: string;
  threadId: string;
  /** The sender's address; `fromName` its display name, given apart as Gmail does. */
  from: string;
  fromName?: string;
  to: string[];
  subject: string;
  text: string;
  html?: string;
  labelIds: string[];
  /** When the mailbox received it, ms; by default now, after the mail added before. */
  internalDate: number;
  attachments: string[];
}

export interface FakeGmail extends OAuthFixture {
  mails: FakeMail[];
  /** A mail the mailbox receives; its id is `m-<n>` unless given. */
  add(mail?: Partial<FakeMail>): FakeMail;
  /** The queries of every search, in order. */
  searches: string[];
  /** The ids of every get_message, in order. */
  reads: string[];
  /** Every tool call's name, in order. */
  calls: string[];
  /** The next `times` tool calls answer HTTP `status`. */
  failNext(status: number, times?: number): void;
  /** What a search reports withheld (`omittedContent`). */
  withheld: { reason: string; omittedCount: number }[];
  /** Searches from now wait for `release`, then answer with the mails of that moment; `held` counts them. */
  holdSearches(): { held: () => number; release: () => void };
}

const NEVER_SEARCHED = ['SPAM', 'TRASH'];

export function startFakeGmail(): FakeGmail {
  const mails: FakeMail[] = [];
  const searches: string[] = [];
  const reads: string[] = [];
  const calls: string[] = [];
  const withheld: FakeGmail['withheld'] = [];
  let failing: { status: number; times: number } | null = null;
  let hold: { held: number; done: Promise<void> } | null = null;
  const text = (data: unknown) => ({ content: [{ type: 'text', text: JSON.stringify(data) }] });

  const search = (args: Record<string, unknown>) => {
    const query = String(args.query ?? '');
    searches.push(query);
    const after = Number(/after:(\d+)/.exec(query)?.[1] ?? 0) * 1000;
    const matches = (mail: FakeMail) => mail.internalDate >= after && !mail.labelIds.some(label => NEVER_SEARCHED.includes(label) || label === 'DRAFT')
      && !(query.includes('-in:sent') && mail.labelIds.includes('SENT'))
      && !(query.includes('-in:chats') && mail.labelIds.includes('CHAT'))
      && !(query.includes('-category:promotions') && mail.labelIds.includes('CATEGORY_PROMOTIONS'));
    const threads = [...new Set(mails.filter(matches).map(mail => mail.threadId))].reverse();
    const size = Number(args.pageSize ?? 20);
    const start = Number(args.pageToken ?? 0);
    const page = threads.slice(start, start + size).map(threadId => ({
      id: threadId,
      messages: mails.filter(mail => mail.threadId === threadId).map(mail => ({ id: mail.id, labelIds: mail.labelIds, date: new Date(mail.internalDate).toISOString() })),
    }));
    const data = {
      threads: page,
      ...(start + size < threads.length ? { nextPageToken: String(start + size) } : {}),
      ...(withheld.length ? { omittedContent: { omittedReasonCounts: withheld } } : {}),
    };
    return { ...text(data), structuredContent: data };
  };

  const message = (args: Record<string, unknown>) => {
    const id = String(args.messageId ?? '');
    reads.push(id);
    const mail = mails.find(entry => entry.id === id);
    if (mail === undefined) return { content: [{ type: 'text', text: 'NOT_FOUND: Requested entity was not found.' }], isError: true };
    return text({
      id: mail.id, threadId: mail.threadId, sender: mail.from, toRecipients: mail.to, subject: mail.subject,
      ...(mail.fromName !== undefined ? { addressDisplayNames: [{ emailAddress: mail.from, displayName: mail.fromName }] } : {}),
      date: new Date(mail.internalDate).toISOString(), internalDate: String(mail.internalDate),
      plaintextBody: mail.text, ...(mail.html !== undefined ? { htmlBody: mail.html } : {}),
      attachments: mail.attachments.map((filename, index) => ({ id: `att-${index}`, filename, mimeType: 'application/octet-stream', partId: String(index + 1) })),
      labelIds: mail.labelIds, viewUrl: `https://mail.google.com/mail/u/0/#all/${mail.id}`,
    });
  };

  const fixture = startOAuthFixture({
    registration: false,
    clients: { [TEST_CLIENT.clientId]: TEST_CLIENT.clientSecret },
    authMethods: ['client_secret_post', 'client_secret_basic'],
    tools: (name, args, scope) => {
      calls.push(name);
      if (failing !== null && failing.times > 0) {
        failing.times -= 1;
        return new Response('busy', { status: failing.status });
      }
      if (name === 'search_threads' && hold !== null) { const gate = hold; gate.held += 1; return gate.done.then(() => search(args)); }
      if (name === 'search_threads') return search(args);
      if (name === 'get_message') return message(args);
      if (name === 'send_message' && !scope.split(' ').includes('https://www.googleapis.com/auth/gmail.send')) {
        return new Response('insufficient scope', { status: 403, headers: { 'www-authenticate': 'Bearer error="insufficient_scope", scope="https://www.googleapis.com/auth/gmail.send"' } });
      }
      return undefined;
    },
  });
  return Object.assign(fixture, {
    mails, searches, reads, calls, withheld,
    add(mail: Partial<FakeMail> = {}): FakeMail {
      const received = Math.max(Date.now(), (mails.at(-1)?.internalDate ?? 0) + 1);
      const id = mail.id ?? `m-${mails.length + 1}`;
      const full: FakeMail = { id, threadId: id, from: 'ada@example.com', fromName: 'Ada', to: ['owner@example.com'], subject: 'Hello', text: 'A short mail.', labelIds: ['INBOX', 'UNREAD'], internalDate: received, attachments: [], ...mail };
      mails.push(full);
      return full;
    },
    failNext(status: number, times = 1) { failing = { status, times }; },
    holdSearches() {
      const { promise, resolve } = Promise.withResolvers<void>();
      const gate = { held: 0, done: promise };
      hold = gate;
      return { held: () => gate.held, release: () => { if (hold === gate) hold = null; resolve(); } };
    },
  });
}
