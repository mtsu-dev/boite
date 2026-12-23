/**
 * What `core.<path>` is where the core is another program: each answer comes from the contract, or for turns and
 * messages from the rows of the journal, which are what a client receives. What is not here is `inside`.
 */
import { Database } from 'bun:sqlite';
import { createHash, randomBytes } from 'node:crypto';
import { join } from 'node:path';
import type { Message, RpcMethodName, RpcMethods, ThreadSummary, Turn } from '../../packages/contracts/src/index.ts';
import type { CoreClient } from '../../packages/core/src/client.ts';

/** A core as the bridge has it. */
export interface Far {
  dataDir: string;
  /** Asks and waits, as the owner. */
  now<M extends RpcMethodName>(method: M, params: RpcMethods[M]['params']): RpcMethods[M]['result'];
  /** Another client of the owner, for what may need this thread before it answers. */
  client(): Promise<CoreClient>;
  stop(): Promise<void>;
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
  const later = async <M extends RpcMethodName>(method: M, params: RpcMethods[M]['params']): Promise<RpcMethods[M]['result']> =>
    (await far.client()).call(method, params);
  const rows = <T>(sql: string, ...given: string[]): T[] => {
    const journal = new Database(join(far.dataDir, 'boite.db'), { readonly: true });
    try {
      return (journal.query(sql).all(...given) as { data: string }[]).map(({ data }) => JSON.parse(data) as T);
    } finally {
      journal.close();
    }
  };
  /** One of a list, or the refusal of the core for one that is not there. */
  const need = <T>(found: T | null | undefined, field: string, id: unknown): T => {
    if (found == null) throw new Error(`${field}: expected one of this core, received ${String(id)}`);
    return found;
  };

  const threads = (): ThreadSummary[] => now('threads.list', { includeArchived: true });
  const thread = (id: string): ThreadSummary | null => threads().find((one) => one.id === id) ?? null;
  const turns = (id: string): Turn[] => rows('SELECT data FROM turns WHERE thread = ? ORDER BY rowid', id);
  const messages = (threadId: string): Message[] => {
    const all: Message[] = [];
    for (let before: string | null | undefined; before !== null;) {
      const page = now('messages.list', { threadId, fullText: true, ...(before === undefined ? {} : { before }) });
      all.unshift(...page.messages);
      before = page.before;
    }
    return all;
  };
  const accounts = () => now('accounts.list', {});
  const projects = () => now('projects.list', {});
  const providers = () => now('providers.list', {}).loaded;

  return {
    'accounts.add': (params) => now('accounts.add', params),
    'accounts.list': accounts,
    'accounts.require': (id) => need(accounts().find((one) => one.id === id), 'accountId', id),
    'activity.get': (threadId) => now('threads.get', { threadId, limit: 1 }).activity,
    'agents.tokenFor': (threadId) => tokenFor(far.dataDir, threadId),
    close: () => far.stop(),
    'delegation.config': (threadId) => now('delegation.get', { threadId }).config,
    'delegation.configure': (threadId, config) => now('delegation.configure', { threadId, config }),
    'delegation.get': (threadId) => now('delegation.get', { threadId }),
    'group.create': (name) => later('group.create', { name }),
    'group.invite': () => later('group.invite', {}),
    'group.join': (invite) => later('group.join', { invite }),
    'group.view': () => now('group.get', {}),
    'journal.getAccount': (id) => accounts().find((one) => one.id === id) ?? null,
    'journal.getMessage': (id) => {
      const [row] = rows<Message>('SELECT data FROM messages WHERE id = ?', id);
      return row === undefined ? null : messages(row.threadId).find((one) => one.id === id) ?? null;
    },
    'journal.getProject': (id) => projects().find((one) => one.id === id) ?? null,
    'journal.getThread': thread,
    'journal.getTurn': (id) => rows<Turn>('SELECT data FROM turns WHERE id = ?', id)[0] ?? null,
    'journal.lastTurn': (id) => turns(id).at(-1) ?? null,
    'journal.listMessages': messages,
    'journal.listProjects': projects,
    'journal.listThreads': (projectId, { includeArchived = true } = {}) => now('threads.list', { includeArchived, ...(projectId === undefined ? {} : { projectId }) }),
    'journal.listTurns': turns,
    'journal.runningTurn': (id) => turns(id).find((turn) => turn.status === 'running') ?? null,
    'projects.list': projects,
    'projects.require': (id) => need(projects().find((one) => one.id === id), 'projectId', id),
    'providers.get': (id) => shown(providers().find((one) => one.id === id), `core.providers.get('${id}')`),
    'providers.list': providers,
    'providers.require': (id) => shown(need(providers().find((one) => one.id === id), 'providerId', id), `core.providers.require('${id}')`),
    'scheduler.state': () => now('scheduler.get', {}),
    'settings.get': () => now('settings.get', {}),
    'settings.set': (patch) => now('settings.set', patch),
    'threads.archive': (threadId, archived = true, ...more) => now('threads.archive', { threadId, archived, ...none(more, 'core.threads.archive') }),
    'threads.create': (params, ...more) => now('threads.create', { ...params, ...none(more, 'core.threads.create') }),
    'threads.get': (threadId) => now('threads.get', { threadId }),
    'threads.isBusy': (id) => need(thread(id), 'threadId', id).status !== 'idle',
    'threads.list': (params) => now('threads.list', params ?? {}),
    'threads.listQuestions': (threadId) => now('questions.list', { threadId }),
    // The core has the words for one it does not know.
    'threads.require': (threadId) => thread(threadId) ?? now('threads.get', { threadId, limit: 1 }),
    'threads.startTurn': (threadId, prompt, ...more) => now('turns.start', { threadId, prompt, ...none(more, 'core.threads.startTurn') }),
    'threads.stopTurn': (threadId, ...more) => now('turns.stop', { threadId, ...none(more, 'core.threads.stopTurn') }).stopped,
    'workflows.get': (threadId, runId) => now('workflows.get', { threadId, runId }),
  };
}

/** Nothing: what else such a function takes has no words in the contract. */
function none(more: unknown[], path: string): object {
  if (more.some((one) => one !== undefined)) throw new Inside(`${path}(more)`);
  return {};
}

/** A record that the contract tells in part only: the rest of it is inside. */
function shown<T extends object>(record: T | undefined, path: string): T | undefined {
  const asked = (key: string | symbol): string => `${path}.${String(key)}`;
  return record && new Proxy(record, {
    get: (it, key) => {
      if (typeof key === 'string' && !(key in it) && key !== 'then' && key !== 'toJSON') throw new Inside(asked(key));
      return Reflect.get(it, key) as unknown;
    },
    set: (_, key) => { throw new Inside(`${asked(key)} =`); },
  });
}

/** What a test may change without a word: it only spares the TypeScript core a look at the network. */
const IGNORED = ['contacts.selfUrl', 'plugins.updateSources'];

/** Stands for `core`: what is answered, by its path, and `inside` for the rest. */
export function coreOf(far: Far): unknown {
  const known = answers(far);
  const part = (path: string): unknown => new Proxy(() => undefined, {
    get(_, key) {
      // An assertion that prints the value, or an `await`, asks for these.
      if (typeof key === 'symbol' || key === 'then' || key === 'toJSON') return undefined;
      const next = path === '' ? key : `${path}.${key}`;
      if (next in known) return known[next];
      if (path === '') return part(key);
      throw new Inside(`core.${next}`);
    },
    set(_, key) {
      const next = path === '' ? String(key) : `${path}.${String(key)}`;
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
