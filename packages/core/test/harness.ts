import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { OPEN_AGENT_DEFAULTS, testBuildVersion, type RpcEvents, type Settings, type Turn } from '@boite/contracts';
import { connect, LONGEST_PAUSE_MS, waitLimit } from '../src/client.ts';
import type { CoreClient } from '../src/client.ts';
import { Core, CORE_VERSION, type CoreOptions } from '../src/core.ts';
import { newToken } from '../src/ids.ts';
import { MemoryVault } from '../src/platform/secret-vault.ts';
import { startServer } from '../src/server.ts';
import type { RunningServer } from '../src/server.ts';
import { UpgradeError } from '../src/ws-client.ts';

export interface TestCore {
  core: Core;
  server: RunningServer;
  url: string;
  token: string;
  dataDir: string;
  connect(): Promise<CoreClient>;
  stop(): Promise<void>;
}

/**
 * The suite runs as a Dev build, on a Release or a Nightly commit too: the
 * tests of a tagged feature would otherwise fail on the day one is stamped.
 */
export const TEST_VERSION = testBuildVersion(CORE_VERSION);

export interface TestCoreOptions {
  /** Restart fixtures can retain the address peers already trust, like an installed core. */
  port?: number;
  serverUpdates?: CoreOptions['serverUpdates'];
  bundleHash?: string;
  helloTimeoutMs?: number;
  relayCongestionTimeoutMs?: number;
  settings?: Partial<Settings>;
  /** `boot`: keep `agentBotCreation`, `coordinationReach` and `contacts` as the core's own start stored them. */
  agentDefaults?: 'boot';
  boiteGuide?: boolean;
  onShutdown?: () => void;
  retentionPassMs?: number;
  slowReadMs?: number;
  loadSampling?: CoreOptions['loadSampling'];
  pullRequestWatches?: CoreOptions['pullRequestWatches'];
  /** A data directory an earlier test core used: the restart a test wants to see. The test removes it. */
  dataDir?: string;
  /** The version the core is, instead of its package's: a test names a Release to read what it holds off. */
  version?: string;
  /** The secret vault; a memory vault by default, so no test reaches the system's. */
  secretVault?: CoreOptions['secretVault'];
  /** The admin policy file; a missing file inside the data directory by default, so the machine's never applies. */
  policyFile?: string;
  /** Google's addresses on a local server, and a shorter mail poll (`agents/mail/mailboxes.ts`). */
  mail?: CoreOptions['mail'];
}

const HOST_AGENT_OPT_INS = [
  'BOITE_E2E_CLAUDE', 'BOITE_E2E_CODEX', 'BOITE_E2E_GROK', 'BOITE_E2E_GROK_QUOTA', 'BOITE_E2E_GROK_PROXY',
  'BOITE_E2E_OPENCODE', 'BOITE_E2E_OPENCODE2', 'BOITE_E2E_PI', 'BOITE_E2E_HERMES', 'BOITE_E2E_VIBE', 'BOITE_E2E_ANTIGRAVITY',
  'BOITE_E2E_ANTIGRAVITY_INSTALL', 'BOITE_E2E_INSTALLS', 'BOITE_E2E_PLUGIN_INSTALL', 'BOITE_E2E_COUNCIL',
  'BOITE_E2E_COLD_WAKE', 'BOITE_BENCH_CLAUDE', 'BOITE_BENCH_HOST_AGENTS',
];

/** Hold admission as an account login would, without limiting unrelated work. */
export function holdAccountTurns(harness: TestCore, accountId?: string): () => void {
  const blocksAccount = harness.core.plugins.blocksAccount;
  harness.core.plugins.blocksAccount = id => accountId === undefined || id === accountId || blocksAccount.call(harness.core.plugins, id);
  return () => {
    harness.core.plugins.blocksAccount = blocksAccount;
    harness.core.scheduler.onSettingsChanged();
  };
}

/** Scripted SDK tests supply their own capabilities and executable, independent of shipped catalogs. */
export function scriptedClaude(harness: TestCore): void {
  const descriptor = harness.core.providers.require('claude');
  const levels = ['low', 'medium', 'high', 'xhigh', 'max', 'ultrathink'].map(id => ({ id, label: id }));
  descriptor.models = [
    { id: 'claude-sonnet-5', name: 'Scripted Sonnet', default: true, effort: { levels, default: 'high' } },
    { id: 'claude-opus-5', name: 'Scripted Opus', effort: { levels, default: 'high' } },
    { id: 'claude-opus-4-7', name: 'Scripted legacy Opus', effort: { levels: levels.slice(0, 3), default: 'high' } },
    { id: 'claude-haiku-4-5-20251001', name: 'Scripted Haiku' },
  ];
  for (const profile of Object.values(descriptor.profiles)) {
    if (profile) profile.executable = [{ kind: 'file', value: process.execPath }];
  }
}

/**
 * Windows hands out its local ports in order, and when several processes reach the end of the range together
 * it now and then refuses, at once, a connection to a server that listens. The same connection then passes,
 * so one that fails to connect within a second is tried once more, and says so in the log. A server that is
 * not there refuses both; a timeout or an answer that is no upgrade is never tried again.
 */
export async function openingTwice<T>(open: () => Promise<T>, platform: string = process.platform): Promise<T> {
  const began = performance.now();
  try {
    return await open();
  } catch (error) {
    const cause = error instanceof Error ? error.cause : undefined;
    const refused = cause instanceof UpgradeError && !cause.timedOut && cause.message.startsWith('could not connect to 127.0.0.1:');
    if (platform !== 'win32' || !refused || performance.now() - began > 1000) throw error;
    console.warn(`[harness] second connection attempt: ${cause.message}`);
    return open();
  }
}

export async function startTestCore(options: TestCoreOptions = {}): Promise<TestCore> {
  const dataDir = options.dataDir ?? mkdtempSync(join(tmpdir(), 'boite-core-'));
  process.env.BOITE_DATA_DIR = dataDir;
  // Drafts land in the test's own directory, never in the user's Documents.
  process.env.BOITE_DRAFTS_DIR = join(dataDir, 'Documents', 'Boite');
  // The echo provider ships only when asked for; every test drives it.
  process.env.BOITE_ECHO = '1';
  // No test runs the agents installed on this machine, unless an opt-in live
  // test asked for them: a version check or a probe would start the user's CLIs.
  const live = HOST_AGENT_OPT_INS.some(name => process.env[name] === '1');
  process.env.BOITE_HOST_AGENTS = live ? '1' : '0';
  // A group never reads this machine's Tailscale state: tests give loopback addresses only.
  process.env.BOITE_TAILNET = '0';
  // A shell the tests open must not write what they type into the user's own
  // PowerShell or bash history: cmd and sh keep none.
  process.env.BOITE_TERMINAL_SHELL = process.platform === 'win32' ? (process.env.ComSpec ?? 'C:\\Windows\\System32\\cmd.exe') : '/bin/sh';

  const token = newToken();
  const journalExisted = existsSync(join(dataDir, 'journal.db'));
  const core = new Core({ dataDir, token, version: options.version ?? TEST_VERSION, onShutdown: options.onShutdown, bundleHash: options.bundleHash, serverUpdates: options.serverUpdates, retentionPassMs: options.retentionPassMs, loadSampling: options.loadSampling, pullRequestWatches: options.pullRequestWatches, secretVault: options.secretVault ?? (() => Promise.resolve(new MemoryVault())), policyFile: options.policyFile ?? join(dataDir, 'no-policy.json'), ...(options.mail ? { mail: options.mail } : {}) });
  // The scripted agents echo their prompt, and the line that teaches `boite ask`
  // would ride along in every reply: a test that wants it turns it back on.
  // A new data directory starts closed (`agentBotCreation`, `coordinationReach`); the suites written before
  // those settings drive agents across projects and machines, so the harness opens it unless a test asks for the start as shipped.
  // Contacts start off on a new data directory too (`contacts`); the contact suites predate the switch, so it is on for them the same way.
  core.settings.set({ asyncQuestions: false, ...(journalExisted || options.agentDefaults === 'boot' ? {} : { ...OPEN_AGENT_DEFAULTS, contacts: true }), ...options.settings });
  // An install never reads the real update sources on GitHub: a test that needs one sets its own.
  core.plugins.updateSources = {};
  // Keep scripted replies limited to test input unless testing session context.
  if (!options.boiteGuide) core.journal.setSetting('brain', { path: null, enabled: false, boiteGuide: false });

  // Finish the setup snapshot before the server subscribes, so its delayed
  // broadcast cannot reach a test observing only its own scheduler changes.
  await Promise.resolve();

  const server = startServer({
    core,
    host: '127.0.0.1',
    port: options.port ?? 0,
    ...(options.helloTimeoutMs === undefined ? {} : { helloTimeoutMs: options.helloTimeoutMs }),
    ...(options.slowReadMs === undefined ? {} : { slowReadMs: options.slowReadMs }),
    ...(options.relayCongestionTimeoutMs === undefined ? {} : { relayCongestionTimeoutMs: options.relayCongestionTimeoutMs }),
    // Read now, not when `server.ts` loaded: an end-to-end test names the UI it built first (`tests/e2e/lib/prod-ui.ts`).
    ...(process.env.BOITE_UI_DIR ? { uiDir: process.env.BOITE_UI_DIR } : {}),
  });

  const clients: CoreClient[] = [];
  // A test that shuts the core down itself still has `afterEach` calling this,
  // and closing a journal or a bus twice is not the thing under test.
  let stopped = false;
  return {
    core,
    server,
    url: server.url,
    token,
    dataDir,
    async connect(): Promise<CoreClient> {
      const client = await openingTwice(() => connect(server.url, token));
      clients.push(client);
      return client;
    },
    async stop(): Promise<void> {
      if (stopped) return;
      stopped = true;
      // Before anything closes: a wait still polling from here on belongs to a
      // test that already ended, and it must stay silent rather than land in the next one.
      stops += 1;
      for (const client of clients) client.close();
      await server.stop();
      await core.close();
      delete process.env.BOITE_DATA_DIR;
      if (options.dataDir === undefined) await removeDir(dataDir);
    },
  };
}

/** A project directory inside the test data directory, so nothing outside it is touched. */
export function testProject(harness: TestCore, client: CoreClient): Promise<{ id: string; path: string }> {
  return client.call('projects.add', { path: harness.dataDir, name: 'test' });
}

export async function echoThread(
  harness: TestCore,
  client: CoreClient,
  title = 'echo thread',
): Promise<{ threadId: string; accountId: string }> {
  const project = await testProject(harness, client);
  const accounts = await client.call('accounts.list', {});
  const account = accounts.find((entry) => entry.providerId === 'echo');
  if (account === undefined) throw new Error('no echo account');
  const thread = await client.call('threads.create', {
    projectId: project.id,
    providerId: 'echo',
    accountId: account.id,
    title,
  });
  return { threadId: thread.id, accountId: account.id };
}

/** The turn another agent's letter opens on a thread at rest. */
export async function letterTurn(harness: TestCore, from: string, to: string, text: string): Promise<Turn> {
  const { coordination, journal } = harness.core;
  for (const id of [from, to]) coordination.configure(id, { mode: 'brief', resources: '', remote: false, paused: false });
  const before = new Set(journal.listTurns(to).map(turn => turn.id));
  await coordination.send({ threadId: from, to: coordination.get(to).self, text, requestId: crypto.randomUUID() });
  const opened = () => journal.listTurns(to).find(turn => turn.execution?.operation === 'coordination' && !before.has(turn.id));
  await waitFor(() => opened() !== undefined);
  return opened()!;
}

/** A new client on an echo thread it already follows, the opening of many echo tests. */
export async function openEchoThread(harness: TestCore): Promise<{ client: CoreClient; threadId: string }> {
  const client = await harness.connect();
  const { threadId } = await echoThread(harness, client);
  await client.call('threads.subscribe', { threadId });
  return { client, threadId };
}

/**
 * Starts a turn with the wait for its end already listening, so a fast turn
 * cannot finish unseen. The end comes back unawaited: the test awaits it where
 * it asserts on it.
 */
export async function startTurn(
  client: CoreClient,
  threadId: string,
  prompt: string,
  timeoutMs?: number,
): Promise<{ finished: Promise<RpcEvents['turn.finished']> }> {
  const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, timeoutMs);
  await client.call('turns.start', { threadId, prompt });
  return { finished };
}

/**
 * The context gauge as the clients see it, one entry per change: the token
 * count, or `'pending'` while the agent has compacted and measured nothing yet.
 */
export function recordReadings(client: CoreClient, threadId: string): (number | 'pending')[] {
  const readings: (number | 'pending')[] = [];
  client.on('thread.updated', (thread) => {
    if (thread.id !== threadId || thread.context == null) return;
    const reading = thread.context.pending === true ? 'pending' : thread.context.tokens;
    if (readings.at(-1) !== reading) readings.push(reading);
  });
  return readings;
}

/** How many test cores have stopped. A wait that outlives a stop was abandoned by its test. */
let stops = 0;

/**
 * Archives the thread through a write that fails after the thread row is
 * saved, so the whole transaction rolls back. Returns the error it threw;
 * any other failure, an early refusal included, is thrown on.
 */
export function rolledBackArchive(harness: TestCore, threadId: string): unknown {
  const announce = harness.core.projects.announce;
  harness.core.projects.announce = () => { throw new Error('injected failure after the thread was written'); };
  try { harness.core.threads.archive(threadId, true); }
  catch (error) {
    if (!(error instanceof Error) || !error.message.includes('injected failure')) throw error;
    return error;
  }
  finally { harness.core.projects.announce = announce; }
  throw new Error('the archive did not fail');
}

/**
 * Polls until `predicate` holds. A predicate that throws rejects the wait. A wait
 * whose test core stopped while it polled goes quiet instead: bun fails the
 * running test on any late rejection, so a wait left behind by a failed test
 * (its predicate now reading a closed journal) would otherwise fail the next test,
 * whose own wait then fails the one after, down the whole file.
 * One pause takes at most `LONGEST_PAUSE_MS` from the limit: CI runners stand still for seconds.
 * On an Intel Mac the limit is that of `waitLimit`.
 */
export function waitFor(predicate: () => boolean, timeoutMs = 5000): Promise<void> {
  let left = waitLimit(timeoutMs), seen = performance.now();
  const generation = stops;
  // Capture the waiting fixture, before the timer loses its caller's stack.
  const timeout = new Error('timed out waiting for a condition');
  return new Promise<void>((resolve, reject) => {
    const tick = (): void => {
      if (stops !== generation) return;
      let held: boolean;
      try {
        held = predicate();
      } catch (error) {
        reject(error);
        return;
      }
      if (held) {
        resolve();
        return;
      }
      const now = performance.now();
      left -= Math.min(now - seen, LONGEST_PAUSE_MS);
      seen = now;
      if (left < 0) {
        reject(timeout);
        return;
      }
      setTimeout(tick, 10);
    };
    tick();
  });
}

/**
 * Sends what `core` keeps for that machine and waits until it took it all. `flush` alone
 * returns at once while a send the outbox started by itself is still on its way, so a
 * check right after it can run before that send lands. It is asked again because that
 * earlier send can still fail, and the outbox then waits 5 s before its next try.
 */
export async function delivered(core: Core, coreId: string): Promise<void> {
  const { remote } = core.delegation;
  let failure: unknown;
  await remote.flush(coreId);
  await waitFor(() => {
    if (failure !== undefined) throw failure;
    const { reports, stops } = remote.waiting(coreId);
    if (reports + stops === 0) return true;
    remote.flush(coreId).catch(error => { failure = error; });
    return false;
  });
}

/** Windows holds the journal files a moment after close; a few retries beat a flaky teardown. */
export async function removeDir(dir: string, attempts = 20): Promise<void> {
  for (let attempt = 0; attempt < attempts; attempt += 1) {
    try {
      rmSync(dir, { recursive: true, force: true });
      return;
    } catch {
      await new Promise<void>((resolve) => setTimeout(resolve, 25));
    }
  }
}

/**
 * Subagents and memory passes off for a persistent agent: what a scenario
 * reads then stays within the echo driver's 2,000-token context window, which
 * the subagent guide would fill and compact in the middle of it.
 */
export async function quietAgent(client: { call: Awaited<ReturnType<TestCore['connect']>>['call'] }, agent: { id: string; revision: number }) {
  // Nor a morning brief, which would wake it at 09:00 in the middle of a scenario (agents-writing.test.ts covers it).
  const { routines } = await client.call('agents.snapshot', {});
  for (const routine of routines) if (routine.agentId === agent.id && routine.builtin === 'morning') await client.call('agents.routine.remove', { routineId: routine.id });
  const runtime = await client.call('agents.runtime.get', { agentId: agent.id });
  return client.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: agent.revision, config: { ...runtime, subagents: { ...runtime.subagents, enabled: false }, autoMemory: false } });
}

/**
 * Records every query of `h`'s journal that reads `table` by a full scan (EXPLAIN QUERY PLAN
 * says SCAN <table>): one runs on the event loop and blocks the core for seconds on a large
 * journal. Returns the SQL seen so far; the wrapper is undone with the core.
 */
export function fullScans(h: TestCore, table: 'messages' | 'turns' | 'threads' | 'settings'): () => string[] {
  return recordPlans(h, table, plan => plan.some(step => new RegExp(`^SCAN ${table}\\b`).test(step.detail)));
}

/** The same for a query that reads every row it matches to sort them, before it gives the first: a `LIMIT` saves nothing there. */
export function wholeSorts(h: TestCore, table: 'messages' | 'turns' | 'threads' | 'settings'): () => string[] {
  const read = new RegExp(`^(?:SCAN|SEARCH) ${table}\\b`);
  return recordPlans(h, table, plan => plan.some(sort => sort.detail.startsWith('USE TEMP B-TREE FOR ORDER BY') && plan.some(step => step.parent === sort.parent && read.test(step.detail))));
}

interface PlanStep { parent: number; detail: string }

function recordPlans(h: TestCore, table: 'messages' | 'turns' | 'threads' | 'settings', found: (plan: PlanStep[]) => boolean): () => string[] {
  const db = h.core.journal.db;
  const query = db.query.bind(db), prepare = db.prepare.bind(db);
  const seen = new Set<string>();
  const record = (sql: string): void => {
    if (new RegExp(`\\b${table}\\b`).test(sql) && !/^\s*EXPLAIN/i.test(sql)) {
      // `?1` may repeat: it takes one value.
      const numbered = (sql.match(/\?(\d+)/g) ?? []).map(ref => Number(ref.slice(1)));
      const params = Array<string>(numbered.length > 0 ? Math.max(...numbered) : sql.split('?').length - 1).fill('x');
      let plan: PlanStep[] = [];
      // Its own statement, finalized at once: a cached one left open fails the caller's savepoint.
      const explain = prepare(`EXPLAIN QUERY PLAN ${sql}`);
      try { plan = explain.all(...params) as PlanStep[]; } catch { /* named parameters: not judged */ } finally { explain.finalize(); }
      if (found(plan)) seen.add(sql.replace(/\s+/g, ' ').trim());
    }
  };
  db.query = ((sql: string) => { record(sql); return query(sql); }) as typeof db.query;
  db.prepare = ((sql: string, ...rest: []) => { record(sql); return prepare(sql, ...rest); }) as typeof db.prepare;
  return () => [...seen];
}
