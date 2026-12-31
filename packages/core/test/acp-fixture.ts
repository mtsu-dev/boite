// What the ACP suites share: the core a test starts, the fake ACP agent and its log.
import { mkdirSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect } from 'bun:test';
import type { PermissionMode, RpcEvents, Settings, WorkflowRun } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { echoThread, startTestCore, startTurn, waitFor } from './harness.ts';
import type { TestCore } from './harness.ts';
import { countLogLines, readScriptedLog, writeScriptedProvider } from './scripted-provider.ts';

/** The fake ACP agent: a real ACP process over stdio, run by bun. */
export const FAKE_AGENT = fileURLToPath(new URL('./fixtures/acp-agent.ts', import.meta.url));

// The core a test started; each test file closes it after each test with `closeAcpCore`.
export let harness: TestCore | null = null;
export let logFile = '';
const reopened: TestCore[] = [];
let restoreDriver: (() => void) | null = null;
let unsubscribeWorkflow: (() => void) | null = null;

/** The driver a test swapped in, put back after the test. */
export function replaceDriver(restore: () => void): void {
  restoreDriver = restore;
}

/** For a test that stopped its core itself. */
export function releaseHarness(): void {
  harness = null;
}

/**
 * A second core on the folder of the test's first one. A test cut by its time limit never reaches the line that
 * stops it, so `closeAcpCore` does: left alive on a removed folder, it fails the test after. Asked for once the
 * test has ended, it stays silent like `waitFor`.
 */
export function reopenCore(first: TestCore): Promise<TestCore> {
  if (harness !== first) return new Promise(() => undefined);
  return startTestCore({ dataDir: first.dataDir }).then(core => {
    // The test may be cut while it stops this core: `closeAcpCore` then waits for that stop, and the folder goes after.
    const stop = core.stop.bind(core);
    let stopping: Promise<void> | undefined;
    core.stop = () => stopping ??= stop();
    reopened.push(core);
    return core;
  });
}

export async function closeAcpCore(): Promise<void> {
  // Closing the core can settle the workflow a timed-out test is still awaiting.
  unsubscribeWorkflow?.();
  unsubscribeWorkflow = null;
  const open = harness;
  harness = null;
  delete process.env['ACP_FAKE_LOG'];
  delete process.env['ACP_FAKE_NO_MODES'];
  delete process.env['ACP_FAKE_REFUSE_MODES'];
  delete process.env['ACP_FAKE_MODE_OPTION'];
  delete process.env['ACP_FAKE_LATE_MODEL'];
  delete process.env['ACP_FAKE_EMPTY_MODELS'];
  delete process.env['ACP_FAKE_REFUSE_SMART'];
  delete process.env['ACP_FAKE_HANG_SMART'];
  delete process.env['ACP_FAKE_NO_IMAGES'];
  delete process.env['ACP_FAKE_VIBE'];
  delete process.env['ACP_FAKE_HANG_INIT'];
  delete process.env['ACP_FAKE_EXIT_AT_START'];
  delete process.env['ACP_FAKE_FORGET'];
  delete process.env['ACP_FAKE_NO_LOAD'];
  delete process.env['ACP_FAKE_LOAD_AUTH'];
  delete process.env['ACP_FAKE_LOAD_BROKEN'];
  delete process.env['ACP_FAKE_COST_PER_PROCESS'];
  delete process.env['ACP_FAKE_OPENCODE2'];
  try {
    for (const core of reopened.splice(0).reverse()) await core.stop();
    if (open !== null) await open.stop();
  } finally {
    restoreDriver?.();
    restoreDriver = null;
  }
}

export async function startCore(settings?: Partial<Settings>, onShutdown?: () => void): Promise<CoreClient> {
  const started = await startTestCore({ settings, onShutdown });
  harness = started;
  logFile = join(started.dataDir, 'acp-fake.log');
  // `spawnChild` gets `process.env` plus the account environment, so this is
  // what reaches the fake agent.
  process.env['ACP_FAKE_LOG'] = logFile;
  return started.connect();
}

export function fakeLog(): string {
  return readScriptedLog(logFile);
}

/** A user descriptor for the fake agent: `protocol: "acp"`, launched as `bun <fixture>`. */
export function writeDescriptor(dataDir: string, images = true): void {
  writeScriptedProvider(dataDir, FAKE_AGENT, {
    id: 'acp-fake',
    schemaVersion: 1,
    name: 'Fake ACP agent',
    shortName: 'AcpFake',
    protocol: 'acp',
    roots: ['{isolationDir}'],
    auth: { kind: 'none' },
    // One model, like OpenCode's shipped descriptor: the agent owns the list,
    // and `providers.probe` is the only way to learn the rest.
    models: [{ id: 'default', name: 'Agent default', default: true }],
    capabilities: {
      approvals: true,
      hooks: false,
      checkpoint: false,
      images,
      planMode: false,
      resume: true,
    },
  });
}

export async function acpAccount(client: CoreClient, projectPath?: string): Promise<{ dataDir: string; projectId: string; accountId: string }> {
  const dataDir = harness?.dataDir ?? '';
  writeDescriptor(dataDir);
  const loaded = await client.call('providers.reload', {});
  expect(loaded.rejected).toEqual([]);
  expect(loaded.loaded.some((provider) => provider.id === 'acp-fake' && provider.available)).toBe(true);

  const project = await client.call('projects.add', { path: projectPath ?? dataDir, name: 'acp' });
  const account = await client.call('accounts.add', {
    providerId: 'acp-fake',
    label: 'Fake',
    useDefaultLocation: true,
  });
  return { dataDir, projectId: project.id, accountId: account.id };
}

export async function acpThread(client: CoreClient, model?: string, permissionMode?: PermissionMode, projectPath?: string): Promise<string> {
  const { projectId, accountId } = await acpAccount(client, projectPath);
  // A model the descriptor does not carry is only accepted once the agent has
  // listed it, which is what the picker does before it offers it.
  if (model !== undefined && model !== 'default') {
    await client.call('providers.probe', { providerId: 'acp-fake', accountId });
  }
  const project = { id: projectId };
  const account = { id: accountId };
  const thread = await client.call('threads.create', {
    projectId: project.id,
    providerId: 'acp-fake',
    accountId: account.id,
    title: 'acp thread',
    ...(model === undefined ? {} : { model }),
    ...(permissionMode === undefined ? {} : { permissionMode }),
  });
  await client.call('threads.subscribe', { threadId: thread.id });
  return thread.id;
}

export async function acpSubagent(client: CoreClient): Promise<string> {
  const { accountId } = await acpAccount(client);
  const { threadId } = await echoThread(harness!, client, 'Parent');
  await client.call('delegation.configure', { threadId, config: {
    ...harness!.core.delegation.config(threadId),
    profiles: [{ id: 'acp', name: 'ACP', providerId: 'acp-fake', accountId, model: 'default', effort: null }],
  } });
  const { thread } = await client.call('delegation.spawn', { threadId, profileId: 'acp', task: 'First delegated turn', requestId: 'acp-subagent' });
  await waitFor(() => harness!.core.threads.require(thread.id).archived);
  return thread.id;
}

export async function acpWorkflowStep(client: CoreClient, worktree = false): Promise<{ rootId: string; runId: string; threadId: string }> {
  const h = harness!;
  const path = worktree ? join(h.dataDir, 'git-project') : undefined;
  if (path) {
    mkdirSync(path);
    for (const args of [['init', '-q'], ['-c', 'user.name=Boite test', '-c', 'user.email=test@boite.invalid', 'commit', '-q', '--allow-empty', '-m', 'fixture']]) {
      const git = Bun.spawnSync(['git', ...args], { cwd: path, stderr: 'pipe' });
      if (!git.success) throw new Error(git.stderr.toString());
    }
  }
  const { accountId, projectId } = await acpAccount(client, path);
  const rootId = worktree ? (await client.call('threads.create', {
    projectId, providerId: 'echo', accountId: (await client.call('accounts.list', {})).find(account => account.providerId === 'echo')!.id,
    title: 'Workflow parent',
  })).id : (await echoThread(h, client, 'Workflow parent')).threadId;
  await client.call('delegation.configure', { threadId: rootId, config: {
    ...h.core.delegation.config(rootId),
    profiles: [{ id: 'acp', name: 'ACP', providerId: 'acp-fake', accountId, model: 'default', effort: null }],
  } });
  const run = await client.call('workflows.start', { threadId: rootId, requestId: 'acp-workflow', plan: {
    name: 'ACP workflow', steps: [{ id: 'step', profile: 'acp', task: 'First attempt [internal]', worktree }],
  } });
  // Settlement may already have committed by the time the start reply arrives.
  let settled = h.core.workflows.get(rootId, run.id);
  if (settled.finishedAt === null) {
    const finished = Promise.withResolvers<WorkflowRun>();
    const off = h.core.bus.onCommitted((name, payload) => {
      if (name !== 'workflows.changed') return;
      const change = payload as RpcEvents['workflows.changed'];
      if (change.threadId !== rootId || change.runId !== run.id) return;
      const current = h.core.workflows.get(rootId, run.id);
      if (current.finishedAt !== null) finished.resolve(current);
    });
    unsubscribeWorkflow = off;
    try {
      settled = await finished.promise;
    } finally {
      off();
      unsubscribeWorkflow = null;
    }
  }
  expect(settled.status).toBe('failed');
  const threadId = settled.nodes[0]!.instances[0]!.threadId!;
  if (worktree) {
    // An explicit follow-up opens the managed checkout before starting ACP.
    await h.core.delegation.worktrees.enter(threadId);
  }
  return { rootId, runId: run.id, threadId };
}

/** A fresh core with one ACP thread on it, the opening of most tests here. */
export async function startThread(
  settings?: Partial<Settings>,
  ...thread: [model?: string, permissionMode?: PermissionMode]
): Promise<{ client: CoreClient; threadId: string }> {
  const client = await startCore(settings);
  return { client, threadId: await acpThread(client, ...thread) };
}

/** How many times the fake was told to switch to a given mode. */
export function setModeCount(modeId: string): number {
  return countLogLines(fakeLog(), `set_mode ${modeId}`);
}

/** Everything the core logged on this connection, as `<level> <message>` lines. */
export function collectLogs(client: CoreClient): string[] {
  const lines: string[] = [];
  client.on('core.log', (entry) => {
    lines.push(`${entry.level} ${entry.message}`);
  });
  return lines;
}

/** How many times a given `<configId> <value>` pair was set on the fake. */
export function configCount(pair: string): number {
  return countLogLines(fakeLog(), `set_config_option ${pair}`);
}

/** One `initialize` per agent process, which is what the probe cache saves. */
export function initializeCount(): number {
  return countLogLines(fakeLog(), 'initialize');
}

export async function finishTurn(client: CoreClient, threadId: string, prompt: string): Promise<RpcEvents['turn.finished']> {
  const { finished } = await startTurn(client, threadId, prompt, 20000);
  return finished;
}

export async function runTurn(client: CoreClient, threadId: string, prompt: string): Promise<void> {
  const { finished } = await startTurn(client, threadId, prompt, 20000);
  const done = await finished;
  expect(done.error).toBeNull();
  expect(done.status).toBe('done');
}
