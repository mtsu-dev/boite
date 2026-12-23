/**
 * `boite threads`: find the other threads on this core and on linked cores,
 * read their conversations and talk with them (`boite agents` before; the
 * old word still answers). Addresses are short where
 * they can be: a thread id alone, `<machine>/<thread-id>` or a core id
 * prefix, resolved against the directory. `contacts` and `ask` reach other
 * owners' Boites linked as contacts.
 */
import type { AgentAddress, AgentContact, AgentLetter, AgentMatch, AgentRelation, CoordinationView, RpcResult } from '@boite/contracts';
import { threadActive, COORDINATION_RECENT_COMPLETION_MS, TRANSCRIPT_READ_BUDGET, TRANSCRIPT_READ_ENTRIES } from '@boite/contracts';
import type { CoreClient } from './client.ts';
import { namesMachine } from './coordination-letter.ts';

/** What `boite threads` says when nothing is reachable. */
export const NO_CONTACT = 'no other thread is reachable; the user can turn communication on in the thread\'s Communication settings and link machines in Machines';

/** The default wait stays under a two-minute tool timeout. */
const WAIT_DEFAULT_S = 90;
export const WAIT_MAX_S = 300;

export interface AgentsOptions {
  requestId?: string;
  wait: boolean;
  timeout?: number;
  last?: number;
  before?: number;
  entry?: string;
  offset?: number;
  tool?: string;
}

type Printer = (lines: string[], value: unknown) => void;
class AgentsUsage extends Error {}
export { AgentsUsage };

export function ago(at: number | undefined, now = Date.now()): string {
  if (at === undefined) return '';
  const s = Math.max(0, Math.round((now - at) / 1000));
  if (s < 60) return `${s}s ago`;
  if (s < 3600) return `${Math.round(s / 60)}m ago`;
  if (s < 86_400) return `${Math.round(s / 3600)}h ago`;
  return `${Math.round(s / 86_400)}d ago`;
}

/** An entry id or an address as one shell word: another machine chooses the id, PowerShell splats a bare leading @, and the hint is run as printed. */
function shellWord(text: string): string {
  return /^[\w.:-]+$/.test(text) ? text : `'${text.replace(/'/g, `'\\''`)}'`;
}
function clock(at: number): string {
  return new Date(at).toISOString().slice(0, 16).replace('T', ' ');
}

/** What to type to reach a contact: its thread id here, `<machine>/<thread>` elsewhere. */
function shortAddress(contact: AgentContact, selfCore: string): string {
  return contact.coreId === selfCore ? contact.threadId : `${contact.machine.replace(/\s+/g, '-')}/${contact.threadId}`;
}

export const INACTIVE_CONTACT_WARNING = 'warning: contacting an inactive thread is allowed but discouraged unless it completed work in the last 15 minutes.';

export function inactiveContact(contact: AgentContact, now: number): boolean {
  const completed = contact.lastCompletedAt;
  const recent = typeof completed === 'number' && completed <= now && now - completed <= COORDINATION_RECENT_COMPLETION_MS;
  return contact.status !== 'error' && !threadActive(contact.status) && !recent;
}

export function contactLine(contact: AgentContact, selfCore: string, now = Date.now(), warnInactive = true): string {
  const working = threadActive(contact.status);
  const completed = contact.lastCompletedAt;
  const completion = typeof completed === 'number' ? `last completed ${ago(completed, now)}` : completed === null ? 'no completed turn' : 'last completion unknown';
  const facts = [contact.project, contact.coreId === selfCore ? 'this machine' : contact.machine, `${contact.status} (${working ? 'working' : 'not working'})`, contact.agent, contact.branch ?? undefined,
    contact.activeAt === undefined ? undefined : `active ${ago(contact.activeAt, now)}`, completion,
    contact.paused ? 'coordination paused' : undefined, contact.projectArchived ? 'project archived; delivery will restore it' : undefined]
    .filter((fact): fact is string => typeof fact === 'string' && fact.length > 0);
  const resources = contact.resources ? `\n    resources: ${contact.resources}` : '';
  // A failed thread left its work unfinished: a message wakes it to resume, unlike one that is merely done.
  const warning = contact.status === 'error' ? '\n    note: its last turn failed; a message wakes it to resume.'
    : warnInactive && inactiveContact(contact, now) ? `\n    ${INACTIVE_CONTACT_WARNING}` : '';
  return `${shortAddress(contact, selfCore)}  ${JSON.stringify(contact.title)}  (${facts.join(', ')})${resources}${warning}`;
}

/** A thread address as typed, without the `@` the message box writes before a conversation it mentions. */
export function threadArgument(typed: string): string {
  return typed.startsWith('@') ? typed.slice(1) : typed;
}

/**
 * `thr_x`, `<machine>/thr_x`, `<core-id prefix>/thr_x` or the full address,
 * each with or without a leading `@`.
 * Only the full address skips the directory: the others must name exactly one contact.
 * `@thr_x` is the message box's mention of a thread of its own machine
 * (`composer-mention.svelte.ts`), so it names this core's thread directly:
 * one the directory leaves out (finished, or past its cap) included, and never
 * another machine's that happens to share the id. The core then says whether
 * this thread may read it.
 */
export function resolveAgent(typed: string, contacts: AgentContact[], selfCore: string, unavailable: readonly string[] = []): AgentAddress {
  const target = threadArgument(typed);
  const parts = target.split('/');
  if (parts.length > 2 || parts.some(part => part.length === 0)) throw new AgentsUsage(`thread: expected <thread-id>, <machine>/<thread-id> or <core-id>/<thread-id>, got ${target}`);
  const [where, threadId] = parts.length === 2 ? [parts[0]!, parts[1]!] : [null, parts[0]!];
  if (where === null && target !== typed) return { coreId: selfCore, threadId };
  if (where !== null && /^[0-9a-f]{64}$/.test(where)) return { coreId: where, threadId };
  const found = contacts.filter(contact => contact.threadId === threadId && (where === null
    || namesMachine(where, contact.machine, contact.coreId)
    || (where === 'here' && contact.coreId === selfCore)));
  if (found.length === 1) return { coreId: found[0]!.coreId, threadId };
  // A machine that did not answer listed nothing: its thread may well exist.
  const silent = unavailable.length === 0 ? '' : ` (unavailable, so not searched: ${unavailable.join(', ')})`;
  if (found.length === 0) throw new Error(`thread ${target}: no reachable thread has this address${silent}; boite threads lists them, boite threads find <words> searches them`);
  throw new Error(`thread ${target}: ${found.length} threads share this id; name the machine: ${found.map(contact => shortAddress(contact, '')).join(', ')}`);
}

/**
 * The contacts an address may name: the threads of the machine it starts with,
 * or of this one for a bare id, as `boite threads` prints them. Every machine
 * is asked only when that one answered and lists no such thread: a contact may
 * go by the same name.
 */
export async function contactsAt(client: CoreClient, threadId: string, typed: string): Promise<RpcResult<'collaboration.directory'>> {
  const parts = threadArgument(typed).split('/');
  const near = await client.call('collaboration.directory', { threadId, machine: parts.length > 1 ? parts[0]! : 'here' });
  if (near.unavailable.length > 0 || near.agents.some(agent => agent.threadId === parts.at(-1))) return near;
  return client.call('collaboration.directory', { threadId });
}

/** How the other end relates to this thread, in the words `boite threads` prints. */
const RELATION: Record<AgentRelation, string> = {
  starter: 'started this thread', started: 'you started it', parent: 'your parent', child: 'your subagent',
  resident: 'a personal mochi', project: 'same project', 'other-project': 'other project', machine: 'other machine',
};
/** Past this, `send` and `reply` remind the agent that a message is read best short. */
const COMPACT_CHARS = 600;

function letterLine(letter: AgentLetter, self: AgentAddress): string {
  const incoming = letter.to.coreId === self.coreId && letter.to.threadId === self.threadId;
  const where = [letter.from.project, letter.from.coreId === self.coreId ? undefined : `on ${letter.from.machine}`, letter.contact ? `contact ${letter.contact.name}, not your user` : undefined,
    letter.relation ? RELATION[letter.relation] : undefined].filter(Boolean).join(', ');
  const other = incoming ? `from ${letter.from.threadId} ${JSON.stringify(letter.from.title)}${where ? ` (${where})` : ''}` : `to ${letter.to.threadId} ${JSON.stringify(letter.toTitle)}${letter.relation ? ` (${RELATION[letter.relation]})` : ''}`;
  const state = letter.status === 'delivered' || letter.status === 'received' ? '' : ` [${letter.status}${letter.error ? `: ${letter.error}` : ''}]`;
  return `${clock(letter.createdAt)} ${incoming ? '<-' : '->'} ${other} (id ${letter.id})${state}\n    ${letter.text.replace(/\n/g, '\n    ')}`;
}

function sameAddress(a: AgentAddress, b: AgentAddress): boolean {
  return a.coreId === b.coreId && a.threadId === b.threadId;
}

/**
 * `threads ask` words: `--contact <name>`, `--to <contact>/<thread-id>`,
 * `--new` (a new thread there), `--share` (a project opened), `--wait`,
 * `--timeout <s>`; the rest is the request, and every word after `--` is,
 * `--wait` included. `ask <contact> <text>`, the old
 * form, still reaches the core, which takes a leading contact name off.
 */
export function askArgs(words: string[]): { text: string; contact?: string; target?: string; want?: 'thread' | 'share'; wait: boolean; timeout?: number } {
  const out: { text: string; contact?: string; target?: string; want?: 'thread' | 'share'; wait: boolean; timeout?: number } = { text: '', wait: false };
  const text: string[] = [];
  for (let index = 0; index < words.length; index += 1) {
    const word = words[index] ?? '';
    const value = (): string => {
      const next = words[index + 1];
      if (next === undefined || next === '' || next.startsWith('--')) throw new AgentsUsage(`${word} needs a value`);
      index += 1;
      return next;
    };
    if (word === '--') { text.push(...words.slice(index + 1)); break; }
    if (word === '--contact') out.contact = value();
    else if (word === '--to') {
      const to = value();
      const slash = to.lastIndexOf('/');
      if (slash <= 0 || slash === to.length - 1) throw new AgentsUsage(`--to: expected <contact>/<thread-id>, got ${to}`);
      out.target = to;
    } else if (word === '--new' || word === '--share') {
      const want = word === '--new' ? 'thread' : 'share';
      if (out.want && out.want !== want) throw new AgentsUsage('--new and --share exclude each other');
      out.want = want;
    } else if (word === '--wait') out.wait = true;
    else if (word === '--timeout') {
      const seconds = Number(value());
      if (!Number.isFinite(seconds) || seconds < 0 || seconds > WAIT_MAX_S) throw new AgentsUsage(`--timeout: expected 0 to ${WAIT_MAX_S} seconds`);
      out.timeout = seconds;
    } else if (word.startsWith('--')) throw new AgentsUsage(`threads ask: unknown flag ${word}; it reads --contact, --to, --new, --share, --wait and --timeout; put the text after -- to keep a word like that`);
    else text.push(word);
  }
  out.text = text.join(' ').trim();
  if (!out.text) throw new AgentsUsage('threads ask needs the request text: who or what you need, and why');
  return out;
}

export async function agentsCommand(client: CoreClient, threadId: string, rest: string[], options: AgentsOptions, print: Printer): Promise<void> {
  const want = (index: number, what: string): string => {
    const value = rest[index];
    if (value === undefined) throw new AgentsUsage(`threads ${rest[0] ?? ''} needs ${what}`);
    return value;
  };
  const action = want(0, 'find, read, send, reply, log, wait, inbox, contacts or ask');
  const view = (): Promise<CoordinationView> => client.call('collaboration.get', { threadId });
  // The directory is asked only when the address needs it, or for the contact line a send prints: a full core id or, for a read, a leading @ names the thread alone.
  const resolve = async (target: string, contact = true): Promise<{ to: AgentAddress; self: AgentAddress; contact?: AgentContact }> => {
    const bare = threadArgument(target);
    const named = /^[0-9a-f]{64}\//.test(bare) || (!contact && bare !== target && !bare.includes('/'));
    const [{ self }, { agents, unavailable }] = await Promise.all([view(), named ? Promise.resolve({ agents: [] as AgentContact[], unavailable: [] }) : contactsAt(client, threadId, target)]);
    const to = resolveAgent(target, agents, self.coreId, unavailable);
    return { to, self, contact: agents.find(agent => sameAddress(agent, to)) };
  };
  const timeoutMs = (given = options.timeout): number => {
    const seconds = given ?? WAIT_DEFAULT_S;
    if (!Number.isFinite(seconds) || seconds < 0 || seconds > WAIT_MAX_S) throw new AgentsUsage(`--timeout: expected 0 to ${WAIT_MAX_S} seconds`);
    return Math.round(seconds * 1000);
  };
  const waitFor = async (from: AgentAddress | undefined, self: AgentAddress, seconds = options.timeout): Promise<string[]> => {
    const { letters } = await client.call('collaboration.wait', { threadId, ...(from ? { from } : {}), timeoutMs: timeoutMs(seconds) });
    if (letters.length === 0) return [`no answer within ${Math.round(timeoutMs(seconds) / 1000)}s; it will arrive later as a message`];
    return letters.map(letter => letterLine(letter, self));
  };

  // `threads` and `threads list` are the listing, in control-cli.ts.
  if (action === 'find' || action === 'search') {
    const query = rest.slice(1).join(' ');
    if (!query) throw new AgentsUsage('threads find needs words to look for');
    const [{ self }, result] = await Promise.all([view(), client.call('collaboration.search', { threadId, query })]);
    const now = Date.now();
    const lines = result.matches.map((match: AgentMatch) => [
      `${contactLine(match, self.coreId, now, false)}\n    matched: ${match.matched.join(', ')}`,
      ...match.excerpts.map(text => `    > ${text}`),
    ].join('\n'));
    if (lines.length === 0) lines.push(`no reachable thread matches ${JSON.stringify(query)}`);
    print([...lines, ...(result.matches.some(match => inactiveContact(match, now)) ? [INACTIVE_CONTACT_WARNING] : []), ...result.unavailable.map(name => `unavailable: ${name}`)], result);
  } else if (action === 'read') {
    // As typed: a leading @ names this machine's thread (`resolveAgent`), and the next page's command keeps it.
    const typed = want(1, "a thread from boite threads; quote an @ address ('@thr_x'), a bare @word is dropped by PowerShell");
    // Its own id needs no directory: the history a fresh session carries points at its own tool output.
    const { to, self } = threadArgument(typed) === threadId ? await view().then(({ self }) => ({ to: self, self })) : await resolve(typed, false);
    if (options.offset !== undefined && options.entry === undefined) throw new AgentsUsage('threads read --offset goes with --entry <id>');
    if (options.tool !== undefined && options.entry === undefined) throw new AgentsUsage('threads read --tool goes with --entry <id>, the message that made the call');
    const result = await client.call('collaboration.read', { threadId, target: to, ...(options.last === undefined ? {} : { limit: options.last }), ...(options.before === undefined ? {} : { before: options.before }),
      ...(options.entry === undefined ? {} : { entry: options.entry, ...(options.offset === undefined ? {} : { offset: options.offset }), ...(options.tool === undefined ? {} : { tool: options.tool }) }) });
    const lines = [contactLine(result.contact, self.coreId)];
    // A page that stopped at the size budget holds fewer entries than asked; the same cursor continues it.
    if (result.more && result.entries[0]) lines.push(`(${result.entries.length < (options.last ?? TRANSCRIPT_READ_ENTRIES) ? `stopped at ${TRANSCRIPT_READ_BUDGET} characters; ` : ''}older entries: --before ${result.entries[0].at})`);
    for (const entry of result.entries) {
      const tools = entry.tools.length > 0 ? ` [tools: ${entry.tools.join(', ')}]` : '';
      const span = entry.offset === undefined ? '' : ` [characters ${entry.offset} to ${entry.offset + entry.text.length} of ${entry.length}]`;
      lines.push(`${clock(entry.at)} ${entry.role}:${tools}${span}${entry.text ? `\n    ${entry.text.replace(/\n/g, '\n    ')}` : ''}`);
      // The id and offset of the rest: a cut entry is never lost.
      if (entry.next !== undefined) lines.push(`    (cut at ${entry.next} of ${entry.length} characters; the rest: boite threads read ${shellWord(typed)} --entry ${shellWord(entry.id)}${options.tool === undefined ? '' : ` --tool ${shellWord(options.tool)}`} --offset ${entry.next})`);
    }
    print(lines, result);
  } else if (action === 'send' || action === 'reply') {
    const target = want(1, action === 'send' ? 'a thread from boite threads' : 'an incoming message id from threads inbox');
    const body = rest.slice(2).join(' ');
    if (!body) throw new AgentsUsage(`threads ${action} needs message text`);
    let to: AgentAddress;
    let self: AgentAddress;
    let contact: AgentContact | undefined;
    if (action === 'reply') {
      const current = await view();
      self = current.self;
      const letter = current.messages.find(m => m.id === target && m.to.coreId === self.coreId && m.to.threadId === threadId);
      if (!letter) throw new AgentsUsage('reply needs an incoming message id from threads inbox');
      to = { coreId: letter.from.coreId, threadId: letter.from.threadId };
      contact = (await contactsAt(client, threadId, `${to.coreId === self.coreId ? 'here' : to.coreId}/${to.threadId}`)).agents.find(agent => sameAddress(agent, to));
    } else ({ to, self, contact } = await resolve(target));
    const letter = await client.call('collaboration.send', { threadId, to, text: body, requestId: options.requestId ?? crypto.randomUUID(), ...(action === 'reply' ? { replyTo: target } : {}) });
    const recipient = contact ? contactLine(contact, self.coreId) : 'warning: recipient activity is unknown; sending or replying may wake an inactive thread and restore its archived project. Check boite threads or threads read before contacting it.';
    const lines = [recipient, `id: ${letter.id}`, `status: ${letter.status}`, ...(letter.error ? [`error: ${letter.error}`] : []),
      ...(body.length > COMPACT_CHARS ? [`note: ${body.length} characters. Keep messages to other threads to one to three short lines; the recipient already sees your thread, project and task.`] : [])];
    if (options.wait && letter.status !== 'rejected') lines.push(...await waitFor(to, self));
    else lines.push('Delivery is not consent. Wait for an explicit reply before a disruptive action.');
    print(lines, letter);
  } else if (action === 'log') {
    const { to, self } = await resolve(want(1, 'a thread from boite threads'));
    const current = await view();
    const letters = current.messages.filter(m => sameAddress(m.from, to) || sameAddress(m.to, to));
    print(letters.length === 0 ? [`no message exchanged with ${want(1, '')} yet`] : letters.map(letter => letterLine(letter, self)), letters);
  } else if (action === 'wait') {
    const current = await view();
    const from = rest[1] === undefined ? undefined : (await resolve(rest[1])).to;
    print(await waitFor(from, current.self), null);
  } else if (action === 'inbox') {
    const current = await view();
    print([
      `communication: ${current.config.mode === 'off' ? 'off' : current.config.paused ? 'paused' : 'on'}${current.config.remote ? ', other projects and machines' : ', this project only'}`,
      `sent this hour: ${current.sent}${current.sendLimit === null ? '' : ` of ${current.sendLimit}`}`,
      ...current.messages.map(letter => letterLine(letter, current.self)),
    ], current);
  } else if (action === 'contacts') {
    const contacts = await client.call('collaboration.contacts', { threadId });
    // Each thread this one is in relation with is a destination it writes to now, with no new request.
    const lines = contacts.flatMap(contact => [`${contact.name}  (${contact.link}${contact.projects.length ? `, opened to you: ${contact.projects.join(', ')}` : ''})`,
      ...(contact.relations ?? []).map(relation => `  in touch: ${JSON.stringify(relation.title)}, write with boite send ${relation.address} <text>`)]);
    if (lines.length === 0) lines.push('no contact available; in Nightly and Dev builds the owner can turn on Contacts in Settings > Experiments');
    else lines.push('Ask with boite threads ask <what you need> [--contact <name>] [--to <contact>/<thread-id>] [--new]: name the contact and it goes straight to its Contacts mochi, which finds the thread or starts one, after its owner\'s Accept when they do not trust this owner; the answer names the thread to write to with boite send. Asking --to a thread you are already in touch with sends your text there at once.');
    print(lines, contacts);
  } else if (action === 'ask') {
    const { text: body, contact, target, want: wanted, wait, timeout } = askArgs(rest.slice(1));
    const request = await client.call('collaboration.ask', { threadId, text: body, ...(contact ? { contact } : {}), ...(target ? { target } : {}), ...(wanted ? { want: wanted } : {}) });
    if (request.followUp) {
      // Already in touch with that thread: the text went there as a message, no request.
      const to = `${request.contact.replace(/\s+/g, '-')}/${request.target?.threadId ?? ''}`;
      const lines = request.status === 'accepted' ? [`already in touch: message ${request.followUp.letterId} for ${to} (${request.followUp.status ?? 'status unknown'}); its replies come here. Next time write with boite send ${to} <text>.`]
        : [`not sent to ${to}: ${request.reason ?? 'rejected'}`];
      if ((wait || options.wait) && request.status === 'accepted' && request.target) {
        const from = { coreId: request.coreId, threadId: request.target.threadId };
        lines.push(...await waitFor(from, (await view()).self, timeout ?? options.timeout));
      }
      print(lines, request);
      return;
    }
    const lines = [`request ${request.id}${request.contact ? ` for ${request.contact}` : ''}: ${request.status}${request.gitRemote ? ` (sent with your git remote ${request.gitRemote})` : ''}`,
      request.stage === 'host' ? "The group's Mochis host, where the Contacts mochi lives, has not taken it yet: it waits here and is offered again for 7 days."
        : request.stage === 'bot' ? 'It names no contact: the Contacts mochi here picks one and sends it on.'
        : wanted === 'share' ? `Sent to ${request.contact}'s Operator, which asks its owner to open a project; opening a project always waits for their Accept.`
        : `Sent to ${request.contact}'s Operator, which finds the thread or starts one; when ${request.contact} does not trust this owner yet, it waits for their Accept.`];
    if (wait || options.wait) lines.push(...await waitFor(undefined, (await view()).self, timeout ?? options.timeout));
    else lines.push('The answer comes back to this thread as a message: the thread to write to with boite send, or the reason for a refusal.');
    print(lines, request);
  } else throw new AgentsUsage('threads expects list, find, read, send, reply, log, wait, inbox, contacts or ask');
}
