// What the Codex suites share: the core a test starts, the fake Codex app-server and its log.
import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { expect } from 'bun:test';
import type { PermissionMode, Settings } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { USAGE_DRAIN } from '../src/drivers/codex/usage-report.ts';
import { startTestCore, startTurn } from './harness.ts';
import type { TestCore } from './harness.ts';
import { countLogLines, readScriptedLog, writeScriptedProvider } from './scripted-provider.ts';

/** The fake Codex app-server: a real ndjson JSON-RPC process over stdio, run by bun. */
export const FAKE_SERVER = fileURLToPath(new URL('./fixtures/codex-server.ts', import.meta.url));
/** The fixture's environment switches a test may set; every one is cleared after it. */
const FAKE_SWITCHES = ['CODEX_FAKE_LOGIN_EMAIL', 'CODEX_FAKE_NO_LIVE_SETTINGS', 'CODEX_FAKE_FORK_ERROR', 'CODEX_FAKE_FORK_SAME', 'CODEX_FAKE_LOST', 'CODEX_FAKE_DEAF', 'CODEX_FAKE_SLOW_START', 'CODEX_FAKE_OUTPUT_GATE', 'CODEX_FAKE_HOOKS', 'CODEX_FAKE_INIT_FAILURES', 'CODEX_FAKE_INIT_ERROR', 'CODEX_FAKE_CRASH_ERROR', 'CODEX_FAKE_INIT_RPC_ERROR', 'CODEX_FAKE_LOGIN_WAIT', 'CODEX_FAKE_RESET_CREDITS', 'CODEX_FAKE_RESET_ERROR', 'CODEX_FAKE_SLOW_MODELS', 'CODEX_FAKE_ARCHIVED', 'CODEX_FAKE_MCP', 'CODEX_FAKE_CONFIG_READ_ERROR', 'CODEX_FAKE_CONFIG', 'CODEX_FAKE_GRACE', 'CODEX_FAKE_CONFIG_READ_HANG', 'CODEX_FAKE_SKILLS', 'CODEX_FAKE_SLOW_SKILLS', 'CODEX_FAKE_PREDICTION', 'CODEX_FAKE_LIMITED_MODEL', 'CODEX_FAKE_BUCKET_RESETS', 'CODEX_FAKE_RESUME_USAGE', 'CODEX_FAKE_COMPACT', 'CODEX_FAKE_RESUMED_MODEL', 'CODEX_FAKE_MODALITIES', 'CODEX_FAKE_VERSION'];

/** The core a test started; `closeCodexCore` stops it. */
export let harness: TestCore | null = null;
let logFile = '';
const USAGE_DRAIN_MS = USAGE_DRAIN.ms;
/**
 * For a turn whose usage comes after its completion: a retired process waits only 250 ms for it, which a loaded
 * runner can spend between the fake's completion and its usage, so the usage would be lost with the process.
 */
export function holdUsageDrain(): void { USAGE_DRAIN.ms = 30_000; }

/** Keeps the usage a fake turn sends after its completion until the returned call. Set it before the turn starts. */
export function holdLateUsage(): () => void {
  const gate = join(harness!.dataDir, 'usage-ready');
  process.env['CODEX_FAKE_USAGE_GATE'] = gate;
  return () => writeFileSync(gate, 'ready');
}

/** After each test of a file that shares this fixture. */
export async function closeCodexCore(): Promise<void> {
  const open = harness;
  harness = null;
  delete process.env['CODEX_FAKE_LOG'];
  delete process.env['CODEX_FAKE_USAGE_GATE'];
  USAGE_DRAIN.ms = USAGE_DRAIN_MS;
  delete process.env['CODEX_FAKE_STARTUP_GATE'];
  for (const name of FAKE_SWITCHES) delete process.env[name];
  if (open !== null) await open.stop();
}

export async function startCore(settings?: Partial<Settings>): Promise<CoreClient> {
  const started = await startTestCore(settings === undefined ? {} : { settings });
  harness = started;
  logFile = join(started.dataDir, 'codex-fake.log');
  // `spawnChild` gets `process.env` plus the account environment, so this is
  // what reaches the fake server.
  process.env['CODEX_FAKE_LOG'] = logFile;
  return started.connect();
}

/** A fresh core with one Codex thread on it, the opening of most tests here. */
export async function startThread(
  settings?: Partial<Settings>,
  ...thread: [permissionMode?: PermissionMode, effort?: string]
): Promise<{ client: CoreClient; threadId: string }> {
  const client = await startCore(settings);
  return { client, threadId: await codexThread(client, ...thread) };
}

/** Ends the running core so the next `startCore` gets a fresh data directory and log. */
export async function stopCore(): Promise<void> {
  const open = harness;
  harness = null;
  if (open !== null) await open.stop();
}

export function fakeLog(): string {
  return readScriptedLog(logFile);
}

/** The `config` each conversation's thread opened with, oldest first, at least one; the thread of a title or a translation (`title.ts`) is left out. */
export function threadConfigs(): Record<string, unknown>[] {
  const configs = fakeLog().split('\n').filter(line => /^config:thread\/(start|resume) /.test(line))
    .map(line => JSON.parse(line.slice(line.indexOf(' ') + 1)) as Record<string, unknown>)
    .filter(config => 'tools.update_plan.enabled' in config);
  expect(configs).not.toBeEmpty();
  return configs;
}

/** A user descriptor for the fake server: `protocol: "codex-appserver"`, launched as `bun <fixture>`. */
export function writeDescriptor(dataDir: string, launcher?: string): void {
  writeScriptedProvider(dataDir, FAKE_SERVER, {
    id: 'codex-fake',
    schemaVersion: 1,
    name: 'Fake Codex app-server',
    shortName: 'CodexFake',
    protocol: 'codex-appserver',
    roots: ['{isolationDir}'],
    auth: { kind: 'none' },
    models: [
      {
        id: 'fake-codex',
        name: 'Fake Codex',
        default: true,
        effort: {
          levels: [
            { id: 'low', label: 'Low' },
            { id: 'high', label: 'High' },
          ],
          default: 'low',
        },
      },
      // The shipped descriptor's one model: "the agent keeps its own". A probe
      // keeps it first, and the driver never puts it on the wire.
      { id: 'default', name: 'Agent default' },
    ],
    capabilities: {
      approvals: true,
      hooks: false,
      checkpoint: false,
      images: true,
      planMode: true,
      resume: true,
    },
  });
  if (launcher === undefined) return;
  // Started through a launcher file of its own, which an update can rewrite.
  const file = join(dataDir, 'providers', 'codex-fake.json');
  const descriptor = JSON.parse(readFileSync(file, 'utf8')) as { profiles: Record<string, { executable: unknown; launch: unknown }> };
  for (const profile of Object.values(descriptor.profiles)) {
    profile.executable = [{ kind: 'file', value: launcher }];
    profile.launch = { args: [] };
  }
  writeFileSync(file, JSON.stringify(descriptor), 'utf8');
}

export async function codexAccount(client: CoreClient, launcher?: string): Promise<{ dataDir: string; projectId: string; accountId: string }> {
  const dataDir = harness?.dataDir ?? '';
  writeDescriptor(dataDir, launcher);
  const loaded = await client.call('providers.reload', {});
  expect(loaded.rejected).toEqual([]);
  expect(loaded.loaded.some((provider) => provider.id === 'codex-fake' && provider.available)).toBe(true);

  const project = await client.call('projects.add', { path: dataDir, name: 'codex' });
  const account = await client.call('accounts.add', {
    providerId: 'codex-fake',
    label: 'Fake',
    useDefaultLocation: true,
  });
  return { dataDir, projectId: project.id, accountId: account.id };
}

export async function codexThread(client: CoreClient, permissionMode?: PermissionMode, effort?: string): Promise<string> {
  const { projectId, accountId } = await codexAccount(client);
  const thread = await client.call('threads.create', {
    projectId,
    providerId: 'codex-fake',
    accountId,
    title: 'codex thread',
    model: 'fake-codex',
    ...(effort === undefined ? {} : { effort }),
    ...(permissionMode === undefined ? {} : { permissionMode }),
  });
  await keepTitle(client, thread.id);
  await client.call('threads.subscribe', { threadId: thread.id });
  return thread.id;
}

/**
 * A title the user typed: no title call follows the first turn, so the
 * app-servers, `initialize` and `thread/start` lines a test counts are the turns' own.
 */
export async function keepTitle(client: CoreClient, threadId: string): Promise<void> {
  const thread = await client.call('threads.get', { threadId });
  await client.call('threads.update', { threadId, title: thread.title });
}

/** How many lines of the fake log are exactly this one. */
export function countLines(line: string): number {
  return countLogLines(fakeLog(), line);
}

export async function runTurn(client: CoreClient, threadId: string, prompt: string): Promise<void> {
  const { finished } = await startTurn(client, threadId, prompt, 20000);
  const done = await finished;
  expect(done.error).toBeNull();
  expect(done.status).toBe('done');
}
