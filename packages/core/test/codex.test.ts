import { inspectJournal } from '../src/journal/integrity.ts';
import { accountLoginRevision } from '../src/account-login-revision.ts';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, spyOn, test } from 'bun:test';
import { LIMIT_SWITCH_NO_QUOTA, type FileAttachment, type MessagePart, type PermissionMode, type QuotaReading, type RpcEvents, type Settings } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { Core } from '../src/core.ts';
import { getDriver, probedModelsOf } from '../src/drivers/index.ts';
import { toolFreeInference } from '../src/drivers/tool-free.ts';
import { profileFor } from '../src/providers/resolve.ts';
import { readCodexQuota } from '../src/drivers/codex.ts';
import { codexQuotaDetails, codexQuotaReading } from '../src/quota-details.ts';
import { consumeCodexReset } from '../src/drivers/codex/models.ts';
import { CodexRateLimits } from '../src/drivers/codex/rate-limits.ts';
import { SpentWindows } from '../src/drivers/codex/availability.ts';
import { CodexTurn } from '../src/drivers/codex/turn.ts';
import { lastUserInput } from '../src/threads/inputs.ts';
import { CodexUsageReports, USAGE_DRAIN } from '../src/drivers/codex/usage-report.ts';
import type { TurnContext } from '../src/drivers/types.ts';
import { readOnlyEnv } from '../src/drivers/codex/protocol.ts';
import type { CodexRpc } from '../src/drivers/codex/rpc.ts';
import { nativeScopeOf } from '../src/platform/scoped.ts';
import { memoryLimitOfJob, cpuRateOfGlobalJob } from '../src/platform/windows/jobs.ts';
import { holdAccountTurns, recordReadings, startTestCore, startTurn, waitFor } from './harness.ts';
import { TITLE_RETRY } from '../src/threads/retitle.ts';
import { CONFIG_READ } from '../src/drivers/codex/config.ts';
import { CAPACITY_RETRY } from '../src/threads/turn-attempts.ts';
import { LIMIT_RESUME } from '../src/threads/limit-resume.ts';
import type { TestCore } from './harness.ts';
import { countLogLines, countProcesses, delayStderrAfterExit, expectBackgroundRecovery, expectLossAfterFinalResult, expectLossInNextPrompt, readScriptedLog, writeScriptedProvider } from './scripted-provider.ts';
import { thrown } from './settle.ts';

/** The fake Codex app-server: a real ndjson JSON-RPC process over stdio, run by bun. */
const PIXEL = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';
const FAKE_SERVER = fileURLToPath(new URL('./fixtures/codex-server.ts', import.meta.url));
/** The fixture's environment switches a test may set; every one is cleared after it. */
const FAKE_SWITCHES = ['CODEX_FAKE_LOGIN_EMAIL', 'CODEX_FAKE_NO_LIVE_SETTINGS', 'CODEX_FAKE_FORK_ERROR', 'CODEX_FAKE_FORK_SAME', 'CODEX_FAKE_LOST', 'CODEX_FAKE_DEAF', 'CODEX_FAKE_SLOW_START', 'CODEX_FAKE_OUTPUT_GATE', 'CODEX_FAKE_HOOKS', 'CODEX_FAKE_INIT_FAILURES', 'CODEX_FAKE_INIT_ERROR', 'CODEX_FAKE_CRASH_ERROR', 'CODEX_FAKE_INIT_RPC_ERROR', 'CODEX_FAKE_LOGIN_WAIT', 'CODEX_FAKE_RESET_CREDITS', 'CODEX_FAKE_RESET_ERROR', 'CODEX_FAKE_SLOW_MODELS', 'CODEX_FAKE_ARCHIVED', 'CODEX_FAKE_MCP', 'CODEX_FAKE_CONFIG_READ_ERROR', 'CODEX_FAKE_CONFIG', 'CODEX_FAKE_GRACE', 'CODEX_FAKE_CONFIG_READ_HANG', 'CODEX_FAKE_SKILLS', 'CODEX_FAKE_SLOW_SKILLS', 'CODEX_FAKE_PREDICTION', 'CODEX_FAKE_LIMITED_MODEL', 'CODEX_FAKE_BUCKET_RESETS', 'CODEX_FAKE_RESUME_USAGE', 'CODEX_FAKE_COMPACT', 'CODEX_FAKE_RESUMED_MODEL', 'CODEX_FAKE_MODALITIES', 'CODEX_FAKE_VERSION'];

test('native collaboration is journalled and appears in Team without using Boite delegation', async () => {
  const { client, threadId } = await startThread();
  const { finished } = await startTurn(client, threadId, '[agents]');
  expect((await finished).status).toBe('done');
  const thread = await client.call('threads.get', { threadId });
  expect(JSON.stringify(thread.messages)).not.toContain('Private child work');
  expect(JSON.stringify(thread.messages)).not.toContain('Private command output');
  expect(thread.messages.flatMap(m => m.parts).filter(p => p.type === 'tool' && p.name === 'Agent')).toHaveLength(4);
  const team = await client.call('delegation.get', { threadId });
  expect(team.agents).toHaveLength(0);
  expect(team.nativeAgents).toEqual([
    expect.objectContaining({ id: 'native-reviewer', task: 'Review parser boundaries', model: 'fake-smart', status: 'done', result: 'Parser checked' }),
    expect.objectContaining({ id: 'native-other', name: '/root/research', status: 'done' }),
  ]);
});

test('a crashed Codex app-server reports live exec handles and subagents while a descendant holds its pipes', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
  const procs = harness!.core.procs;
  const spawn = procs.spawnChild.bind(procs);
  let release: (() => void) | undefined;
  const intercepted = spyOn(procs, 'spawnChild').mockImplementation((...args) => {
    const child = spawn(...args);
    if (!release) release = delayStderrAfterExit(child, 0, true);
    return child;
  });
  try {
    await expectBackgroundRecovery(client, threadId, ['watch the build', 'subagent: Review the async parser']);
  } finally {
    release?.();
    intercepted.mockRestore();
  }
});

test('a prompt sent while an idle Codex app-server drains its exit carries the work that exit lost', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
  await expectLossInNextPrompt(harness!, client, threadId, ['watch the build', 'subagent: Review the async parser']);
});

test('a Codex app-server that exits before its final turn result is read still reports the work it lost', async () => {
  const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
  await expectLossAfterFinalResult(harness!, client, threadId, ['watch the build', 'subagent: Review the async parser'], '"turn/completed"');
});

test('Send now during Codex startup stops the old turn and starts one new native turn before output', async () => {
  const { client, threadId } = await startThread();
  const startupGate = join(harness!.dataDir, 'codex-startup-ready');
  const outputGate = join(harness!.dataDir, 'codex-output-ready');
  process.env['CODEX_FAKE_STARTUP_GATE'] = startupGate;
  process.env['CODEX_FAKE_OUTPUT_GATE'] = outputGate;
  const turn = await client.call('turns.start', { threadId, prompt: '[slow] Keep working' });
  await waitFor(() => fakeLog().includes('thread/start approvalPolicy='));
  expect(harness!.core.threads.progress.get(threadId)?.phase).toBe('starting');
  const stopping = spyOn(harness!.core.threads.runner.handles.get(threadId)!, 'stop');
  try {
    await client.call('composer.put', { section: 'inputs', id: threadId, expectedRevision: 0, sendNow: true,
      value: { input: { text: 'still typing', attachments: [], paused: false,
        queued: [{ id: 'codex-startup-followup', text: 'also check the mochis', attachments: [] }] } } });
    await waitFor(() => stopping.mock.calls.length > 0);
    expect(fakeLog()).not.toContain('turn/start ');
  } finally {
    stopping.mockRestore();
    writeFileSync(startupGate, 'ready');
  }
  await waitFor(() => harness!.core.journal.getTurn(turn.id)?.status === 'stopped');
  await waitFor(() => harness!.core.composer.storage.get('inputs', threadId).value?.input.queued.length === 0);
  await waitFor(() => fakeLog().split('\n').filter(line => line.startsWith('turn/start ')).length === 1);
  expect(fakeLog()).not.toContain('turn/steer');
  const turns = harness!.core.journal.listTurns(threadId);
  expect(turns).toHaveLength(2);
  expect(turns[1]?.status).toBe('running');
  expect(harness!.core.journal.listMessages(threadId).filter(message => message.role === 'user').at(-1)).toMatchObject({ turnId: turns[1]!.id, parts: [{ type: 'text', text: 'also check the mochis' }] });
  expect(harness!.core.composer.storage.get('inputs', threadId).value?.input.text).toBe('still typing');
  expect(fakeLog()).not.toContain('waiting for interrupt');
  writeFileSync(outputGate, 'ready');
  await waitFor(() => harness!.core.journal.getTurn(turns[1]!.id)?.status === 'done');
  expect(fakeLog().split('\n').filter(line => line.startsWith('turn/start '))).toHaveLength(1);
  expect(harness!.core.journal.listMessages(threadId).flatMap(message => message.parts).some(part => part.type === 'tool')).toBe(false);
});

test('coordination steers the current Codex turn without creating a user turn', async () => {
  const { client, threadId } = await startThread();
  await client.call('turns.start', { threadId, prompt: '[slow] Deploy' });
  await waitFor(() => fakeLog().includes('waiting for interrupt'));
  await waitFor(() => harness!.core.journal.listMessages(threadId).some(m => m.role === 'assistant'));
  expect(await harness!.core.threads.steer(threadId, 'Boite agent coordination. Wait for the VM.')).toBe(true);
  expect(fakeLog()).toContain('turn/steer codex-fake-turn-1 Boite agent coordination');
  const turn = harness!.core.journal.listTurns(threadId)[0]!;
  expect(await client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'User correction [steer-delta]',
    attachments: [{ kind: 'image', mimeType: 'image/png', data: 'aGVsbG8=', name: 'sample.png' }], clientRequestId: 'codex_steer_01' })).toEqual({ accepted: true });
  expect(fakeLog()).toContain('turn/steer codex-fake-turn-1 User correction');
  expect(fakeLog()).toContain('steer-images 1 data:image/png;base64,');
  expect(harness!.core.journal.listTurns(threadId)).toHaveLength(1);
  expect(harness!.core.journal.listMessages(threadId).filter(m => m.role === 'user')).toHaveLength(2);
  expect(harness!.core.journal.listMessages(threadId).some(m => m.role === 'system')).toBe(true);
  const replied = () => harness!.core.journal.listMessages(threadId).findIndex(m => m.parts.some(part => part.type === 'text' && part.text.includes('Steer answered')));
  await waitFor(() => replied() >= 0);
  expect(replied()).toBeGreaterThan(harness!.core.journal.listMessages(threadId).findLastIndex(m => m.role === 'user'));
  await client.call('turns.stop', { threadId });
});

let harness: TestCore | null = null;

/** A short WAV header and silence: what the composer uploads for a recorded sound. */
const WAV = Buffer.concat([Buffer.from('RIFF\x24\x00\x00\x00WAVEfmt ', 'latin1'), Buffer.alloc(28)]).toString('base64');

/** A thread on `model`, after the probe that lists the server's models, as the picker does. */
async function hearingThread(model: string): Promise<{ client: CoreClient; threadId: string }> {
  process.env['CODEX_FAKE_MODALITIES'] = JSON.stringify({ 'fake-smart': ['text', 'image', 'audio'] });
  const client = await startCore();
  const { projectId, accountId } = await codexAccount(client);
  const probed = await client.call('providers.probe', { providerId: 'codex-fake', accountId });
  expect(probed.models.find(entry => entry.id === 'fake-smart')?.media).toEqual(['audio']);
  expect(probed.models.find(entry => entry.id === 'fake-fast')?.media).toBeUndefined();
  const thread = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'codex sound', model });
  await keepTitle(client, thread.id);
  await client.call('threads.subscribe', { threadId: thread.id });
  return { client, threadId: thread.id };
}

async function soundTurn(client: CoreClient, threadId: string, prompt: string, sound: FileAttachment): Promise<string> {
  const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20000);
  await client.call('turns.start', { threadId, prompt, attachments: [sound] });
  return (await finished).status;
}

function localAudioPaths(): string[] {
  return fakeLog().split('\n').filter(line => line.startsWith('localAudio ')).map(line => line.slice('localAudio '.length));
}

test('a sound goes to a Codex model that hears it as localAudio, beside its file line; a model that does not gets the file only', async () => {
  const { client, threadId } = await hearingThread('fake-smart');
  const { providerId, accountId } = harness!.core.threads.require(threadId);
  expect((await client.call('drafts.media', { providerId, accountId, model: 'fake-smart' })).audio).toContain('webm');
  expect(await client.call('drafts.media', { providerId, accountId, model: 'fake-fast' })).toEqual({});
  const sound = { kind: 'file' as const, mimeType: 'audio/wav', name: 'note.wav', data: WAV };
  expect(await soundTurn(client, threadId, 'what do you hear', sound)).toBe('done');
  const [path] = localAudioPaths();
  expect(localAudioPaths()).toHaveLength(1);
  expect(readFileSync(path!).toString('base64')).toBe(WAV);
  const prompt = harness!.core.journal.listMessages(threadId).filter(m => m.role === 'assistant').flatMap(m => m.parts)
    .flatMap(part => part.type === 'text' ? [part.text] : []).join('');
  expect(prompt).toContain(JSON.stringify({ name: 'note.wav', path, mimeType: 'audio/wav', bytes: Buffer.from(WAV, 'base64').length, sentAs: 'audio' }));

  // The same sound to a model whose catalog lists no audio: a file line only, which any model reads with its tools.
  await client.call('threads.update', { threadId, model: 'fake-fast' });
  expect(await soundTurn(client, threadId, 'and now', sound)).toBe('done');
  expect(localAudioPaths()).toHaveLength(1);
  const after = harness!.core.journal.listMessages(threadId).filter(m => m.role === 'assistant').at(-1)!.parts
    .flatMap(part => part.type === 'text' ? [part.text] : []).join('');
  expect(after).toContain('"name":"note.wav"');
  expect(after).not.toContain('sentAs');
});

test('a sound sent while a Codex turn runs steers it as localAudio when the model hears it', async () => {
  const { client, threadId } = await hearingThread('fake-smart');
  await client.call('turns.start', { threadId, prompt: '[slow] Listen for the cue' });
  await waitFor(() => fakeLog().includes('waiting for interrupt'));
  const turn = harness!.core.journal.listTurns(threadId)[0]!;
  expect(await client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'This is the cue',
    attachments: [{ kind: 'file', mimeType: 'audio/wav', data: WAV, name: 'cue.wav' }], clientRequestId: 'codex_steer_sound' })).toEqual({ accepted: true });
  expect(fakeLog()).toContain('turn/steer codex-fake-turn-1 This is the cue');
  const [path] = localAudioPaths();
  expect(localAudioPaths()).toHaveLength(1);
  expect(readFileSync(path!).toString('base64')).toBe(WAV);
  await client.call('turns.stop', { threadId });
});

test('a voice note sent alone after a stopped Codex turn still reaches the model as the request', async () => {
  const { client, threadId } = await hearingThread('fake-smart');
  await client.call('turns.start', { threadId, prompt: '[slow] Keep listening' });
  await waitFor(() => fakeLog().includes('waiting for interrupt'));
  // Wait for the stopped turn's own event: the journal records it first, and soundTurn would take that late event for the note's.
  const stopped = client.next('turn.finished', turn => turn.threadId === threadId, 20000);
  await client.call('turns.stop', { threadId });
  expect((await stopped).status).toBe('stopped');
  expect(await soundTurn(client, threadId, '', { kind: 'file', mimeType: 'audio/wav', name: 'note.wav', data: WAV })).toBe('done');
  expect(localAudioPaths()).toHaveLength(1);
  const echoed = harness!.core.journal.listMessages(threadId).filter(m => m.role === 'assistant').at(-1)!.parts
    .flatMap(part => part.type === 'text' ? [part.text] : []).join('');
  expect(echoed).toContain('Keep listening');
  expect(echoed).toContain("The user's message is the attached voice note, sent without text.");
  // The thread shows what was sent: a note, no text.
  const sent = harness!.core.journal.listMessages(threadId).filter(m => m.role === 'user').at(-1)!;
  expect(sent.parts.flatMap(part => part.type === 'text' ? [part.text] : []).join('')).toBe('');
});

test('a voice note sent alone after a thread move stays the request after the move note', async () => {
  const { threadId } = await hearingThread('fake-smart');
  harness!.core.journal.putMessage({ id: 'msg_moved_note', threadId, turnId: 'turn-moved', role: 'user', state: 'complete', createdAt: Date.now(), parts: [
    { type: 'text', text: '', moved: { note: '[Moved to /tmp/elsewhere]\n' } } as MessagePart,
    { type: 'file', name: 'note.wav', mimeType: 'audio/wav', data: WAV },
  ] });
  expect(lastUserInput(harness!.core, threadId, 'turn-moved', { audio: ['wav'] }).prompt)
    .toBe("[Moved to /tmp/elsewhere]\nThe user's message is the attached voice note, sent without text. Listen to it, then answer what it says as their request, in the language they speak.");
  // A model that does not hear it: the move note alone, the file line follows as before.
  expect(lastUserInput(harness!.core, threadId, 'turn-moved').prompt).toBe('[Moved to /tmp/elsewhere]\n');
});

test('permission changes restart the active native turn immediately inside the same Boite turn', async () => {
  const { client, threadId } = await startThread(undefined, 'bypassPermissions');
  const turn = await client.call('turns.start', { threadId, prompt: '[slow] Keep working' });
  await waitFor(() => fakeLog().includes('waiting for interrupt'));
  await client.call('threads.update', { threadId, permissionMode: 'yolo' });
  await waitFor(() => fakeLog().split('waiting for interrupt').length === 3);
  expect(threadConfigs().some(config => 'features.hooks' in config)).toBe(false);
  await client.call('threads.update', { threadId, permissionMode: 'default' });
  await waitFor(() => /thread\/resume .* approvalPolicy=on-request sandbox=workspace-write/.test(fakeLog()));
  await waitFor(() => fakeLog().split('waiting for interrupt').length === 4);
  const snapshot = await client.call('threads.get', { threadId });
  expect(snapshot.turns).toHaveLength(1);
  expect(snapshot.turns[0]).toMatchObject({ id: turn.id, status: 'running' });
  expect(snapshot.messages.filter(message => message.role === 'user')).toHaveLength(1);
  const finished = client.next('turn.finished', ended => ended.threadId === threadId);
  await client.call('turns.stop', { threadId });
  expect((await finished).status).toBe('stopped');
});

test.each([false, true])('a permission change during Codex startup sends the prompt only under the new mode (lost=%s)', async lost => {
  process.env['CODEX_FAKE_SLOW_START'] = '300';
  if (lost) process.env['CODEX_FAKE_LOST'] = '1';
  const { client, threadId } = await startThread(undefined, 'bypassPermissions');
  const { finished } = await startTurn(client, threadId, 'Keep working');
  await waitFor(() => fakeLog().includes('thread/start approvalPolicy=never sandbox=danger-full-access'));
  await client.call('threads.update', { threadId, permissionMode: 'default' });
  expect((await finished).status).toBe('done');
  expect(fakeLog()).toMatch(/thread\/resume .* approvalPolicy=on-request sandbox=workspace-write/);
  if (lost) expect(fakeLog()).toContain('thread/start approvalPolicy=on-request sandbox=workspace-write');
  expect(fakeLog().split('turn/start model=').length - 1).toBe(1);
});

test('Codex reasoning without summaries remains visible through tool completion and reconnect without creating text', async () => {
  const client = await startCore(), threadId = await codexThread(client);
  const thinking = client.next('thread.updated', thread => thread.id === threadId && thread.progress?.phase === 'thinking');
  await client.call('turns.start', { threadId, prompt: '[silent-reasoning]' });
  expect((await thinking).progress?.at).toEqual(expect.any(Number));
  await waitFor(() => fakeLog().includes('silent tool complete'));
  const reopened = await harness!.connect();
  await reopened.call('threads.subscribe', { threadId });
  const snapshot = await reopened.call('threads.get', { threadId });
  expect(snapshot.progress?.phase).toBe('waiting');
  const parts = snapshot.messages.filter(message => message.role === 'assistant').flatMap(message => message.parts);
  expect(parts.filter(part => part.type === 'text')).toEqual([{ type: 'text', text: 'Message already stored.', complete: true }]);
  expect(parts.filter(part => part.type === 'thinking')).toEqual([]);
  expect(parts.filter(part => part.type === 'tool')).toHaveLength(1);
  expect(parts.find(part => part.type === 'tool')).toMatchObject({ status: 'done', output: 'Filesystem copied' });
  expect(JSON.stringify(snapshot)).not.toContain('opaque-do-not-render');
  const at = snapshot.progress!.at;
  await Bun.sleep(1100);
  const afterSignal = await reopened.call('threads.get', { threadId });
  expect(afterSignal.progress?.at).toBe(at);
  expect(afterSignal.progress?.providerAt).toBeGreaterThan(snapshot.progress!.providerAt!);
  expect(afterSignal.messages).toEqual(snapshot.messages);
  await client.call('turns.stop', { threadId });
});
let logFile = '';
const USAGE_DRAIN_MS = USAGE_DRAIN.ms;
/**
 * For a turn whose usage comes after its completion: a retired process waits only 250 ms for it, which a loaded
 * runner can spend between the fake's completion and its usage, so the usage would be lost with the process.
 */
function holdUsageDrain(): void { USAGE_DRAIN.ms = 30_000; }

afterEach(async () => {
  const open = harness;
  harness = null;
  delete process.env['CODEX_FAKE_LOG'];
  delete process.env['CODEX_FAKE_USAGE_GATE'];
  USAGE_DRAIN.ms = USAGE_DRAIN_MS;
  delete process.env['CODEX_FAKE_STARTUP_GATE'];
  for (const name of FAKE_SWITCHES) delete process.env[name];
  if (open !== null) await open.stop();
});

async function startCore(settings?: Partial<Settings>): Promise<CoreClient> {
  const started = await startTestCore(settings === undefined ? {} : { settings });
  harness = started;
  logFile = join(started.dataDir, 'codex-fake.log');
  // `spawnChild` gets `process.env` plus the account environment, so this is
  // what reaches the fake server.
  process.env['CODEX_FAKE_LOG'] = logFile;
  return started.connect();
}

/** A fresh core with one Codex thread on it, the opening of most tests here. */
async function startThread(
  settings?: Partial<Settings>,
  ...thread: [permissionMode?: PermissionMode, effort?: string]
): Promise<{ client: CoreClient; threadId: string }> {
  const client = await startCore(settings);
  return { client, threadId: await codexThread(client, ...thread) };
}

/** Ends the running core so the next `startCore` gets a fresh data directory and log. */
async function stopCore(): Promise<void> {
  const open = harness;
  harness = null;
  if (open !== null) await open.stop();
}

function fakeLog(): string {
  return readScriptedLog(logFile);
}

/** The `config` each conversation's thread opened with, oldest first, at least one; the thread of a title or a translation (`title.ts`) is left out. */
function threadConfigs(): Record<string, unknown>[] {
  const configs = fakeLog().split('\n').filter(line => /^config:thread\/(start|resume) /.test(line))
    .map(line => JSON.parse(line.slice(line.indexOf(' ') + 1)) as Record<string, unknown>)
    .filter(config => 'tools.update_plan.enabled' in config);
  expect(configs).not.toBeEmpty();
  return configs;
}

/** A user descriptor for the fake server: `protocol: "codex-appserver"`, launched as `bun <fixture>`. */
function writeDescriptor(dataDir: string, launcher?: string): void {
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

async function codexAccount(client: CoreClient, launcher?: string): Promise<{ dataDir: string; projectId: string; accountId: string }> {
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

async function codexThread(client: CoreClient, permissionMode?: PermissionMode, effort?: string): Promise<string> {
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
async function keepTitle(client: CoreClient, threadId: string): Promise<void> {
  const thread = await client.call('threads.get', { threadId });
  await client.call('threads.update', { threadId, title: thread.title });
}

describe('codex driver', () => {
  test('a reset selects the earliest available Codex credit and uses the supplied retry key without starting a turn', async () => {
    const credit = { status: 'available', resetType: 'codexRateLimits' };
    process.env['CODEX_FAKE_RESET_CREDITS'] = JSON.stringify({ availableCount: 3, credits: [
      { ...credit, id: 'later', expiresAt: 2000000000 },
      { ...credit, id: 'unending', expiresAt: null },
      { ...credit, id: 'soon', expiresAt: 1900000000 },
      { ...credit, id: 'expired', expiresAt: 1 },
      { ...credit, id: 'already-used', status: 'redeemed', expiresAt: 1800000000 },
      { ...credit, id: 'other-purpose', resetType: 'unknown', expiresAt: 1800000000 },
    ] });
    const client = await startCore();
    const { dataDir, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    const threadId = `quota-reset:${accountId}`;
    let selected: string | undefined;
    const outcome = await consumeCodexReset({ provider, accountId, cwd: dataDir,
      accountEnv: core.accounts.accountEnv(core.accounts.require(accountId), provider),
      spawnChild: (cmd, args, opts) => core.procs.spawnChild(threadId, cmd, args, opts),
      killTree: () => core.procs.killTree(threadId), log: () => undefined }, 'fixture-retry-key', { remember: id => { selected = id; } });
    await core.procs.stopAndWait(threadId);
    expect(outcome).toBe('reset');
    expect(selected).toBe('soon');
    expect(fakeLog().trim().split('\n')).toEqual(['initialize', 'initialized', 'account/rateLimits/read {}',
      'account/rateLimitResetCredit/consume {"idempotencyKey":"fixture-retry-key","creditId":"soon"}']);
  });
  test.each([
    { credits: null },
    { credits: [{ id: 'partial', status: 'available', resetType: 'codexRateLimits', expiresAt: 1900000000 }] },
  ])('a Codex reset refuses missing or partial details before consuming a credit (%j)', async ({ credits }) => {
    process.env['CODEX_FAKE_RESET_CREDITS'] = JSON.stringify({ availableCount: 2, credits });
    const client = await startCore();
    const { dataDir, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    const threadId = `quota-reset:${accountId}`;
    let selected = false;
    expect(await thrown(consumeCodexReset({ provider, accountId, cwd: dataDir,
      accountEnv: core.accounts.accountEnv(core.accounts.require(accountId), provider),
      spawnChild: (cmd, args, opts) => core.procs.spawnChild(threadId, cmd, args, opts),
      killTree: () => core.procs.killTree(threadId), log: () => undefined }, 'fixture-retry-key', { remember: () => { selected = true; } })))
      .toThrow('reset details');
    await core.procs.stopAndWait(threadId);
    expect(selected).toBe(false);
    expect(fakeLog().trim().split('\n')).toEqual(['initialize', 'initialized', 'account/rateLimits/read {}']);
  });
  test('a Codex retry sends its pinned credit even when the provider no longer lists it', async () => {
    const client = await startCore();
    const { dataDir, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    const threadId = `quota-reset:${accountId}`;
    const consume = () => consumeCodexReset({ provider, accountId, cwd: dataDir,
      accountEnv: core.accounts.accountEnv(core.accounts.require(accountId), provider),
      spawnChild: (cmd, args, opts) => core.procs.spawnChild(threadId, cmd, args, opts),
      killTree: () => core.procs.killTree(threadId), log: () => undefined }, 'fixture-retry-key', { creditId: 'soon', remember: () => { throw new Error('must reuse the pinned credit'); } });
    process.env['CODEX_FAKE_RESET_ERROR'] = 'private-credit-id and fixture-token in a provider error';
    expect(await thrown(consume())).toThrow('Codex could not confirm the reset');
    await core.procs.stopAndWait(threadId);
    delete process.env['CODEX_FAKE_RESET_ERROR'];
    const outcome = await consume();
    await core.procs.stopAndWait(threadId);
    expect(outcome).toBe('reset');
    expect(fakeLog().trim().split('\n')).toEqual(['initialize', 'initialized',
      'account/rateLimitResetCredit/consume {"idempotencyKey":"fixture-retry-key","creditId":"soon"}',
      'initialize', 'initialized',
      'account/rateLimitResetCredit/consume {"idempotencyKey":"fixture-retry-key","creditId":"soon"}']);
  });
  test('quota reads preserve reset counts and balances without starting a turn or redeeming credits', async () => {
    const client = await startCore();
    const { dataDir, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    const threadId = `quota:${accountId}`;
    const raw = await readCodexQuota({ provider, accountId, cwd: dataDir,
      accountEnv: core.accounts.accountEnv(core.accounts.require(accountId), provider),
      spawnChild: (cmd, args, opts) => core.procs.spawnChild(threadId, cmd, args, opts),
      killTree: () => core.procs.killTree(threadId), log: () => undefined });
    await core.procs.stopAndWait(threadId);
    expect(codexQuotaDetails(raw)).toEqual({ resetCredits: { availableCount: 2, nextExpiresAt: null },
      credits: { kind: 'balance', enabled: null, remaining: 42.5, limit: null, unlimited: false } });
    const lines = fakeLog().trim().split('\n');
    expect(lines).toEqual(['initialize', 'initialized', 'account/rateLimits/read {}']);
  });
  test('a resume on Codex\'s own model checks the bucket of the model Codex is configured with, read without opening a thread', async () => {
    const client = await startCore();
    const { dataDir, projectId, accountId } = await codexAccount(client);
    const core = harness!.core;
    const created = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'default route', model: 'default' });
    const thread = core.threads.require(created.id);
    // The gateway's address in the account's environment: Codex runs its turns, so reads its model, under the gateway's provider.
    for (const profile of Object.values(core.providers.require('codex-fake').profiles)) if (profile) profile.env = { ...profile.env, BOITE_SUBSCRIPTION_PROXY_URL: 'http://127.0.0.1:9/v1' };
    const resetsAt = Math.floor(Date.now() / 1000) + 3600;
    let sparkUsed = 100;
    // The shape codex-cli answers to account/rateLimits/read, with its Spark bucket (openai/codex#23150).
    const window = (usedPercent: number, windowDurationMins: number, at: number) => ({ usedPercent, windowDurationMins, resetsAt: at });
    // The fake provider has no quota reader of its own: the account answers this reading, ready and fresh.
    spyOn(core.quotas, 'readCurrent').mockImplementation(async id => ({
      accountId: id, providerId: 'codex-fake', providerName: 'Fake Codex app-server', label: 'Fake', enabled: true,
      status: 'ready', checkedAt: Date.now(), error: null, ...codexQuotaReading({
        rateLimits: { limitId: 'codex', limitName: null, primary: window(25, 300, resetsAt), secondary: window(9, 10080, resetsAt), credits: null, planType: 'pro' },
        rateLimitsByLimitId: {
          codex: { limitId: 'codex', limitName: null, primary: window(25, 300, resetsAt), secondary: window(9, 10080, resetsAt), credits: null, planType: 'pro' },
          codex_bengalfox: { limitId: 'codex_bengalfox', limitName: 'GPT-5.3-Codex-Spark', primary: window(sparkUsed, 300, resetsAt), secondary: window(0, 10080, resetsAt), credits: null, planType: 'pro' },
        },
      }),
    }));
    const quotas = core.threads.limitResumes;
    const reads = () => fakeLog().split('\n').filter(line => line.startsWith('config/read')).length;
    // Codex runs Spark from its config.toml: its spent bucket decides, not the general one with room.
    process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex-spark' });
    expect(await quotas.hasQuota(thread)).toBe(false);
    expect(await quotas.hasQuota({ ...thread, model: null })).toBe(false);
    expect(fakeLog()).toContain(`config/read cwd=${dataDir} noPlugins=false provider=boite_subscription_proxy`);
    expect(fakeLog()).not.toMatch(/thread\/start|turn\/start/);
    // A profile in force names the model over the top-level key.
    process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex', profile: 'quick', profiles: { quick: { model: 'gpt-5.3-codex-spark' } } });
    expect(await quotas.hasQuota(thread)).toBe(false);
    sparkUsed = 20;
    expect(await quotas.hasQuota(thread)).toBe(true);
    sparkUsed = 100;
    // Configured on the general model, or on none (Codex's own default, as model/list flags it): the general room stands.
    process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex' });
    expect(await quotas.hasQuota(thread)).toBe(true);
    process.env['CODEX_FAKE_CONFIG'] = '{}';
    expect(await quotas.hasQuota(thread)).toBe(true);
    // A Codex that cannot say which model it runs claims no room for it.
    process.env['CODEX_FAKE_CONFIG_READ_ERROR'] = '1';
    expect(await quotas.hasQuota(thread)).toBe(false);
    delete process.env['CODEX_FAKE_CONFIG_READ_ERROR'];
    // An explicit model needs no read: its own route decides.
    const before = reads();
    expect(await quotas.hasQuota({ ...thread, model: 'gpt-5.3-codex-spark' })).toBe(false);
    expect(await quotas.hasQuota({ ...thread, model: 'gpt-5.3-codex' })).toBe(true);
    expect(reads()).toBe(before);
  });
  // A model the descriptor knows takes no image refuses the request's own image before the receipt, as a direct start on it would.
  for (const image of [false, true]) test(`a resume on Codex's own model runs the model its quota check confirmed, on a saved thread that ran Spark, the selection kept${image ? ', and refuses images that model does not take' : ''}`, async () => {
    const client = await startCore({ autoResumeLimitedThreads: true });
    const { projectId, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    for (const profile of Object.values(provider.profiles)) if (profile) profile.isolation = { CODEX_HOME: '{isolationDir}' };
    if (image) provider.models.push({ id: 'gpt-5.3-codex', name: 'GPT-5.3-Codex', images: false });
    const spare = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Spare' });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId: spare.id, title: 'own model', model: 'default' });
    await keepTitle(client, threadId);
    await client.call('threads.subscribe', { threadId });
    const resetsAt = Math.floor(Date.now() / 1000) + 3600;
    const window = (usedPercent: number) => ({ usedPercent, windowDurationMins: 300, resetsAt });
    // The general bucket has room, Spark's is spent.
    spyOn(core.quotas, 'readCurrent').mockImplementation(async id => ({
      accountId: id, providerId: 'codex-fake', providerName: 'Fake Codex app-server', label: 'Fake', enabled: true,
      status: 'ready', checkedAt: Date.now(), error: null, ...codexQuotaReading({
        rateLimits: { limitId: 'codex', limitName: null, primary: window(25), secondary: null, credits: null, planType: 'pro' },
        rateLimitsByLimitId: {
          codex: { limitId: 'codex', limitName: null, primary: window(25), secondary: null, credits: null, planType: 'pro' },
          codex_bengalfox: { limitId: 'codex_bengalfox', limitName: 'GPT-5.3-Codex-Spark', primary: window(100), secondary: null, credits: null, planType: 'pro' },
        },
      }),
    }));
    // The spare account's session ran Spark, from Codex's config at the time.
    process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex-spark' });
    expect((await (await startTurn(client, threadId, 'Draft the plan')).finished).status).toBe('done');
    await client.call('threads.update', { threadId, accountId, model: 'default' });
    const limited = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
    await client.call('turns.start', { threadId, prompt: 'Go on [usage-limited]', attachments: image ? [{ kind: 'image', mimeType: 'image/png', data: PIXEL, name: 'chart.png' }] : [] });
    const failed = await limited;
    expect(failed.status).toBe('error');
    await waitFor(() => core.threads.list({}).find(thread => thread.id === threadId)?.retry !== undefined);
    // Codex is configured on the general model now: the resume on the spare account's saved session checks and runs it.
    process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex' });
    const starts = () => fakeLog().split('\n').filter(line => line.startsWith('turn/start '));
    await client.call('threads.update', { threadId, accountId: spare.id, model: 'default' });
    if (image) {
      await waitFor(() => core.threads.resumes.entry(threadId)?.recovery?.detail?.includes('GPT-5.3-Codex') === true, 10_000);
      expect(core.journal.turnRequest(threadId, `limit-resume_${failed.id}`)).toBeNull();
      expect(starts()).toHaveLength(2);
      expect(core.threads.require(threadId).model).toBe('default');
      return;
    }
    await waitFor(() => starts().length === 3, 10_000);
    expect(fakeLog()).toContain(`thread/resume ${core.threads.require(threadId).sessionId}`);
    expect(starts()[2]).toStartWith('turn/start model=gpt-5.3-codex ');
    expect(core.threads.require(threadId).model).toBe('default');
  });
  // The confirmed model runs the turn; the thread, a mochi's policy and the plans that guard it keep the selected alias.
  for (const mochi of [false, true]) test(`a resume on the model Codex's quota check confirmed keeps the selected own model${mochi ? ' on a mochi allowed only its own model' : ''}: no divider, and a second limit resumes on that model at its reset`, async () => {
    const client = await startCore({ autoResumeLimitedThreads: true });
    const { projectId, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    for (const profile of Object.values(provider.profiles)) if (profile) profile.isolation = { CODEX_HOME: '{isolationDir}' };
    const spare = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Spare' });
    let threadId: string;
    if (mochi) {
      const selection = { providerId: 'codex-fake', accountId: spare.id, model: 'default', effort: null, permissionMode: 'default' as const };
      const agent = await client.call('agents.profile.save', { value: { name: 'Ada', domain: '', instructions: '', avatar: '', status: 'active', selection } });
      await client.call('agents.runtime.configure', { agentId: agent.id, expectedRevision: agent.revision, config: {
        defaultRoute: selection,
        allowedRoutes: [{ ...selection, id: 'spare', name: 'Spare' }, { ...selection, accountId, id: 'main', name: 'Main' }],
        subagents: { enabled: true, paused: false, profiles: [] }, autoMemory: false, dailyBudgetUsd: null,
      } });
      threadId = core.workforce.sessionOf(agent.id)!.threadId;
      // Its introduction goes first.
      await waitFor(() => core.journal.listTurns(threadId).some(turn => turn.status === 'done') && !core.threads.isBusy(threadId), 15_000);
    } else {
      threadId = (await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId: spare.id, title: 'own model', model: 'default' })).id;
    }
    await keepTitle(client, threadId);
    await client.call('threads.subscribe', { threadId });
    const starts = () => fakeLog().split('\n').filter(line => line.startsWith('turn/start ')).slice(base);
    const base = fakeLog().split('\n').filter(line => line.startsWith('turn/start ')).length;
    const soon = Math.ceil(Date.now() / 1000) + 4, later = Math.floor(Date.now() / 1000) + 3600;
    // Spark has room until its one turn spends it; the general bucket always has room.
    const sparkSpent = () => fakeLog().includes('limited model gpt-5.3-codex-spark\n');
    const window = (usedPercent: number, resetsAt: number) => ({ usedPercent, windowDurationMins: 300, resetsAt });
    spyOn(core.quotas, 'readAccount').mockImplementation(async id => {
      const spark = sparkSpent() ? window(100, soon) : window(20, later);
      return {
        accountId: id, providerId: 'codex-fake', providerName: 'Fake Codex app-server', label: 'Fake', enabled: true,
        status: 'ready', checkedAt: Date.now(), error: null, ...codexQuotaReading({
          rateLimits: { limitId: 'codex', limitName: null, primary: window(25, later), secondary: null, credits: null, planType: 'pro' },
          rateLimitsByLimitId: {
            codex: { limitId: 'codex', limitName: null, primary: window(25, later), secondary: null, credits: null, planType: 'pro' },
            codex_bengalfox: { limitId: 'codex_bengalfox', limitName: 'GPT-5.3-Codex-Spark', primary: spark, secondary: null, credits: null, planType: 'pro' },
          },
        }),
      };
    });
    const { marginMs } = LIMIT_RESUME;
    LIMIT_RESUME.marginMs = 0;
    try {
      process.env['CODEX_FAKE_LIMITED_MODEL'] = 'gpt-5.3-codex-spark';
      process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex-spark' });
      expect((await (await startTurn(client, threadId, 'Draft the plan')).finished).status).toBe('done');
      await client.call('threads.update', { threadId, accountId, model: 'default' });
      const limited = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
      await client.call('turns.start', { threadId, prompt: 'Go on [usage-limited-once]' });
      const failed = await limited;
      expect(failed.status).toBe('error');
      await waitFor(() => core.threads.list({}).find(thread => thread.id === threadId)?.retry !== undefined);
      // Back on the spare account, Codex is configured on Spark, which has room: the resume runs it, and fails on it.
      await client.call('threads.update', { threadId, accountId: spare.id, model: 'default' });
      await waitFor(() => core.journal.listTurns(threadId).at(-1)?.execution?.operation === 'resume' && core.journal.listTurns(threadId).at(-1)?.status === 'error', 10_000);
      expect(core.journal.listTurns(threadId).at(-1)?.error ?? '').not.toContain('withdrawn');
      await waitFor(() => starts().length === 3, 5_000);
      expect(starts()[2]).toStartWith('turn/start model=gpt-5.3-codex-spark ');
      const resumed = core.journal.listTurns(threadId).at(-1)!;
      expect(resumed.execution?.operation).toBe('resume');
      expect(resumed.switched?.to.model).toBe('default');
      // Its reset is Spark's: the plan resumes then, on the model it waited for.
      await waitFor(() => core.threads.resumes.entry(threadId)?.plan?.turnId === resumed.id, 10_000);
      expect(core.threads.resumes.entry(threadId)?.plan?.at).toBe(soon * 1000);
      await waitFor(() => starts().length === 4 && core.journal.listTurns(threadId).at(-1)?.status === 'done', 15_000);
      expect(starts()[3]).toStartWith('turn/start model=gpt-5.3-codex-spark ');
      expect(core.journal.turnRequest(threadId, `limit-resume_${resumed.id}`)).not.toBeNull();
      // The next turn of the user's runs on the selection the transcript last stated.
      const { finished } = await startTurn(client, threadId, 'And now?');
      const next = await finished;
      expect(next.status).toBe('done');
      expect(core.journal.getTurn(next.id)?.switched).toBeUndefined();
      expect(core.journal.listTurns(threadId).filter(turn => turn.switched !== undefined).map(turn => turn.switched?.to.model)).toEqual(['default', 'default']);
      expect(core.threads.require(threadId).model).toBe('default');
    } finally {
      LIMIT_RESUME.marginMs = marginMs;
    }
  }, 40_000);
  test('a queued quota resume rechecks the pinned Codex model after the account reconnects', async () => {
    const client = await startCore({ autoResumeLimitedThreads: true });
    const { projectId, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    for (const profile of Object.values(provider.profiles)) if (profile) profile.isolation = { CODEX_HOME: '{isolationDir}' };
    const spare = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Spare' });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'own model', model: 'default' });
    await keepTitle(client, threadId);
    await client.call('threads.subscribe', { threadId });
    const later = Math.floor(Date.now() / 1000) + 3600;
    const window = (usedPercent: number) => ({ usedPercent, windowDurationMins: 300, resetsAt: later });
    const general = { limitId: 'codex', limitName: null, primary: window(100), secondary: null, credits: null, planType: 'pro' };
    const spark = { limitId: 'codex_bengalfox', limitName: 'GPT-5.3-Codex-Spark', primary: window(20), secondary: null, credits: null, planType: 'pro' };
    const reads = spyOn(core.quotas, 'readAccount').mockImplementation(async id => ({
      accountId: id, providerId: 'codex-fake', providerName: 'Fake Codex app-server', label: 'Fake', enabled: true,
      status: 'ready', checkedAt: Date.now(), error: null, ...codexQuotaReading({
        rateLimits: general, rateLimitsByLimitId: { codex: general, codex_bengalfox: spark },
      }),
    }));
    const release = holdAccountTurns(harness!, spare.id);
    try {
      process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex-spark' });
      const failed = await (await startTurn(client, threadId, 'Review [usage-limited-once]')).finished;
      expect(failed.status).toBe('error');
      await waitFor(() => core.threads.resumes.planned(threadId));
      await client.call('threads.update', { threadId, accountId: spare.id, model: 'default' });
      const receipt = () => core.journal.turnRequest(threadId, `limit-resume_${failed.id}`);
      await waitFor(() => receipt() !== null);
      const id = receipt()!.turn_id;
      expect(core.journal.getTurn(id)).toMatchObject({
        status: 'queued', execution: { accountId: spare.id, effectiveModel: 'gpt-5.3-codex-spark' },
      });

      process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex' });
      const login = core.accounts.require(spare.id);
      core.journal.putAccount(login);
      core.bus.emit('accounts.updated', login);
      const finished = client.next('turn.finished', turn => turn.id === id);
      release();

      expect(await finished).toMatchObject({
        status: 'done', execution: { accountId: spare.id, effectiveModel: 'gpt-5.3-codex-spark' },
      });
      const starts = fakeLog().split('\n').filter(line => line.startsWith('turn/start '));
      expect(starts).toHaveLength(2);
      expect(starts[1]).toStartWith('turn/start model=gpt-5.3-codex-spark ');
      expect(reads.mock.calls.filter(([account]) => account === spare.id)).toHaveLength(2);
      expect(receipt()?.turn_id).toBe(id);
      expect(core.journal.listTurns(threadId).map(turn => turn.id)).toEqual([failed.id, id]);
    } finally {
      release();
      reads.mockRestore();
    }
  }, 10_000);
  // A restart cuts the resume that runs the model the quota check confirmed: on that selection the handoff runs it again,
  // on another one it runs what that selection's own check confirms, or nothing without room.
  for (const target of ['the same selection', 'another account with room', 'another account without room'] as const) test(`a restart handoff of a quota resume on Codex's own model, cut on a saved session, runs the model confirmed for ${target}`, async () => {
    const client = await startCore({ autoResumeLimitedThreads: true });
    const { projectId, accountId } = await codexAccount(client);
    const core = harness!.core;
    const provider = core.providers.require('codex-fake');
    for (const profile of Object.values(provider.profiles)) if (profile) profile.isolation = { CODEX_HOME: '{isolationDir}' };
    const spare = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Spare' });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId: spare.id, title: 'own model', model: 'default' });
    await keepTitle(client, threadId);
    await client.call('threads.subscribe', { threadId });
    const later = Math.floor(Date.now() / 1000) + 3600;
    const window = (usedPercent: number) => ({ usedPercent, windowDurationMins: 300, resetsAt: later });
    // Spark has room; the general bucket has room unless `general` says it is spent.
    const reading = (general: number) => async (id: string) => ({
      accountId: id, providerId: 'codex-fake', providerName: 'Fake Codex app-server', label: 'Fake', enabled: true,
      status: 'ready' as const, checkedAt: Date.now(), error: null, ...codexQuotaReading({
        rateLimits: { limitId: 'codex', limitName: null, primary: window(general), secondary: null, credits: null, planType: 'pro' },
        rateLimitsByLimitId: {
          codex: { limitId: 'codex', limitName: null, primary: window(general), secondary: null, credits: null, planType: 'pro' },
          codex_bengalfox: { limitId: 'codex_bengalfox', limitName: 'GPT-5.3-Codex-Spark', primary: window(20), secondary: null, credits: null, planType: 'pro' },
        },
      }),
    });
    spyOn(core.quotas, 'readAccount').mockImplementation(reading(25));
    const starts = () => fakeLog().split('\n').filter(line => line.startsWith('turn/start '));
    let next: Core | undefined;
    try {
      // The spare account's saved session, from Codex configured on Spark.
      process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex-spark' });
      expect((await (await startTurn(client, threadId, 'Draft the plan')).finished).status).toBe('done');
      await client.call('threads.update', { threadId, accountId, model: 'default' });
      const limited = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
      await client.call('turns.start', { threadId, prompt: 'Go on [usage-limited-once] [slow]' });
      expect((await limited).status).toBe('error');
      await waitFor(() => core.threads.list({}).find(thread => thread.id === threadId)?.retry !== undefined);
      // Back on the spare account, the switch's check confirms Spark: the resume runs it until the restart cuts it.
      await client.call('threads.update', { threadId, accountId: spare.id, model: 'default' });
      await waitFor(() => starts().length === 3 && fakeLog().split('\n').filter(line => line === 'waiting for interrupt').length === 1, 10_000);
      expect(starts()[2]).toStartWith('turn/start model=gpt-5.3-codex-spark ');
      const cut = core.journal.listTurns(threadId).at(-1)!;
      expect(cut.execution).toMatchObject({ operation: 'resume', model: 'default', effectiveModel: 'gpt-5.3-codex-spark' });
      await core.threads.handoff.begin(50);
      expect(core.journal.getTurn(cut.id)?.status).toBe('stopped');
      expect(core.threads.require(threadId).sessionId).not.toBeNull();
      if (target !== 'the same selection') await client.call('threads.update', { threadId, accountId, model: 'default' });
      client.close();
      await harness!.server.stop();
      await core.close();

      // Codex is configured on the general model by now.
      process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex' });
      next = new Core({ dataDir: harness!.dataDir, token: harness!.token });
      const reads = spyOn(next.quotas, 'readAccount').mockImplementation(reading(target === 'another account without room' ? 100 : 25));
      next.threads.handoff.resume();
      if (target === 'another account without room') {
        const reopened = next;
        await waitFor(() => reads.mock.calls.length > 0 && reopened.threads.resumes.entry(threadId)?.recovery?.detail === LIMIT_SWITCH_NO_QUOTA, 10_000);
        expect(reopened.journal.turnRequest(threadId, `restart_${cut.id}`)).toBeNull();
        expect(starts()).toHaveLength(3);
        expect(reopened.journal.listTurns(threadId)).toHaveLength(3);
        return;
      }
      await waitFor(() => starts().length === 4, 10_000);
      const model = target === 'the same selection' ? 'gpt-5.3-codex-spark' : 'gpt-5.3-codex';
      expect(starts()[3]).toStartWith(`turn/start model=${model} `);
      const handed = next.journal.listTurns(threadId).at(-1)!;
      expect(handed.execution).toMatchObject({ operation: 'resume', model: 'default', effectiveModel: model });
      expect(next.journal.turnRequest(threadId, `restart_${cut.id}`)?.turn_id).toBe(handed.id);
      // The selection the transcript last stated is the one the turn keeps.
      if (target === 'the same selection') expect(handed.switched).toBeUndefined();
      // The receipt keeps it one turn.
      next.threads.handoff.resume();
      await Bun.sleep(50);
      expect(next.journal.listTurns(threadId)).toHaveLength(4);
      expect(reads.mock.calls.length > 0).toBe(target !== 'the same selection');
    } finally {
      if (next) {
        next.scheduler.stop(threadId);
        await next.close();
      }
    }
  }, 40_000);
  test('viewing prepares one session without a turn and reuses it with retention disabled', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    await client.call('threads.focus', { threadId });
    await waitFor(() => fakeLog().includes('thread/start'));
    expect(countLines('initialize')).toBe(1);
    expect(fakeLog()).not.toContain('turn/start');
    expect(harness!.core.journal.listTurns(threadId)).toHaveLength(0);
    expect(harness!.core.journal.listMessages(threadId)).toHaveLength(0);
    for (const prompt of ['first', 'second']) {
      const { finished } = await startTurn(client, threadId, prompt);
      expect((await finished).status).toBe('done');
    }
    expect(countLines('initialize')).toBe(1);
    expect(harness!.core.procs.liveCount(threadId)).toBe(1);
    const other = await harness!.connect();
    await other.call('threads.focus', { threadId });
    await client.call('threads.focus', { threadId: null });
    const { finished } = await startTurn(other, threadId, 'another viewer');
    expect((await finished).status).toBe('done');
    expect(countLines('initialize')).toBe(1);
    other.close();
    await waitFor(() => harness!.core.procs.liveCount(threadId) === 0, 35_000);
  }, 40_000);

  const predictions = (): number => fakeLog().split('\n').filter(line => line.startsWith('thread/prediction/request ')).length;

  test('a completed turn asks the composer prediction once and keeps it until the next message; a child or the setting off asks nothing', async () => {
    process.env['CODEX_FAKE_PREDICTION'] = 'completed';
    const { client, threadId } = await startThread();
    // The owner looks at the thread: its process stays for the prediction's answer.
    await client.call('threads.focus', { threadId });
    const events: RpcEvents['thread.suggestion'][] = [];
    harness!.core.bus.onCommitted((name, payload) => { if (name === 'thread.suggestion') events.push(payload as RpcEvents['thread.suggestion']); });
    const first = await startTurn(client, threadId, 'first');
    const turn = await first.finished;
    expect(turn.status).toBe('done');
    await waitFor(() => events.length === 1);
    expect(predictions()).toBe(1);
    expect(events[0]).toMatchObject({ threadId, suggestion: { turnId: turn.id, text: expect.stringMatching(/^next after codex-fake-turn-/) } });
    expect((await client.call('threads.get', { threadId })).suggestion).toMatchObject({ turnId: turn.id });
    // The owner sends the next message: the prediction no longer applies.
    const second = await startTurn(client, threadId, 'second');
    await waitFor(() => events.length >= 2);
    expect(events[1]).toEqual({ threadId, suggestion: null });
    await second.finished;
    await waitFor(() => predictions() === 2);

    // A delegated child is not a conversation the owner drives.
    const child = await codexThread(client);
    harness!.core.journal.putThread({ ...harness!.core.journal.getThread(child)!, parentThreadId: threadId });
    expect((await (await startTurn(client, child, 'child')).finished).status).toBe('done');
    // The child's result may wake the parent for a turn of its own: one request per finished parent turn, none for the child.
    const parentDone = (): number => harness!.core.journal.listTurns(threadId).filter(turn => turn.status === 'done').length;
    await waitFor(() => harness!.core.journal.getThread(threadId)?.status === 'idle' && predictions() === parentDone());
    await Bun.sleep(50);
    expect(predictions()).toBe(parentDone());
    const before = predictions();
    // Off: the next turn asks nothing either.
    await client.call('settings.set', { promptSuggestions: false });
    expect((await (await startTurn(client, threadId, 'third')).finished).status).toBe('done');
    await Bun.sleep(50);
    expect(predictions()).toBe(before);
  }, 30_000);

  test('a composer prediction the server refuses shows nothing, is asked once per session and logged once', async () => {
    delete process.env['CODEX_FAKE_PREDICTION'];
    const { client, threadId } = await startThread();
    await client.call('threads.focus', { threadId });
    for (const prompt of ['one', 'two']) expect((await (await startTurn(client, threadId, prompt)).finished).status).toBe('done');
    await Bun.sleep(50);
    expect(predictions()).toBe(1);
    expect((await client.call('threads.get', { threadId })).suggestion ?? null).toBeNull();
  }, 30_000);

  test('sending while preparation is opening waits for the same process', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_SLOW_START'] = '200';
    await client.call('threads.focus', { threadId });
    await waitFor(() => fakeLog().includes('thread/start'));
    const { finished } = await startTurn(client, threadId, 'during startup');
    expect((await finished).status).toBe('done');
    expect(countLines('initialize')).toBe(1);
    expect(fakeLog().split('\n').filter(line => line.startsWith('turn/start'))).toHaveLength(1);
  });

  test('a viewed selection change replaces setup without creating a turn', async () => {
    const { client, threadId } = await startThread();
    await client.call('threads.focus', { threadId });
    await waitFor(() => fakeLog().includes('thread/start'));
    await client.call('threads.update', { threadId, permissionMode: 'bypassPermissions' });
    await waitFor(() => countLines('initialize') === 2);
    await waitFor(() => fakeLog().includes('sandbox=danger-full-access'));
    expect(harness!.core.journal.listTurns(threadId)).toHaveLength(0);
    const { finished } = await startTurn(client, threadId, 'new setup');
    expect((await finished).status).toBe('done');
    expect(countLines('initialize')).toBe(2);
    await client.call('threads.archive', { threadId });
    await waitFor(() => harness!.core.procs.liveCount(threadId) === 0);
    await client.call('threads.focus', { threadId });
    expect(countLines('initialize')).toBe(2);
  });

  test('an unsuccessful preparation leaves a later prompt able to recover', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '1';
    process.env['CODEX_FAKE_INIT_ERROR'] = 'startup failed without a retryable SQLite error';
    const failed = client.next('core.log', entry => entry.message.includes('preparing the visible conversation failed'));
    await client.call('threads.focus', { threadId });
    await waitFor(() => countLines('initialize') === 1);
    await failed;
    await waitFor(() => harness!.core.procs.liveCount(threadId) === 0);
    expect(harness!.core.journal.listTurns(threadId)).toHaveLength(0);
    delete process.env['CODEX_FAKE_INIT_ERROR'];
    delete process.env['CODEX_FAKE_INIT_FAILURES'];
    const { finished } = await startTurn(client, threadId, 'recover');
    expect((await finished).status).toBe('done');
    expect(countLines('initialize')).toBe(2);
  });

  test('an agent that exits before it answers initialize fails the turn with its exit code and last stderr line', async () => {
    const { client, threadId } = await startThread();
    const said = 'thread new: 1.8 GiB free on / under the 2.0 GiB reserve';
    process.env['CODEX_FAKE_INIT_EXIT'] = '125';
    process.env['CODEX_FAKE_INIT_ERROR'] = said;
    try {
      const { finished } = await startTurn(client, threadId, 'never answered', 20000);
      const turn = await finished;
      expect(turn.status).toBe('error');
      expect(turn.error).toBe(`the codex agent exited with code 125: ${said}`);
      expect(countLines('initialize')).toBe(1);
    } finally {
      delete process.env['CODEX_FAKE_INIT_EXIT'];
      delete process.env['CODEX_FAKE_INIT_ERROR'];
    }
  });

  test('archiving before lazy preparation starts cannot launch an abandoned process', async () => {
    const { client, threadId } = await startThread();
    const contexts = harness!.core.threads.contexts;
    const make = contexts.makeSessionContext.bind(contexts);
    let archived = false;
    const setup = spyOn(contexts, 'makeSessionContext').mockImplementation((...args) => {
      const context = make(...args);
      void harness!.core.threads.archive(threadId, true);
      archived = true;
      return context;
    });
    try {
      await client.call('threads.focus', { threadId });
      await waitFor(() => archived);
      // The next RPC follows archive and the resolved preparation microtasks.
      expect((await client.call('threads.get', { threadId })).archived).toBe(true);
      expect(countLines('initialize')).toBe(0);
      expect(harness!.core.procs.liveCount(threadId)).toBe(0);
      expect(harness!.core.journal.listTurns(threadId)).toHaveLength(0);
    } finally { setup.mockRestore(); }
  });

  test('preparation honors SQLite backoff without an active turn', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '1';
    process.env['CODEX_FAKE_INIT_RPC_ERROR'] = 'exit';
    const procs = harness!.core.procs;
    const spawn = procs.spawnChild.bind(procs);
    const launches: number[] = [];
    const launch = spyOn(procs, 'spawnChild').mockImplementation((...args) => {
      if (args[0] === threadId) launches.push(performance.now());
      return spawn(...args);
    });
    let retryAt = 0;
    const log = harness!.core.log.bind(harness!.core);
    const logging = spyOn(harness!.core, 'log').mockImplementation((level, message) => {
      if (message.includes('retrying SQLite initialization')) retryAt = performance.now();
      log(level, message);
    });
    try {
      await client.call('threads.focus', { threadId });
      await waitFor(() => fakeLog().includes('thread/start'));
      expect(launches).toHaveLength(2);
      expect(retryAt).toBeGreaterThan(0);
      expect(launches[1]! - retryAt).toBeGreaterThanOrEqual(450);
      expect(harness!.core.journal.listTurns(threadId)).toHaveLength(0);
      const { finished } = await startTurn(client, threadId, 'after preparation recovered');
      expect((await finished).status).toBe('done');
      expect(countLines('initialize')).toBe(2);
    } finally { launch.mockRestore(); logging.mockRestore(); }
  });

  test('an initialize RPC error waits for late SQLite stderr and exit before retrying', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '1';
    process.env['CODEX_FAKE_INIT_RPC_ERROR'] = 'exit';
    const { finished } = await startTurn(client, threadId, 'Sent once', 20000);
    expect((await finished).status).toBe('done');
    expect(countLines('initialize')).toBe(2);
    expect(fakeLog().match(/^turn\/start /gm)).toHaveLength(1);
  });

  test('an initialize RPC error from a live process fails within a bounded wait', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '99';
    process.env['CODEX_FAKE_INIT_RPC_ERROR'] = 'live';
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20000);
    const failureLog = client.next('core.log', entry => entry.level === 'error' && entry.threadId === threadId, 20000);
    await client.call('turns.start', { threadId, prompt: 'Never sent' });
    await waitFor(() => fakeLog().includes('initialize RPC error'), 20000);
    const waiting = performance.now();
    expect((await finished).status).toBe('error');
    expect(performance.now() - waiting).toBeLessThan(4000);
    expect((await failureLog).message).toContain('failed:');
    expect(countLines('initialize')).toBe(1);
    expect(fakeLog()).not.toContain('turn/start');
    await waitFor(() => harness!.core.procs.liveCount(threadId) === 0);
  });

  test('late messages and close from a failed initialization cannot affect the recovered turn', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '1';
    const procs = harness!.core.procs;
    const spawn = procs.spawnChild.bind(procs);
    let releaseClose: (() => void) | undefined;
    let sendLateMessages: (() => void) | undefined;
    let first = true;
    const intercepted = spyOn(procs, 'spawnChild').mockImplementation((...args) => {
      const child = spawn(...args);
      if (!first) return child;
      first = false;
      sendLateMessages = () => {
        child.stdout.emit('data', `${JSON.stringify({ id: 'stale-approval', method: 'item/commandExecution/requestApproval', params: { command: 'echo stale', reason: 'old startup' } })}\n`);
        child.stdout.emit('data', `${JSON.stringify({ method: 'item/agentMessage/delta', params: { itemId: 'stale-output', delta: 'stale startup output' } })}\n`);
      };
      const emit = child.emit.bind(child);
      child.emit = (event: string | symbol, ...values: unknown[]) => {
        if (event !== 'close') return emit(event, ...values);
        // The process has exited and stderr is drained, but another inherited
        // pipe can defer close after an initialize error response was received.
        releaseClose = () => { releaseClose = undefined; child.emit = emit; emit(event, ...values); };
        queueMicrotask(() => child.stdout.emit('data', '{"id":1,"error":{"code":-32603,"message":"SQLite initialization failed"}}\n'));
        return true;
      };
      return child;
    });
    try {
      const { finished } = await startTurn(client, threadId, '[slow]', 20000);
      await waitFor(() => fakeLog().includes('waiting for interrupt'), 20000);
      expect(releaseClose).toBeDefined();
      sendLateMessages!();
      expect(await client.call('permissions.list', { threadId })).toEqual([]);
      releaseClose!();
      await client.call('turns.stop', { threadId });
      expect((await finished).status).toBe('stopped');
      expect(countLines('initialize')).toBe(2);
      expect(fakeLog().match(/^turn\/start /gm)).toHaveLength(1);
      expect(harness!.core.journal.listMessages(threadId).flatMap(message => message.parts).some(part => part.type === 'text' && part.text.includes('stale startup output'))).toBe(false);
    } finally {
      releaseClose?.();
      intercepted.mockRestore();
    }
  });

  test('SQLite initialization retries before sending a prompt and keeps the recovered session warm', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 1 });
    process.env['CODEX_FAKE_INIT_FAILURES'] = '1';
    const { finished } = await startTurn(client, threadId, 'First', 20000);
    expect((await finished).status).toBe('done');
    const { finished: second } = await startTurn(client, threadId, 'Second', 20000);
    expect((await second).status).toBe('done');
    expect(fakeLog().split('\n').filter(line => line === 'initialize')).toHaveLength(2);
    expect(fakeLog().match(/^thread\/start /gm)).toHaveLength(1);
    expect(fakeLog().match(/^turn\/start /gm)).toHaveLength(2);
    expect(harness!.core.journal.listMessages(threadId).filter(message => message.role === 'assistant').some(message => message.parts.some(part => part.type === 'error'))).toBe(false);
  });

  test.each(['close', 'RPC error'])('SQLite initialization gives up after three attempts without sending a prompt: %s', async failure => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '99';
    if (failure === 'RPC error') process.env['CODEX_FAKE_INIT_RPC_ERROR'] = 'exit';
    const { finished } = await startTurn(client, threadId, 'Never sent', 20000);
    const turn = await finished;
    expect(turn.status).toBe('error');
    expect(turn.error).toContain('database is locked');
    expect(fakeLog().split('\n').filter(line => line === 'initialize')).toHaveLength(3);
    expect(fakeLog()).not.toContain('thread/start');
    expect(fakeLog()).not.toContain('turn/start');
    await waitFor(() => harness!.core.procs.liveCount(threadId) === 0);
  });

  test('other initialization failures are not retried', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '99';
    process.env['CODEX_FAKE_INIT_ERROR'] = 'invalid configuration';
    const { finished } = await startTurn(client, threadId, 'Never sent', 20000);
    expect((await finished).status).toBe('error');
    expect(fakeLog().split('\n').filter(line => line === 'initialize')).toHaveLength(1);
    expect(fakeLog()).not.toContain('turn/start');
  });

  test('stopping during SQLite initialization backoff prevents another process and prompt', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_INIT_FAILURES'] = '99';
    const core = harness!.core;
    let stopped = false;
    const unsubscribe = core.bus.onAny((name, payload) => {
      if (name === 'core.log' && (payload as RpcEvents['core.log']).message.includes('retrying SQLite initialization')) {
        stopped = core.threads.stopTurn(threadId);
      }
    });
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20000);
    try {
      await client.call('turns.start', { threadId, prompt: 'Never sent' });
      expect((await finished).status).toBe('stopped');
      expect(stopped).toBe(true);
      expect(fakeLog().split('\n').filter(line => line === 'initialize')).toHaveLength(1);
      expect(fakeLog()).not.toContain('turn/start');
    } finally {
      unsubscribe();
    }
  });

  test('a SQLite error after sending the prompt is not retried', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_CRASH_ERROR'] = 'failed to initialize sqlite state runtime under test-home';
    const { finished } = await startTurn(client, threadId, '[crash]', 20000);
    const turn = await finished;
    expect(turn.status).toBe('error');
    expect(turn.error).toContain('failed to initialize sqlite state runtime');
    expect(fakeLog().split('\n').filter(line => line === 'initialize')).toHaveLength(1);
    expect(fakeLog().match(/^turn\/start /gm)).toHaveLength(1);
    await waitFor(() => harness!.core.procs.liveCount(threadId) === 0);
  });

  test('a Codex killed in a command during a restart handoff stops its turn without an error, its output kept', async () => {
    const { client, threadId } = await startThread();
    const core = harness!.core;
    const running = client.next('message.part', event => event.threadId === threadId && event.part.type === 'tool' && event.part.status === 'running', 20000);
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20000);
    await client.call('threads.subscribe', { threadId });
    await client.call('turns.start', { threadId, prompt: '[cut]' });
    await running;
    // The grace waits for the command; the agent dies in it, then settles its tool after its failure.
    void core.threads.handoff.begin(10_000);
    const turn = await finished;
    expect(turn.status).toBe('stopped');
    expect(turn.error).toBeNull();
    const parts = core.journal.listMessages(threadId).flatMap(message => message.state === 'error' ? [{ type: 'failed' }] : message.parts);
    expect(parts.filter(part => part.type === 'error' || part.type === 'failed')).toEqual([]);
    expect(parts.find(part => part.type === 'tool')).toMatchObject({ output: expect.stringContaining('half done') });
  });

  test('an asynchronous question draws a card without waiting, and its answer steers the running turn', async () => {
    const { client, threadId } = await startThread();
    const asked = client.next('question.asked', (q) => q.threadId === threadId);
    await client.call('turns.start', { threadId, prompt: 'Build [async][slow]' });
    const question = await asked;
    expect(question).toMatchObject({ text: 'Which name?', async: true, allowText: true, multiple: false });
    expect(question.options.map((option) => option.label)).toEqual(['later.txt', 'extra.txt']);
    await waitFor(() => fakeLog().includes('waiting for interrupt'));
    // Nothing waits on the card: the thread keeps running.
    expect(harness!.core.journal.getThread(threadId)?.status).toBe('running');
    // The question's own text is the card, not a line of the answer.
    const texts = harness!.core.journal.listMessages(threadId).flatMap((m) => m.parts).filter((p) => p.type === 'text' && p.text.includes('- later.txt'));
    expect(texts).toEqual([]);

    await client.call('questions.answer', { threadId, questionId: question.id, optionIds: [question.options[0]!.id] });
    await waitFor(() => fakeLog().includes('turn/steer codex-fake-turn-1 > Which name?'));
    const card = harness!.core.journal.listMessages(threadId).flatMap((m) => m.parts).find((p) => p.type === 'question');
    expect(card).toMatchObject({ async: true, answer: { optionIds: [question.options[0]!.id] } });
    expect(harness!.core.journal.listTurns(threadId)).toHaveLength(1);
    await client.call('turns.stop', { threadId });
  });

  test('an asynchronous question answered after its turn ended goes out as the next prompt', async () => {
    const { client, threadId } = await startThread();
    const asked = client.next('question.asked', (q) => q.threadId === threadId);
    const { finished } = await startTurn(client, threadId, 'Build [async]', 20000);
    const question = await asked;
    expect((await finished).status).toBe('done');
    // The card outlives its turn.
    expect(await client.call('questions.list', { threadId })).toHaveLength(1);

    const next = client.next('turn.finished', (turn) => turn.threadId === threadId, 20000);
    await client.call('questions.answer', { threadId, questionId: question.id, optionIds: [], text: 'notes-2.txt' });
    expect((await next).status).toBe('done');
    const prompts = harness!.core.journal.listMessages(threadId).filter((m) => m.role === 'user').map((m) => m.parts[0]?.type === 'text' ? m.parts[0].text : '');
    expect(prompts).toEqual(['Build [async]', '> Which name?\n\nnotes-2.txt']);
    expect(await client.call('questions.list', { threadId })).toEqual([]);
  });

  test('a running command draws its output live, a sleep is a card, and both carry their times', async () => {
    const { client, threadId } = await startThread();
    const seen: MessagePart[] = [];
    client.on('message.part', (event) => { if (event.threadId === threadId) seen.push(event.part); });
    await runTurn(client, threadId, 'Run [stream] [flood]');
    const live = seen.find((part) => part.type === 'tool' && part.status === 'running' && part.output === 'line one\n');
    expect(live).toBeDefined();
    // 200 lines inside one beat: one running redraw carrying the last 4,000 characters.
    const flood = seen.filter((part) => part.type === 'tool' && part.status === 'running' && part.output?.includes('x'.repeat(95)));
    expect(flood).toHaveLength(1);
    const tail = flood[0]?.type === 'tool' ? flood[0].output ?? '' : '';
    expect(tail).toHaveLength(4_000);
    expect(tail.startsWith('0160')).toBe(true);
    expect(tail.endsWith(`0199${'x'.repeat(95)}\n`)).toBe(true);
    const parts = harness!.core.journal.listMessages(threadId).flatMap((m) => m.parts);
    const command = parts.find((part) => part.type === 'tool' && part.name === 'Bash');
    const sleep = parts.find((part) => part.type === 'tool' && part.name === 'Sleep');
    expect(command).toMatchObject({ status: 'done', output: 'line one\nline two\n' });
    expect(parts.filter((part) => part.type === 'tool' && part.output === 'flood done')).toHaveLength(1);
    expect(sleep).toMatchObject({ status: 'done', input: { durationMs: 50 } });
    for (const part of [command, sleep]) {
      if (part?.type !== 'tool') throw new Error('no tool part');
      expect(typeof part.startedAt).toBe('number');
      expect(part.finishedAt! - part.startedAt!).toBeGreaterThanOrEqual(400);
    }
  });

  test('a running session forwards its rolling rate-limit updates as quota readings, merged into one full read', async () => {
    const { client, threadId } = await startThread();
    const observed: { accountId: string; reading: QuotaReading }[] = [];
    spyOn(harness!.core.quotas, 'observe').mockImplementation((accountId, reading) => { observed.push({ accountId, reading }); });
    await runTurn(client, threadId, 'Check [limits]');
    const accountId = harness!.core.threads.require(threadId).accountId;
    // The first update asks the live process for the full reading; the second, sparse one is merged into it,
    // forwarded with the read or after it.
    expect(countLines('account/rateLimits/read {}')).toBe(1);
    expect(observed.length).toBeGreaterThan(0);
    expect(observed.every(({ accountId: id }) => id === accountId)).toBe(true);
    expect(observed.at(-1)!.reading).toMatchObject({
      windows: [{ id: 'primary', usedPercent: 100 }, { id: 'secondary', label: 'Weekly', usedPercent: 35, resetsAt: 1_900_000_000_000 }],
      resetCredits: { availableCount: 2 },
      credits: { kind: 'balance', remaining: 42.5 },
    });
  });

  test('a rolling update sent after the answer to the full read goes over it; one sent before fills only what the read lacks', async () => {
    // The answer and the updates around it can come in one chunk of stdout: each is handled
    // before the awaited answer lands, and only the answer's place among them tells which is newer.
    const live = () => {
      let answer: (raw: unknown) => void = () => undefined;
      const rpc = { request: (_method: string, _params: unknown, options?: { onAccepted?(): void }) => new Promise(resolve => {
        answer = raw => { options?.onAccepted?.(); resolve(raw); };
      }) } as unknown as CodexRpc;
      const readings: QuotaReading[] = [];
      const limits = new CodexRateLimits(() => rpc, () => ({ quota: reading => { readings.push(reading); }, log: () => undefined }));
      return { limits, readings, answer: (raw: unknown) => answer(raw) };
    };
    const window = (usedPercent: number, minutes: number) => ({ usedPercent, windowDurationMins: minutes, resetsAt: 1_900_000_000 });
    const update = (primary: number | null, secondary: number | null) => ({ rateLimits: { limitId: 'codex',
      primary: primary === null ? null : window(primary, 300), secondary: secondary === null ? null : window(secondary, 10080), credits: null } });
    const percents = (reading: QuotaReading) => reading.windows.map(w => [w.id, w.usedPercent]);

    // Before the answer: older than the read on what it carries. After it: newer.
    const both = live();
    both.limits.updated(update(10, 10));
    both.limits.updated(update(20, 20));
    both.answer({ rateLimits: { limitId: 'codex', primary: window(30, 300), secondary: window(30, 10080) } });
    both.limits.updated(update(null, 35));
    both.limits.updated(update(null, 40));
    await Bun.sleep(0);
    expect(both.readings.map(percents)).toEqual([[['primary', 30], ['secondary', 40]]]);

    // A read without the weekly window keeps the one an earlier update gave.
    const sparse = live();
    sparse.limits.updated(update(10, null));
    sparse.limits.updated(update(20, 77));
    sparse.answer({ rateLimits: { limitId: 'codex', primary: window(30, 300) } });
    await Bun.sleep(0);
    expect(sparse.readings.map(percents)).toEqual([[['primary', 30], ['secondary', 77]]]);
  });

  test('a retry reports live progress without failing the turn or accepting an older native turn', async () => {
    const { client, threadId } = await startThread();
    const details: (string | null)[] = [];
    client.on('thread.updated', thread => {
      if (thread.id === threadId && thread.progress?.phase === 'retrying') details.push(thread.progress.detail);
    });
    await runTurn(client, threadId, 'Continue [retry-progress]');
    expect(details).toEqual(['provider overloaded']);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.progress).toBeNull();
    expect(thread.messages.flatMap(message => message.parts).some(part => part.type === 'error')).toBe(false);
  });

  test('a turn Codex refuses at capacity tries again by itself and a usage limit plans a resume at the spent window', async () => {
    const delays = CAPACITY_RETRY.delaysMs;
    CAPACITY_RETRY.delaysMs = [20, 20, 20];
    try {
      const { client, threadId } = await startThread({ autoResumeLimitedThreads: true });
      await runTurn(client, threadId, 'Continue [at-capacity]');
      expect(fakeLog().match(/at-capacity refused/g)).toHaveLength(1);

      const { finished } = await startTurn(client, threadId, 'Go on [usage-limited]', 20000);
      const failed = await finished;
      expect(failed.status).toBe('error');
      expect(failed.error).toContain('usage limit');
      // The five-hour window is the spent one, in milliseconds; the weekly one is not spent.
      await waitFor(() => harness!.core.threads.list({}).find(thread => thread.id === threadId)?.retry?.resetsAt === 4_102_444_800_000);
      expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });
    } finally { CAPACITY_RETRY.delaysMs = delays; }
  });

  // A reset belongs to the login that reported it: another login signed in to the same account slot must show room, while a routine check of the same login keeps the reset.
  for (const relogin of ['another login', 'the same login'] as const) test(`a usage limit reset is resumed on ${relogin} in the same account slot only as it allows`, async () => {
    const client = await startCore({ autoResumeLimitedThreads: true, warmProcessMinutes: 0 });
    const { projectId, accountId, dataDir } = await codexAccount(client);
    const core = harness!.core;
    writeFileSync(join(dataDir, 'fake-login.json'), '{}');
    process.env['CODEX_FAKE_LOGIN_EMAIL'] = 'first@example.test';
    const first = await client.call('accounts.check', { accountId, refresh: true });
    expect(first).toMatchObject({ status: 'ok', identity: 'first@example.test' });
    const { id } = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'same slot', model: 'fake-codex' });
    await keepTitle(client, id);
    await client.call('threads.subscribe', { threadId: id });
    expect((await (await startTurn(client, id, 'Draft the plan')).finished).status).toBe('done');
    const reset = Math.floor(Date.now() / 1000) + 4;
    process.env['CODEX_FAKE_BUCKET_RESETS'] = JSON.stringify({ spark: reset, codex: reset });
    const { marginMs } = LIMIT_RESUME;
    LIMIT_RESUME.marginMs = 0;
    try {
      const failed = await (await startTurn(client, id, 'Carry on [usage-limited-buckets]')).finished;
      expect(failed.status).toBe('error');
      await waitFor(() => core.threads.resumes.planned(id));
      const login = relogin === 'another login' ? 'second@example.test' : 'first@example.test';
      process.env['CODEX_FAKE_LOGIN_EMAIL'] = login;
      expect(await client.call('accounts.check', { accountId, refresh: true })).toMatchObject({ status: 'ok', identity: login, id: first.id });
      // The new login's general window is spent for an hour.
      const read = spyOn(core.quotas, 'readCurrent').mockResolvedValue({
        accountId, providerId: 'codex-fake', providerName: 'Fake Codex app-server', label: 'Fake', enabled: true, status: 'ready', checkedAt: Date.now(), error: null,
        windows: [{ id: 'five-hour', label: 'General', usedPercent: 100, resetsAt: Date.now() + 3_600_000 }],
      });
      await waitFor(() => !core.threads.resumes.planned(id), 8_000);
      const receipt = core.journal.turnRequest(id, `limit-resume_${failed.id}`);
      if (receipt) await waitFor(() => core.journal.getTurn(receipt.turn_id)?.finishedAt != null);
      const lines = fakeLog().split('\n');
      const actual = { checks: read.mock.calls.length, launches: lines.filter(line => line.startsWith('turn/start ')).length - 2,
        onNewLogin: lines.filter(line => line === 'turn/login second@example.test').length, basis: receipt ? core.journal.getTurn(receipt.turn_id)?.execution?.quotaBasis ?? null : null };
      read.mockRestore();
      if (relogin === 'another login') expect(actual).toEqual({ checks: 1, launches: 0, onNewLogin: 0, basis: null });
      else expect(actual).toEqual({ checks: 0, launches: 1, onNewLogin: 0, basis: 'reset' });
    } finally { LIMIT_RESUME.marginMs = marginMs; }
  }, 15_000);

  // A saved session on Codex's own model resumes Spark while config/read names the general model: the limit, its plan and its resume all go by Spark's bucket.
  for (const spent of ['general only', 'Spark only'] as const) test(`a usage limit on the model a resumed Codex session served is resumed by that model's bucket when ${spent} is spent`, async () => {
    const client = await startCore({ autoResumeLimitedThreads: true, warmProcessMinutes: 0 });
    const { projectId, accountId } = await codexAccount(client);
    const core = harness!.core;
    const { id } = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'own model', model: 'default' });
    await keepTitle(client, id);
    await client.call('threads.subscribe', { threadId: id });
    expect((await (await startTurn(client, id, 'Initial task')).finished).status).toBe('done');
    const base = Math.floor(Date.now() / 1000);
    const spark = base + 3, general = base + 3600;
    process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model: 'gpt-5.3-codex' });
    process.env['CODEX_FAKE_RESUMED_MODEL'] = 'gpt-5.3-codex-spark';
    process.env['CODEX_FAKE_BUCKET_RESETS'] = JSON.stringify({ spark, codex: general });
    const { marginMs } = LIMIT_RESUME;
    LIMIT_RESUME.marginMs = 0;
    try {
      const failed = await (await startTurn(client, id, 'Carry on [usage-limited-buckets]')).finished;
      expect(failed.status).toBe('error');
      expect(fakeLog().split('\n').filter(line => line.startsWith('thread/resume '))).toHaveLength(1);
      await waitFor(() => core.threads.resumes.planned(id));
      expect(core.threads.resumes.entry(id)?.plan?.resetsAt).toBe(spark * 1000);
      const windows = [{ id: 'five-hour', label: 'General', usedPercent: spent === 'general only' ? 100 : 20, resetsAt: general * 1000 }];
      const scopedWindows = { spark: [{ id: 'five-hour', label: 'Spark', usedPercent: spent === 'Spark only' ? 100 : 20, resetsAt: general * 1000 }] };
      const cache = spyOn(core.quotas, 'cached').mockReturnValue([{
        accountId, providerId: 'codex-fake', providerName: 'Fake Codex app-server', label: 'Fake', enabled: true,
        status: 'ready', checkedAt: Date.now(), error: null, windows, scopedWindows,
      }]);
      const receipt = () => core.journal.turnRequest(id, `limit-resume_${failed.id}`)?.turn_id;
      await waitFor(() => receipt() !== undefined, 6000);
      await waitFor(() => core.journal.getTurn(receipt()!)?.finishedAt != null);
      cache.mockRestore();
      const resumed = core.journal.getTurn(receipt()!)!;
      const starts = fakeLog().split('\n').filter(line => line.startsWith('turn/start '));
      expect({ effective: resumed.execution?.effectiveModel, launched: starts.length - 2, model: starts[2]?.split(' ')[1] ?? null })
        .toEqual(spent === 'general only'
          ? { effective: 'gpt-5.3-codex-spark', launched: 1, model: 'model=gpt-5.3-codex-spark' }
          : { effective: 'gpt-5.3-codex-spark', launched: 0, model: null });
    } finally { LIMIT_RESUME.marginMs = marginMs; }
  }, 12_000);

  // Codex reports Spark's bucket and the general one apart: a turn's limit resets with the bucket of the model it ran, whichever resets later.
  for (const model of ['gpt-5.3-codex-spark', 'fake-codex'] as const) test(`a live Codex usage limit on ${model} plans the resume at the reset of that model's bucket`, async () => {
    const client = await startCore({ autoResumeLimitedThreads: true });
    const { projectId, accountId } = await codexAccount(client);
    harness!.core.providers.require('codex-fake').models.push({ id: 'gpt-5.3-codex-spark', name: 'GPT-5.3-Codex-Spark' });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'buckets', model });
    await keepTitle(client, threadId);
    const soon = 4_102_444_800, later = soon + 7_200;
    const own = model === 'fake-codex' ? { codex: soon, spark: later } : { spark: soon, codex: later };
    process.env['CODEX_FAKE_BUCKET_RESETS'] = JSON.stringify(own);
    const { finished } = await startTurn(client, threadId, 'Go on [usage-limited-buckets]', 20000);
    expect((await finished).status).toBe('error');
    expect(fakeLog().split('\n').filter(line => line.startsWith('turn/start '))[0]).toStartWith(`turn/start model=${model} `);
    await waitFor(() => harness!.core.threads.list({}).find(thread => thread.id === threadId)?.retry != null);
    expect(harness!.core.threads.list({}).find(thread => thread.id === threadId)?.retry?.resetsAt).toBe(soon * 1000);
  });

  test('spent Codex windows of a model Boite does not know read as the latest reset of any bucket', () => {
    const windows = new SpentWindows();
    const spent = (resetsAt: number) => ({ usedPercent: 100, windowDurationMins: 300, resetsAt });
    windows.note({ limitId: 'codex_bengalfox', limitName: 'GPT-5.3-Codex-Spark', primary: spent(4_102_444_800), secondary: null });
    windows.note({ limitId: 'codex', primary: spent(4_102_448_400), secondary: null });
    expect(windows.latest()).toBe(4_102_448_400_000);
    expect(windows.latest(Date.now(), null)).toBe(4_102_448_400_000);
    expect(windows.latest(Date.now(), 'gpt-5.3-codex-spark')).toBe(4_102_444_800_000);
    expect(windows.latest(Date.now(), 'gpt-5.3-codex')).toBe(4_102_448_400_000);
  });

  test('a Codex usage limit parses reset text, ignores expired rate-limit snapshots and handles turn/start RPC rejections', async () => {
    const { client, threadId } = await startThread({ autoResumeLimitedThreads: true });
    const before = Date.now();
    const { finished: textDone } = await startTurn(client, threadId, 'Go on [usage-limited-text]', 20000);
    expect((await textDone).status).toBe('error');
    const expectedMin = before + (2 * 3600 + 14 * 60) * 1000;
    const expectedMax = before + (2 * 3600 + 16 * 60) * 1000;
    await waitFor(() => {
      const at = harness!.core.threads.list({}).find(thread => thread.id === threadId)?.retry?.resetsAt;
      return typeof at === 'number' && at >= expectedMin && at <= expectedMax;
    }, 3000);
    expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });

    const beforeStale = Date.now();
    const { finished: staleDone } = await startTurn(client, threadId, 'Go on [usage-limited-stale-window]', 20000);
    expect((await staleDone).status).toBe('error');
    await waitFor(() => {
      const at = harness!.core.threads.list({}).find(thread => thread.id === threadId)?.retry?.resetsAt;
      return typeof at === 'number' && at >= beforeStale + (2 * 3600 + 55 * 60) * 1000;
    }, 3000);
    expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });

    const { finished: rpcDone } = await startTurn(client, threadId, 'Go on [usage-limited-rpc]', 20000);
    expect((await rpcDone).status).toBe('error');
    const expectedRpc = Date.parse('2030-05-01T15:00:00Z');
    await waitFor(() => harness!.core.threads.list({}).find(thread => thread.id === threadId)?.retry?.resetsAt === expectedRpc, 3000);
    expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });
  });

  test.each([
    'apiKeySpendLimitExceeded', 'projectSpendLimitExceeded', 'organizationSpendLimitExceeded', 'gatewaySpendLimitExceeded',
  ])('%s stops the turn as a usage limit, with the words received and no try again', async code => {
    const { client, threadId } = await startThread({ autoResumeLimitedThreads: true });
    const { finished } = await startTurn(client, threadId, `Go on [spend-limit ${code}]`, 20000);
    expect(await finished).toMatchObject({ status: 'error', error: 'Request access at https://example.com/budget. Approvals take effect in 15 minutes.' });
    await waitFor(() => harness!.core.threads.resumes.entry(threadId)?.recovery?.detail != null, 3000);
    const { recovery, retry } = await client.call('threads.get', { threadId });
    expect(recovery).toMatchObject({ kind: 'usage-limit', resetsAt: null });
    expect(retry ?? null).toBeNull();
  });

  test('a rate limit that passes is no usage limit: the turn is tried again', async () => {
    const { client, threadId } = await startThread({ autoResumeLimitedThreads: true });
    const { finished } = await startTurn(client, threadId, 'Go on [rate-limited]', 20000);
    expect((await finished).status).toBe('error');
    await waitFor(() => harness!.core.threads.resumes.retryOf(threadId)?.kind === 'auto-continue', 3000);
    expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });
  });

  test('a Douane pool exhaustion usage limit on Codex plans a resume at gatewayPoolReset', async () => {
    const earliestReset = Date.now() + 2 * 3600 * 1000;
    const laterReset = Date.now() + 6 * 3600 * 1000;
    const server = Bun.serve({
      port: 0,
      hostname: '127.0.0.1',
      fetch(request) {
        const url = new URL(request.url);
        if (url.pathname === '/v1/quotas') {
          return Response.json({
            updated_at: new Date().toISOString(),
            providers: [{
              provider: 'codex', name: 'Codex', display: 'accounts',
              entries: [
                { id: 'codex-a', label: 'Codex A', status: 'cooldown', windows: [{ id: 'five-hour', label: '5 hours', remaining_percent: 0, reset_at: new Date(laterReset).toISOString() }], credits: [] },
                { id: 'codex-b', label: 'Codex B', status: 'ready', windows: [{ id: 'five-hour', label: '5 hours', remaining_percent: 0, reset_at: new Date(earliestReset).toISOString() }], credits: [] },
              ],
            }],
          });
        }
        return new Response('not found', { status: 404 });
      },
    });
    try {
      const { client, threadId } = await startThread();
      await client.call('subscriptionProxy.configure', {
        subscriptionProxy: { enabled: true, kind: 'douane', baseUrl: `http://127.0.0.1:${server.port}/v1`, dashboardUrl: `http://127.0.0.1:${server.port}/admin/#quotas` },
        key: 'douane-codex-test-key',
      });

      for (const directive of ['[douane-503]', '[douane-ws-exhausted]', '[douane-429]']) {
        const { finished } = await startTurn(client, threadId, `Go on ${directive}`, 20000);
        expect((await finished).status).toBe('error');
        await waitFor(() => harness!.core.threads.list({}).find(thread => thread.id === threadId)?.retry?.resetsAt === earliestReset, 3000);
        expect(await client.call('turns.cancelRetry', { threadId })).toEqual({ cancelled: true });
      }

      const { finished: outageDone } = await startTurn(client, threadId, 'Go on [douane-503-outage]', 20000);
      expect((await outageDone).status).toBe('error');
      const { recovery } = await client.call('threads.get', { threadId });
      expect(recovery?.kind).toBe('interrupted');
    } finally {
      server.stop(true);
    }
  });

  test('service tiers are model-specific, persisted and sent on the frozen turn', async () => {
    const client = await startCore();
    const { projectId, accountId } = await codexAccount(client);
    const models = (await client.call('providers.probe', { providerId: 'codex-fake', accountId })).models;
    expect(models.find(m => m.id === 'fake-smart')?.speeds?.map(s => s.id)).toEqual(['fast', 'ultrafast']);
    expect(models.find(m => m.id === 'fake-fast')?.speeds?.map(s => s.id)).toEqual(['fast', 'ultrafast']);
    expect(models.find(m => m.id === 'fake-plain')?.speeds).toBeUndefined();
    const thread = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, model: 'fake-smart', speed: 'ultrafast' });
    expect((await client.call('threads.get', { threadId: thread.id })).speed).toBe('ultrafast');
    const finished = client.next('turn.finished', t => t.threadId === thread.id);
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: 'hello' });
    expect(turn.execution?.speed).toBe('ultrafast');
    await client.call('threads.update', { threadId: thread.id, speed: null });
    expect((await finished).status).toBe('done');
    expect(fakeLog()).toContain('"serviceTier":"ultrafast"');
    const switched = await client.call('threads.update', { threadId: thread.id, model: 'fake-plain' });
    expect(switched.speed).toBeNull();
    expect(() => harness!.core.threads.update({ threadId: thread.id, speed: 'fast' })).toThrow(/does not offer this speed/);
  });

  test('manual compaction resumes the native session and waits for its completed turn', async () => {
    const { client, threadId } = await startThread();
    let finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('turns.start', { threadId, prompt: 'remember this' });
    await finished;
    const before = await client.call('threads.get', { threadId });
    const gauge = recordReadings(client, threadId);
    const readings: unknown[] = [];
    const order: string[] = [];
    client.on('thread.updated', (thread) => {
      if (thread.id !== threadId) return;
      readings.push(thread.context);
      if (thread.context?.tokens === 32000) order.push('dropped');
    });
    client.on('turn.finished', (turn) => { if (turn.threadId === threadId) order.push('finished'); });
    finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    const turn = await client.call('threads.compact', { threadId });
    expect(turn.execution?.operation).toBe('compact');
    expect((await finished).status).toBe('done');
    // The gauge drops before the compaction turn ends, to the count Codex gave of what is left.
    expect(order[0]).toBe('dropped');
    const after = await client.call('threads.get', { threadId });
    expect(after.sessionId).toBe(before.sessionId);
    expect(after.context).toMatchObject({ tokens: 32000, window: 200000 });
    expect(after.context?.pending).toBeUndefined();
    expect(readings).not.toContainEqual(expect.objectContaining({ pending: true }));
    expect(gauge).toEqual([95000, 32000]);
    const divider = after.messages.flatMap((m) => m.parts).find((p) => p.type === 'compaction');
    expect(divider).toMatchObject({ type: 'compaction', trigger: 'manual', preTokens: 95000, postTokens: 32000 });
    expect(fakeLog()).toContain('thread/compact/start');
    client.close();
  });

  test.each(['silent', 'summary', 'billed-zero', 'billed-zero-twice', 'billed-zero-new-turn'])('a compaction Codex does not count (%s) leaves the gauge pending until the next reading', async (mode) => {
    process.env['CODEX_FAKE_COMPACT'] = mode;
    const { client, threadId } = await startThread();
    expect((await (await startTurn(client, threadId, '[usage]')).finished).status).toBe('done');
    await waitFor(() => (harness!.core.journal.getThread(threadId)?.context?.tokens ?? 0) > 0);
    const gauge = recordReadings(client, threadId);
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    expect((await finished).status).toBe('done');
    const compacted = await client.call('threads.get', { threadId });
    // Neither the summary request's cost nor the old conversation: nothing measured yet.
    expect(compacted.context).toMatchObject({ tokens: 0, window: 200000, pending: true });
    expect(compacted.messages.flatMap((m) => m.parts).find((p) => p.type === 'compaction')).toMatchObject({ postTokens: null });
    // The gauge empties when the compaction ends; a summary request's reading measured the old context and never shows.
    const compaction = gauge.slice(gauge.indexOf(95000), gauge.indexOf('pending') + 1);
    expect(compaction).toEqual([95000, 'pending']);
    // That request is still billed to the compaction's turn.
    if (mode === 'summary') expect(harness!.core.journal.lastTurn(threadId)?.usage?.inputTokens).toBeGreaterThan(0);
    const next = await startTurn(client, threadId, '[usage]');
    expect((await next.finished).status).toBe('done');
    const measured = await client.call('threads.get', { threadId });
    expect(measured.context?.pending).toBeUndefined();
    expect(measured.context?.tokens).toBeGreaterThan(0);
    client.close();
  });

  test.each([
    ['warm', 5, 'silent', '[usage]'],
    ['resumed in a new process', 0, 'silent', '[usage]'],
    ['after a late reading of an earlier turn', 5, 'silent-late', '[usage]'],
    ['resumed after a billed summary', 0, 'summary', '[usage]'],
    ['resumed after a billed summary with no count before the cut', 0, 'cold', 'hello'],
    ['resumed after a billed reading shaped like a recount', 0, 'billed-zero', '[usage]'],
    ['sent between the resume and the next turn', 0, 'summary', '[usage]'],
  ] as const)('token info Codex sends again after an uncounted compaction does not bring the old count back (%s)', async (name, warmProcessMinutes, mode, opening) => {
    process.env['CODEX_FAKE_COMPACT'] = mode;
    const { client, threadId } = await startThread({ warmProcessMinutes });
    expect((await (await startTurn(client, threadId, opening)).finished).status).toBe('done');
    const compacted = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    expect((await compacted).status).toBe('done');
    const between = name.startsWith('sent between');
    if (between) {
      // The reading comes while the turn still waits for the skills a leading `/name` may need, so before it starts.
      process.env['CODEX_FAKE_RESUME_USAGE'] = '1';
      process.env['CODEX_FAKE_SLOW_SKILLS'] = '400';
    }
    const gauge = recordReadings(client, threadId);
    expect((await (await startTurn(client, threadId, `${between ? '/fake ' : ''}[replay-last]`)).finished).status).toBe('done');
    if (between) expect(fakeLog().indexOf('resume usage sent')).toBeLessThan(fakeLog().lastIndexOf('turn/start'));
    expect(gauge.filter(reading => reading !== 'pending')).toEqual([]);
    expect((await client.call('threads.get', { threadId })).context).toMatchObject({ tokens: 0, pending: true });
    client.close();
  });

  test.each([
    ['above that count, warm', 5, 'usage-big', 110000],
    ['above that count, resumed in a new process', 0, 'usage-big', 110000],
    ['equal to that count and naming no window, warm', 5, 'usage-same', 95000],
    ['equal to that count and naming no window, resumed in a new process', 0, 'usage-same', 95000],
    ['then another naming no window, warm', 5, 'usage-same][usage-after', 97000],
    ['then another naming no window, resumed in a new process', 0, 'usage-same][usage-after', 97000],
    ['above that count, then the reading before the cut sent again, warm', 5, 'usage-big][replay-last', 110000],
    ['above that count, then the reading before the cut sent again, resumed in a new process', 0, 'usage-big][replay-last', 110000],
  ] as const)('a request billed after an uncounted compaction is measured whatever the count before it (%s)', async (_, warmProcessMinutes, directive, tokens) => {
    process.env['CODEX_FAKE_COMPACT'] = 'silent';
    const { client, threadId } = await startThread({ warmProcessMinutes });
    expect((await (await startTurn(client, threadId, '[usage]')).finished).status).toBe('done');
    const compacted = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    expect((await compacted).status).toBe('done');
    expect((await (await startTurn(client, threadId, `[${directive}]`)).finished).status).toBe('done');
    const context = (await client.call('threads.get', { threadId })).context;
    expect(context).toMatchObject({ tokens, window: 200000 });
    expect(context?.pending).toBeUndefined();
    client.close();
  });

  test('a new process compacting again takes no old billed reading shaped like a recount, sent again inside the item, for the count', async () => {
    process.env['CODEX_FAKE_COMPACT'] = 'billed-zero';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    expect((await (await startTurn(client, threadId, '[usage]')).finished).status).toBe('done');
    for (const mode of ['billed-zero', 'silent-resend']) {
      process.env['CODEX_FAKE_COMPACT'] = mode;
      const compacted = client.next('turn.finished', (turn) => turn.threadId === threadId);
      await client.call('threads.compact', { threadId });
      expect((await compacted).status).toBe('done');
    }
    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages.flatMap((m) => m.parts).filter((p) => p.type === 'compaction').at(-1)).toMatchObject({ postTokens: null });
    expect(thread.context).toMatchObject({ tokens: 0, pending: true });
    client.close();
  });

  test('a model change forgets the window, so a new process on the new model names none it did not report', async () => {
    process.env['CODEX_FAKE_COMPACT'] = 'silent';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    expect((await (await startTurn(client, threadId, '[usage]')).finished).status).toBe('done');
    const compacted = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    expect((await compacted).status).toBe('done');
    expect((await client.call('threads.get', { threadId })).context).toMatchObject({ window: 200000, pending: true });
    await client.call('threads.update', { threadId, model: 'fake-plain' });
    expect((await client.call('threads.get', { threadId })).context).toMatchObject({ window: null, pending: true });
    expect((await (await startTurn(client, threadId, '[usage-same][usage-after]')).finished).status).toBe('done');
    expect((await client.call('threads.get', { threadId })).context).toMatchObject({ tokens: 97000, window: null });
    client.close();
  });

  test('two uncounted compactions in a row keep the count Codex may send again after a restart', async () => {
    process.env['CODEX_FAKE_COMPACT'] = 'silent';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    expect((await (await startTurn(client, threadId, '[usage]')).finished).status).toBe('done');
    for (let i = 0; i < 2; i++) {
      const compacted = client.next('turn.finished', (turn) => turn.threadId === threadId);
      await client.call('threads.compact', { threadId });
      expect((await compacted).status).toBe('done');
    }
    const gauge = recordReadings(client, threadId);
    expect((await (await startTurn(client, threadId, '[replay-last]')).finished).status).toBe('done');
    expect(gauge).not.toContain(95000);
    expect((await client.call('threads.get', { threadId })).context).toMatchObject({ tokens: 0, pending: true });
    client.close();
  });

  test('a second recount in the same compaction is the size it names', async () => {
    process.env['CODEX_FAKE_COMPACT'] = 'recount-twice';
    const { client, threadId } = await startThread();
    expect((await (await startTurn(client, threadId, '[usage]')).finished).status).toBe('done');
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    expect((await finished).status).toBe('done');
    const compacted = await client.call('threads.get', { threadId });
    expect(compacted.context).toMatchObject({ tokens: 10000, window: 200000 });
    expect(compacted.messages.flatMap((m) => m.parts).find((p) => p.type === 'compaction')).toMatchObject({ postTokens: 10000 });
    client.close();
  });

  test('after an uncounted compaction, the next one names no stale size and a summary request with no reading before it is not taken for the count', async () => {
    process.env['CODEX_FAKE_COMPACT'] = 'silent';
    const { client, threadId } = await startThread();
    expect((await (await startTurn(client, threadId, '[usage]')).finished).status).toBe('done');
    let finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    await finished;
    process.env['CODEX_FAKE_COMPACT'] = 'cold';
    finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    await finished;
    const thread = await client.call('threads.get', { threadId });
    const dividers = thread.messages.flatMap((m) => m.parts).filter((p) => p.type === 'compaction');
    expect(dividers).toMatchObject([{ preTokens: 95000, postTokens: null }, { preTokens: null, postTokens: null }]);
    expect(thread.context).toMatchObject({ tokens: 0, window: 200000, pending: true });
    client.close();
  });

  test('two uncounted compactions in one turn: the second names no size from before the first', () => {
    const context = { tokens: 95000, window: 200000, at: 1 };
    const turn = new CodexTurn({ thread: { context }, turn: { id: 't', startedAt: 1 } } as unknown as TurnContext);
    const reports = new CodexUsageReports();
    reports.compactionStarted(turn);
    expect(reports.compactionEnded(turn)).toEqual({ preTokens: 95000, postTokens: null });
    reports.compactionStarted(turn);
    expect(reports.compactionEnded(turn)).toEqual({ preTokens: null, postTokens: null });
  });

  test('a late reading from a turn begun before an uncounted compaction bills that turn but leaves the gauge pending', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 1 });
    const gate = join(harness!.dataDir, 'usage-ready');
    process.env['CODEX_FAKE_USAGE_GATE'] = gate;
    holdUsageDrain();
    process.env['CODEX_FAKE_COMPACT'] = 'silent';
    const earlier = await startTurn(client, threadId, '[late-context]', 20000);
    const ended = await earlier.finished;
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId);
    await client.call('threads.compact', { threadId });
    await finished;
    expect((await client.call('threads.get', { threadId })).context?.pending).toBe(true);
    writeFileSync(gate, 'release');
    await waitFor(() => harness!.core.journal.getTurn(ended.id)?.usage?.outputTokens === 10);
    expect(harness!.core.journal.getThread(threadId)?.context).toMatchObject({ tokens: 0, pending: true });
    client.close();
  });
  test('getDriver returns the codex driver', () => {
    expect(getDriver('codex-appserver').protocol).toBe('codex-appserver');
  });

  test('the independent compaction limit reaches Codex and a warm session reloads changed or disabled limits between turns', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5, autoCompact: { tokens: 200_000, moments: [] } });
    let sessionId: string | null = null;
    for (const tokens of [200_000, 250_000, null]) {
      await client.call('settings.set', { autoCompact: tokens === null ? null : { tokens, moments: [] } });
      const { finished } = await startTurn(client, threadId, 'keep working');
      expect((await finished).status).toBe('done');
      const thread = await client.call('threads.get', { threadId });
      if (sessionId === null) sessionId = thread.sessionId;
      expect(thread.sessionId).toBe(sessionId);
      const configs = fakeLog().split('\n').filter(line => /^config:thread\/(start|resume) /.test(line));
      const config = JSON.parse(configs.at(-1)!.slice(configs.at(-1)!.indexOf(' ') + 1));
      if (tokens === null) expect(config).not.toHaveProperty('model_auto_compact_token_limit');
      else expect(config.model_auto_compact_token_limit).toBe(tokens);
    }
    expect(fakeLog().split('\n').filter(line => line === 'initialize')).toHaveLength(3);
    expect(fakeLog()).not.toContain('turn/interrupt');
  });

  test('with background compaction on, Codex compacts in the background by itself and the switch reopens the session', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5, autoCompact: { tokens: 200_000, moments: [] }, backgroundCompaction: true });
    const launched = () => fakeLog().split('\n').filter(line => line.startsWith('background-compaction'));
    const run = async () => expect((await (await startTurn(client, threadId, 'keep working')).finished).status).toBe('done');
    await run();
    // Until the window is known the core keeps its copy, even on a warm session.
    expect(launched()).toEqual([]);
    const owns = () => getDriver('codex-appserver').capabilities?.ownBackgroundCompaction?.(threadId);
    expect(owns()).toBe(false);
    harness!.core.threads.agentState.noteContext(threadId, { tokens: 10_000, window: 400_000 });
    await run();
    // 80% of the 200 000 limit is 40% of a 400 000 window.
    const opened = 'background-compaction features.async_compaction.enabled=true features.async_compaction.model_async_compact_threshold_percent=40';
    expect(launched()).toEqual([opened]);
    expect(owns()).toBe(true);
    await run();
    expect(launched()).toEqual([opened]);
    await client.call('settings.set', { backgroundCompaction: false });
    await run();
    expect(owns()).toBe(false);
    await client.call('settings.set', { backgroundCompaction: true });
    await run();
    expect(launched()).toEqual([opened, opened]);
    expect(fakeLog().split('\n').filter(line => line === 'initialize')).toHaveLength(4);
  });

  for (const version of ['0.144.6', '0.162.1']) test(`Codex ${version} opens, titles and forks without the settings it refuses, and the core keeps its own compaction copy`, async () => {
    process.env['CODEX_FAKE_VERSION'] = version;
    const { client, threadId } = await startThread({ warmProcessMinutes: 5, autoCompact: { tokens: 200_000, moments: [] }, backgroundCompaction: true });
    harness!.core.threads.agentState.noteContext(threadId, { tokens: 10_000, window: 400_000 });
    expect((await (await startTurn(client, threadId, 'keep working')).finished).status).toBe('done');
    expect(getDriver('codex-appserver').capabilities?.ownBackgroundCompaction?.(threadId)).toBe(false);
    await client.call('threads.retitle', { threadId });
    const answer = (await client.call('threads.get', { threadId })).messages.at(-1)!;
    expect((await client.call('threads.fork', { threadId, messageId: answer.id })).sessionId).toBeTruthy();
    const opened = fakeLog().split('\n').filter(line => /^config:thread\/(start|fork) /.test(line));
    expect(opened.length).toBeGreaterThanOrEqual(3);
    expect(opened.every(line => line.includes('"features.multi_agent":false') && line.includes('"agents.enabled":false') === (version === '0.162.1'))).toBe(true);
  });

  test('a provider selected in the Codex config keeps the core copy', async () => {
    process.env['CODEX_FAKE_CONFIG'] = JSON.stringify({ model_provider: 'custom' });
    const { client, threadId } = await startThread({ warmProcessMinutes: 5, autoCompact: { tokens: 200_000, moments: [] }, backgroundCompaction: true });
    harness!.core.threads.agentState.noteContext(threadId, { tokens: 10_000, window: 400_000 });
    expect((await (await startTurn(client, threadId, 'keep working')).finished).status).toBe('done');
    expect(getDriver('codex-appserver').capabilities?.ownBackgroundCompaction?.(threadId)).toBe(false);
  });

  test('through the subscription proxy, Codex keeps its blocking compaction and the core its own copy', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5, autoCompact: { tokens: 200_000, moments: [] }, backgroundCompaction: true });
    harness!.core.threads.agentState.noteContext(threadId, { tokens: 10_000, window: 400_000 });
    const provider = harness!.core.providers.require('codex-fake');
    for (const profile of Object.values(provider.profiles)) if (profile) profile.env = { ...profile.env, BOITE_SUBSCRIPTION_PROXY_URL: 'http://127.0.0.1:9/v1' };
    expect((await (await startTurn(client, threadId, 'keep working')).finished).status).toBe('done');
    expect(fakeLog()).toContain('boite_subscription_proxy');
    expect(fakeLog()).not.toContain('remote_compaction');
    expect(fakeLog().split('\n').filter(line => line.startsWith('background-compaction'))).toEqual([]);
  });

  test('native plan tools are enabled on new and resumed sessions and populate activity', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    for (let i = 0; i < 2; i++) {
      harness!.core.activity.tasks(threadId, []);
      const { finished } = await startTurn(client, threadId, '[tasks]', 20000);
      expect((await finished).status).toBe('done');
      expect((await client.call('threads.get', { threadId })).activity?.tasks).toEqual([
        { id: '0', text: 'Inspect source', status: 'completed' },
        { id: '1', text: 'Run checks', status: 'in_progress' },
      ]);
    }
    expect(fakeLog()).toContain('thread/resume');
    // Slow MCP servers get the same grace on every open, so their tools reach the first turn.
    for (const open of ['thread/start', 'thread/resume']) {
      const config = fakeLog().split('\n').find(line => line.startsWith(`config:${open} `));
      expect(JSON.parse(config!.slice(`config:${open} `.length))).toEqual({ 'tools.update_plan.enabled': true, mcp_optional_startup_grace_ms: 10_000,
        'agents.enabled': false, 'features.multi_agent': false, 'features.multi_agent_v2': false, 'features.step_model_switching': true });
    }
  });

  test('a Codex silent on config/read still opens the thread, with the grace, once the read times out', async () => {
    process.env['CODEX_FAKE_CONFIG_READ_HANG'] = '1';
    CONFIG_READ.timeoutMs = 50;
    try {
      const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
      await runTurn(client, threadId, 'first');
      expect(fakeLog()).toContain('config:thread/start {"tools.update_plan.enabled":true,"mcp_optional_startup_grace_ms":10000,');
    } finally {
      CONFIG_READ.timeoutMs = 10_000;
    }
  });

  test('a startup grace the user set in config.toml, zero included, is left to stand', async () => {
    process.env['CODEX_FAKE_GRACE'] = '0';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    await runTurn(client, threadId, 'first');
    await runTurn(client, threadId, 'second');
    for (const open of ['thread/start', 'thread/resume']) {
      const config = fakeLog().split('\n').find(line => line.startsWith(`config:${open} `));
      expect(JSON.parse(config!.slice(`config:${open} `.length))).not.toHaveProperty('mcp_optional_startup_grace_ms');
    }
  });

  test('a plain prompt streams back as one text part, and the codex thread id is kept', async () => {
    const { client, threadId } = await startThread(undefined, undefined, 'high');

    const deltas: string[] = [];
    client.on('message.delta', (event) => {
      if (event.threadId === threadId) deltas.push(event.text);
    });

    const prompt = 'the fake codex server echoes this back';
    const { finished } = await startTurn(client, threadId, prompt, 20000);

    const done = await finished;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');
    expect(deltas.length).toBeGreaterThan(0);
    expect(deltas.join('')).toBe(prompt);

    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).toMatch(/^codex-fake-/);
    expect(thread.messages[1]?.parts).toEqual([{ type: 'text', text: prompt }]);
    // The thread's model and effort ride on `turn/start`.
    expect(fakeLog()).toContain('turn/start model=fake-codex effort=high');
    // The client says hello the way the protocol asks, request then notification.
    expect(fakeLog()).toContain('initialize\n');
    expect(fakeLog()).toContain('initialized\n');
  });

  test('an image attachment rides turn/start as a data url', async () => {
    const { client, threadId } = await startThread();

    const PNG =
      'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 20000);
    await client.call('turns.start', {
      threadId,
      prompt: 'what is this',
      attachments: [{ kind: 'image', mimeType: 'image/png', data: PNG, name: 'pixel.png' }],
    });
    const done = await finished;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');

    expect(fakeLog()).toContain(`image data:image/png;base64,${PNG}`);
  });

  test('a reasoning delta becomes a thinking part ahead of the answer', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, '[thought]the answer', 20000);
    expect((await finished).status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages[1]?.parts).toEqual([
      { type: 'thinking', text: 'thinking about it', startedAt: expect.any(Number), finishedAt: expect.any(Number) },
      { type: 'text', text: 'the answer' },
    ]);
  });

  test.each([['command', 'done', 0], ['command-failed', 'error', 128]] as const)('a %s item preserves its status and exit code in live and saved parts', async (directive, status, exitCode) => {
    const { client, threadId } = await startThread();

    const parts: MessagePart[] = [];
    client.on('message.part', (event) => {
      if (event.threadId === threadId) parts.push(event.part);
    });

    const { finished } = await startTurn(client, threadId, `[${directive}]`, 20000);
    expect((await finished).status).toBe('done');

    const tools = parts.filter((part) => part.type === 'tool');
    expect(tools).toHaveLength(2);
    expect(tools[0]).toMatchObject({ name: 'Bash', status: 'running', output: null });
    expect(tools[0]).toMatchObject({ input: { command: 'echo hello' } });
    expect(tools[1]).toMatchObject({ name: 'Bash', status, output: 'ok', exitCode });
    const saved = (await client.call('threads.get', { threadId })).messages.flatMap(message => message.parts);
    expect(saved.find(part => part.type === 'tool')).toMatchObject({ status, exitCode });
  });

  test.each([
    ['[approve]', 'allowed'], ['[elicit]', 'elicit accept'], ['[permissions]', 'permissions granted'],
  ])('YOLO accepts %s without a permission card and keeps native hooks', async (prompt, expected) => {
    const { client, threadId } = await startThread(undefined, 'yolo');
    const requested: string[] = [];
    client.on('permission.requested', request => {
      requested.push(request.id);
      void client.call('permissions.answer', { requestId: request.id, decision: 'deny' });
    });
    const { finished } = await startTurn(client, threadId, prompt, 20000);
    expect((await finished).status).toBe('done');
    const parts = (await client.call('threads.get', { threadId })).messages.flatMap(message => message.parts);
    expect(parts.filter(part => part.type === 'text').map(part => part.text).join('')).toContain(expected);
    expect(parts.filter(part => part.type === 'permission')).toEqual([]);
    expect(requested).toEqual([]);
    expect(fakeLog()).toContain('approvalPolicy=never sandbox=danger-full-access');
    expect(threadConfigs().some(config => 'features.hooks' in config)).toBe(false);
  });

  test('leaving YOLO restarts Codex and restores approval cards, hooks on in both', async () => {
    const { client, threadId } = await startThread(undefined, 'yolo');
    await client.call('settings.set', { warmProcessMinutes: 5 });
    const { finished } = await startTurn(client, threadId, '[approve]', 20000);
    expect((await finished).status).toBe('done');
    await client.call('threads.update', { threadId, permissionMode: 'bypassPermissions' });
    expect((await answerApproval(client, threadId, 'deny')).text).toBe('denied');
    expect(countLines('initialize')).toBe(2);
    const processes = (await client.call('trace.get', { threadId }))
      .filter(process => process.commandLine?.includes(FAKE_SERVER)).sort((a, b) => a.startedAt - b.startedAt);
    expect(processes).toHaveLength(2);
    // An ordinary conversation leaves Codex's deprecated `--config` alone: its settings go with the thread.
    for (const process of processes) expect(process.commandLine).not.toContain('--config');
    expect(threadConfigs()).toHaveLength(2);
    for (const config of threadConfigs()) {
      expect(config).not.toHaveProperty(['features.hooks']);
      // Codex's own subagents stay off in every mode: subagents are Boite conversations.
      expect(config).toMatchObject({ 'agents.enabled': false, 'features.multi_agent': false, 'features.multi_agent_v2': false });
    }
  });

  test('an approval is asked, answered, and the decision reaches the agent', async () => {
    const { client, threadId } = await startThread();

    const allowed = await answerApproval(client, threadId, 'allow');
    expect(allowed.status).toBe('done');
    expect(allowed.text).toBe('allowed');
    expect(allowed.permission).toMatchObject({ type: 'permission', toolName: 'Bash', decision: 'allow' });
    expect(allowed.tool).toMatchObject({ name: 'Bash', status: 'done' });

    const denied = await answerApproval(client, threadId, 'deny');
    expect(denied.status).toBe('done');
    expect(denied.text).toBe('denied');
    expect(denied.permission).toMatchObject({ type: 'permission', toolName: 'Bash', decision: 'deny' });
    expect(denied.tool).toMatchObject({ name: 'Bash', status: 'denied' });
  });

  async function answerApproval(
    client: CoreClient,
    threadId: string,
    decision: 'allow' | 'deny',
  ): Promise<{ status: string; text: string; permission: MessagePart | undefined; tool: MessagePart | undefined }> {
    const requested = client.next('permission.requested', (request) => request.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[approve]', 20000);

    const request = await requested;
    expect(request.toolName).toBe('Bash');
    expect(request.input).toMatchObject({ command: 'echo hello' });
    await client.call('permissions.answer', { requestId: request.id, decision });

    const done = await finished;
    const thread = await client.call('threads.get', { threadId });
    const assistant = thread.messages[thread.messages.length - 1];
    const parts = assistant?.parts ?? [];
    const text = parts.find((part) => part.type === 'text');
    return {
      status: done.status,
      text: text?.type === 'text' ? text.text : '',
      permission: parts.find((part) => part.type === 'permission'),
      tool: parts.find((part) => part.type === 'tool'),
    };
  }

  /** Starts a turn on `prompt`, answers its one permission card, and returns what the agent said. */
  async function answerCard(
    client: CoreClient,
    threadId: string,
    prompt: string,
    decision: 'allow' | 'deny',
  ): Promise<{ request: RpcEvents['permission.requested']; text: string; permission: MessagePart | undefined }> {
    const requested = client.next('permission.requested', (request) => request.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, prompt, 20000);
    const request = await requested;
    await client.call('permissions.answer', { requestId: request.id, decision });
    expect((await finished).status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    const parts = thread.messages[thread.messages.length - 1]?.parts ?? [];
    const text = parts.find((part) => part.type === 'text');
    return { request, text: text?.type === 'text' ? text.text : '', permission: parts.find((part) => part.type === 'permission') };
  }

  test('an MCP tool approval elicited by a server is a permission card, answered accept or decline', async () => {
    const { client, threadId } = await startThread();

    const allowed = await answerCard(client, threadId, '[elicit]', 'allow');
    expect(allowed.request.toolName).toBe('mcp:fake-mcp');
    expect(allowed.request.input).toMatchObject({ message: 'Allow the fake tool to run?', tool_title: 'Fake tool', tool_params: { path: 'a.txt' } });
    expect(allowed.text).toBe('elicit accept');
    expect(allowed.permission).toMatchObject({ type: 'permission', toolName: 'mcp:fake-mcp', decision: 'allow' });

    const denied = await answerCard(client, threadId, '[elicit]', 'deny');
    expect(denied.text).toBe('elicit decline');
    expect(denied.permission).toMatchObject({ type: 'permission', toolName: 'mcp:fake-mcp', decision: 'deny' });
    expect(fakeLog()).toContain('elicit {"action":"accept","content":{}}');
    expect(fakeLog()).toContain('elicit {"action":"decline"}');
  });

  test('a stop during a pending elicitation cancels it', async () => {
    const { client, threadId } = await startThread();
    const requested = client.next('permission.requested', (request) => request.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[elicit][slow]', 20000);
    await requested;
    await client.call('turns.stop', { threadId });
    expect((await finished).status).toBe('stopped');
    await waitFor(() => fakeLog().includes('elicit {"action":"cancel"}'), 3000);
  });

  test('an elicitation boite cannot show is declined without a card', async () => {
    const { client, threadId } = await startThread();
    let cards = 0;
    client.on('permission.requested', (request) => {
      if (request.threadId === threadId) cards += 1;
    });
    const { finished } = await startTurn(client, threadId, '[elicit-url]', 20000);
    const done = await finished;
    expect(done.status).toBe('done');
    expect(cards).toBe(0);
    expect(fakeLog()).toContain('elicit-url {"action":"decline"}');
  });

  test('a permissions request is a card, granted for the turn or refused', async () => {
    const { client, threadId } = await startThread();

    const allowed = await answerCard(client, threadId, '[permissions]', 'allow');
    expect(allowed.request.input).toMatchObject({ permissions: { network: { enabled: true } } });
    expect(allowed.request.description).toBe('the fake wants the network');
    expect(allowed.text).toBe('permissions granted');

    const denied = await answerCard(client, threadId, '[permissions]', 'deny');
    expect(denied.text).toBe('permissions refused');
    expect(fakeLog()).toContain('permissions {"permissions":{"network":{"enabled":true},"fileSystem":null},"scope":"turn"}');
    expect(fakeLog()).toContain('permissions {"permissions":{}}');
  });

  test('currentTime/read is answered in whole Unix seconds', async () => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[time]', 20000);
    expect((await finished).status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages[1]?.parts).toEqual([{ type: 'text', text: 'time ok' }]);
  });

  test('reasoning summary sections are kept apart, the deltas of one section are not', async () => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[summary][thought]the answer', 20000);
    expect((await finished).status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages[1]?.parts).toEqual([
      { type: 'thinking', text: 'thinking about it\n\n**Reading** the file\n\n**Editing** it', startedAt: expect.any(Number), finishedAt: expect.any(Number) },
      { type: 'text', text: 'the answer' },
    ]);
  });

  test('context reported after completion is retained, including a missing total', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    holdUsageDrain();
    const { finished } = await startTurn(client, threadId, '[late-context]', 20000);
    await finished;
    await waitFor(() => harness?.core.journal.getThread(threadId)?.context?.tokens === 90);
    const thread = await client.call('threads.get', {threadId});
    expect(thread.context?.window).toBe(200000);
    expect(thread.context?.breakdown).toEqual({input:60,cache:20,output:10});
    expect(thread.turns.at(-1)?.usage).toMatchObject({inputTokens:60,cacheReadTokens:20,outputTokens:10});
  });

  test('a cold Codex turn keeps a second usage snapshot after completion', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    holdUsageDrain();
    const { finished } = await startTurn(client, threadId, '[partial-usage]', 20000);
    const ended = await finished;
    expect(ended.usage).toMatchObject({ inputTokens: 10, outputTokens: 2 });
    await waitFor(() => harness!.core.journal.getTurn(ended.id)?.usage?.outputTokens === 12);
    expect(harness!.core.journal.getTurn(ended.id)?.usage).toMatchObject({ inputTokens: 70, cacheReadTokens: 20, outputTokens: 12 });
  });

  test('a stopped Codex turn keeps usage sent after the interrupt completes', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 1 });
    const { finished } = await startTurn(client, threadId, '[slow-usage]', 20000);
    await waitFor(() => fakeLog().includes('waiting for interrupt'));
    await client.call('turns.stop', { threadId });
    const ended = await finished;
    expect(ended.status).toBe('stopped');
    await waitFor(() => harness!.core.journal.getTurn(ended.id)?.usage?.outputTokens === 10);
    expect(harness!.core.journal.getTurn(ended.id)?.usage).toMatchObject({ inputTokens: 60, cacheReadTokens: 20, outputTokens: 10 });
  });

  test('late usage from an older turn uses the journal without changing the current turn', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 1 });
    const gate = join(harness!.dataDir, 'usage-ready');
    process.env['CODEX_FAKE_USAGE_GATE'] = gate;
    const { finished: firstFinished } = await startTurn(client, threadId, '[late-context]', 20000);
    const first = await firstFinished;
    for (let i = 0; i < 16; i += 1) {
      const { finished } = await startTurn(client, threadId, `Intervening prompt ${i}`);
      expect((await finished).status).toBe('done');
    }
    const rows = () => harness!.core.journal.db.query(`SELECT count(*) AS total FROM settings WHERE key >= 'native-late-usage:' AND key < 'native-late-usage;'`).get() as { total: number };
    expect(rows().total).toBe(17);
    const { finished } = await startTurn(client, threadId, '[slow]', 20000);
    await waitFor(() => fakeLog().includes('waiting for interrupt'));
    writeFileSync(gate, 'ready');
    await waitFor(() => harness!.core.threads.get(threadId).context?.tokens === 90);
    await client.call('turns.stop', { threadId });
    expect((await finished).usage).toBeNull();
    expect(harness!.core.journal.getTurn(first.id)?.usage).toMatchObject({ inputTokens: 60, cacheReadTokens: 20, outputTokens: 10 });
    await waitFor(() => rows().total === 0);
  }, 20_000);

  test('late usage invalidates an already finished workflow', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 1 });
    const gate = join(harness!.dataDir, 'usage-ready');
    process.env['CODEX_FAKE_USAGE_GATE'] = gate;
    holdUsageDrain();
    const run = await client.call('workflows.start', { threadId, requestId: 'late-usage', plan: {
      name: 'Late usage', steps: [{ id: 'measure', model: 'codex-fake/fake-codex', task: '[late-context]' }],
    } });
    const { core } = harness!;
    const snapshot = () => core.workflows.get(threadId, run.id);
    const measurements: number[] = [];
    // The retired process drains usage for a while only. Release the fake server
    // on the committed completion, before a slow client can miss that window.
    core.bus.onCommitted((name, payload) => {
      if (name !== 'workflows.changed') return;
      const change = payload as RpcEvents['workflows.changed'];
      if (change.runId !== run.id || change.threadId !== threadId) return;
      const view = snapshot();
      if (view.status !== 'done') return;
      const childId = view.nodes[0]!.instances[0]!.threadId!;
      if (!core.journal.getThread(childId)?.archived) return;
      measurements.push(view.usage?.outputTokens ?? 0);
      if (measurements.length === 1) {
        writeFileSync(gate, 'ready');
      }
    });
    let clientUsage: number | undefined;
    const off = client.on('workflows.changed', change => {
      if (change.runId === run.id && change.threadId === threadId) clientUsage = snapshot().usage?.outputTokens;
    });
    await waitFor(() => ['done', 'failed', 'stopped'].includes(snapshot().status));
    expect(snapshot()).toMatchObject({ status: 'done' });
    expect(measurements[0]).toBe(0);
    const childId = snapshot().nodes[0]!.instances[0]!.threadId!;
    expect(core.journal.getThread(childId)?.archived).toBe(true);
    await waitFor(() => core.journal.getThread(childId)?.context?.tokens === 90);
    expect(core.journal.listTurns(childId).at(-1)?.usage).toMatchObject({ inputTokens: 60, cacheReadTokens: 20, outputTokens: 10, buckets: 1 });
    await waitFor(() => measurements.includes(10) && clientUsage === 10);
    off();
    expect(snapshot().nodes[0]?.instances[0]?.usage).toMatchObject({ inputTokens: 60, cacheReadTokens: 20, outputTokens: 10 });
  }, 10000);

  test('the turn usage sums every model request of the turn once, with no price, and keeps its input apart from the cache', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, '[usage]', 20000);

    const done = await finished;
    expect(done.status).toBe('done');
    // Two requests (8 + 20 input, 2 + 15 cached, 1 written, 4 + 6 output),
    // neither the thread's earlier history nor the repeated update. Codex's
    // input holds both cache counts; the turn keeps only the uncached part,
    // so the four buckets add up to what the model processed once.
    expect(done.usage).toEqual({
      inputTokens: 10,
      outputTokens: 10,
      cacheReadTokens: 17,
      cacheWriteTokens: 1,
      buckets: 1,
      costUsdEquivalent: null,
    });
    // The usage page reads the turn as it was stored.
    const history = await client.call('usage.history', { edges: [0, Date.now() + 60_000] });
    expect(history.rows.map((row) => row.usage.inputTokens)).toEqual([10]);
  });

  test('stopping a turn interrupts it and the agent process is gone', async () => {
    const { client, threadId } = await startThread();

    const started = client.next('process.started', (record) => record.threadId === threadId, 20000);
    const exited = client.next('process.exited', (record) => record.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[slow]', 20000);
    await started;
    // A turn under way: a stop during the start sends no prompt at all (below).
    await waitFor(() => fakeLog().includes('waiting for interrupt'));

    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    expect((await finished).status).toBe('stopped');
    await exited;

    expect(fakeLog()).toContain('turn/interrupt codex-fake-turn-1');
    await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
    const trace = await client.call('trace.get', { threadId });
    expect(trace).toHaveLength(1);
    expect(trace[0]?.exitedAt).not.toBeNull();
  });

  test('a stop the agent never acts on ends the turn stopped after the grace, and the thread goes on', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_DEAF'] = '1';

    const { finished } = await startTurn(client, threadId, '[slow]', 15000);
    await waitFor(() => fakeLog().includes('waiting for interrupt'));
    const stoppedAt = Date.now();
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    const done = await finished;
    expect(done.status).toBe('stopped');
    expect(done.error).toBeNull();
    // The grace, then the process: never the whole scheduler drain.
    expect(Date.now() - stoppedAt).toBeLessThan(4500);
    expect(fakeLog()).toContain('turn/interrupt codex-fake-turn-1');
    await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
    expect((await client.call('threads.get', { threadId })).status).toBe('idle');

    delete process.env['CODEX_FAKE_DEAF'];
    await runTurn(client, threadId, 'still here');
  });

  test('core shutdown during an accepted turn Codex never completes ends it once, before the journal closes', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_DEAF'] = '1';
    const finished: { status: string; error: string | null }[] = [];
    const logs: string[] = [];
    harness!.core.bus.onAny((name, payload) => {
      if (name === 'core.log') logs.push((payload as RpcEvents['core.log']).message);
      if (name !== 'turn.finished') return;
      const turn = payload as RpcEvents['turn.finished'];
      if (turn.threadId === threadId) finished.push({ status: turn.status, error: turn.error });
    });
    await client.call('turns.start', { threadId, prompt: '[slow]' });
    await waitFor(() => fakeLog().includes('waiting for interrupt'));
    const stoppingAt = Date.now();
    // A drain shorter than the stop grace: the driver shutdown is what closes Codex.
    void harness!.core.drain(200);
    await stopCore();
    const stoppedIn = Date.now() - stoppingAt;
    await new Promise((resolve) => setTimeout(resolve, 3_500));
    // The drain stops the turn, Codex ignores the interrupt, and closing the
    // session ends it at once: never the stop grace after the journal closed.
    expect(finished).toEqual([{ status: 'stopped', error: null }]);
    expect(stoppedIn).toBeLessThan(2_500);
    expect(logs.filter((line) => /closed database|database is closed/i.test(line))).toEqual([]);
  }, 20000);

  test('a stop that lands while the thread opens sends no prompt', async () => {
    const { client, threadId } = await startThread();
    process.env['CODEX_FAKE_SLOW_START'] = '800';

    const { finished } = await startTurn(client, threadId, 'expensive prompt', 15000);
    await waitFor(() => fakeLog().includes('thread/start'));
    if (process.platform === 'win32') {
      expect(memoryLimitOfJob(nativeScopeOf(harness!.core.procs.platform, threadId))?.priority).toBe(0x20);
      expect(cpuRateOfGlobalJob()).toEqual({ flags: 5, rate: 7500 });
    }
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    const done = await finished;
    expect(done.status).toBe('stopped');
    expect(done.error).toBeNull();
    expect(fakeLog()).not.toContain('turn/start');
    if (process.platform === 'win32') expect(memoryLimitOfJob(nativeScopeOf(harness!.core.procs.platform, threadId))?.priority).toBe(0x4000);
    // The thread the agent opened is kept for the next turn.
    expect((await client.call('threads.get', { threadId })).sessionId).not.toBeNull();
  });

  test('a server that dies fails the turn with its exit code and stderr, and the next turn works', async () => {
    const { client, threadId } = await startThread();

    const { finished: crashed } = await startTurn(client, threadId, '[crash]', 20000);

    const failure = await crashed;
    expect(failure.status).toBe('error');
    expect(failure.error).toContain('exited with code 3');
    expect(failure.error).toContain('boom');

    const { finished: again } = await startTurn(client, threadId, 'still here', 20000);
    const done = await again;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');
  });

  test('a free-form question draws a card, and the answer reaches the agent', async () => {
    const { client, threadId } = await startThread();
    await client.call('threads.subscribe', { threadId });

    const asked = client.next('question.asked', (request) => request.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[input]', 20000);

    const question = await asked;
    expect(question.text).toBe('Pick: which one?');
    expect(question.options).toEqual([
      { id: 'red', label: 'Red' },
      { id: 'blue', label: 'Blue' },
    ]);
    // `isOther` is the server saying the user may write their own answer.
    expect(question.allowText).toBe(true);
    expect(question.multiple).toBe(false);
    expect(await client.call('questions.list', { threadId })).toHaveLength(1);

    await client.call('questions.answer', { threadId, questionId: question.id, optionIds: ['blue'] });

    const done = await finished;
    expect(done.status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    const parts = thread.messages[thread.messages.length - 1]?.parts ?? [];
    expect(parts.find((part) => part.type === 'question')).toMatchObject({
      type: 'question',
      questionId: question.id,
      answer: { optionIds: ['blue'] },
    });
    // What the fake server received: the label of what the user picked.
    const text = parts.find((part) => part.type === 'text');
    expect(text?.type === 'text' ? text.text : '').toBe('input answered Blue');
    expect(await client.call('questions.list', {})).toEqual([]);
  });

  test('a warm thread keeps one agent process for two turns, a cold one starts a second', async () => {
    const warmClient = await startCore({ warmProcessMinutes: 5 });
    const warmThread = await codexThread(warmClient);
    const warm = countProcesses(warmClient, warmThread);
    await runTurn(warmClient, warmThread, 'first');
    expect(warm.started).toHaveLength(1);
    expect(warm.exited).toHaveLength(0);
    if (process.platform === 'win32') expect(memoryLimitOfJob(nativeScopeOf(harness!.core.procs.platform, warmThread))?.priority).toBe(0x4000);
    await runTurn(warmClient, warmThread, 'second');
    expect(warm.started).toHaveLength(1);
    expect(warm.exited).toHaveLength(0);
    if (process.platform === 'win32') expect(memoryLimitOfJob(nativeScopeOf(harness!.core.procs.platform, warmThread))?.priority).toBe(0x4000);
    // One process, so one `initialize` and one `thread/start` for the two turns.
    expect(countLines('initialize')).toBe(1);
    await stopCore();

    const coldClient = await startCore({ warmProcessMinutes: 0 });
    const coldThread = await codexThread(coldClient);
    const cold = countProcesses(coldClient, coldThread);
    await runTurn(coldClient, coldThread, 'first');
    await runTurn(coldClient, coldThread, 'second');
    expect(cold.started).toHaveLength(2);
  });

  test('a model and an effort changed on a warm thread ride the next turn/start', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await codexAccount(client);
    // The picker's probe first: `fake-smart` is the server's model, not the
    // descriptor's, so nothing may put it on a thread before the agent listed it.
    await client.call('providers.probe', { providerId: 'codex-fake', accountId });
    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'codex-fake',
      accountId,
      title: 'codex switch',
      model: 'fake-codex',
      effort: 'low',
    });
    await keepTitle(client, thread.id);
    await client.call('threads.subscribe', { threadId: thread.id });
    const counted = countProcesses(client, thread.id);

    await runTurn(client, thread.id, 'first');
    expect(countLines('turn/start model=fake-codex effort=low')).toBe(1);

    await client.call('threads.update', { threadId: thread.id, model: 'fake-smart', effort: 'high' });
    await runTurn(client, thread.id, 'second');

    // Neither is in the session key: the same app-server took the new pair on
    // the turn itself, and its thread was neither restarted nor resumed.
    expect(countLines('turn/start model=fake-smart effort=high')).toBe(1);
    expect(counted.started).toHaveLength(1);
    expect(counted.exited).toHaveLength(0);
    expect(fakeLog()).not.toContain('thread/resume');
  });

  test.each([false, true])('an effort and a speed changed during a turn reach that turn (server without the request: %s)', async (old) => {
    if (old) process.env['CODEX_FAKE_NO_LIVE_SETTINGS'] = '1';
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await codexAccount(client);
    await client.call('providers.probe', { providerId: 'codex-fake', accountId });
    const thread = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'codex live', model: 'fake-smart', effort: 'low' });
    await keepTitle(client, thread.id);
    await client.call('threads.subscribe', { threadId: thread.id });
    const counted = countProcesses(client, thread.id);
    const turn = await client.call('turns.start', { threadId: thread.id, prompt: '[slow] Deploy' });
    await waitFor(() => fakeLog().includes('waiting for interrupt'));

    // The core sends the difference between the turn and the latest selection, so
    // changes made while one is still on its way to the app-server merge: a fast
    // tier and its removal cancel out. Each one has to reach the server before the
    // next is made, or a slow runner's round trip sends two requests instead of four.
    const settingsSent = (): number => fakeLog().split('\n').filter(line => line.startsWith('turn/settings/update')).length;
    const reached = async (count: number): Promise<void> => {
      if (!old) await waitFor(() => settingsSent() === count);
    };
    await client.call('threads.update', { threadId: thread.id, effort: 'high' });
    await reached(1);
    await client.call('threads.update', { threadId: thread.id, speed: 'fast' });
    await reached(2);
    await client.call('threads.update', { threadId: thread.id, speed: null });
    await reached(3);
    await client.call('threads.update', { threadId: thread.id, effort: 'medium' });
    if (old) {
      // One refusal tells this app-server has no such request; nothing else is sent to it.
      await waitFor(() => harness!.core.threads.runner.handles.has(thread.id));
      await client.call('turns.stop', { threadId: thread.id });
      await waitFor(() => harness!.core.journal.getTurn(turn.id)?.status === 'stopped');
      expect(fakeLog()).not.toContain('turn/settings/update');
      expect(harness!.core.journal.getTurn(turn.id)?.execution).toMatchObject({ effort: 'low', speed: null });
    } else {
      await waitFor(() => harness!.core.journal.getTurn(turn.id)?.execution?.effort === 'medium');
      expect(fakeLog().split('\n').filter(line => line.startsWith('turn/settings/update'))).toEqual([
        'turn/settings/update codex-fake-turn-1 effort=high serviceTier=-',
        'turn/settings/update codex-fake-turn-1 effort=- serviceTier=fast',
        'turn/settings/update codex-fake-turn-1 effort=- serviceTier=null',
        'turn/settings/update codex-fake-turn-1 effort=medium serviceTier=-',
      ]);
      expect(harness!.core.journal.getTurn(turn.id)?.execution).toMatchObject({ effort: 'medium', speed: null });
      await client.call('turns.stop', { threadId: thread.id });
      await waitFor(() => harness!.core.journal.getTurn(turn.id)?.status === 'stopped');
    }
    // Never a restart, and never a turn/interrupt before the user's own stop.
    expect(counted.started).toHaveLength(1);
    expect(countLines('turn/start model=fake-smart effort=low')).toBe(1);
    expect(harness!.core.threads.require(thread.id)).toMatchObject({ effort: 'medium', speed: null });
  });

  test('a dropped session is resumed on the codex thread id the first turn minted', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });

    await runTurn(client, threadId, 'first');
    const sessionId = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(sessionId).not.toBe('');

    // The process went with the turn, so the second one resumes on a new one.
    await runTurn(client, threadId, 'second');
    await waitFor(() => fakeLog().includes(`thread/resume ${sessionId} `));
    expect(countLines('initialize')).toBe(2);
    expect((await client.call('threads.get', { threadId })).sessionId).toBe(sessionId);

    // One startup fails before a third prompt resumes the same native thread.
    process.env['CODEX_FAKE_INIT_FAILURES'] = '3';
    await runTurn(client, threadId, 'third');
    expect(countLines('initialize')).toBe(4);
    expect(countLines('turn/start model=fake-codex effort=')).toBe(3);
    expect(fakeLog().split('\n').filter(line => line.startsWith(`thread/resume ${sessionId} `))).toHaveLength(2);
    expect((await client.call('threads.get', { threadId })).sessionId).toBe(sessionId);
  });

  test('a moved thread resumes its codex session in the new folder, told where it went', async () => {
    const { client, threadId } = await startThread();
    await runTurn(client, threadId, 'first');
    const sessionId = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(sessionId).not.toBe('');

    const path = join(harness!.dataDir, 'elsewhere');
    mkdirSync(path, { recursive: true });
    const target = await client.call('projects.add', { path, name: 'elsewhere' });
    const moved = await client.call('threads.move', { threadId, projectId: target.id });
    expect(moved).toMatchObject({ cwd: path, sessionId });

    await runTurn(client, threadId, 'second');
    // The warm process was started in the old folder: a new one resumes the same thread with the new cwd.
    await waitFor(() => fakeLog().includes(`thread/resume ${sessionId} `));
    expect(fakeLog()).toContain(`cwd=${path}`);
    expect(countLines('initialize')).toBe(2);
    expect((await client.call('threads.get', { threadId })).sessionId).toBe(sessionId);
    const prompt = harness!.core.threads.get(threadId).messages.filter((message) => message.role === 'user').at(-1)?.parts[0];
    expect(prompt?.type === 'text' ? prompt.moved?.to.cwd : null).toBe(path);
  });

  test('a thread whose rollout is gone starts over with the history instead of failing for good', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });

    await runTurn(client, threadId, 'remember the word pelican');
    const lost = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(lost).not.toBe('');

    process.env['CODEX_FAKE_LOST'] = '1';
    await runTurn(client, threadId, 'which word?');
    expect(fakeLog()).toContain(`thread/resume ${lost} `);
    // Resume refused, then one fresh start in the same turn.
    expect(countLines('initialize')).toBe(3);
    expect(fakeLog().split('\n').filter((line) => line.startsWith('thread/start'))).toHaveLength(2);

    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).not.toBe(lost);
    expect(thread.sessionId).not.toBeNull();
    expect(thread.sessionGeneration).toBe(1);
    const parts = thread.messages.flatMap((message) => message.parts);
    expect(parts.some((part) => part.type === 'error')).toBe(false);
    // The fake echoes its prompt: the fresh thread was told what the lost one knew.
    const answer = thread.messages.at(-1)?.parts.find((part) => part.type === 'text');
    expect(answer?.type === 'text' ? answer.text : '').toContain('remember the word pelican');
  });

  test('a thread archived in the Codex app is unarchived and resumed with its history instead of failing', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    await runTurn(client, threadId, 'first');
    const sessionId = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(sessionId).not.toBe('');

    process.env['CODEX_FAKE_ARCHIVED'] = '1';
    await runTurn(client, threadId, 'second');
    const lines = fakeLog().split('\n');
    // Refused, unarchived, then resumed on the same native thread, never started over.
    const resumed = lines.flatMap((line, at) => line.startsWith(`thread/resume ${sessionId} `) ? [at] : []);
    const unarchived = lines.indexOf(`thread/unarchive ${sessionId}`);
    expect(resumed).toHaveLength(2);
    expect(unarchived).toBeGreaterThan(resumed[0]!);
    expect(unarchived).toBeLessThan(resumed[1]!);
    expect(lines.filter(line => line.startsWith('thread/start'))).toHaveLength(1);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).toBe(sessionId);
    expect(thread.sessionGeneration ?? 0).toBe(0);
  });

  test('a stop that lands while a lost thread resumes ends the turn stopped and starts nothing fresh', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    await runTurn(client, threadId, 'remember the word pelican');
    const lost = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(lost).not.toBe('');

    process.env['CODEX_FAKE_LOST'] = '1';
    process.env['CODEX_FAKE_SLOW_START'] = '800';
    const { finished } = await startTurn(client, threadId, 'expensive prompt', 15000);
    await waitFor(() => fakeLog().includes(`thread/resume ${lost} `));
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    const done = await finished;
    expect(done.status).toBe('stopped');
    expect(done.error).toBeNull();
    // The resume was refused and nothing followed it: no fresh process, thread or prompt.
    const log = fakeLog();
    const afterResume = log.slice(log.indexOf('thread/resume'));
    expect(afterResume).not.toContain('initialize');
    expect(afterResume).not.toContain('thread/start');
    expect(afterResume).not.toContain('turn/start');
    const stopped = await client.call('threads.get', { threadId });
    expect(stopped.messages.flatMap((message) => message.parts).some((part) => part.type === 'error')).toBe(false);
    // The lost id goes all the same: the next prompt opens a fresh thread with the history.
    expect(stopped.sessionId).toBeNull();
    expect(stopped.sessionGeneration).toBe(1);

    delete process.env['CODEX_FAKE_SLOW_START'];
    await runTurn(client, threadId, 'which word?');
    expect(countLines('initialize')).toBe(3);
    const thread = await client.call('threads.get', { threadId });
    const answer = thread.messages.at(-1)?.parts.find((part) => part.type === 'text');
    expect(answer?.type === 'text' ? answer.text : '').toContain('remember the word pelican');
  });

  test('the permission mode becomes the approval policy and the sandbox codex takes', async () => {
    const planning = await startCore();
    const planThread = await codexThread(planning, 'plan');
    await runTurn(planning, planThread, 'first');
    expect(fakeLog()).toContain('thread/start approvalPolicy=never sandbox=read-only');

    await stopCore();

    const { client, threadId } = await startThread();
    await runTurn(client, threadId, 'first');
    expect(fakeLog()).toContain('thread/start approvalPolicy=on-request sandbox=workspace-write');

    await stopCore();

    const loose = await startCore();
    const looseThread = await codexThread(loose, 'bypassPermissions');
    await runTurn(loose, looseThread, 'first');
    expect(fakeLog()).toContain('thread/start approvalPolicy=never sandbox=danger-full-access');
  });

  test('a probe lists the models the server offers, each with its own effort scale', async () => {
    const client = await startCore();
    const { accountId } = await codexAccount(client);

    const probed = client.next(
      'providers.probed',
      (event) => event.providerId === 'codex-fake' && event.accountId === accountId,
      20000,
    );
    const result = await client.call('providers.probe', { providerId: 'codex-fake', accountId });

    expect(result.models.map((model) => model.id)).toEqual(['default', 'fake-fast', 'fake-smart', 'fake-plain']);
    // The descriptor's own entry stays first and never claims to be the default.
    expect(result.models[0]).toEqual({ id: 'default', name: 'Agent default', default: false });
    expect(result.models.find((model) => model.default === true)?.id).toBe('fake-smart');

    // Unlike ACP's one session-wide scale, each Codex model carries its own.
    expect(result.models[1]?.effort).toEqual({
      levels: [
        { id: 'low', label: 'Low', description: 'quick' },
        { id: 'medium', label: 'Medium', description: 'balanced' },
      ],
      default: 'medium',
    });
    expect(result.models[2]?.effort?.default).toBe('high');
    // A model with no reasoning control carries no effort block at all.
    expect(result.models[3]?.effort).toBeUndefined();
    expect(result.probedAt).toBeGreaterThan(0);

    // A second client learns the same list from the event.
    expect((await probed).models.map((model) => model.id)).toEqual([
      'default',
      'fake-fast',
      'fake-smart',
      'fake-plain',
    ]);

    // The agent process is gone: nothing is left running for a probe.
    await waitFor(() => harness?.core.procs.liveCount(`probe:codex-fake:${accountId}`) === 0);
    const trace = await client.call('trace.get', { threadId: `probe:codex-fake:${accountId}` });
    expect(trace.every((row) => row.exitedAt !== null)).toBe(true);
    expect(countLines('model/list')).toBe(1);
  });

  test('a list already read is answered without a process, and a refresh reads it again', async () => {
    const client = await startCore();
    const { accountId } = await codexAccount(client);
    const first = await client.call('providers.probe', { providerId: 'codex-fake', accountId });
    expect(first.models.map((model) => model.id)).toContain('fake-smart');
    expect((await client.call('providers.probe', { providerId: 'codex-fake', accountId })).probedAt).toBe(first.probedAt);
    expect(countLines('model/list')).toBe(1);
    await client.call('providers.probe', { providerId: 'codex-fake', accountId, refresh: true });
    expect(countLines('model/list')).toBe(2);
  });

  test('a refreshed catalog uses the compatible prepared host without a disposable process', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });
    const thread = harness!.core.threads.require(threadId);
    process.env['CODEX_FAKE_SLOW_START'] = '200';
    const diagnostics = spyOn(harness!.core.logs, 'record');
    try {
      await client.call('threads.focus', { threadId });
      // The fake logs thread/start before answering it; the host becomes ready after that answer.
      await waitFor(() => diagnostics.mock.calls.some(([, , context]) =>
        context?.threadId === threadId && context.event === 'driver.session.ready'));
      const result = await client.call('providers.probe', { providerId: thread.providerId, accountId: thread.accountId, refresh: true });
      expect(result.models.map(model => model.id)).toContain('fake-smart');
      expect(countLines('initialize')).toBe(1);
      expect(countLines('model/list')).toBe(1);
      expect(harness!.core.procs.liveCount(threadId)).toBe(1);
      expect(harness!.core.procs.liveCount(`probe:${thread.providerId}:${thread.accountId}`)).toBe(0);
      expect(fakeLog()).not.toContain('turn/start');
    } finally {
      diagnostics.mockRestore();
    }
  });

  test.skipIf(process.platform === 'win32')('a warm host started before its program changed answers no catalog read', async () => {
    const client = await startCore({ warmProcessMinutes: 0 });
    const launcher = join(harness!.dataDir, 'codex-launcher');
    const script = (release: string): string => `#!/bin/sh\n# ${release}\nexec "${process.execPath}" "${FAKE_SERVER}" "$@"\n`;
    writeFileSync(launcher, script('old release'), { mode: 0o755 });
    const { projectId, accountId } = await codexAccount(client, launcher);
    const thread = await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'warm host', model: 'fake-codex' });
    await keepTitle(client, thread.id);
    const diagnostics = spyOn(harness!.core.logs, 'record');
    try {
      await client.call('threads.focus', { threadId: thread.id });
      await waitFor(() => diagnostics.mock.calls.some(([, , context]) =>
        context?.threadId === thread.id && context.event === 'driver.session.ready'));
      const refresh = () => client.call('providers.probe', { providerId: 'codex-fake', accountId, refresh: true });
      // Nothing changed since the host started: it answers.
      expect((await refresh()).models.map(model => model.id)).toContain('fake-smart');
      expect(countLines('initialize')).toBe(1);
      writeFileSync(launcher, script('a new, longer release'));
      // The host still runs the old release: every read starts the new one, the second included.
      for (const initialized of [2, 3]) {
        expect((await refresh()).models.map(model => model.id)).toContain('fake-smart');
        expect(countLines('initialize')).toBe(initialized);
      }
      expect(harness!.core.procs.liveCount(thread.id)).toBe(1);
    } finally {
      diagnostics.mockRestore();
    }
  });

  test('a refresh keeps the last catalog for model checks until the agent answers', async () => {
    const client = await startCore();
    const { projectId, accountId } = await codexAccount(client);
    await client.call('providers.probe', { providerId: 'codex-fake', accountId });

    process.env['CODEX_FAKE_SLOW_MODELS'] = '1500';
    let refreshed = false;
    const refresh = client.call('providers.probe', { providerId: 'codex-fake', accountId, refresh: true }).then(() => { refreshed = true; });
    await waitFor(() => countLines('model/list') === 2);
    // Picked from the list on screen while the agent reads it again: no wait for that read.
    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'codex-fake',
      accountId,
      title: 'during the refresh',
      model: 'fake-smart',
    });
    expect(thread.model).toBe('fake-smart');
    expect(refreshed).toBe(false);
    // So is a plain read of the list.
    expect((await client.call('providers.probe', { providerId: 'codex-fake', accountId })).models.map((model) => model.id)).toContain('fake-smart');
    expect(refreshed).toBe(false);
    await refresh;

    // A changed account still drops the list a refresh keeps.
    const again = client.call('providers.probe', { providerId: 'codex-fake', accountId, refresh: true });
    await waitFor(() => countLines('model/list') === 3);
    await client.call('accounts.rename', { accountId, label: 'renamed' });
    expect(probedModelsOf('codex-appserver', 'codex-fake', accountId)).toBeNull();
    await again.catch(() => undefined);
  });

  test('creating a thread discovers its model without opening the picker and sends its effort', async () => {
    const client = await startCore();
    const { projectId, accountId } = await codexAccount(client);
    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'codex-fake',
      accountId,
      title: 'without the picker',
      model: 'fake-smart',
      effort: 'high',
    });
    expect(thread.model).toBe('fake-smart');
    expect(thread.effort).toBe('high');
    expect(countLines('model/list')).toBe(1);

    let failure: unknown;
    try {
      await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, model: 'missing-model' });
    } catch (error) { failure = error; }
    expect(failure).toMatchObject({ rpc: { message: 'the provider does not offer this model', data: { model: 'missing-model' } } });

    await client.call('threads.subscribe', { threadId: thread.id });
    await runTurn(client, thread.id, 'first');
    expect(fakeLog()).toContain('turn/start model=fake-smart effort=high');
  });

  test('a stored model, effort and speed survive a lost catalog, and a new selection discovers it again', async () => {
    const client = await startCore();
    const { projectId, accountId } = await codexAccount(client);
    await client.call('providers.probe', { providerId: 'codex-fake', accountId });
    const thread = await client.call('threads.create', {
      projectId, providerId: 'codex-fake', accountId, model: 'fake-smart', effort: 'high', speed: 'fast',
    });
    await client.call('threads.subscribe', { threadId: thread.id });
    await keepTitle(client, thread.id);
    // A restarted core retains the journal's selection but loses driver catalogs.
    getDriver('codex-appserver').forgetProbes?.({});
    const renamed = await client.call('threads.update', { threadId: thread.id, title: 'Resumed thread', permissionMode: 'plan' });
    expect(renamed).toMatchObject({ model: 'fake-smart', effort: 'high', speed: 'fast', permissionMode: 'plan' });
    expect(countLines('model/list')).toBe(1);
    await runTurn(client, thread.id, 'resume');
    expect(fakeLog()).toContain('turn/start model=fake-smart effort=high');
    expect(fakeLog()).toContain('"serviceTier":"fast"');

    const updated = await client.call('threads.update', { threadId: thread.id, model: 'fake-plain', effort: null, speed: null });
    expect(updated).toMatchObject({ model: 'fake-plain', effort: null, speed: null });
    expect(countLines('model/list')).toBe(2);
  });

  test('model discovery cannot overwrite a selection changed by another client while it waits', async () => {
    const { client, threadId } = await startThread();
    const driver = getDriver('codex-appserver');
    const original = driver.probe!;
    let release!: () => void;
    const blocked = new Promise<void>(resolve => { release = resolve; });
    const probe = spyOn(driver, 'probe').mockImplementation(async ctx => {
      await blocked;
      return original(ctx);
    });
    try {
      // Handle the refusal as soon as it settles, including when the test fails.
      const changing = client.call('threads.update', { threadId, model: 'fake-smart', effort: 'high' }).catch(error => error);
      await waitFor(() => probe.mock.calls.length === 1);
      await client.call('threads.update', { threadId, permissionMode: 'plan' });
      release();
      expect(await changing).toMatchObject({ message: 'the model selection changed; review the selected model and send again' });
      expect(await client.call('threads.get', { threadId })).toMatchObject({ model: 'fake-codex', permissionMode: 'plan' });
    } finally { release(); probe.mockRestore(); }
  });

  test('the model "default" means the agent keeps its own, so no model reaches the wire', async () => {
    const client = await startCore();
    const { projectId, accountId } = await codexAccount(client);
    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'codex-fake',
      accountId,
      title: 'agent default',
      model: 'default',
    });
    await client.call('threads.subscribe', { threadId: thread.id });
    await runTurn(client, thread.id, 'first');

    expect(fakeLog()).toContain('thread/start approvalPolicy=on-request sandbox=workspace-write model=');
    expect(fakeLog()).toContain('turn/start model= effort=');
    expect(fakeLog()).not.toContain('model=default');
  });

  test('version note translation leaves out project instructions and tools even when the profile enables the shell', async () => {
    const client = await startCore();
    const { accountId } = await codexAccount(client);
    const { core } = harness!;
    const providerId = 'codex-fake';
    profileFor(core.providers.require(providerId))!.launch!.args!.push('--enable', 'shell_tool');
    await toolFreeInference(core, { providerId, accountId, model: 'gpt-6-luna', effort: 'low' },
      'Translate the note', AbortSignal.timeout(10_000), 'version-note');
    // The thread's own config is above the launch arguments, `--enable` included.
    const config = fakeLog().split('\n').find(line => line.startsWith('config:thread/start '))!;
    expect(JSON.parse(config.slice(config.indexOf(' ')))).toMatchObject({ 'features.shell_tool': false, 'features.hooks': false,
      'skills.include_instructions': false, project_doc_max_bytes: 0, web_search: 'disabled' });
  });

  test('the first turn is titled on an ephemeral read-only thread, on the small model at low effort, with no MCP server, hook or plugin', async () => {
    const client = await startCore();
    const { projectId, accountId } = await codexAccount(client);
    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'codex-fake',
      accountId,
      title: 'remember the word pelican',
      model: 'fake-codex',
    });
    await client.call('threads.subscribe', { threadId: thread.id });
    const titled = client.next(
      'thread.updated',
      (summary) => summary.id === thread.id && summary.titleSource === 'agent',
      20000,
    );
    // The user's MCP servers, one already off and one with a dot in its name.
    process.env['CODEX_FAKE_MCP'] = '{"ssh":{"command":"ssh-mcp","enabled":true},"blender.lab":{"command":"blender-mcp"},"__proto__":{"command":"proto-mcp"},"idle":{"command":"idle","enabled":false}}';
    const png = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==';
    const finished = client.next('turn.finished', turn => turn.threadId === thread.id, 20000);
    await client.call('turns.start', { threadId: thread.id, prompt: 'remember the word pelican', attachments: [{ kind: 'image', mimeType: 'image/png', data: png, name: 'pelican.png' }] });

    // The core's one cleaning rule: quotes and the closing period go.
    expect((await titled).title).toBe('Pelican notes');
    await finished;
    // No small model was listed by a probe, so the first of Codex's picks goes out.
    expect(fakeLog()).toContain('thread/start approvalPolicy=never sandbox=read-only model=gpt-6-luna ephemeral');
    expect(fakeLog()).toContain('turn/start model=gpt-6-luna effort=low');
    expect(countLines(`image data:image/png;base64,${png}`)).toBe(2);
    // No MCP server, plugin or app starts for a title: only the conversation's own thread keeps them.
    expect(fakeLog()).toContain(`config/read cwd=${harness!.dataDir} noPlugins=true`);
    // Nor a hook or a native subagent.
    expect(countLines('config:thread/start {"features.hooks":false,"agents.enabled":false,"features.multi_agent":false,"features.multi_agent_v2":false,"mcp_servers":{"ssh":{"enabled":false},"blender.lab":{"enabled":false},"__proto__":{"enabled":false}}}')).toBe(1);
    expect(fakeLog()).toContain('config:thread/start {"tools.update_plan.enabled":true');
    // Its app-server is gone with the answer, traced under the thread.
    await waitFor(() => harness?.core.procs.liveCount(thread.id) === 0);
  });

  test('a Codex that cannot read its config writes no title rather than start its MCP servers', async () => {
    const client = await startCore();
    process.env['CODEX_FAKE_CONFIG_READ_ERROR'] = '1';
    TITLE_RETRY.delayMs = 1;
    try {
      const { projectId, accountId } = await codexAccount(client);
      const prompt = 'remember the word pelican';
      const threadId = (await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: prompt, model: 'fake-codex' })).id;
      await client.call('threads.subscribe', { threadId });
      await runTurn(client, threadId, prompt);
      // Three title attempts, each stopped at config/read, and no ephemeral thread opened.
      await waitFor(() => countLogLines(fakeLog().replace(/ cwd=\S+/g, ''), 'config/read noPlugins=true') === 3);
      expect(fakeLog()).not.toContain(' ephemeral');
      expect((await client.call('threads.get', { threadId })).titleSource).not.toBe('agent');
      // The conversation's own thread still gets the grace when config/read is refused.
      expect(fakeLog()).toContain('config:thread/start {"tools.update_plan.enabled":true,"mcp_optional_startup_grace_ms":10000,');
    } finally {
      TITLE_RETRY.delayMs = 2_000;
    }
  });

  /** How many lines of the fake log are exactly this one. */
  function countLines(line: string): number {
    return countLogLines(fakeLog(), line);
  }

  async function runTurn(client: CoreClient, threadId: string, prompt: string): Promise<void> {
    const { finished } = await startTurn(client, threadId, prompt, 20000);
    const done = await finished;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');
  }
});

test('a persistent agent\'s memory pass on Codex runs read-only, asks nothing, and starts no MCP server, plugin, hook or web search; the agent\'s own turns start without the user\'s hooks and instructions', async () => {
  const client = await startCore();
  const { projectId, accountId } = await codexAccount(client);
  process.env['CODEX_FAKE_MCP'] = '{"ssh":{"command":"ssh-mcp"}}';
  const agent = await client.call('agents.profile.save', { value: {
    name: 'Ada', domain: '', instructions: 'Keep notes.', avatar: '', status: 'active', projectIds: [],
    selection: { providerId: 'codex-fake', accountId, model: 'fake-codex', effort: null, permissionMode: 'yolo' },
  } });
  const self = harness!.core.workforce.sessionOf(agent.id)!.threadId;
  const pass = () => harness!.core.journal.listThreads().find(thread => thread.parentThreadId === self);
  await waitFor(() => pass() !== undefined && harness!.core.journal.listTurns(pass()!.id).length > 0, 20000);
  const child = pass()!;
  expect(child.permissionMode).toBe('plan');
  expect(child.contextMode?.tools).toEqual([]);
  // The agent itself runs with full access; its pass gets the read-only sandbox and never asks.
  await waitFor(() => fakeLog().includes('thread/start approvalPolicy=never sandbox=read-only model=gpt-6-luna\n'), 20000);
  expect(fakeLog()).toContain('thread/start approvalPolicy=never sandbox=danger-full-access model=fake-codex');
  const passed = threadConfigs().find(config => 'web_search' in config);
  expect(passed).toMatchObject({ mcp_servers: { ssh: { enabled: false } }, 'features.hooks': false, project_doc_max_bytes: 0, web_search: 'disabled' });
  await waitFor(() => harness!.core.procs.liveCount(child.id) > 0 || harness!.core.journal.getTurn(harness!.core.journal.listTurns(child.id)[0]!.id)!.status !== 'running', 20000);
  const launched = (await client.call('trace.get', { threadId: child.id })).find(process => process.commandLine?.includes('app-server') || process.commandLine?.includes('codex-server'));
  for (const flag of ['features.plugins=false', 'features.apps=false']) expect(launched?.commandLine).toContain(flag);
  expect(harness!.core.agents.authenticate(harness!.core.agents.tokenFor(child.id))).toBeNull();
  // Its own turns read neither the user's hooks nor their project instructions, and keep its servers, plugins and web search.
  const appServer = async (threadId: string) => (await client.call('trace.get', { threadId })).find(process => process.commandLine?.includes('app-server') || process.commandLine?.includes('codex-server'));
  const own = await appServer(self);
  expect(own?.commandLine).toBeDefined();
  for (const flag of ['features.plugins=false', 'features.apps=false']) expect(own?.commandLine).not.toContain(flag);
  const [ownConfig] = threadConfigs();
  expect(ownConfig).toMatchObject({ 'features.hooks': false, project_doc_max_bytes: 0 });
  expect(ownConfig).not.toHaveProperty('web_search');
  // Codex would list the user's hooks as skipped; neither thread runs any.
  expect(fakeLog()).not.toContain('hooks/list');
  // An ordinary thread on the same account reads them all.
  const plain = (await client.call('threads.create', { projectId, providerId: 'codex-fake', accountId, title: 'plain', model: 'fake-codex' })).id;
  await keepTitle(client, plain);
  const finished = client.next('turn.finished', turn => turn.threadId === plain, 20000);
  await client.call('turns.start', { threadId: plain, prompt: 'hello' });
  await finished;
  const ordinary = threadConfigs().at(-1)!;
  for (const key of ['features.hooks', 'project_doc_max_bytes']) expect(ordinary).not.toHaveProperty([key]);
});

test('Codex skills are the thread\'s slash commands, and /name sends the skill to Codex', async () => {
  process.env['CODEX_FAKE_SKILLS'] = JSON.stringify([
    { name: 'standup', description: 'Write the daily standup from the git log.', interface: { shortDescription: 'Daily standup' }, path: '/skills/standup/SKILL.md', scope: 'user', enabled: true },
    { name: 'retired', description: 'Turned off in Codex.', path: '/skills/retired/SKILL.md', scope: 'user', enabled: false },
    { name: 'two words', description: 'Not a command token.', path: '/skills/two/SKILL.md', scope: 'repo', enabled: true },
  ]);
  const { client, threadId } = await startThread();
  const listed = client.next('thread.commands', (event) => event.threadId === threadId, 10000);
  const { finished: first } = await startTurn(client, threadId, 'hello', 10000);
  expect((await listed).commands).toEqual([{ name: 'standup', description: 'Daily standup', hint: null }]);
  expect((await first).status).toBe('done');
  expect(fakeLog()).not.toContain('skill standup');

  const { finished: second } = await startTurn(client, threadId, '/standup since monday', 10000);
  expect((await second).status).toBe('done');
  expect(fakeLog()).toContain('skill standup /skills/standup/SKILL.md text=$standup since monday\n');
  expect((await client.call('threads.get', { threadId })).commands.map((command) => command.name)).toEqual(['standup']);
});

test('a stop while /name waits for the skills list never sends the prompt', async () => {
  process.env['CODEX_FAKE_SLOW_SKILLS'] = '1500';
  const { client, threadId } = await startThread();
  const { finished } = await startTurn(client, threadId, '/standup', 10000);
  await waitFor(() => fakeLog().includes('skills/list'));
  await client.call('turns.stop', { threadId });
  expect((await finished).status).toBe('stopped');
  await Bun.sleep(1700);
  expect(fakeLog()).not.toContain('turn/start');
});

describe('codex hooks', () => {
  test('a prompt a hook refused shows why in the thread, and a hook Codex skips is reported once', async () => {
    process.env['CODEX_FAKE_HOOKS'] = '1';
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[hook-block]', 10000);
    expect((await finished).status).toBe('done');
    await waitFor(() => fakeLog().includes('hooks/list'));

    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages.at(-1)?.parts).toEqual([
      { type: 'hook', event: 'userPromptSubmit', outcome: 'blocked', message: 'blocked by test hook' },
    ]);
    await waitFor(() => harness!.core.hooks.status().recent.length === 2);
    const status = await client.call('hooks.status', {});
    expect(status.providers.find((provider) => provider.providerId === 'codex-fake'))
      .toMatchObject({ runs: 1, blocked: 1, failed: 0, skipped: 1 });
    expect(status.recent.map((run) => [run.event, run.outcome])).toEqual(
      expect.arrayContaining([['userPromptSubmit', 'blocked'], ['preToolUse', 'skipped']]),
    );
    expect(status.recent.find((run) => run.outcome === 'skipped')?.message).toContain('not reviewed yet');

    // No warm process in tests: the next turn starts a second one, which asks again and adds nothing.
    const { finished: again } = await startTurn(client, threadId, 'hello', 10000);
    expect((await again).status).toBe('done');
    await waitFor(() => fakeLog().split('hooks/list').length === 3);
    expect((await client.call('hooks.status', {})).recent).toHaveLength(2);
  });

  test('a YOLO thread keeps the user hooks: Codex launches with them and the skipped one is reported', async () => {
    process.env['CODEX_FAKE_HOOKS'] = '1';
    const { client, threadId } = await startThread(undefined, 'yolo');
    const { finished } = await startTurn(client, threadId, 'hello', 10000);
    expect((await finished).status).toBe('done');
    await waitFor(() => fakeLog().includes('hooks/list'));
    await waitFor(() => harness!.core.hooks.status().recent.length === 1);
    expect(harness!.core.hooks.status().recent[0]).toMatchObject({ event: 'preToolUse', outcome: 'skipped' });
    expect(threadConfigs().some(config => 'features.hooks' in config)).toBe(false);
  });
});

test('connection checks refresh Codex auth and never mistake models for a login', async () => {
  const client = await startCore();
  const { accountId } = await codexAccount(client);
  const checked = await client.call('accounts.check', { accountId, refresh: true });
  expect(checked.status).toBe('unauthenticated');
  expect(checked.identity).toBeNull();
  expect(fakeLog()).toContain('account/read refresh=true');
  expect(fakeLog()).not.toContain('model/list');
});

test('a verification after Codex sign-in waits for the previous check to release the account process', async () => {
  const client = await startCore();
  const { accountId, dataDir } = await codexAccount(client);
  const core = harness!.core;
  writeFileSync(join(dataDir, 'fake-login.json'), '{}');
  const open = spyOn(core.accounts.operations, 'open');
  const before = core.accounts.verify(accountId);
  const signedIn = core.accounts.verify(accountId, true);
  const overlapping = open.mock.calls.filter(call => call[2] === `check:${accountId}`).length;
  try {
    const checks = await Promise.allSettled([before, signedIn]);
    expect(checks.map(check => check.status)).toEqual(['fulfilled', 'fulfilled']);
    expect(overlapping).toBe(1);
    expect(open.mock.calls.filter(call => call[2] === `check:${accountId}`)).toHaveLength(2);
  } finally { open.mockRestore(); }
});

test('Codex device login keeps its code, checks the completed login and returns the email', async () => {
  const client = await startCore();
  await codexAccount(client);
  harness!.core.providers.require('codex-fake').login = { command: ['unused-cli-login'] };
  const { id: accountId } = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Isolated' });
  const link = client.next('account.login', event => event.accountId === accountId && event.url !== null);
  const finished = client.next('account.login', event => event.accountId === accountId && event.state !== 'running');
  // The new login's models are read once it is done.
  const probed = client.next('providers.probed', event => event.accountId === accountId);
  await client.call('accounts.login', { accountId });
  expect((await link).output).toContain('TEST-CODE');
  expect((await client.call('accounts.logins', {}))[0]?.output).toContain('TEST-CODE');
  expect((await finished).state).toBe('done');
  expect(harness!.core.accounts.require(accountId)).toMatchObject({ status: 'ok', identity: 'work@example.com' });
  expect(fakeLog()).toContain('account/login/start chatgptDeviceCode');
  expect(fakeLog()).toContain('account/read refresh=true');
  expect((await probed).models.length).toBeGreaterThan(0);
  // Neither the login nor that read keeps the install leased.
  await waitFor(() => harness!.core.providers.installs.leaseCount('codex-fake') === 0);
  const core = harness!.core;
  const revision = accountLoginRevision(core, accountId);
  const quotaGeneration = core.quotas.generation(accountId);
  const signedInAgain = client.next('account.login', event => event.accountId === accountId && event.state !== 'running');
  await client.call('accounts.login', { accountId });
  expect((await signedInAgain).state).toBe('done');
  expect(accountLoginRevision(core, accountId)).not.toBe(revision);
  expect(core.quotas.generation(accountId)).not.toBe(quotaGeneration);
});

test('cancelling a Codex device login closes its process and releases the install', async () => {
  process.env['CODEX_FAKE_LOGIN_WAIT'] = '1';
  const client = await startCore();
  await codexAccount(client);
  harness!.core.providers.require('codex-fake').login = { command: ['unused-cli-login'] };
  const { id: accountId } = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Isolated' });
  const link = client.next('account.login', event => event.accountId === accountId && event.url !== null);
  await client.call('accounts.login', { accountId });
  await link;
  // On Windows the registry drops a pid when its Job Object reports the exit,
  // which a loaded runner delivered after Node's 'close' (codex.test.ts on CI,
  // 2026-10-18). Holding that event back reproduces it; elsewhere it never fires.
  const registry = harness!.core.procs as unknown as { onJobExited(...args: unknown[]): void };
  const onJobExited = registry.onJobExited;
  registry.onJobExited = (...args) => { setTimeout(() => onJobExited.apply(registry, args), 300); };
  try {
    await client.call('accounts.loginCancel', { accountId });
    expect(await client.call('accounts.logins', {})).toEqual([]);
    expect(harness!.core.procs.liveCount(`login:${accountId}`)).toBe(0);
    expect(harness!.core.providers.installs.leaseCount('codex-fake')).toBe(0);
  } finally {
    delete (registry as Partial<typeof registry>).onJobExited;
  }
});

test('a sign-in started again while the cancelled one leaves does not hold up the cancel', async () => {
  process.env['CODEX_FAKE_LOGIN_WAIT'] = '1';
  const client = await startCore();
  await codexAccount(client);
  harness!.core.providers.require('codex-fake').login = { command: ['unused-cli-login'] };
  const { id: accountId } = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Isolated' });
  const link = client.next('account.login', event => event.accountId === accountId && event.url !== null);
  await client.call('accounts.login', { accountId });
  await link;
  // The cancelled login reads as failed before Windows reports its exit, and the
  // client may sign in again at once: that new process is not the cancel's to wait for.
  const registry = harness!.core.procs as unknown as { onJobExited(...args: unknown[]): void };
  const onJobExited = registry.onJobExited;
  registry.onJobExited = (...args) => { setTimeout(() => onJobExited.apply(registry, args), 300); };
  try {
    const failed = client.next('account.login', event => event.accountId === accountId && event.state === 'failed');
    const cancel = client.call('accounts.loginCancel', { accountId });
    await failed;
    const again = client.next('account.login', event => event.accountId === accountId && event.url !== null);
    await client.call('accounts.login', { accountId });
    await again;
    expect(await cancel).toEqual({ ok: true });
    expect(harness!.core.procs.liveCount(`login:${accountId}`)).toBe(1);
  } finally {
    delete (registry as Partial<typeof registry>).onJobExited;
  }
  await client.call('accounts.loginCancel', { accountId });
  expect(harness!.core.procs.liveCount(`login:${accountId}`)).toBe(0);
});

describe('native Codex fork', () => {
  async function completed(client: CoreClient, threadId: string, prompt: string) {
    const { finished } = await startTurn(client, threadId, prompt);
    expect((await finished).status).toBe('done');
    return (await client.call('threads.get', { threadId })).messages.at(-1)!;
  }
  // A cold source tears its agent process down after the turn finishes, and
  // the child's exit releases its install lease later. Wait for both, so a
  // lease left after a fork is the fork's own.
  async function sourceIdle(threadId: string) {
    await waitFor(() => harness!.core.procs.liveCount(threadId) === 0
      && harness!.core.providers.installs.leaseCount('codex-fake') === 0);
  }
  test('native boundary uses the recorded native turn, independent target session and runtime settings', async () => {
    process.env['CODEX_FAKE_MCP'] = '{"ssh":{"command":"ssh-mcp"}}';
    const { client, threadId } = await startThread();
    const provider = harness!.core.providers.require('codex-fake');
    for (const profile of Object.values(provider.profiles)) if (profile) profile.isolation = { CODEX_HOME: '{isolationDir}' };
    const isolated = await client.call('accounts.add', { providerId: 'codex-fake', label: 'Fork isolated' });
    await client.call('threads.update', { threadId, accountId: isolated.id });
    const first = await completed(client, threadId, 'First');
    await completed(client, threadId, 'Second');
    const before = harness!.core.threads.require(threadId);
    const starts = fakeLog().split('turn/start ').length;
    const fork = await client.call('threads.fork', { threadId, messageId: first.id });
    expect(fakeLog().split('turn/start ').length).toBe(starts);
    expect(fork.sessionId).toBeTruthy();
    expect(fork.sessionId).not.toBe(before.sessionId);
    expect(harness!.core.threads.require(threadId)).toEqual(before);
    const wire = fakeLog().split('\n').find(line => line.startsWith('thread/fork '));
    expect(wire).toContain(`threadId=${before.sessionId} lastTurnId=codex-fake-turn-1`);
    expect(wire).toContain(`cwd=${fork.cwd} model=fake-codex`);
    expect(wire).toContain('approvalPolicy=on-request sandbox=workspace-write');
    expect(wire).toContain(`accountHome=${isolated.isolationDir}`);
    expect(wire).toContain('excludeTurns=true planEnabled=true');
    // The setup process skips the MCP servers; the fork's own session later keeps them.
    expect(fakeLog()).toContain('config:thread/fork {"tools.update_plan.enabled":true,"mcp_optional_startup_grace_ms":10000,"mcp_servers":{"ssh":{"enabled":false}},"agents.enabled":false,"features.multi_agent":false,"features.multi_agent_v2":false}');
    expect(fakeLog()).toContain(`thread/turns/list threadId=${fork.sessionId} limit=1 sortDirection=desc`);
    // Windows may retain the trace row until its usage event or the 1 s fallback.
    await waitFor(() => harness!.core.procs.liveCount(fork.id) === 0);
    expect(harness!.core.procs.liveCount(fork.id)).toBe(0);
    expect(harness!.core.threads.get(fork.id).messages).toHaveLength(2);
    await client.call('threads.subscribe', { threadId: fork.id });
    await completed(client, fork.id, 'Fork continuation');
    expect(fakeLog()).toContain(`thread/resume ${fork.sessionId}`);
    expect(fakeLog().split('\n').filter(line => line.includes('"mcp_servers"'))).toHaveLength(1);
  });
  test('a fork made through the subscription proxy resumes under the proxy provider', async () => {
    const { client, threadId } = await startThread();
    // The gateway's address reaches the driver in the account's environment, where `subscriptionProxyEnv` puts it.
    const provider = harness!.core.providers.require('codex-fake');
    for (const profile of Object.values(provider.profiles)) if (profile) profile.env = { ...profile.env, BOITE_SUBSCRIPTION_PROXY_URL: 'http://127.0.0.1:9/v1' };
    const first = await completed(client, threadId, 'First');
    await completed(client, threadId, 'Second');
    await sourceIdle(threadId);
    const fork = await client.call('threads.fork', { threadId, messageId: first.id });
    await client.call('threads.subscribe', { threadId: fork.id });
    await completed(client, fork.id, 'Fork continuation');
    expect(fakeLog()).toContain(`thread/resume ${fork.sessionId}`);
  });
  test('native fork failure leaves source and journal thread count unchanged', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    const reply = await completed(client, threadId, 'First');
    const before = harness!.core.threads.require(threadId);
    const count = harness!.core.journal.db.query('SELECT COUNT(*) AS count FROM threads').get();
    process.env['CODEX_FAKE_FORK_ERROR'] = '1';
    try { expect(await thrown(harness!.core.threads.fork(threadId, reply.id, false))).toThrow('native fork refused'); }
    finally { delete process.env['CODEX_FAKE_FORK_ERROR']; }
    expect(harness!.core.threads.require(threadId)).toEqual(before);
    expect(harness!.core.journal.db.query('SELECT COUNT(*) AS count FROM threads').get()).toEqual(count);
  });
  test('partial turn falls back to bounded seed without native fork', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    await completed(client, threadId, 'First');
    const prompt = harness!.core.threads.get(threadId).messages[0]!;
    const fork = await client.call('threads.fork', { threadId, messageId: prompt.id });
    expect(fork.sessionId).toBeNull();
    expect(harness!.core.threads.get(fork.id).messages).toHaveLength(1);
    expect(fakeLog()).not.toContain('thread/fork ');
  });
  test('source selection changes during native preparation discard only the new session', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    const reply = await completed(client, threadId, 'First');
    await sourceIdle(threadId);
    const before = harness!.core.threads.require(threadId);
    const count = harness!.core.journal.db.query('SELECT COUNT(*) AS count FROM threads').get();
    const driver = getDriver('codex-appserver');
    const original = driver.forkSession!.bind(driver);
    let forkId: string | null = null;
    const fork = spyOn(driver, 'forkSession').mockImplementation(async (ctx, checkpoint, sourceThreadId) => {
      const native = await original(ctx, checkpoint, sourceThreadId);
      forkId = native.sessionId;
      harness!.core.journal.putThread({ ...before, selectionVersion: (before.selectionVersion ?? 0) + 1 });
      return native;
    });
    try { expect(await thrown(harness!.core.threads.fork(threadId, reply.id, false))).toThrow('source thread changed'); }
    finally { fork.mockRestore(); }
    expect(fakeLog()).toContain(`thread/archive ${forkId}`);
    expect(fakeLog()).not.toContain(`thread/archive ${before.sessionId}`);
    expect(harness!.core.journal.db.query('SELECT COUNT(*) AS count FROM threads').get()).toEqual(count);
    expect(harness!.core.providers.installs.leaseCount('codex-fake')).toBe(0);
  });
  test.each(['CODEX_FAKE_FORK_IGNORE_CUT', 'CODEX_FAKE_FORK_VERIFY_ERROR'])('unverified native boundary fails closed with %s', async flag => {
    const client = await startCore(); const threadId = await codexThread(client);
    const reply = await completed(client, threadId, 'First');
    await completed(client, threadId, 'Later secret');
    await sourceIdle(threadId);
    const source = harness!.core.threads.require(threadId);
    const count = harness!.core.journal.db.query('SELECT COUNT(*) AS count FROM threads').get();
    process.env[flag] = '1';
    try { expect(await thrown(harness!.core.threads.fork(threadId, reply.id, false))).toThrow(); }
    finally { delete process.env[flag]; }
    expect(harness!.core.threads.require(threadId)).toEqual(source);
    expect(harness!.core.journal.db.query('SELECT COUNT(*) AS count FROM threads').get()).toEqual(count);
    expect(fakeLog()).toContain('thread/archive codex-fork-');
    expect(fakeLog()).not.toContain(`thread/archive ${source.sessionId}`);
    expect(harness!.core.providers.installs.leaseCount('codex-fake')).toBe(0);
  });
  test('unsupported bounded verification seeds fork and rewind only after confirmed native cleanup', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    const reply = await completed(client, threadId, 'First');
    await completed(client, threadId, 'Later secret');
    const source = harness!.core.threads.get(threadId);
    process.env['CODEX_FAKE_FORK_NO_LIST'] = '1';
    try {
      const fork = await harness!.core.threads.fork(threadId, reply.id, false);
      expect(fork.sessionId).toBeNull();
      expect(fork.forkOrigin?.mode).toBe('seeded');
      expect(harness!.core.threads.get(fork.id).messages).toHaveLength(2);
      process.env['CODEX_FAKE_FORK_ARCHIVE_ERROR'] = '1';
      try { expect(await thrown(harness!.core.threads.fork(threadId, reply.id, false))).toThrow(); }
      finally { delete process.env['CODEX_FAKE_FORK_ARCHIVE_ERROR']; }
      expect({ ...harness!.core.threads.get(threadId), load: null }).toEqual({ ...source, load: null });
      const nextPrompt = source.messages.filter(message => message.role === 'user')[1]!;
      const rewind = await harness!.core.threads.rewind(threadId, nextPrompt.id);
      expect(rewind.session).toBe('seeded');
      expect(rewind.thread.sessionId).toBeNull();
      expect(rewind.thread.messages).toHaveLength(2);
      expect(fakeLog()).not.toContain(`thread/archive ${source.sessionId}`);
    } finally { delete process.env['CODEX_FAKE_FORK_NO_LIST']; }
  });
  test('native fork carries the worktree cwd rather than seeding a different folder', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    const path = harness!.dataDir;
    for (const args of [['init', '-q'], ['commit', '-q', '--allow-empty', '-m', 'init']]) {
      const git = Bun.spawnSync({ cmd: ['git', ...args], cwd: path, stdout: 'pipe', stderr: 'pipe', windowsHide: true,
        env: { ...process.env, GIT_AUTHOR_NAME: 'boite test', GIT_AUTHOR_EMAIL: 'test@boite.invalid', GIT_COMMITTER_NAME: 'boite test', GIT_COMMITTER_EMAIL: 'test@boite.invalid' },
      });
      if (!git.success) throw new Error(git.stderr.toString());
    }
    const reply = await completed(client, threadId, 'First');
    const fork = await client.call('threads.fork', { threadId, messageId: reply.id, worktree: true });
    expect(fork.cwd).not.toBe(path);
    expect(fork.sessionId).toBeTruthy();
    expect(fakeLog()).toContain(`cwd=${fork.cwd} model=fake-codex`);
  });

  test('a server returning the source session id is rejected without archiving source', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    const reply = await completed(client, threadId, 'First');
    await sourceIdle(threadId);
    const source = harness!.core.threads.require(threadId);
    process.env['CODEX_FAKE_FORK_SAME'] = '1';
    try { expect(await thrown(harness!.core.threads.fork(threadId, reply.id, false))).toThrow('distinct from the source'); }
    finally { delete process.env['CODEX_FAKE_FORK_SAME']; }
    expect(fakeLog()).not.toContain(`thread/archive ${source.sessionId}`);
    expect(harness!.core.threads.require(threadId)).toEqual(source);
    expect(harness!.core.providers.installs.leaseCount('codex-fake')).toBe(0);
  });

  test('native provenance survives a cold core reopen', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    const reply = await completed(client, threadId, 'First');
    const fork = await client.call('threads.fork', { threadId, messageId: reply.id });
    expect(fork.forkOrigin).toEqual({ threadId, messageId: reply.id, turnId: reply.turnId, mode: 'native' });
    expect(inspectJournal(harness!.core.journal, { limit: 500 }).issues).toEqual([]);
    await harness!.server.stop(); await harness!.core.close();
    const reopened = new Core({ dataDir: harness!.dataDir, token: harness!.token });
    try { expect(reopened.threads.require(fork.id).forkOrigin).toEqual(fork.forkOrigin); }
    finally { await reopened.close(); }
  });

});

describe('native Codex rewind', () => {
  async function run(client: CoreClient, threadId: string, prompt: string) {
    const { finished: done } = await startTurn(client, threadId, prompt);
    expect((await done).status).toBe('done');
  }
  test('rewind forks the last kept completed native turn and leaves old session untouched', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    await run(client, threadId, 'First'); await run(client, threadId, 'Second');
    const before = harness!.core.threads.require(threadId);
    const secondPrompt = harness!.core.threads.get(threadId).messages.filter(message => message.role === 'user')[1]!;
    const result = await client.call('threads.rewind', { threadId, messageId: secondPrompt.id });
    expect(result.session).toBe('native');
    expect(inspectJournal(harness!.core.journal, { limit: 500 }).issues).toEqual([]);
    expect(result.thread.sessionId).toBeTruthy();
    expect(result.thread.sessionId).not.toBe(before.sessionId);
    expect(result.thread.sessionResumeAt ?? null).toBeNull();
    expect(result.thread.sessionGeneration).toBe((before.sessionGeneration ?? 0) + 1);
    expect(result.thread.messages).toHaveLength(2);
    expect(fakeLog()).toContain(`thread/fork threadId=${before.sessionId} lastTurnId=codex-fake-turn-1`);
    expect(fakeLog()).not.toContain('thread/rollback');
    expect(fakeLog()).not.toContain(`thread/archive ${before.sessionId}`);
    await run(client, threadId, 'Replacement');
    expect(fakeLog()).toContain(`thread/resume ${result.thread.sessionId}`);
  });
  test.each([0, 1])('failed file restoration discards only the prepared fork without cutting the thread (warm minutes %s)', async warmProcessMinutes => {
    const client = await startCore({ warmProcessMinutes }); const threadId = await codexThread(client);
    await run(client, threadId, 'First'); await run(client, threadId, 'Second');
    // Cold source teardown is asynchronous; a retained warm source owns its
    // lease throughout the failed rewind. Neither belongs to the setup fork.
    // Windows trace exit and the child exit callback release these resources
    // separately, so observing one does not prove the other was released.
    if (warmProcessMinutes === 0) await waitFor(() => harness!.core.procs.liveCount(threadId) === 0
      && harness!.core.providers.installs.leaseCount('codex-fake') === 0);
    const sourcePids = harness!.core.procs.liveOf(threadId).map(process => process.pid);
    const sourceLeases = harness!.core.providers.installs.leaseCount('codex-fake');
    expect(sourcePids).toHaveLength(warmProcessMinutes === 0 ? 0 : 1);
    expect(sourceLeases).toBe(sourcePids.length);
    const before = harness!.core.threads.get(threadId);
    const secondPrompt = before.messages.filter(message => message.role === 'user')[1]!;
    const restore = spyOn(harness!.core.threads.codeCheckpoints, 'rewind').mockRejectedValue(new Error('files changed externally'));
    try { expect(await thrown(harness!.core.threads.rewind(threadId, secondPrompt.id))).toThrow('files changed externally'); }
    finally { restore.mockRestore(); }
    expect({ ...harness!.core.threads.get(threadId), load: null }).toEqual({ ...before, load: null });
    expect(fakeLog()).toContain('thread/archive codex-fork-');
    expect(fakeLog()).not.toContain(`thread/archive ${before.sessionId}`);
    // Child exit releases the lease; Windows trace usage arrives separately.
    // Wait for both while preserving the retained source process and its lease.
    await waitFor(() => harness!.core.procs.liveCount(threadId) === sourcePids.length
      && harness!.core.providers.installs.leaseCount('codex-fake') === sourceLeases);
    expect(harness!.core.procs.liveOf(threadId).map(process => process.pid)).toEqual(sourcePids);
    expect(harness!.core.providers.installs.leaseCount('codex-fake')).toBe(sourceLeases);
  });
  test('rewinding first prompt stays fresh and does not call native fork', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    await run(client, threadId, 'First');
    const first = harness!.core.threads.get(threadId).messages[0]!;
    const result = await client.call('threads.rewind', { threadId, messageId: first.id });
    expect(result.session).toBe('seeded');
    expect(result.thread.sessionId).toBeNull();
    expect(result.thread.messages).toHaveLength(0);
    expect(fakeLog()).not.toContain('thread/fork ');
  });
  test('a retained point inside a completed native turn stays seeded', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    await run(client, threadId, 'First');
    const first = harness!.core.threads.get(threadId).messages[0]!;
    harness!.core.journal.putMessage({ ...first, id: 'mid-followup', createdAt: first.createdAt + 10 });
    harness!.core.journal.putMessage({ ...first, id: 'mid-final-reply', role: 'assistant', createdAt: first.createdAt + 20 });
    const result = await client.call('threads.rewind', { threadId, messageId: 'mid-followup' });
    expect(result.session).toBe('seeded');
    expect(result.thread.sessionId).toBeNull();
    expect(result.thread.messages).toHaveLength(2);
    expect(fakeLog()).not.toContain('thread/fork ');
  });
  test('native failure runs no file restoration and leaves all source records intact', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    await run(client, threadId, 'First'); await run(client, threadId, 'Second');
    const before = harness!.core.threads.get(threadId);
    const secondPrompt = before.messages.filter(message => message.role === 'user')[1]!;
    const restore = spyOn(harness!.core.threads.codeCheckpoints, 'rewind');
    process.env['CODEX_FAKE_FORK_ERROR'] = '1';
    try { expect(await thrown(harness!.core.threads.rewind(threadId, secondPrompt.id))).toThrow('native fork refused'); }
    finally { delete process.env['CODEX_FAKE_FORK_ERROR']; }
    expect(restore).not.toHaveBeenCalled(); restore.mockRestore();
    expect({ ...harness!.core.threads.get(threadId), load: null }).toEqual({ ...before, load: null });
  });

  test('source selection changed during file preparation rejects native commit and discards its fork', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    await run(client, threadId, 'First'); await run(client, threadId, 'Second');
    const before = harness!.core.threads.require(threadId);
    const messages = harness!.core.threads.get(threadId).messages;
    const secondPrompt = messages.filter(message => message.role === 'user')[1]!;
    const restore = spyOn(harness!.core.threads.codeCheckpoints, 'rewind').mockImplementation(async (_thread, _turns, _message, cut) => {
      harness!.core.journal.putThread({ ...before, selectionVersion: (before.selectionVersion ?? 0) + 1 });
      return cut({ status: 'unchanged', count: 0 });
    });
    try { expect(await thrown(harness!.core.threads.rewind(threadId, secondPrompt.id))).toThrow('changed while restoring files'); }
    finally { restore.mockRestore(); }
    expect(harness!.core.threads.get(threadId).messages).toEqual(messages);
    expect(harness!.core.threads.require(threadId).sessionId).toBe(before.sessionId);
    expect(fakeLog()).toContain('thread/archive codex-fork-');
    expect(fakeLog()).not.toContain(`thread/archive ${before.sessionId}`);
  });
  test('native capability discovery does not hydrate turn or message histories', async () => {
    const client = await startCore(); const threadId = await codexThread(client);
    await run(client, threadId, 'First');
    const thread = harness!.core.threads.require(threadId);
    const turns = spyOn(harness!.core.journal, 'listTurns').mockImplementation(() => { throw new Error('Unexpected full turn hydration'); });
    const messages = spyOn(harness!.core.journal, 'walkMessages').mockImplementation(() => { throw new Error('Unexpected transcript hydration'); });
    try {
      expect(harness!.core.threads.branching.nativeForkAvailable(thread)).toBe(true);
      expect(harness!.core.threads.branching.nativeRewindAvailable(thread)).toBe(true);
      expect(harness!.core.threads.branching.nativeForkAvailable({ ...thread, sessionGeneration: (thread.sessionGeneration ?? 0) + 1 })).toBe(false);
    } finally { turns.mockRestore(); messages.mockRestore(); }
  });

});

test('a read-only session on Windows leaves the Store off its PATH only when the Store holds its pwsh', () => {
  const store = 'C:\\Users\\Me\\AppData\\Local\\Microsoft\\WindowsApps';
  const env = { Path: `C:\\Windows\\system32;${store};${store}\\Microsoft.PowerShell_8wekyb3d8bbwe;C:\\Tools`, HOME: 'home' };
  expect(readOnlyEnv(env, 'win32', () => `${store}\\pwsh.exe`)).toEqual({ Path: 'C:\\Windows\\system32;C:\\Tools', HOME: 'home' });
  expect(readOnlyEnv(env, 'win32', () => 'C:\\Program Files\\PowerShell\\7\\pwsh.exe')).toBe(env);
  expect(readOnlyEnv(env, 'win32', () => null)).toBe(env);
  expect(readOnlyEnv(env, 'linux', () => `${store}\\pwsh.exe`)).toBe(env);
});
