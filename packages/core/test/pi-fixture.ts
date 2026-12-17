/** The fake pi and the core around it, shared by the pi driver tests (pi*.test.ts). */
import { expect } from 'bun:test';
import { readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { Settings } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { setPiReadDeadlineForTests, setPiStopDeadlineForTests } from '../src/drivers/pi/session.ts';
import { startTestCore, startTurn, waitFor } from './harness.ts';
import type { TestCore } from './harness.ts';
import { countLogLines, readScriptedLog, writeScriptedProvider } from './scripted-provider.ts';

/** The fake pi in RPC mode: a real JSON-lines process over stdio, run by bun. */
export const FAKE_AGENT = fileURLToPath(new URL('./fixtures/pi-agent.ts', import.meta.url));
export let harness: TestCore | null = null;
export let logFile = '';

/** Ends the core a test started and clears what it set for the fake pi: each pi test file's `afterEach`. */
export async function closePiCore(): Promise<void> {
  const open = harness;
  harness = null;
  delete process.env['PI_FAKE_LOG'];
  delete process.env['PI_FAKE_CURRENT'];
  delete process.env['PI_FAKE_STATE_REMOVES'];
  delete process.env['PI_FAKE_GONE'];
  delete process.env['PI_FAKE_GONE_AS'];
  delete process.env['PI_CODING_AGENT_DIR'];
  delete process.env['PI_FAKE_VIRTUAL'];
  delete process.env['PI_FAKE_LITERAL'];
  delete process.env['PI_FAKE_PARTIAL_SUFFIX'];
  delete process.env['PI_FAKE_SHADOW'];
  delete process.env['PI_FAKE_NO_TEAM'];
  delete process.env['PI_FAKE_PLAIN_IMAGES'];
  delete process.env['PI_FAKE_SLOW_EXIT'];
  delete process.env['PI_FAKE_SLOW_STATE'];
  delete process.env['PI_FAKE_SLOW_EFFORT'];
  delete process.env['PI_FAKE_EFFORT_ACK_ORDER'];
  delete process.env['PI_FAKE_TEXT_ONLY_SMART'];
  delete process.env['PI_FAKE_LATE_MODEL_REPORT'];
  delete process.env['PI_FAKE_EFFORT_DEFAULTS'];
  delete process.env['PI_FAKE_AFTER_MODEL_EFFORT'];
  delete process.env['PI_FAKE_STARTUP_EFFORT'];
  delete process.env['PI_FAKE_STARTUP_EFFORT_FROM'];
  delete process.env['PI_FAKE_DURING_MODEL_STATE_EFFORT'];
  delete process.env['PI_FAKE_MODEL_STATE_ORDER'];
  delete process.env['PI_FAKE_PERSIST_EFFORT'];
  delete process.env['PI_FAKE_REFUSE_EFFORT'];
  delete process.env['PI_FAKE_REFUSE_STATE'];
  delete process.env['PI_FAKE_INHERIT_EFFORT'];
  delete process.env['PI_FAKE_SILENT'];
  delete process.env['PI_FAKE_END_ON_STATE'];
  delete process.env['PI_FAKE_CASE'];
  delete process.env['PI_FAKE_SPARE'];
  delete process.env['PI_FAKE_SILENT_MODEL_STATE'];
  delete process.env['PI_FAKE_EXTENSION_PROVIDER'];
  delete process.env['PI_FAKE_ONE_SHOT_REFUSAL'];
  // A timed-out test skips its own `finally`: its deadlines must not reach the next test.
  setPiReadDeadlineForTests(null);
  setPiStopDeadlineForTests(null);
  if (open !== null) await open.stop();
}

export async function startCore(settings?: Partial<Settings>, dataDir?: string): Promise<CoreClient> {
  const started = await startTestCore({ settings, dataDir });
  harness = started;
  logFile = join(started.dataDir, 'pi-fake.log');
  // `spawnChild` gets `process.env` plus the account environment, so this is
  // what reaches the fake agent.
  process.env['PI_FAKE_LOG'] = logFile;
  // pi's settings live in its agent folder: one of this core's own, never the machine's `~/.pi/agent`.
  process.env['PI_CODING_AGENT_DIR'] = join(started.dataDir, 'pi-agent');
  return started.connect();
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

/** Every `argv ...` line the fake wrote, one per agent process it started. */
export function argvLines(): string[] {
  return fakeLog()
    .split('\n')
    .filter((line) => line.startsWith('argv '));
}

/** The `BOITE_COMPACTION` each agent process the fake started was given, in launch order. */
export function compactionLines(): { tokens: number; background: boolean; ratios: Record<string, number> }[] {
  return fakeLog().split('\n').filter((line) => line.startsWith('compaction ')).map((line) => JSON.parse(line.slice('compaction '.length)));
}

/** How many times the fake was sent one command, so a cached probe is provable. */
export function countLines(line: string): number {
  return countLogLines(fakeLog(), line);
}

/**
 * Waits for something without failing on the wait, so the assertion that
 * follows is what names whatever did not happen.
 */
export async function settle(predicate: () => boolean): Promise<void> {
  try {
    await waitFor(predicate);
  } catch {
    // the expectation after this call reports what is missing
  }
}

/**
 * A second fake pi, as small as the one thing it proves: it raises an extension
 * dialog once the run has settled, which is a dialog reaching the client with
 * no prompt in flight. The shared fixture only ever asks inside a run.
 */
export function writeLateDialogAgent(dataDir: string): string {
  const path = join(dataDir, 'pi-late-dialog.mjs');
  writeFileSync(
    path,
    [
      "import { appendFileSync, existsSync } from 'node:fs';",
      "const LOG = process.env.PI_FAKE_LOG ?? '';",
      `const READY = ${JSON.stringify(join(dataDir, 'pi-late-dialog-ready'))};`,
      "function log(line) { if (LOG.length > 0) appendFileSync(LOG, line + '\\n', 'utf8'); }",
      "function send(payload) { process.stdout.write(JSON.stringify(payload) + '\\n'); }",
      'const ZERO = { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, totalTokens: 0,',
      '  cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0, total: 0 } };',
      'function run() {',
      "  send({ type: 'message_update', usage: ZERO,",
      "    assistantMessageEvent: { type: 'text_delta', contentIndex: 0, delta: 'done' } });",
      "  send({ type: 'agent_settled' });",
      '  // The test releases this dialog after turn.finished, so context reads',
      '  // cannot leave a closing turn attached when the request arrives.',
      '  const ready = setInterval(() => {',
      '    if (!existsSync(READY)) return;',
      '    clearInterval(ready);',
      "    send({ type: 'extension_ui_request', id: 'late-1', method: 'confirm',",
      "      title: 'Late', message: 'after the run' });",
      '  }, 10);',
      '}',
      'function handle(message) {',
      "  if (message.type === 'extension_ui_response') {",
      "    log('late-answer ' + message.id + ' cancelled=' + (message.cancelled === true));",
      '    return;',
      '  }',
      "  if (message.type === 'prompt') {",
      "    send({ id: message.id, type: 'response', command: 'prompt', success: true });",
      '    setTimeout(run, 0);',
      '    return;',
      '  }',
      "  if (message.type === 'get_state') {",
      "    send({ id: message.id, type: 'response', command: 'get_state', success: true, data: { isStreaming: false } });",
      '    return;',
      '  }',
      "  if (message.type === 'get_commands') {",
      "    send({ id: message.id, type: 'response', command: 'get_commands', success: true, data: { commands: [] } });",
      '    return;',
      '  }',
      "  send({ id: message.id, type: 'response', command: message.type, success: false, error: 'not implemented' });",
      '}',
      "let buffer = '';",
      "process.stdin.setEncoding('utf8');",
      "process.stdin.on('data', (chunk) => {",
      '  buffer += chunk;',
      '  for (;;) {',
      "    const at = buffer.indexOf('\\n');",
      '    if (at < 0) break;',
      '    const line = buffer.slice(0, at).trim();',
      '    buffer = buffer.slice(at + 1);',
      '    if (line.length === 0) continue;',
      '    handle(JSON.parse(line));',
      '  }',
      '});',
      '',
    ].join('\n'),
    'utf8',
  );
  return path;
}

/** A user descriptor for the fake agent: `protocol: "pi"`, launched as `bun <fixture>`. */
export function writeDescriptor(dataDir: string, agent: string = FAKE_AGENT): void {
  writeScriptedProvider(dataDir, agent, {
    id: 'pi-fake',
    schemaVersion: 1,
    name: 'Fake pi',
    shortName: 'PiFake',
    protocol: 'pi',
    roots: ['{isolationDir}'],
    auth: { kind: 'none' },
    models: [
      // Like the shipped descriptor: "the agent keeps its own", plus one entry
      // written down, so a thread can pick a model before anything is probed.
      { id: 'default', name: 'pi default', default: true },
      {
        id: 'anthropic/claude-sonnet-5',
        name: 'Fake pi model',
        effort: {
          levels: [
            { id: 'low', label: 'Low' },
            { id: 'high', label: 'High' },
          ],
          default: 'low',
        },
      },
    ],
    capabilities: {
      approvals: false,
      hooks: false,
      checkpoint: true,
      images: true,
      planMode: false,
      resume: true,
    },
  });
}

export async function piAccount(
  client: CoreClient,
  agent: string = FAKE_AGENT,
): Promise<{ dataDir: string; projectId: string; accountId: string }> {
  const dataDir = harness?.dataDir ?? '';
  writeDescriptor(dataDir, agent);
  const loaded = await client.call('providers.reload', {});
  expect(loaded.rejected).toEqual([]);
  expect(loaded.loaded.some((provider) => provider.id === 'pi-fake' && provider.available)).toBe(true);

  const project = await client.call('projects.add', { path: dataDir, name: 'pi' });
  const account = await client.call('accounts.add', {
    providerId: 'pi-fake',
    label: 'Fake',
    useDefaultLocation: true,
  });
  return { dataDir, projectId: project.id, accountId: account.id };
}

export async function piThread(client: CoreClient, model?: string, effort?: string): Promise<string> {
  const { projectId, accountId } = await piAccount(client);
  const thread = await client.call('threads.create', {
    projectId,
    providerId: 'pi-fake',
    accountId,
    ...(model === undefined ? {} : { model }),
    ...(effort === undefined ? {} : { effort }),
  });
  // Pin the title for tests that measure the lifetime of the conversation process.
  await client.call('threads.update', { threadId: thread.id, title: 'pi thread' });
  await client.call('threads.subscribe', { threadId: thread.id });
  return thread.id;
}

/** A fresh core with one Pi thread on it, the opening of most tests here. */
export async function startThread(
  settings?: Partial<Settings>,
  ...thread: [model?: string, effort?: string]
): Promise<{ client: CoreClient; threadId: string }> {
  const client = await startCore(settings);
  return { client, threadId: await piThread(client, ...thread) };
}

export function piSessionFile(threadId: string): string {
  const sessionId = harness!.core.threads.require(threadId).sessionId;
  const dir = join(harness!.dataDir, 'pi-sessions', threadId);
  return join(dir, readdirSync(dir).find(name => name.endsWith(`_${sessionId}.jsonl`))!);
}

/** The same thread, on a fake pi the test wrote rather than the shared fixture. */
export async function threadOnAgent(client: CoreClient, agent: string): Promise<string> {
  const { projectId, accountId } = await piAccount(client, agent);
  const thread = await client.call('threads.create', {
    projectId,
    providerId: 'pi-fake',
    accountId,
  });
  await client.call('threads.update', { threadId: thread.id, title: 'pi thread' });
  await client.call('threads.subscribe', { threadId: thread.id });
  return thread.id;
}

/** Everything the core logged on this connection, as `<level> <message>` lines. */
export function collectLogs(client: CoreClient): string[] {
  const lines: string[] = [];
  client.on('core.log', (entry) => {
    lines.push(`${entry.level} ${entry.message}`);
  });
  return lines;
}

/** Runs one turn to its end and expects it done without an error. */
export async function runTurn(client: CoreClient, threadId: string, prompt: string): Promise<void> {
  const { finished } = await startTurn(client, threadId, prompt, 20000);
  const done = await finished;
  expect(done.error).toBeNull();
  expect(done.status).toBe('done');
}
