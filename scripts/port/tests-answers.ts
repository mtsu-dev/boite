/**
 * What `core.<path>` is where the core is another program: each answer comes from the contract, or for turns and
 * messages from the rows of the journal, which are what a client receives. What is not here is `inside`.
 */
import { Database } from 'bun:sqlite';
import { createHash, randomBytes } from 'node:crypto';
import { rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Attachment, Message, MessagePart, ProcessRecord, RpcMethodName, RpcMethods, ThreadSummary, Turn } from '../../packages/contracts/src/index.ts';
import type { CoreClient } from '../../packages/core/src/client.ts';
import { answered, asked, written } from './tests-names.ts';

/** A core as the bridge has it. */
export interface Far {
  dataDir: string;
  /** Asks and waits, as the owner or as who has this key. */
  now<M extends RpcMethodName>(method: M, params: RpcMethods[M]['params'], as?: string): RpcMethods[M]['result'];
  /** Another client of the owner, for what may need this thread before it answers. */
  client(): Promise<CoreClient>;
  /** What the core said of itself when it started. */
  info: CoreClient['core'];
  url: string;
  /** Whether the agent of a running turn is at work. The one a test plays is once its driver was asked. */
  isAtWork(thread: string): boolean;
  stop(): Promise<void>;
  /** Where a test says that contacts call this core. */
  selfUrl?: () => Promise<string>;
}

/** What the `tailscale` of a core answers, in its data folder; it is on no tailnet without this file. */
export const TAILNET = 'tailnet.json';

function onTailnet(far: Far, name: string | null): void {
  const file = join(far.dataDir, TAILNET);
  if (name === null) rmSync(file, { force: true });
  else writeFileSync(file, JSON.stringify({ BackendState: 'Running', Self: { DNSName: `${name}.` } }));
}

/**
 * `contacts.invite` where a test gave the address: a core only knows the name of its machine, so the link gets that
 * address afterwards. A machine can only be shared from a true tailnet, which is one while the core looks at it.
 */
export async function invite(far: Far, client: CoreClient, params: RpcMethods['contacts.invite']['params']): Promise<RpcMethods['contacts.invite']['result']> {
  const isPlain = params.internet !== true && params.lan !== true && [undefined, true, false].includes(params.share);
  if (far.selfUrl === undefined || !isPlain) return client.call('contacts.invite', params);
  const url = await far.selfUrl();
  // The core tells its own address to those who come in, never that of a proxy that a test put before it. It keeps
  // what it finds here for a minute.
  const known = url === far.url ? 'localhost' : null;
  onTailnet(far, known);
  const isShared = params.share !== false && far.now('contacts.get', {}).tailscale.apiKey;
  onTailnet(far, isShared ? 'desk.tail1234.ts.net' : 'localhost');
  const made = await client.call('contacts.invite', { ...params, share: isShared });
  onTailnet(far, known);
  const [scheme, written] = made.link.split('#') as [string, string];
  const said = { ...JSON.parse(Buffer.from(written, 'base64url').toString()) as object, u: url };
  const link = `${scheme}#${Buffer.from(JSON.stringify(said)).toString('base64url')}`;
  return { ...made, link, ...(isShared || params.share === false ? {} : { share: { status: 'manual', reason: 'the test gave the address' } }) } as typeof made;
}

export class Inside extends Error {
  constructor(path: string) {
    super(`inside: ${path}`);
    // A test that takes this for an error of the core still says where it looked.
    console.error(this.message);
  }
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
type Answers = Record<string, (...given: any[]) => unknown>;

function answers(far: Far): Answers {
  const { now } = far;
  let client: Promise<CoreClient> | undefined;
  const later = async <M extends RpcMethodName>(method: M, params: RpcMethods[M]['params']): Promise<RpcMethods[M]['result']> =>
    (await (client ??= far.client())).call(method, params);
  const rows = <T>(sql: string, ...given: string[]): T[] => {
    const journal = new Database(join(far.dataDir, 'boite.db'), { readonly: true });
    try {
      return (journal.query(sql).all(...asked(given)) as { data: string }[]).map(({ data }) => answered(JSON.parse(data) as T));
    } finally {
      journal.close();
    }
  };
  /** Changes the rows of the journal behind the back of the core, as a test does with the one it has in its own process. */
  const change = <T>(work: (journal: Database) => T): T => {
    const journal = new Database(join(far.dataDir, 'boite.db'));
    try {
      journal.run('PRAGMA busy_timeout = 5000');
      return journal.transaction(work).immediate(journal);
    } finally {
      journal.close();
    }
  };
  /** A record over the one that is there: what the contract does not tell of it stays. */
  const put = (table: 'projects' | 'threads' | 'turns', given: { id: string }): void => {
    const record = written(table, given);
    change((journal) => {
      const before = journal.query(`SELECT data FROM ${table} WHERE id = ?`).get(record.id) as { data: string } | null;
      const data = JSON.stringify({ ...(before === null ? {} : JSON.parse(before.data) as object), ...record });
      journal.query(`INSERT INTO ${table} (id, data) VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET data = excluded.data`).run(record.id, data);
    });
  };
  const putMessage = (message: Message): void => {
    const { parts, ...head } = written('messages', message);
    change((journal) => {
      journal.query('DELETE FROM messages WHERE id = ?').run(head.id);
      const { lastInsertRowid } = journal.query('INSERT INTO messages (data) VALUES (?)').run(JSON.stringify(head));
      parts.forEach((part, index) => journal.query('INSERT INTO parts (message, idx, head) VALUES (?, ?, ?)').run(lastInsertRowid, index, JSON.stringify(part)));
    });
  };
  const document = <T>(id: string): T | undefined => rows<T>('SELECT data FROM documents WHERE id = ?', id)[0];
  const putDocument = (id: string, data: unknown): void => {
    change((journal) => journal.query('INSERT INTO documents VALUES (?1, ?2) ON CONFLICT (id) DO UPDATE SET data = excluded.data').run(id, JSON.stringify(data)));
  };
  /** What the TypeScript core keeps under these names is a document here. */
  const setting = (key: string): { read(): unknown; write(value: unknown): void } => {
    const [, kind, id] = /^(delegation|coordination):(\w+)$/.exec(key) ?? [];
    if (id === undefined) throw new Inside(`core.journal.getSetting('${key}')`);
    if (kind === 'delegation') return { read: () => document(`team/${id}`), write: (value) => { putDocument(`team/${id}`, value); } };
    return { read: () => document<{ config: unknown }>(`talk/${id}`)?.config, write: (config) => { putDocument(`talk/${id}`, { config, stopped: false }); } };
  };
  /** The key of who acts in a test, where that is an agent. */
  const as = (who: unknown, threadId: string): string | undefined => {
    if (who === 'agent') return tokenFor(far.dataDir, threadId);
    if (who === undefined || who === 'user' || who === 'owner') return undefined;
    throw new Inside(`a call by ${String(who)}`);
  };
  /** One of a list, or the refusal of the core for one that is not there. */
  const need = <T>(found: T | null | undefined, field: string, id: unknown): T => {
    if (found == null) throw new Error(`${field}: expected one of this core, received ${String(id)}`);
    return found;
  };

  const threads = (): ThreadSummary[] => now('threads.list', { includeArchived: true });
  const thread = (id: string): ThreadSummary | null => threads().find((one) => one.id === id) ?? null;
  const turns = (id: string): Turn[] => rows('SELECT data FROM turns WHERE thread = ? ORDER BY rowid', id);
  const running = (id: string): Turn | undefined => turns(id).find((turn) => turn.status === 'running');
  /** The journal has the data of a file where a client is given it apart. */
  const whole = (threadId: string, messageId: string, part: MessagePart, partIndex: number): MessagePart => {
    if ((part.type !== 'file' && part.type !== 'image') || part.dataDeferred !== true) return part;
    const { dataDeferred: _, bytes: __, ...own } = part;
    return { ...own, data: now('messages.attachment', { threadId, messageId, partIndex }).data };
  };
  const messages = (threadId: string): Message[] => {
    const all: Message[] = [];
    for (let before: string | null | undefined; before !== null;) {
      const page = now('messages.list', { threadId, fullText: true, ...(before === undefined ? {} : { before }) });
      all.unshift(...page.messages);
      before = page.before;
    }
    return all.map((message) => ({ ...message, parts: message.parts.map((part, index) => whole(threadId, message.id, part, index)) }));
  };
  const accounts = () => now('accounts.list', {});
  const projects = () => now('projects.list', {});
  const providers = () => now('providers.list', {}).loaded;
  const processes = (threadId: string): ProcessRecord[] => now('trace.get', { threadId }).filter((one) => one.exitedAt === null);
  /** The agent that a conversation has now, without the one of `FIXTURE`. */
  const agents = (id: string): number => rows("SELECT data FROM runs WHERE id = ? AND data ->> '$.session.program' != ''", id).length;
  const contacts = () => {
    const state = now('contacts.get', {});
    // The name that `invite` gives a machine leads where the address of the test does.
    return { ...state, contacts: state.contacts.map((one) => ({ ...one, ...(one.url == null ? {} : { url: one.url.replace('//localhost:', '//127.0.0.1:') }) })) };
  };
  const contact = (id: string | null) => contacts().contacts.find((one) => one.coreId === id);
  const mochis = () => now('agents.snapshot', {});
  const records = (kind: string): { id: string }[] => {
    const { profiles, sessions, routines, triggers = [], mailboxes = [], remoteAccesses = [] } = mochis();
    const kinds: Record<string, { id: string }[]> = { profile: profiles, session: sessions, routine: routines, trigger: triggers, mailbox: mailboxes, remote: remoteAccesses };
    const all = kinds[kind];
    if (all === undefined) throw new Inside(`core.workforce.records('${kind}')`);
    return all;
  };
  const members = () => {
    const group = now('group.get', {});
    const self = now('collaboration.identity', {}).coreId;
    return (group?.cores ?? []).filter((one) => one.coreId !== self)
      .map(({ coreId, name, addresses }) => shown({ coreId, name, url: addresses[0] ?? '' }, 'core.group.peers()'));
  };

  return {
    ...same(now, NOW),
    ...same(later, LATER),
    'accounts.check': (accountId, ...more) => now('accounts.check', { accountId, ...none(more, 'core.accounts.check') }),
    // What a file or a setting changed is found by itself.
    'accounts.ensureDefaults': () => undefined,
    'accounts.list': accounts,
    'accounts.remove': async (accountId) => void await later('accounts.remove', { accountId }),
    'accounts.rename': (accountId, label) => now('accounts.rename', { accountId, label }),
    'accounts.require': (id) => need(accounts().find((one) => one.id === id), 'accountId', id),
    'activity.get': (threadId) => now('threads.get', { threadId, limit: 1 }).activity,
    'agents.tokenFor': (threadId) => tokenFor(far.dataDir, threadId),
    baseUrl: () => far.url,
    close: () => far.stop(),
    'composer.storage.get': (section, id) => now('composer.get', { section, id }),
    'contacts.find': contact,
    'contacts.flags.list': () => contacts().flags ?? [],
    'contacts.has': (id) => contact(id) !== undefined,
    'contacts.invite': async (share, internet, lan) => invite(far, await (client ??= far.client()), { share, internet, lan }),
    'contacts.join': (link) => later('contacts.join', { link }),
    'contacts.linkOf': (id) => contact(id)?.link,
    'contacts.linked': (id) => contact(id)?.link === 'connected',
    'contacts.list': () => contacts().contacts,
    'contacts.liveInvites': () => contacts().invitations,
    'contacts.messages.history': (params) => now('contacts.history', params),
    'contacts.messages.preview': (id) => contact(id)?.latest,
    'contacts.messages.cancel': (params) => now('contacts.cancelMessage', params),
    'contacts.messages.read': (params) => now('contacts.read', params),
    'contacts.messages.send': (params) => now('contacts.message', params),
    'contacts.relations.list': () => contacts().relations ?? [],
    'contacts.remove': (coreId) => later('contacts.remove', { coreId }),
    'contacts.requests.list': () => contacts().requests,
    'contacts.setSettings': (settings) => now('contacts.settings', { settings }),
    // Both ends of a link ask over it.
    'coordination.bridge.available': (id) => contact(id)?.link === 'connected',
    'coordination.card': () => {
      const { coreId, publicKey } = now('collaboration.identity', {});
      return { coreId, publicKey };
    },
    'coordination.check': (coreId) => later('collaboration.check', { coreId }),
    'coordination.config': (threadId) => now('collaboration.get', { threadId }).config,
    'coordination.configure': (threadId, config) => now('collaboration.configure', { threadId, config }),
    'coordination.directory': (threadId) => later('collaboration.directory', { threadId }),
    'coordination.get': (threadId) => now('collaboration.get', { threadId }),
    'coordination.identity': () => now('collaboration.identity', {}),
    'coordination.pause': (threadId, reason = 'stop') => {
      if (reason !== 'stop') throw new Inside(`core.coordination.pause('${String(reason)}')`);
      const { config } = now('collaboration.get', { threadId });
      if (!config.paused && config.mode !== 'off') putDocument(`talk/${String(threadId)}`, { config: { ...config, paused: true }, stopped: true });
    },
    'coordination.peers': () => now('collaboration.peers', {}),
    'coordination.read': (threadId, target, limit, before, entry, offset, tool) => later('collaboration.read', { threadId, target, limit, before, entry, offset, tool }),
    'coordination.search': (threadId, query, ...more) => later('collaboration.search', { threadId, query, ...none(more, 'core.coordination.search') }),
    'coordination.send': (params, ...more) => later('collaboration.send', { ...params, ...none(more, 'core.coordination.send') }),
    'coordination.trust': (peer) => now('collaboration.trust', { peer }),
    'coordination.untrust': (coreId, ...more) => now('collaboration.untrust', { coreId, ...none(more, 'core.coordination.untrust') }),
    'coordination.wait': (threadId, from, timeoutMs, ...more) => later('collaboration.wait', { threadId, from, timeoutMs, ...none(more, 'core.coordination.wait') }),
    'delegation.config': (threadId) => now('delegation.get', { threadId }).config,
    'delegation.configure': (threadId, config) => now('delegation.configure', { threadId, config }),
    'delegation.get': (threadId) => now('delegation.get', { threadId }),
    'delegation.models': (threadId, _, machine, refresh) => later('delegation.models', { threadId, machine, refresh }),
    'delegation.resume': (threadId, agentId, who, ...more) => now('delegation.resume', { threadId, agentId, ...none(more, 'core.delegation.resume') }, as(who, threadId as string)),
    'delegation.send': (params, ...more) => now('delegation.send', { ...params, ...none(more, 'core.delegation.send') }),
    'delegation.stop': (threadId, agentId, ...more) => now('delegation.stop', { threadId, agentId, ...none(more, 'core.delegation.stop') }).stopped,
    // What another core finds after it is the same: this one stops with its agents.
    drain: () => far.stop(),
    'group.create': (name) => later('group.create', { name }),
    'group.invite': () => later('group.invite', {}),
    'group.join': (invite) => later('group.join', { invite }),
    'group.leave': () => later('group.leave', {}),
    'group.peers': members,
    'group.remove': (coreId) => now('group.remove', { coreId }),
    'group.rename': (name) => now('group.rename', { name }),
    'group.view': () => now('group.get', {}),
    info: () => far.info,
    'journal.getAccount': (id) => accounts().find((one) => one.id === id) ?? null,
    'journal.getMessage': (id) => {
      const [row] = rows<Message>('SELECT data FROM messages WHERE id = ?', id);
      return row === undefined ? null : messages(row.threadId).find((one) => one.id === id) ?? null;
    },
    'journal.getProject': (id) => projects().find((one) => one.id === id) ?? null,
    'journal.getSetting': (key) => setting(key).read(),
    'journal.getThread': thread,
    'journal.getTurn': (id) => rows<Turn>('SELECT data FROM turns WHERE id = ?', id)[0] ?? null,
    'journal.lastTurn': (id) => turns(id).at(-1) ?? null,
    'journal.listMessages': messages,
    'journal.listProcesses': (threadId, limit) => now('trace.get', { threadId, limit }),
    'journal.listProjects': projects,
    'journal.listThreads': (projectId, { includeArchived = true } = {}) => now('threads.list', { includeArchived, ...(projectId === undefined ? {} : { projectId }) }),
    'journal.listTurns': turns,
    'journal.putMessage': putMessage,
    'journal.putProject': (project) => { put('projects', project); },
    'journal.putThread': (row) => { put('threads', row); },
    'journal.putTurn': (turn) => { put('turns', turn); },
    'journal.runningTurn': (id) => running(id) ?? null,
    'journal.setSetting': (key, value) => { setting(key).write(value); },
    'journal.walkTurnMessages': (threadId, turnId) => messages(threadId).filter((one) => one.turnId === turnId),
    'mcp.list': () => now('mcp.list', {}),
    'plugins.state': (id) => need(now('plugins.list', {}).find((one) => one.id === id), 'id', id),
    'procs.liveCount': (threadId) => processes(threadId).length,
    'procs.liveOf': processes,
    'projects.add': (path, name) => now('projects.add', { path, name }),
    'projects.archive': (projectId, archived) => now('projects.archive', { projectId, archived }),
    'projects.drafts': () => now('projects.drafts', {}),
    'projects.list': projects,
    'projects.registered': (path) => projects().find((one) => one.path === path) ?? null,
    'projects.remove': async (projectId) => void await later('projects.remove', { projectId }),
    'projects.rename': (projectId, name) => now('projects.rename', { projectId, name }),
    'projects.require': (id) => need(projects().find((one) => one.id === id), 'projectId', id),
    'providers.get': (id) => shown(providers().find((one) => one.id === id), `core.providers.get('${id}')`),
    'providers.list': () => now('providers.list', {}),
    'providers.require': (id) => shown(need(providers().find((one) => one.id === id), 'providerId', id), `core.providers.require('${id}')`),
    'quotas.list': (refresh, requestId, ...more) => later('quotas.list', { refresh, requestId, ...none(more, 'core.quotas.list') }),
    'scheduler.state': () => now('scheduler.get', {}),
    'settings.get': () => now('settings.get', {}),
    'settings.set': (patch) => now('settings.set', patch),
    // The connection that transcribes is one, and any other name another.
    'speech.cancel': (who, requestId) => void (who === 'one' ? later('speech.cancel', { requestId }) : now('speech.cancel', { requestId })),
    'speech.get': () => now('speech.config', {}),
    'speech.transcribe': (_, params) => later('speech.transcribe', params),
    'speech.uninstall': (params) => later('speech.uninstall', params ?? {}),
    get 'speech.local.canInstallRuntime'() { return now('speech.status', {}).canInstallRuntime as never; },
    get 'speech.local.installing'() { return now('speech.status', {}).installing as never; },
    get 'speech.local.root'() { return join(far.dataDir, 'speech') as never; },
    'threads.archive': (threadId, archived = true, ...more) => now('threads.archive', { threadId, archived, ...none(more, 'core.threads.archive') }),
    'threads.agentState.background.get': (threadId) => now('threads.get', { threadId, limit: 1 }).background,
    'threads.agentState.backgroundHistory.list': (threadId) => now('threads.get', { threadId, limit: 1 }).backgroundHistory ?? [],
    'threads.cancelRetry': (threadId) => now('turns.cancelRetry', { threadId }).cancelled,
    'threads.compact': (threadId, expectedSelectionVersion, ...more) => now('threads.compact', { threadId, expectedSelectionVersion, ...none(more, 'core.threads.compact') }),
    'threads.create': (params, ...more) => now('threads.create', { ...params, ...none(more, 'core.threads.create') }),
    'threads.fork': (threadId, messageId, worktree) => later('threads.fork', { threadId, messageId, worktree }),
    'threads.get': (threadId) => now('threads.get', { threadId }),
    'threads.isBusy': (id) => need(thread(id), 'threadId', id).status !== 'idle',
    'threads.list': (params) => now('threads.list', params ?? {}),
    'threads.listPermissions': (threadId) => now('permissions.list', { threadId }),
    'threads.listQuestions': (threadId) => now('questions.list', { threadId }),
    'threads.markRead': (threadId, interruptionAt, ...more) => {
      now('threads.markRead', { threadId, interruptionAt, ...none(more, 'core.threads.markRead') });
      return thread(threadId);
    },
    'threads.move': (threadId, projectId, stopBackground) => later('threads.move', { threadId, projectId, stopBackground }),
    'threads.pin': (threadId, pinned) => now('threads.pin', { threadId, pinned }),
    'threads.remove': async (threadId) => void await later('threads.remove', { threadId }),
    // The core has the words for one it does not know.
    'threads.require': (threadId) => thread(threadId) ?? now('threads.get', { threadId, limit: 1 }),
    'threads.restoreDeleted': (threadId) => now('threads.restore', { threadId }),
    'threads.retitle': (threadId) => later('threads.retitle', { threadId }),
    'threads.rewind': (threadId, messageId, images, keep) => later('threads.rewind', { threadId, messageId, images, keep }),
    'threads.startTurn': (threadId, input, origin, ...more) => {
      const { prompt, attachments, ...own } = (typeof input === 'string' ? { prompt: input } : input) as { prompt: string; attachments?: Attachment[] };
      const other = [...Object.values(own), origin?.kind === 'user' && Object.keys(origin).length === 1 ? undefined : origin, ...more];
      return now('turns.start', { threadId, prompt, attachments, ...none(other, 'core.threads.startTurn') });
    },
    // An agent that waits for its next turn has a process too, which is no turn.
    'threads.runner.handles.has': (id) => running(id) !== undefined && agents(id) > 0 && far.isAtWork(id),
    'threads.stopTurn': (threadId, ...more) => now('turns.stop', { threadId, ...none(more, 'core.threads.stopTurn') }).stopped,
    'threads.unrewind': (threadId, messageId) => later('threads.unrewind', { threadId, messageId }),
    'threads.update': (params, ...more) => now('threads.update', { ...params, ...none(more, 'core.threads.update') }),
    'workflows.control': (params, who) => now('workflows.control', params, as(who, params.threadId as string)),
    'workflows.get': (threadId, runId) => now('workflows.get', { threadId, runId }),
    'workflows.list': (threadId) => now('workflows.list', { threadId }),
    'workflows.output': (threadId, value) => now('workflows.output', { threadId, value }, as('agent', threadId)),
    'workflows.start': (params, who) => now('workflows.start', params, as(who, params.threadId as string)),
    'workforce.agentOfThread': (threadId) => {
      const { profiles, sessions } = mochis();
      const agentId = sessions.find((one) => one.threadId === threadId)?.agentId;
      return profiles.find((one) => one.id === agentId) ?? null;
    },
    'workforce.limits': () => mochis().limits,
    'workforce.open': (agentId) => now('agents.open', { agentId }),
    'workforce.records.find': (kind, id) => records(kind).find((one) => one.id === id) ?? null,
    'workforce.records.get': (kind, id) => need(records(kind).find((one) => one.id === id), kind, id),
    'workforce.records.list': records,
    'workforce.resident.brain': (agentId) => now('agents.brain.get', { agentId }),
    'workforce.resident.config': (agentId) => now('agents.runtime.get', { agentId }),
    'workforce.resident.setGrants': (grants) => now('agents.accounts.set', { grants }),
    'workforce.sessionOf': (agentId) => mochis().sessions.find((one) => one.agentId === agentId) ?? null,
    'workforce.snapshot': (threadId, desk) => now('agents.snapshot', { threadId, desk }),
  };
}

/** What takes the parameters of a method of the contract and gives its result, at once or as a promise. */
const NOW: Record<string, RpcMethodName> = {
  'accounts.add': 'accounts.add',
  'activity.control': 'threads.activity.control',
  'activity.set': 'threads.activity.set',
  'contacts.revoke': 'contacts.revoke',
  'council.get': 'council.get',
  'council.list': 'council.list',
  'council.stop': 'council.stop',
  'delegation.resultPage': 'delegation.result',
  'plugins.list': 'plugins.list',
  'speech.configure': 'speech.configure',
  'speech.install': 'speech.install',
  'speech.status': 'speech.status',
  'threads.answerPermission': 'permissions.answer',
  'threads.answerQuestion': 'questions.answer',
  'threads.messages': 'messages.list',
  'workforce.brainOf': 'agents.brain.get',
  'workforce.builtins.ensure': 'agents.builtin.ensure',
  'workforce.entrusted.entrust': 'agents.entrust',
  'workforce.noteMemory': 'agents.memory.note',
  'workforce.resident.configure': 'agents.runtime.configure',
  'workforce.resident.saveBrain': 'agents.brain.save',
  'workforce.routines.remove': 'agents.routine.remove',
  'workforce.routines.run': 'agents.routine.run',
  'workforce.routines.save': 'agents.routine.save',
  'workforce.saveProfile': 'agents.profile.save',
  'workforce.setLimits': 'agents.limits.set',
  'workforce.triggers.remove': 'agents.trigger.remove',
};
const LATER: Record<string, RpcMethodName> = {
  'council.again': 'council.again',
  'council.start': 'council.start',
  'brain.configure': 'brain.configure',
  'brain.status': 'brain.status',
  'brain.sync': 'brain.sync',
  'contacts.decide': 'contacts.decide',
  'contacts.grant': 'contacts.grant',
  'contacts.update': 'contacts.update',
  'projects.listFresh': 'projects.list',
};

function same(ask: (method: RpcMethodName, params: never) => unknown, methods: Record<string, RpcMethodName>): Answers {
  return Object.fromEntries(Object.entries(methods).map(([path, method]) =>
    [path, (params = {}, ...more) => ask(method, { ...params, ...none(more[0] === 'owner' ? more.slice(1) : more, `core.${path}`) } as never)]));
}

/** Nothing: what else such a function takes has no words in the contract. */
function none(more: unknown[], path: string): object {
  if (more.some((one) => one !== undefined)) throw new Inside(`${path}(more)`);
  return {};
}

/** A record that the contract tells in part only: the rest of it is inside. */
function shown<T extends object>(record: T | undefined, path: string): T | undefined {
  const asked = (key: string | symbol): string => `${path}.${String(key)}`;
  const stand = record && new Proxy(record, {
    get: (it, key) => {
      if (typeof key === 'string' && !(key in it) && key !== 'then' && key !== 'toJSON') throw new Inside(asked(key));
      return Reflect.get(it, key) as unknown;
    },
    set: (_, key) => { throw new Inside(`${asked(key)} =`); },
  });
  if (stand !== undefined) shownInPart.add(stand);
  return stand;
}

/** The records that are told in part. A test that copies one gives it to the TypeScript core. */
export const shownInPart = new WeakSet<object>();

/** What a test may change without a word: it only spares the TypeScript core a look at the network. */
const IGNORED = ['plugins.updateSources'];

/** Stands for `core`: what is answered, by its path, and `inside` for the rest. */
export function coreOf(far: Far): unknown {
  const known = answers(far);
  const isPart = (path: string): boolean => Object.keys(known).some((one) => one.startsWith(`${path}.`));
  const part = (path: string): unknown => new Proxy(() => undefined, {
    get(_, key) {
      // An assertion that prints the value, or an `await`, asks for these.
      if (typeof key === 'symbol' || key === 'then' || key === 'toJSON') return undefined;
      const next = path === '' ? key : `${path}.${key}`;
      if (next in known) return known[next];
      if (next === 'dataDir') return far.dataDir;
      if (next === 'version') return far.info.version;
      if (path === '' || isPart(next)) return part(next);
      throw new Inside(`core.${next}`);
    },
    set(_, key, value) {
      const next = path === '' ? String(key) : `${path}.${String(key)}`;
      if (next === 'contacts.selfUrl') {
        far.selfUrl = value as Far['selfUrl'];
        return true;
      }
      if (IGNORED.includes(next)) return true;
      throw new Inside(`core.${next} =`);
    },
    apply() { throw new Inside(`core.${path}()`); },
  });
  return part('');
}

/** What the core keeps of an agent that does nothing. */
const AT_REST = {
  child: 1, generation: 0, protocol: 'echo', env: '', codec: null, read: 0, written: 0, unsure: '', seen: 0, turn: null, interrupted: false,
  session: { program: '', args: [], cwd: '/', model: null, effort: null, speed: null, permission_mode: 'default', resume: null, resume_at: null, home: null, instructions: '', bare: false, private: false, context: null, servers: [] },
  background: [], writing: null, usage: null, context: null, context_shown: 0, phase: null, resume_at: null,
};

/**
 * Gives a conversation a key that stays good whatever becomes of its agents, as in the TypeScript core. The Rust one
 * only knows the keys of the agents it started, by their hash in `runs`, and forgets each with its agent: so the row
 * comes back when it goes, and has the hash in capitals, which is the same to whoever looks for it, and another to
 * the core that closes the connections of an agent that ended. The key of a real agent is lost meanwhile.
 */
const FIXTURE = `
  BEGIN IMMEDIATE;
  ALTER TABLE runs RENAME TO runs_before;
  CREATE TABLE runs (id TEXT PRIMARY KEY, data TEXT NOT NULL, token TEXT COLLATE NOCASE AS (data ->> 'token'));
  INSERT INTO runs (id, data) SELECT id, data FROM runs_before;
  DROP TABLE runs_before;
  CREATE TABLE test_keys (id TEXT PRIMARY KEY, hash TEXT NOT NULL, rest TEXT NOT NULL);
  CREATE TRIGGER test_key_added AFTER INSERT ON runs BEGIN
    UPDATE runs SET data = json_set(data, '$.token', hash) FROM test_keys WHERE runs.id = new.id AND test_keys.id = new.id;
  END;
  CREATE TRIGGER test_key_kept AFTER UPDATE ON runs BEGIN
    UPDATE runs SET data = json_set(data, '$.token', hash) FROM test_keys WHERE runs.id = new.id AND test_keys.id = new.id;
  END;
  CREATE TRIGGER test_key_back AFTER DELETE ON runs BEGIN
    INSERT INTO runs (id, data) SELECT id, rest FROM test_keys WHERE id = old.id AND id IN (SELECT id FROM threads);
  END;
  COMMIT;`;

/** The keys already given, by data folder and conversation. */
const given = new Map<string, string>();

/** The key of an agent that a test speaks for. */
function tokenFor(dataDir: string, thread: string): string {
  const name = `${dataDir} ${thread}`;
  const known = given.get(name);
  if (known !== undefined) return known;
  const token = randomBytes(32).toString('hex');
  const hash = createHash('sha256').update(token).digest('hex').toUpperCase();
  const journal = new Database(join(dataDir, 'boite.db'));
  try {
    journal.run('PRAGMA busy_timeout = 5000');
    if (journal.query("SELECT 1 FROM sqlite_master WHERE name = 'test_keys'").get() === null) journal.run(FIXTURE);
    journal.query('INSERT INTO test_keys VALUES (?1, ?2, ?3)').run(thread, hash, JSON.stringify({ ...AT_REST, thread, token: hash }));
    journal.query('INSERT INTO runs (id, data) SELECT id, rest FROM test_keys WHERE id = ?1 ON CONFLICT (id) DO UPDATE SET data = data').run(thread);
  } finally {
    journal.close();
  }
  given.set(name, token);
  return token;
}
