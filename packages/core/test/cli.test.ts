import { afterEach, beforeEach, describe, expect, spyOn, test } from 'bun:test';
import { mkdirSync, readFileSync, renameSync, rmdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { AGENT_ENV, EXPERIMENT_STAGES, privateTerminalComposerId, RpcErrorCode, type ExperimentId, type FeatureStage, type Message } from '@boite/contracts';
import { placeLine, runCli, splitLine } from '../src/cli.ts';
import { parse } from '../src/cli-args.ts';
import { continuationInput } from '../src/continuation.ts';
import * as cwdCheck from '../src/threads/cwd.ts';
import type { CliIo } from '../src/cli.ts';
import { setDriver } from '../src/drivers/index.ts';
import type { TurnResult } from '../src/drivers/index.ts';
import { RpcFailure } from '../src/errors.ts';
import { echoThread, startTestCore, waitFor } from './harness.ts';
import { makeAgent } from './agent-fixture.ts';
import type { TestCore } from './harness.ts';
import { rejection, thrown } from './settle.ts';

let harness: TestCore;
let threadId: string;
let cwd: string;

interface Run {
  code: number;
  out: string;
  err: string;
}

async function boite(args: string[], env: Record<string, string> = {}): Promise<Run> {
  let out = '';
  let err = '';
  const io: CliIo = {
    out: (text) => {
      out += text;
    },
    err: (text) => {
      err += text;
    },
    env: {
      [AGENT_ENV.threadId]: threadId,
      [AGENT_ENV.coreUrl]: harness.url,
      [AGENT_ENV.token]: harness.core.agents.tokenFor(threadId),
      ...env,
    },
    cwd,
  };
  const code = await runCli(args, io);
  return { code, out, err };
}

function ownerBoite(args: string[]): Promise<Run> {
  return boite([...args, '--core', harness.url], {
    [AGENT_ENV.threadId]: '', [AGENT_ENV.token]: '', [AGENT_ENV.coreUrl]: '', BOITE_TOKEN: harness.token,
  });
}

beforeEach(async () => {
  harness = await startTestCore();
  const client = await harness.connect();
  ({ threadId } = await echoThread(harness, client));
  const thread = await client.call('threads.get', { threadId });
  cwd = thread.cwd;
  mkdirSync(join(cwd, 'src'), { recursive: true });
  writeFileSync(join(cwd, 'src', 'a.ts'), 'export const a = 1;\n');
});

afterEach(async () => {
  await harness.stop();
});

test('delegate spawn --project reaches the core from a mochi looking after several projects', async () => {
  const client = await harness.connect();
  const projects = await client.call('projects.list', {});
  const project = projects[0]!;
  const otherPath = join(harness.dataDir, 'other-project');
  mkdirSync(otherPath);
  const second = await client.call('projects.add', { path: otherPath, name: 'Other' });
  const bot = await makeAgent(harness, client, { projectIds: [project.id, second.id] });
  threadId = bot.threadId;
  await client.call('delegation.configure', { threadId, config: { enabled: true, paused: false, profiles: [], anyModel: true } });
  const run = await boite(['delegate', 'spawn', 'Inspect the project', '--project', project.name, '--json']);
  expect([run.err, run.code]).toEqual(['', 0]);
  expect(JSON.parse(run.out).thread).toMatchObject({ projectId: project.id, cwd: project.path, parentThreadId: threadId });
});

test('splits a trailing line off a path and leaves a drive letter alone', () => {
  expect(splitLine('src/a.ts:12')).toEqual({ path: 'src/a.ts', line: 12 });
  expect(splitLine('C:\\x\\a.ts')).toEqual({ path: 'C:\\x\\a.ts', line: undefined });
  expect(splitLine('C:\\x\\a.ts:3')).toEqual({ path: 'C:\\x\\a.ts', line: 3 });
});

test('server checks need no thread as owner and remain forbidden to thread agents', async () => {
  writeFileSync(join(harness.dataDir, 'core.json'), JSON.stringify({ port: harness.server.port, host: '127.0.0.1', token: harness.token }), { mode: 0o600 });
  let out = '';
  let err = '';
  const code = await runCli(['server', 'check', '--data-dir', harness.dataDir, '--json'], {
    cwd, env: {}, out: text => { out += text; }, err: text => { err += text; }
  });
  expect(code).toBe(0); expect(err).toBe('');
  expect(JSON.parse(out).currentVersion).toBe(harness.core.version);
  const agent = await boite(['server', 'update']);
  expect(agent.code).toBe(1); expect(agent.err).toContain('core.updateStatus');
});

test('owner thread new forwards explicit effort and speed, and refuses unavailable tiers', async () => {
  const provider = JSON.parse(readFileSync(join(import.meta.dir, '../src/providers/shipped/echo.json'), 'utf8'));
  provider.id = 'cli-echo';
  mkdirSync(join(harness.dataDir, 'providers'), { recursive: true });
  writeFileSync(join(harness.dataDir, 'providers', 'cli-echo.json'), JSON.stringify(provider));
  const owner = await harness.connect();
  expect((await owner.call('providers.reload', {})).rejected).toEqual([]);
  harness.core.providers.get('cli-echo')!.models[0]!.speeds = [{ id: 'fast', label: 'Fast' }];
  harness.core.accounts.ensureDefaults();
  const account = harness.core.accounts.list().find(row => row.providerId === 'cli-echo')!;
  const source = await owner.call('threads.create', { projectId: harness.core.threads.require(threadId).projectId!, providerId: 'cli-echo', accountId: account.id });
  const terminal = async (flags: string[]) => {
    let out = '', err = '';
    const code = await runCli(['thread', 'new', 'test', 'Plan the release', '--core', harness.url, '--thread', source.id, '--json', ...flags], {
      out: text => { out += text; }, err: text => { err += text; }, env: { BOITE_TOKEN: harness.token }, cwd,
    });
    return { code, out, err };
  };
  const created = await terminal(['--effort', 'low', '--speed', 'fast']);
  expect([created.code, created.err]).toEqual([0, '']);
  expect(JSON.parse(created.out).thread).toMatchObject({ effort: 'low', speed: 'fast' });
  const before = harness.core.journal.listThreads().length;
  const invalid = await terminal(['--speed', 'missing']);
  expect(invalid.code).toBe(1);
  expect(invalid.err).toContain('the model does not offer this speed');
  expect(harness.core.journal.listThreads()).toHaveLength(before);
  const remote = await terminal(['--machine', 'another']);
  expect(remote.err).toContain('from a terminal, reach that machine with --core');
});

test('threads commands discover, send and reply using the calling thread identity, and the old agents spelling still answers', async () => {
  const client = await harness.connect();
  const other = (await echoThread(harness, client, 'VM worker')).threadId;
  const config = { mode: 'brief' as const, resources: 'VM', remote: false, paused: false };
  harness.core.coordination.configure(threadId, config);
  harness.core.coordination.configure(other, config);
  const listed = await boite(['threads', '--json']);
  expect(listed.code).toBe(0);
  const contact = JSON.parse(listed.out).agents[0];
  expect(contact).toMatchObject({ status: 'idle', lastCompletedAt: null, projectArchived: false, paused: false });
  expect((await boite(['threads', 'list'])).out.match(/contacting an inactive thread is allowed but discouraged/g)).toHaveLength(1);
  // Bots' brains and the user's notes still say `boite agents list`: it answers the same, with nothing extra.
  const legacy = await boite(['agents', 'list', '--json']);
  expect([legacy.code, legacy.err, JSON.parse(legacy.out).agents]).toEqual([0, '', JSON.parse(listed.out).agents]);
  expect((await boite(['agents', 'inbox'])).code).toBe(0);
  const sent = await boite(['threads', 'send', `${contact.coreId}/${other}`, 'Can I restart?', '--json']);
  expect(sent.code).toBe(0);
  const letter = JSON.parse(sent.out);
  expect(letter.from.threadId).toBe(threadId);
  const incoming = await harness.core.coordination.send({ threadId: other, to: harness.core.coordination.get(threadId).self, text: 'Wait', replyTo: letter.id, requestId: 'reply' });
  const reply = await boite(['threads', 'reply', incoming.id, 'Understood', '--json']);
  expect(reply.code).toBe(0);
  expect(JSON.parse(reply.out).replyTo).toBe(incoming.id);
  expect((await boite(['threads', 'inbox'])).out).toContain(`<- from ${other}`);
  harness.core.coordination.pause(other);
  const warned = await boite(['threads', 'send', other, 'Another question']);
  expect(warned.code).toBe(0);
  expect(warned.out).toContain('coordination paused');
  const direct = await boite(['threads', 'send', `${contact.coreId}/${other}`, 'Direct address']);
  expect(direct.code).toBe(0);
  expect(direct.out).toContain('recipient activity is unknown');
});

test('the history a fresh session carries points at its own tool output, which threads read pages whole', async () => {
  const client = await harness.connect();
  const other = (await echoThread(harness, client, 'Neighbour')).threadId;
  // Past 4 KiB the output lives in part_blobs; past 16,000 characters the read pages it.
  const output = `first line\n${'x'.repeat(20_000)}\nlast line`;
  harness.core.journal.putMessage({ id: 'ran', threadId, turnId: 'history', role: 'assistant', state: 'complete', createdAt: Date.now(), parts: [{ type: 'tool', toolId: 'call-big', name: 'Bash', input: {}, status: 'done', output }] });
  const { prompt } = continuationInput(harness.core.journal, threadId, null, { prompt: 'Go on', attachments: [] }, harness.core.providers.require('echo'));
  const command = /read it whole with: boite (threads read \S+ --entry ran --tool call-big)\.\]/.exec(prompt)?.[1];
  expect(command).toBe(`threads read ${threadId} --entry ran --tool call-big`);
  // With coordination off too: the thread reads nothing but its own journal.
  const config = harness.core.coordination.config(threadId);
  harness.core.coordination.configure(threadId, { ...config, mode: 'off' });
  // So does a message the history left out, which it names by id.
  harness.core.journal.putMessage({ id: 'left-out', threadId, turnId: 'history', role: 'user', state: 'complete', createdAt: Date.now() - 1, parts: [{ type: 'text', text: 'an exchange the history left out' }] });
  expect((await boite(['threads', 'read', threadId, '--entry', 'left-out'])).out).toContain('user: [characters 0 to 32 of 32]\n    an exchange the history left out');
  const first = await boite(command!.split(' '));
  expect(first.code).toBe(0);
  expect(first.out).toContain('assistant: [tools: Bash] [characters 0 to 16000 of 20021]\n    first line\n    xxx');
  const rest = /the rest: boite (threads read \S+ --entry ran --tool call-big --offset 16000)\)/.exec(first.out)?.[1];
  expect(rest).toBe(`threads read ${threadId} --entry ran --tool call-big --offset 16000`);
  const second = await boite(rest!.split(' '));
  expect(second.out).toContain('[characters 16000 to 20021 of 20021]');
  expect(second.out).toContain('xxx\n    last line');
  expect(second.out).not.toContain('the rest:');
  // The older `agents` name of the command takes the same flags.
  expect((await boite(['agents', 'read', threadId, '--entry', 'ran', '--tool', 'call-big', '--offset', '20000'])).out).toContain('[characters 20000 to 20021 of 20021]');
  // Another thread's tool output stays unread, its own text still reads.
  harness.core.coordination.configure(threadId, config);
  harness.core.journal.putMessage({ id: 'theirs', threadId: other, turnId: 'history', role: 'assistant', state: 'complete', createdAt: Date.now(), parts: [{ type: 'tool', toolId: 'call-1', name: 'Bash', input: {}, status: 'done', output: 'private' }] });
  const refused = await boite(['threads', 'read', other, '--entry', 'theirs', '--tool', 'call-1']);
  expect(refused.code).not.toBe(0);
  expect(refused.err).toContain('a thread reads only its own tool output');
  expect((await boite(['threads', 'read', threadId, '--entry', 'ran', '--tool', 'missing'])).err).toContain('tool: missing is not a tool call of entry ran');
});

test('threads reach each other by a short address, find by chat, read and wait for an answer', async () => {
  const client = await harness.connect();
  const other = (await echoThread(harness, client, 'VM worker')).threadId;
  harness.core.journal.putMessage({ id: 'said', threadId: other, turnId: 'history', role: 'user', state: 'complete', createdAt: Date.now(), parts: [{ type: 'text', text: 'the staging database keeps timing out' }] });
  const listed = await boite(['threads', 'list']);
  expect(listed.out).toContain(`${other}  "VM worker"`);
  const found = await boite(['threads', 'find', 'staging', 'timing']);
  expect(found.out).toContain(other);
  expect(found.out).toContain('> the staging database keeps timing out');
  const read = await boite(['threads', 'read', other, '--last', '5']);
  expect(read.out).toContain('user:\n    the staging database keeps timing out');
  // A cut entry prints the command that reads its rest, and running it does.
  const report = `${'r'.repeat(500)}the rest of the report`;
  harness.core.journal.putMessage({ id: 'report', threadId: other, turnId: 'history', role: 'assistant', state: 'complete', createdAt: Date.now() + 1, parts: [{ type: 'text', text: report }] });
  const cut = await boite(['threads', 'read', other, '--last', '1']);
  const command = /the rest: boite (threads read \S+ --entry report --offset 500)\)/.exec(cut.out)?.[1];
  expect(command).toBe(`threads read ${other} --entry report --offset 500`);
  const rest = await boite(command!.split(' '));
  expect(rest.out).toContain('[characters 500 to 522 of 522]\n    the rest of the report');
  // An id another machine chose is printed as one shell word, so the hint cannot run anything else.
  harness.core.journal.putMessage({ id: "x'; touch pwned; '", threadId: other, turnId: 'history', role: 'assistant', state: 'complete', createdAt: Date.now() + 2, parts: [{ type: 'text', text: report }] });
  expect((await boite(['threads', 'read', other, '--last', '1'])).out).toContain(`--entry 'x'\\''; touch pwned; '\\''' --offset 500)`);
  const self = harness.core.coordination.get(threadId).self;
  // The answer goes out once the CLI waits for it: one that came first would wake this idle thread
  // with a turn instead. The CLI reaches its wait late here, as it did on a loaded macOS runner.
  const coordination = harness.core.coordination;
  const wait = coordination.wait.bind(coordination);
  let waiting = false;
  const late = spyOn(coordination, 'wait').mockImplementation(async (...args) => {
    await Bun.sleep(500);
    const result = wait(...args);
    waiting = true;
    return result;
  });
  const answering = waitFor(() => waiting, 10_000).then(() => coordination.send({ threadId: other, to: self, text: 'Restart it, I am done.', requestId: 'answer' }));
  const sent = await boite(['threads', 'send', other, 'May I restart staging?', '--wait', '--timeout', '10']);
  await answering;
  late.mockRestore();
  expect(sent.code).toBe(0);
  expect(sent.out).toContain('Restart it, I am done.');
  expect((await boite(['threads', 'log', other])).out).toContain('-> to');
  expect((await boite(['threads', 'send', 'thr_nobody', 'hi'])).err).toContain('no reachable thread has this address');
});

test('a send retried with the same --request-id is the same letter, and without it a new one', async () => {
  const client = await harness.connect();
  const other = (await echoThread(harness, client, 'VM worker')).threadId;
  const config = { mode: 'brief' as const, resources: 'VM', remote: false, paused: false };
  harness.core.coordination.configure(threadId, config);
  harness.core.coordination.configure(other, config);
  const contact = JSON.parse((await boite(['threads', '--json'])).out).agents[0];
  const args = ['threads', 'send', `${contact.coreId}/${other}`, 'Can I restart?', '--request-id', 'cli_send_retry_001', '--json'];
  const first = await boite(args);
  expect(first.code).toBe(0);
  const again = await boite(args);
  expect(again.code).toBe(0);
  expect(JSON.parse(again.out).id).toBe(JSON.parse(first.out).id);
  const fresh = await boite(['threads', 'send', `${contact.coreId}/${other}`, 'Can I restart?', '--json']);
  expect(JSON.parse(fresh.out).id).not.toBe(JSON.parse(first.out).id);
  const received = harness.core.journal.db.query('SELECT COUNT(*) AS n FROM coordination_letters WHERE thread_id = ?').get(other) as { n: number };
  expect(received.n).toBe(2);
});

test('a mochi reads its memory, notes facts, keeps its routines and its desk from its own thread, under mochi or the old bot and agent', async () => {
  const client = await harness.connect();
  const worker = threadId;
  const project = harness.core.threads.require(worker).projectId!;
  const { agent, threadId: own } = await makeAgent(harness, client, { projectIds: [project] });
  threadId = own;
  cwd = harness.core.threads.require(own).cwd;
  const noted = await boite(['mochi', 'remember', 'Keep', 'prototypes', 'small.', '--json']);
  expect(noted.code).toBe(0);
  expect(JSON.parse(noted.out).noted).toBe('Keep prototypes small.');
  expect(JSON.parse((await boite(['mochi', 'memory', '--json'])).out).text).toContain('Keep prototypes small.');
  // The old spellings, as mochis' brains still write them.
  expect(JSON.parse((await boite(['bot', 'memory', '--json'])).out).text).toContain('Keep prototypes small.');
  expect(JSON.parse((await boite(['agent', 'memory', '--json'])).out).text).toContain('Keep prototypes small.');
  // --replace and --section are remember's own, wherever they stand, under every name.
  const replaced = await boite(['mochi', 'remember', '--replace', 'Keep prototypes', 'Keep', 'prototypes', 'tiny.', '--json']);
  expect(JSON.parse(replaced.out)).toMatchObject({ noted: 'Keep prototypes tiny.', replaced: 'Keep prototypes' });
  expect(JSON.parse((await boite(['bot', 'remember', 'Lone', 'fact', '--section', 'People', '--json'])).out)).toMatchObject({ section: 'no heading "People": noted at the end' });
  const missing = await boite(['agent', 'remember', '--replace', 'Nobody', 'x']);
  expect(missing.code).not.toBe(0);
  expect(missing.err).toContain('no line of MEMORY.md starts with "Nobody"');
  expect((await boite(['mochi', 'remember', 'x', '--section'])).err).toContain('--section needs a value');
  expect(JSON.parse((await boite(['mochi', 'memory', '--json'])).out).text).toMatch(/^- \d{4}-\d{2}-\d{2} Keep prototypes tiny\.\n- \d{4}-\d{2}-\d{2} Lone fact\n$/);

  const scheduled = await boite(['bot', 'schedule', JSON.stringify({ name: 'Morning', prompt: 'Read the news', schedule: { kind: 'interval', everyMinutes: 60 } }), '--json']);
  expect(scheduled.code).toBe(0);
  const routine = JSON.parse(scheduled.out) as { id: string; agentId: string };
  expect(routine.agentId).toBe(agent.id);
  const renamed = await boite(['bot', 'schedule', JSON.stringify({ id: routine.id, name: 'Early', prompt: 'Read the news', schedule: { kind: 'interval', everyMinutes: 30 } }), '--json']);
  expect(JSON.parse(renamed.out)).toMatchObject({ id: routine.id, name: 'Early', schedule: { everyMinutes: 30 } });
  expect((JSON.parse((await boite(['bot', 'routines', '--json'])).out) as { id: string }[]).map(r => r.id)).toEqual([routine.id]);
  expect((await boite(['bot', 'unschedule', routine.id])).code).toBe(0);
  expect(harness.core.workforce.records.list('routine')).toEqual([]);

  expect((await boite(['bot', 'watch', worker])).code).toBe(0);
  expect((await client.call('agents.snapshot', {})).watches.map(w => w.threadId)).toEqual([worker]);
  expect((await boite(['bot', 'unwatch', worker])).code).toBe(0);
  expect((await client.call('agents.snapshot', {})).watches).toEqual([]);
  mkdirSync(join(harness.dataDir, 'elsewhere'), { recursive: true });
  const elsewhere = await client.call('projects.add', { path: join(harness.dataDir, 'elsewhere'), name: 'Elsewhere' });
  const outside = await client.call('threads.create', { projectId: elsewhere.id, providerId: 'echo', accountId: harness.core.threads.require(worker).accountId, title: 'Outside' });
  expect((await boite(['bot', 'watch', outside.id])).code).toBe(0);
  expect((await client.call('agents.snapshot', {})).watches.map(w => w.threadId)).toEqual([outside.id]);
  expect((await boite(['bot', 'inbox'])).err).toContain('mochi expects memory, remember, recall, open, tidy, routines, checkpoints, triggers, trigger, untrigger, trigger-test, mail, notice, schedule, unschedule, watch, unwatch or new-session');
  // An ordinary thread is no agent's.
  threadId = worker;
  expect((await boite(['bot', 'routines'])).err).toContain("no mochi's thread");
  // Its help reads no mochi: an ordinary thread, a delegated child, reads it too.
  for (const args of [['mochi', 'help'], ['bot', 'help'], ['mochi']]) {
    const help = await boite(args);
    expect([help.code, help.err]).toEqual([0, '']);
    expect(help.out).toContain('mochi remember <fact>');
  }
  expect(JSON.parse((await boite(['mochi', 'help', '--json'])).out).help).toContain('mochi routines');
  // The Mail commands' detail has its own help, out of the general one.
  for (const args of [['mochi', 'mail', 'help'], ['help', 'mochi', 'mail'], ['bot', 'mail', '--help']]) {
    const mail = await boite(args);
    expect([mail.code, mail.err]).toEqual([0, '']);
    expect(mail.out).toContain('boite mochi mail client <mailbox-id> [<download-id>]');
  }
});

test('a mochi is free to act from its own thread: it reaches threads, asks, draws, attaches, delegates and plans like any thread', async () => {
  const client = await harness.connect();
  const worker = threadId;
  const { threadId: own } = await makeAgent(harness, client, { projectIds: [harness.core.threads.require(worker).projectId!] });
  threadId = own;
  cwd = harness.core.threads.require(own).cwd;
  mkdirSync(cwd, { recursive: true });
  // Its communication starts on, so it finds and messages threads without the owner turning it on.
  expect(harness.core.coordination.config(own)).toMatchObject({ mode: 'brief', remote: true, paused: false });
  harness.core.journal.putMessage({ id: 'said-bot', threadId: worker, turnId: 'history', role: 'user', state: 'complete', createdAt: Date.now(), parts: [{ type: 'text', text: 'the nightly build is red' }] });
  const found = await boite(['threads', 'find', 'nightly']);
  expect([found.code, found.err]).toEqual([0, '']);
  expect(found.out).toContain(worker);
  const sent = await boite(['threads', 'send', worker, 'Is it fixed?', '--json']);
  expect([sent.code, sent.err]).toEqual([0, '']);
  expect(JSON.parse(sent.out).from.threadId).toBe(own);
  const asked = await boite(['ask', 'Ship it?', 'yes', 'no']);
  expect([asked.code, asked.err]).toEqual([0, '']);
  writeFileSync(join(cwd, 'note.md'), '# Note\n');
  const attached = await boite(['attach', 'note.md']);
  expect([attached.code, attached.err]).toEqual([0, '']);
  writeFileSync(join(cwd, 'page.html'), '<!doctype html><title>Page</title><p>Hello</p>');
  const drawn = await boite(['view', 'page.html']);
  expect([drawn.code, drawn.err]).toEqual([0, '']);
  for (const command of [['delegate', 'list'], ['workflow', 'check', '{"name":"x","steps":[{"id":"a","task":"t"}]}'], ['browser', 'help'], ['pr', 'list'], ['threads'], ['settings', 'bot']]) {
    const run = await boite(command);
    expect([command.join(' '), run.code, run.err]).toEqual([command.join(' '), 0, '']);
  }
});

test('a question keeps its line breaks, from the command to what it reads back', async () => {
  const text = 'Which bike?\n\nThere are **2** left:\n1. The red one\n2. The blue one';
  await (await harness.connect()).call('turns.start', { threadId, prompt: 'hello [sleep:500]' });
  expect((await boite(['ask', text])).code).toBe(0);
  expect((await boite(['ask', 'list'])).out).toContain(text);
});

describe('usage', () => {
  test('a bare call and a bad flag exit 2, help exits 0', async () => {
    const bare = await boite([]);
    expect(bare.code).toBe(2);
    expect(bare.err).toContain('usage: boite');
    const flag = await boite(['where', '--nope']);
    expect(flag.code).toBe(2);
    expect(flag.err).toContain('unknown flag --nope');
    const missing = await boite(['where', '--request-id', '--json']);
    expect(missing.code).toBe(2);
    expect(missing.err).toContain('--request-id needs a value');
    for (const command of ['unknown', 'constructor', 'toString', '__proto__']) {
      const unknown = await boite([command]);
      expect(unknown.code).toBe(2);
      expect(unknown.err).toContain(`unknown command ${command}`);
      expect(unknown.out).toBe('');
    }
    for (const flag of ['--timeout', '--last', '--before']) {
      const invalid = await boite(['where', flag, '-1']);
      expect(invalid.code).toBe(2);
      expect(invalid.err).toContain(`${flag} needs a number, got -1`);
    }
    const help = await boite(['help']);
    expect(help.code).toBe(0);
    expect(help.err).toContain('usage: boite');
    expect(help.err).toContain('projects recoveries');
    expect(help.err).toContain('proof <output-line> <unchecked> [capture]');
    expect(help.err).toContain('mochi new-session');
    expect(help.err).not.toMatch(/^\s*team\s/m);
    // The mochi card keys notify, watch and morningBrief take one more line; mochi recall, the notebook flags, mochi open and mochi tidy a few; thread recover two;
    // a mochi's decision card (ask --decide) takes five (371 bytes); a mochi's own triggers and its Mail commands, whose detail is in boite mochi mail help, six (399 bytes);
    // changing a workflow on its way (workflow edit|skip|continue, detailed in boite workflow help) one (42 bytes);
    // the project categories two (132 bytes), whose arguments the category command's usage error names;
    // a mochi's notice to the outside agents of its remote accesses two (112 bytes).
    expect(Buffer.byteLength(help.err)).toBeLessThanOrEqual(21_200);
    expect(help.err).not.toContain('mochi mail client');
    expect(help.out).toBe('');
    // Help names bots and threads; the old spellings still run but are not shown.
    for (const shown of ['threads find <words>', 'send <to> <text>', 'mochi remember <fact>', 'settings mochi request', 'threads [list] [--project <p>] [--archived]']) expect(help.err).toContain(shown);
    for (const hidden of ['agents list', 'agents send', 'agent remember', 'settings agent', '--agent <name>', 'threads send', 'threads reply', 'delegate send']) expect(help.err).not.toContain(hidden);
    // A lone help after a command is the same request, never a question titled "help".
    const ask = await boite(['ask', 'help']);
    expect(ask.code).toBe(0);
    expect(ask.out).toContain('boite ask <question>');
    expect(ask.out).not.toContain('delegate spawn');
    const client = await harness.connect();
    expect(await client.call('questions.list', { threadId })).toEqual([]);
  });

  test('command help works in every spelling and JSON without a core', async () => {
    for (const command of ['ask', 'thread', 'delegate', 'task', 'todo', 'settings', 'where', 'workflow', 'window', 'logs', 'secret', 'mochi', 'report', 'incidents']) {
      const env = { [AGENT_ENV.threadId]: '', [AGENT_ENV.coreUrl]: '', [AGENT_ENV.token]: '' };
      const forms = [[command, 'help'], [command, '--help'], ['help', command]];
      const results = await Promise.all(forms.map(args => boite([...args, '--json', '--core', 'http://127.0.0.1:1'], env)));
      for (const [i, result] of results.entries()) expect([result.code, result.err], forms[i]!.join(' ')).toEqual([0, '']);
      expect(new Set(results.map(result => JSON.parse(result.out).help)).size).toBe(1);
      expect(JSON.parse(results[0]!.out).help).toBeString();
      if (command === 'report' || command === 'incidents') {
        expect(JSON.parse(results[0]!.out).help).toContain('boite incidents resolve <n> --why <text>');
      }
    }
    // A lone help where a brief goes asks for the help: it never starts a child or a thread working on "help".
    const offline = { [AGENT_ENV.threadId]: '', [AGENT_ENV.coreUrl]: '', [AGENT_ENV.token]: '' };
    const helpOf = async (args: string[]): Promise<string> => {
      const result = await boite([...args, '--json', '--core', 'http://127.0.0.1:1'], offline);
      expect([result.code, result.err], args.join(' ')).toEqual([0, '']);
      return JSON.parse(result.out).help as string;
    };
    const delegateHelp = await helpOf(['delegate', 'help']);
    for (const args of [['delegate', 'spawn', 'help'], ['delegate', 'spawn', '-h'], ['delegate', 'spawn', '--help'], ['delegate', 'spawn']]) {
      expect(await helpOf(args), args.join(' ')).toBe(delegateHelp);
    }
    const threadHelp = await helpOf(['thread', 'help']);
    for (const args of [['thread', 'new', 'help'], ['thread', 'new', 'boite', 'help']]) expect(await helpOf(args), args.join(' ')).toBe(threadHelp);
    expect(await helpOf(['workflow', 'run', 'help'])).toBe(await helpOf(['workflow', 'help']));
    expect(await helpOf(['delegate', 'council', 'help'])).toBe(await helpOf(['delegate', 'council', '--help']));
    expect(parse(['delegate', 'spawn', '--', 'help']).help).toBeUndefined();
    const client = await harness.connect();
    const finished = client.next('turn.finished', turn => turn.threadId === threadId);
    await client.call('turns.start', { threadId, prompt: 'hello' });
    await finished;
    const literal = await boite(['ask', '--', 'help']);
    expect([literal.code, literal.err]).toEqual([0, '']);
    expect(await client.call('questions.list', { threadId })).toMatchObject([{ text: 'help' }]);
  });

  test('allow and deny help and flag hints name their own command without a core', async () => {
    const env = { [AGENT_ENV.threadId]: '', [AGENT_ENV.coreUrl]: '', [AGENT_ENV.token]: '' };
    for (const command of ['allow', 'deny']) {
      const synopsis = `boite ${command} <id> <request-id>`;
      for (const form of [[command, '--help'], [command, 'help'], ['help', command]]) {
        const result = await boite([...form, '--core', 'http://127.0.0.1:1'], env);
        expect([form.join(' '), result.code, result.err]).toEqual([form.join(' '), 0, '']);
        expect(result.out.startsWith(synopsis + ' ')).toBe(true);
        expect(result.out).not.toContain('allow|deny');
        expect(result.out).not.toContain('need no --thread');
      }
      const hint = await boite([command, '--nope', '--core', 'http://127.0.0.1:1'], env);
      expect(hint.code).toBe(2);
      expect(hint.err).toBe(`unknown flag --nope\nusage: ${synopsis}\nSee boite ${command} help.\n`);
    }
  });

  test('a usage error names the synopsis of its own action, or only the command help', async () => {
    const offline = { [AGENT_ENV.threadId]: '', [AGENT_ENV.coreUrl]: '', [AGENT_ENV.token]: '' };
    const cases: [string[], Record<string, string>, string, string][] = [
      // Refused while parsing, so offline.
      [['delegate', 'result', '--limit', '20000', '--core', 'http://127.0.0.1:1'], offline, '--limit needs an integer from 1 to 16000', 'boite delegate result <child> <turn> [offset] [--limit <characters>]'],
      [['thread', 'restore', '--bad', '--core', 'http://127.0.0.1:1'], offline, 'unknown flag --bad', 'boite thread restore <id>'],
      // Refused by the command once connected.
      [['settings', 'open', 'accounts', 'extra', '--why', 'a login'], {}, 'settings open takes one page, with an optional #card', 'boite settings open <page>[#<card>] --why <text>'],
    ];
    for (const [args, env, message, synopsis] of cases) {
      const result = await boite(args, env);
      const command = synopsis.split(' ')[1];
      expect([args.join(' '), result.code, result.err]).toEqual([args.join(' '), 2, `${message}\nusage: ${synopsis}\nSee boite ${command} help.\n`]);
    }
    // No action, or one the manual does not know: the command's help, never another action's synopsis.
    for (const args of [['delegate', '--limit', '20000'], ['thread', 'frob', '--bad']]) {
      const result = await boite([...args, '--core', 'http://127.0.0.1:1'], offline);
      expect(result.code).toBe(2);
      expect(result.err).toEndWith(`\nusage: boite ${args[0]} <action> [args] [--json]\nSee boite ${args[0]} help.\n`);
    }
  });

  test('desktop subcommand help needs no connection and never launches a program', async () => {
    for (const action of ['run', 'snapshot']) {
      const result = await boite(['--json', 'desktop', action, '--help'], { [AGENT_ENV.threadId]: '', [AGENT_ENV.coreUrl]: '', [AGENT_ENV.token]: '' });
      expect([result.code, result.err]).toEqual([0, '']);
      expect(JSON.parse(result.out).help).toContain('boite desktop');
    }
    const launch = spyOn(harness.core.desktops, 'run').mockRejectedValue(new Error('must not launch'));
    try {
      expect((await boite(['desktop', 'run', '--help'])).code).toBe(0);
      expect(launch).not.toHaveBeenCalled();
    } finally { launch.mockRestore(); }
    expect(parse(['desktop', 'run', 'app', '--help']).positional).toEqual(['desktop', 'run', 'app', '--help']);
    expect(parse(['desktop', 'type', '@e1', '--', '--help']).help).toBeUndefined();
  });

  test('a plugin command receives its own help operands', () => {
    for (const operand of ['help', '--help']) {
      const parsed = parse(['example-plugin-command', operand]);
      expect(parsed.positional).toEqual(['example-plugin-command', operand]);
      expect(parsed.help).toBeUndefined();
    }
  });

  test('outside a thread it says which variable is missing', async () => {
    const run = await boite(['where'], { [AGENT_ENV.threadId]: '' });
    expect(run.code).toBe(1);
    expect(run.err).toContain(AGENT_ENV.threadId);
  });
});

test('workflow show reports state and opens only the explicitly selected result', async () => {
  const client = await harness.connect();
  const run = await client.call('workflows.start', { threadId, requestId: 'cli-show', plan: {
    name: 'Probe', steps: [{ id: 'first', task: 'First workflow brief.' }, { id: 'second', task: 'Second workflow brief.' }],
  } });
  await waitFor(() => harness.core.workflows.get(threadId, run.id).status === 'done');
  const brief = await boite(['workflow', 'show', run.id, '--json']);
  expect([brief.code, brief.err]).toEqual([0, '']);
  const shown = JSON.parse(brief.out);
  expect(shown).not.toHaveProperty('plan');
  expect(shown.nodes.map((node: { instances: unknown[] }) => node.instances)).toMatchObject([[{ key: 'first', status: 'done' }], [{ key: 'second', status: 'done' }]]);
  expect(shown.nodes[0].instances[0]).not.toHaveProperty('result');
  const list = JSON.parse((await boite(['workflow', 'list', '--json'])).out);
  expect(list).toMatchObject([{ id: run.id, name: 'Probe', status: 'done' }]);
  expect(list[0]).not.toHaveProperty('plan');
  expect(list[0]).not.toHaveProperty('nodes');
  const selected = JSON.parse((await boite(['workflow', 'show', run.id, 'first', '--json'])).out);
  expect(selected.nodes).toHaveLength(1);
  expect(selected.nodes[0].instances[0].result).toContain('First workflow brief.');
  const details = JSON.parse((await boite(['workflow', 'show', run.id, '--details', '--json'])).out);
  expect(details.nodes).toHaveLength(2);
  expect(details.plan.name).toBe('Probe');
  // `status` is the verb agents guess: the same command.
  const status = await boite(['workflow', 'status', run.id, '--json']);
  expect([status.code, status.err, JSON.parse(status.out)]).toEqual([0, '', shown]);
  expect(JSON.parse((await boite(['workflow', 'status', run.id, '--details', '--json'])).out)).toEqual(details);
});

test('guessed commands name the right one in one line', async () => {
  const full = await boite(['thread', 'show', threadId, '--full']);
  expect([full.code, full.out, full.err]).toEqual([2, '', 'thread show has no --full; read the whole conversation with boite threads read <thread>\n']);
  for (const args of [['council', 'Which cache is right?'], ['help', 'council']]) {
    const council = await boite(args);
    expect([args.join(' '), council.code, council.out, council.err]).toEqual([args.join(' '), 2, '', 'unknown command council: it is boite delegate council <request>\n']);
  }
});

describe('proof', () => {
  const tool = (id: string, turnId: string, command: string, output: string) => harness.core.journal.putMessage({
    id, threadId, turnId, role: 'assistant', state: 'complete', createdAt: Date.now(),
    parts: [{ type: 'tool', toolId: `call-${id}`, name: 'Bash', input: { command }, status: 'done', output }],
  });
  const cited = (out: string) => (JSON.parse(out) as Message).parts.flatMap(part => part.type === 'text' && part.proof ? [part.proofSource?.messageId] : []);

  beforeEach(async () => {
    const client = await harness.connect();
    const finished = client.next('turn.finished', turn => turn.threadId === threadId);
    const turn = await client.call('turns.start', { threadId, prompt: 'hello' });
    await finished;
    tool('older', turn.id, 'bun test', 'bun test v1\n 12 pass, 0 fail\n');
    tool('newer', turn.id, 'bun test a.test.ts', ' 12 pass, 0 fail\nRan 12 tests');
    tool('other', turn.id, 'git status', 'nothing to commit');
    tool('single', turn.id, 'bun run check', 'PASS');
  });

  test('without a message ID it cites the newest output holding the line', async () => {
    const run = await boite(['proof', ' 12 pass, 0 fail ', 'Windows unchecked.', '--json']);
    expect([run.code, run.err]).toEqual([0, '']);
    expect(cited(run.out)).toEqual(['newer']);
    expect((JSON.parse(run.out) as Message).parts[0]).toMatchObject({ type: 'text', text: '```\nbun test a.test.ts\n12 pass, 0 fail\n```\n\nWindows unchecked.' });
    // A first word that is no message of this thread is the line, and the third word the capture.
    const captured = await boite(['proof', 'nothing to commit', 'Windows unchecked.', 'src/a.ts', '--json']);
    expect([captured.code, captured.err]).toEqual([0, '']);
    expect(cited(captured.out)).toEqual(['other']);
    expect((JSON.parse(captured.out) as Message).parts.some(part => part.type === 'file' && part.source === 'src/a.ts')).toBe(true);
  });

  test('a one-word line with a capture is retried as the line once the core finds no such message', async () => {
    const run = await boite(['proof', 'PASS', 'Windows unchecked.', 'src/a.ts', '--json']);
    expect([run.code, run.err]).toEqual([0, '']);
    expect(cited(run.out)).toEqual(['single']);
    expect((JSON.parse(run.out) as Message).parts.some(part => part.type === 'file' && part.source === 'src/a.ts')).toBe(true);
  });

  test('the older form still names its message', async () => {
    const run = await boite(['proof', 'older', '12 pass, 0 fail', 'Windows unchecked.', '--json']);
    expect([run.code, run.err]).toEqual([0, '']);
    expect(cited(run.out)).toEqual(['older']);
    const wrong = await boite(['proof', 'older', 'Ran 12 tests', 'Windows unchecked.']);
    expect([wrong.code, wrong.err]).toEqual([1, 'error: artifacts.prove.line: expected a line from exactly one completed command in this message\n']);
  });

  test('a line no command printed fails naming what was searched', async () => {
    const run = await boite(['proof', '13 pass', 'Windows unchecked.']);
    expect(run.code).toBe(1);
    expect(run.err).toStartWith('error: artifacts.prove.line: no tool output of this thread has the line "13 pass"');
    // Part of a line is no line: "0 fail" is not proved by "10 fail".
    const part = await boite(['proof', '0 fail', 'Windows unchecked.']);
    expect(part.err).toStartWith('error: artifacts.prove.line: no tool output of this thread has the line "0 fail"');
    const usage = await boite(['proof', 'just a line']);
    expect([usage.code, usage.err.split('\n')[0]]).toEqual([2, 'boite proof <output-line> <unchecked> [capture]']);
  });
});

describe('where', () => {
  test('prints the thread in key: value lines', async () => {
    const run = await boite(['where']);
    expect(run.code).toBe(0);
    expect(run.err).toBe('');
    const lines = run.out.trimEnd().split('\n');
    expect(lines[0]).toBe(`thread: ${threadId}`);
    expect(lines).toContain(`cwd: ${cwd}`);
    expect(lines.some((line) => line.startsWith('agent: echo'))).toBe(true);
  });

  test('--json prints the raw result', async () => {
    const run = await boite(['where', '--json']);
    expect(run.code).toBe(0);
    expect(JSON.parse(run.out)).toMatchObject({ threadId, cwd });
    const flags = await boite(['where', '--json', '--multiple', '--worktree', '--wait', '--timeout', '12', '--last', '4', '--before', '3']);
    expect(flags.code).toBe(0);
    expect(JSON.parse(flags.out)).toMatchObject({ threadId, cwd });
  });
});

test('projects add names a relative folder, respects agent permissions and retries without a duplicate', async () => {
  const folder = join(cwd, 'CLI folder');
  mkdirSync(folder);
  harness.core.coordination.configure(threadId, { mode: 'off', resources: 'CLI integration', remote: false, paused: false });
  const refused = await boite(['projects', 'add', 'CLI', 'folder', '--name', 'CLI project', '--json']);
  expect(refused.code).toBe(1);
  expect(refused.err).toContain('communication is off');
  expect(harness.core.projects.registered(folder)).toBeNull();

  harness.core.coordination.configure(threadId, { mode: 'brief', resources: 'CLI integration', remote: true, paused: false });
  const added = await boite(['projects', 'add', 'CLI', 'folder', '--name', 'CLI project', '--json']);
  expect(added.code).toBe(0);
  expect(added.err).toBe('');
  const project = JSON.parse(added.out);
  expect(project).toMatchObject({ name: 'CLI project', path: folder, added: true, current: false });
  const listed = await boite(['projects', '--json']);
  expect(listed.code).toBe(0);
  expect(JSON.parse(listed.out).filter((row: { id: string }) => row.id === project.id)).toHaveLength(1);

  harness.core.coordination.configure(threadId, { mode: 'off', resources: 'CLI integration', remote: false, paused: false });
  const again = await boite(['projects', 'add', 'CLI folder', '--name', 'A different name']);
  expect(again.code).toBe(0);
  expect(again.out).toContain('Already a project; nothing changed.');
  expect(harness.core.projects.registered(folder)).toMatchObject({ id: project.id, name: 'CLI project' });
  for (const args of [['projects', 'remove'], ['projects', 'add'], ['projects', 'add', 'CLI folder', '--name', '--json']]) {
    expect((await boite(args)).code).toBe(2);
  }
  const help = await boite(['help']);
  expect(help.err).toContain('projects add <folder>');
  expect(help.err).toContain('--name <name>');
});

describe('panel', () => {
  test('show reaches a subscribed client with the relative path and the line', async () => {
    const watcher = await harness.connect();
    await watcher.call('threads.subscribe', { threadId });
    const requested = watcher.next('panel.requested');
    const run = await boite(['show', 'src/a.ts:2']);
    expect(run.code).toBe(0);
    expect(run.out).toBe('shown: yes\n');
    const event = await requested;
    expect(event.threadId).toBe(threadId);
    expect(event.surface).toEqual({ kind: 'file', path: 'src/a.ts', line: 2 });
  });

  test('a file that does not exist is refused by name', async () => {
    const run = await boite(['show', 'src/missing.ts']);
    expect(run.code).toBe(1);
    expect(run.err).toContain('missing.ts');
  });

  test('nobody watching is said, not hidden', async () => {
    const run = await boite(['open', 'tasks']);
    expect(run.code).toBe(0);
    expect(run.out.startsWith('shown: no')).toBe(true);
  });

  test('browse refuses anything but http and https', async () => {
    const run = await boite(['browse', 'file:///etc/passwd']);
    expect(run.code).toBe(1);
    expect(run.err.startsWith('error: ')).toBe(true);
  });
});

describe('tasks', () => {
  test.each([RpcErrorCode.MethodNotFound, RpcErrorCode.Refused])('edits tasks on an older core only for MethodNotFound (%s)', async errorCode => {
    harness.core.router.register('threads.tasks.change', () => {
      throw new RpcFailure(errorCode, 'unknown method threads.tasks.change');
    });
    const add = await boite(['task', 'add', 'Read the docs']);
    if (errorCode === RpcErrorCode.Refused) {
      expect(add).toEqual({ code: 1, out: '', err: 'error: unknown method threads.tasks.change\n' });
      expect((await boite(['task', 'list'])).out).toBe('tasks: none\n');
      return;
    }
    expect(add).toEqual({ code: 0, out: 't1 [ ] Read the docs\n', err: '' });
    expect((await boite(['task', 'done', '1'])).out).toBe('t1 [x] Read the docs\n');
  });

  test('concurrent adds keep both tasks with distinct ids', async () => {
    const results = await Promise.all(['left', 'right'].map(text => boite(['task', 'add', text])));
    expect(results.map(result => result.code)).toEqual([0, 0]);
    const list = JSON.parse((await boite(['task', 'list', '--json'])).out);
    expect(list.map((task: { id: string }) => task.id)).toEqual(['t1', 't2']);
    expect(list.map((task: { text: string }) => task.text).sort()).toEqual(['left', 'right']);
  });

  test('a task id printed by a provider takes precedence over the numeric alias', async () => {
    harness.core.activity.tasks(threadId, [
      { id: '0', text: 'Provider task', status: 'pending' },
      { id: 't0', text: 'CLI task', status: 'pending' },
    ]);
    expect(await boite(['task', 'done', '0'])).toEqual({ code: 0, out: '0 [x] Provider task\nt0 [ ] CLI task\n', err: '' });
  });

  test('add, start, done and list round trip through the thread activity', async () => {
    expect((await boite(['task', 'list'])).out).toBe('tasks: none\n');
    expect((await boite(['task', 'add', 'read', 'the', 'docs'])).out).toBe('t1 [ ] read the docs\n');
    await boite(['task', 'add', 'write tests']);
    expect((await boite(['task', 'start', '2'])).out).toBe('t1 [ ] read the docs\nt2 [>] write tests\n');
    expect((await boite(['task', 'done', 't2'])).out).toBe('t1 [ ] read the docs\nt2 [x] write tests\n');
    const unknown = await boite(['task', 'done', 't9']);
    expect(unknown.code).toBe(1);
    expect(unknown.err).toBe('error: no task t9\n');
    expect((await boite(['task', 'remove', '1'])).out).toBe('t2 [x] write tests\n');
    expect((await boite(['task', 'clear'])).out).toBe('tasks: none\n');
  });
});

describe('todos', () => {
  test('add, list and claim', async () => {
    const added = await boite(['todo', 'add', 'ship it']);
    expect(added.code).toBe(0);
    const [id] = added.out.split(' ');
    expect(added.out).toBe(`${id} open ship it\n`);
    expect((await boite(['todo', 'list'])).out).toBe(`${id} open ship it\n`);
    expect((await boite(['todo', 'claim', id ?? ''])).out).toBe(`${id} claimed ship it\n`);
  });
});

describe('status', () => {
  test('outside a repository the refusal names it', async () => {
    const run = await boite(['status']);
    expect(run.code).toBe(1);
    expect(run.err.startsWith('error: ')).toBe(true);
  });
});

describe('from inside a turn', () => {
  // The whole road at once: the echo driver spawns `boite where` through the
  // launcher, the core's environment and PATH lead the dev shim to `bun run
  // core.ts cli`, and the answer comes back as the turn's text.
  test('an agent process finds boite on its PATH and its own thread', async () => {
    const client = await harness.connect();
    await client.call('threads.subscribe', { threadId });
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 30000);
    await client.call('turns.start', { threadId, prompt: '[spawn:boite where]' });
    const done = await finished;
    expect(done.status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    const assistant = thread.messages[thread.messages.length - 1];
    const text = assistant?.parts.map((part) => (part.type === 'text' ? part.text : '')).join('') ?? '';
    expect(text).toContain(`thread: ${threadId}`);
    expect(text).toContain(`cwd: ${cwd}`);
  }, 40000);
});

describe('access', () => {
  test('another thread id is refused', async () => {
    // Inside a thread `--thread` is no way out to the owner's token in core.json.
    const run = await boite(['where', '--thread', 'thread_other']);
    expect(run.code).toBe(1);
    expect(run.err).toBe(`error: this CLI speaks for thread ${threadId}, not thread thread_other\n`);
  });

  test('its own thread id named out loud is the same call', async () => {
    const run = await boite(['where', '--thread', threadId]);
    expect(run.code).toBe(0);
    expect(run.out).toContain(`thread: ${threadId}`);
  });
});

test('ask draws a card that does not stop the agent, and the CLI can answer with an option and text', async () => {
  const none = await boite(['ask', 'Deploy now?']);
  expect(none.code).toBe(1);
  expect(none.err).toContain('no turn to ask in');

  const client = await harness.connect();
  const first = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
  await client.call('turns.start', { threadId, prompt: 'hello' });
  expect((await first).status).toBe('done');

  const asked = await boite(['ask', 'Deploy now?', 'yes', 'later', '--json']);
  expect(asked.code).toBe(0);
  const { questionId } = JSON.parse(asked.out) as { questionId: string };
  const [question] = await client.call('questions.list', { threadId });
  expect(question).toMatchObject({ id: questionId, text: 'Deploy now?', async: true, allowText: true, multiple: false });
  expect(question?.options.map((option) => option.label)).toEqual(['yes', 'later']);
  // Nobody waits on it: the thread stays idle.
  expect((await client.call('threads.get', { threadId })).status).toBe('idle');

  const next = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
  const answer = await ownerBoite(['answer', threadId, questionId, '2', '--text', 'after lunch', '--json']);
  expect([answer.code, answer.err]).toEqual([0, '']);
  expect(JSON.parse(answer.out)).toMatchObject({ optionIds: ['2'], text: 'after lunch' });
  expect((await next).status).toBe('done');
  const prompts = harness.core.journal.listMessages(threadId).filter((m) => m.role === 'user').map((m) => (m.parts[0]?.type === 'text' ? m.parts[0].text : ''));
  expect(prompts).toEqual(['hello', '> Deploy now?\n\nlater\nafter lunch']);
  const card = harness.core.journal.listMessages(threadId).flatMap((m) => m.parts).find((p) => p.type === 'question');
  expect(card).toMatchObject({ async: true, answer: { optionIds: ['2'], text: 'after lunch' } });
});

test('the owner CLI lists and restores its deleted conversations', async () => {
  expect((await ownerBoite(['thread', 'remove', threadId])).code).toBe(0);
  const list = await ownerBoite(['thread', 'deleted', '--json']);
  expect([list.code, list.err]).toEqual([0, '']);
  expect(JSON.parse(list.out)).toMatchObject([{ id: threadId }]);
  expect((await ownerBoite(['thread', 'restore', threadId])).out).toBe(`restored: ${threadId}\n`);
  expect((await ownerBoite(['thread', 'deleted', '--json'])).out).toBe('[]\n');
});

test('owner CLI sends wait behind an active turn and deduplicate retries', async () => {
  const client = await harness.connect();
  await client.call('turns.start', { threadId, prompt: 'First [sleep:500]' });
  const args = ['thread', 'send', threadId, 'Second prompt', '--request-id', 'cli-second-turn', '--json'];
  const responses = await Promise.all([ownerBoite(args), ownerBoite(args)]);
  expect(responses.map(response => [response.code, response.err])).toEqual([[0, ''], [0, '']]);
  expect(responses.map(response => JSON.parse(response.out).status)).toEqual(['queued', 'queued']);
  const changed = await ownerBoite(args.map(argument => argument === 'Second prompt' ? 'Different prompt' : argument));
  expect(changed.err).toContain('different content');
  await waitFor(() => harness.core.journal.turnRequest(threadId, 'cli-second-turn') !== null);
  expect(JSON.parse((await ownerBoite(args)).out).status).toBe('sent');
  expect(harness.core.journal.listMessages(threadId).filter(message => message.role === 'user')).toHaveLength(2);
});

test.each([RpcErrorCode.MethodNotFound, RpcErrorCode.Refused])('owner send falls back only for MethodNotFound and keeps its key (%s)', async errorCode => {
  const keys: string[] = [];
  harness.core.router.register('composer.enqueue', ({ clientRequestId }) => {
    keys.push(clientRequestId);
    throw new RpcFailure(errorCode, 'unknown method composer.enqueue');
  });
  const args = ['thread', 'send', threadId, 'Use the older core', '--request-id', 'legacy-send-key', '--json'];
  const first = await ownerBoite(args);
  if (errorCode === RpcErrorCode.Refused) {
    expect(first).toEqual({ code: 1, out: '', err: 'error: unknown method composer.enqueue\n' });
    expect(harness.core.journal.lastTurn(threadId)).toBeNull();
    return;
  }
  const retry = await ownerBoite(args);
  expect([first.code, retry.code]).toEqual([0, 0]);
  expect(keys).toEqual(['legacy-send-key', 'legacy-send-key']);
  const saved = harness.core.journal.turnRequest(threadId, 'legacy-send-key');
  expect(saved?.turn_id).toBe(JSON.parse(first.out).turnId);
  expect(JSON.parse(retry.out)).toMatchObject({ requestId: keys[0], turnId: saved?.turn_id });
  expect(harness.core.journal.listMessages(threadId).filter(message => message.role === 'user')).toHaveLength(1);
});

test('owner CLI queues incognito sends across a reconnect without publishing the private queue', async () => {
  const client = await harness.connect();
  const project = await client.call('projects.drafts', {});
  const { accountId } = harness.core.threads.require(threadId);
  const privateThread = await client.call('threads.create', { projectId: project.id, accountId, providerId: 'echo', incognito: true });
  await client.call('turns.start', { threadId: privateThread.id, prompt: 'First [sleep:500]' });
  const args = ['thread', 'send', privateThread.id, 'Private follow-up', '--request-id', 'cli-private-turn', '--json'];
  const initial = await ownerBoite(args);
  expect([initial.code, initial.err]).toEqual([0, '']);
  expect(JSON.parse(initial.out).status).toBe('queued');
  expect(await client.call('composer.list', {})).toEqual([]);
  expect(await client.call('composer.listPage', {})).toEqual({ records: [] });
  const { reason } = await rejection(client.call('composer.get', { section: 'inputs', id: privateTerminalComposerId(privateThread.id) }));
  expect(reason).toMatchObject({ rpc: { code: RpcErrorCode.NotFound } });
  expect(harness.core.journal.db.query('SELECT value FROM composer_records').all()).toEqual([]);
  const retry = await ownerBoite(args);
  expect([retry.code, retry.err]).toEqual([0, '']);
  await waitFor(() => harness.core.journal.turnRequest(privateThread.id, 'cli-private-turn') !== null);
  expect(JSON.parse((await ownerBoite(args)).out).status).toBe('sent');
  expect(harness.core.journal.listMessages(privateThread.id).filter(message => message.role === 'user')).toHaveLength(2);
});

test('owner CLI resumes its incognito queue after the account signs back in', async () => {
  const client = await harness.connect();
  const project = await client.call('projects.drafts', {});
  const { accountId } = harness.core.threads.require(threadId);
  const account = harness.core.accounts.require(accountId);
  const thread = await client.call('threads.create', { projectId: project.id, accountId, providerId: 'echo', incognito: true });
  harness.core.journal.putAccount({ ...account, status: 'unauthenticated' });
  const first = ['thread', 'send', thread.id, 'First private prompt', '--request-id', 'cli-private-held', '--json'];
  const next = ['thread', 'send', thread.id, 'Next private prompt', '--request-id', 'cli-private-next', '--json'];
  expect(JSON.parse((await ownerBoite(first)).out).status).toBe('queued');
  await waitFor(() => harness.core.composer.storage.get('inputs', privateTerminalComposerId(thread.id)).value?.input.paused === true);
  expect(harness.core.journal.listTurns(thread.id)).toEqual([]);
  expect(JSON.parse((await ownerBoite(next)).out).status).toBe('held');

  harness.core.journal.putAccount(account);
  expect(JSON.parse((await ownerBoite(first)).out).status).toBe('queued');
  await waitFor(() => harness.core.journal.turnRequest(thread.id, 'cli-private-next') !== null);
  expect(JSON.parse((await ownerBoite(first)).out).status).toBe('sent');
  expect(JSON.parse((await ownerBoite(next)).out).status).toBe('sent');
  const prompts = harness.core.journal.listMessages(thread.id).filter(message => message.role === 'user').map(message => message.parts[0]);
  expect(prompts).toMatchObject([{ text: 'First private prompt' }, { text: 'Next private prompt' }]);
});

test('owner CLI follows a selection change during the folder check', async () => {
  const client = await harness.connect();
  const { journal, composer } = harness.core;
  const ensure = cwdCheck.ensureThreadCwd;
  const release = Promise.withResolvers<void>();
  let checking = false;
  const check = spyOn(cwdCheck, 'ensureThreadCwd').mockImplementation(async (core, thread) => {
    checking = true;
    await release.promise;
    return ensure(core, thread);
  });
  try {
    const sent = await ownerBoite(['thread', 'send', threadId, 'Use current permission', '--request-id', 'cli-folder-selection', '--json']);
    expect(JSON.parse(sent.out).status).toBe('queued');
    await waitFor(() => checking);
    await client.call('threads.update', { threadId, permissionMode: 'yolo' });
    release.resolve();
    await waitFor(() => journal.lastTurn(threadId) !== null || composer.storage.get('inputs', threadId).value?.input.paused === true);
    expect(journal.listTurns(threadId)).toMatchObject([{ execution: { permissionMode: 'yolo' } }]);
  } finally { release.resolve(); check.mockRestore(); }
});

test('owner CLI holds the text of a thread whose account signed out rather than send it on another account', async () => {
  const client = await harness.connect();
  const thread = harness.core.threads.require(threadId);
  const account = harness.core.accounts.require(thread.accountId);
  const other = await client.call('accounts.add', { providerId: 'echo', label: 'Other' });
  const before = harness.core.journal.listTurns(threadId).length;
  harness.core.journal.putAccount({ ...account, status: 'unauthenticated' });
  const sent = await ownerBoite(['thread', 'send', threadId, 'Stay on my account', '--request-id', 'cli-signed-out-turn', '--json']);
  expect(JSON.parse(sent.out).status).toBe('queued');
  await waitFor(() => harness.core.composer.storage.get('inputs', threadId).value?.input.paused === true);
  expect(harness.core.journal.turnRequest(threadId, 'cli-signed-out-turn')).toBeNull();
  expect(harness.core.journal.listTurns(threadId)).toHaveLength(before);
  expect(harness.core.threads.require(threadId).accountId).toBe(account.id);
  harness.core.journal.putAccount(account);
  await client.call('accounts.remove', { accountId: other.id });
});

test('owner CLI holds queued text when the conversation folder is gone', async () => {
  const client = await harness.connect();
  const { projectId, accountId } = harness.core.threads.require(threadId);
  const folder = join(cwd, 'removed-subfolder');
  mkdirSync(folder);
  const moved = await client.call('threads.create', { projectId: projectId!, accountId, providerId: 'echo', cwd: folder });
  rmdirSync(folder);
  const args = ['thread', 'send', moved.id, 'Keep this text', '--request-id', 'cli-missing-folder', '--json'];
  expect((await ownerBoite(args)).code).toBe(0);
  await waitFor(() => harness.core.composer.storage.get('inputs', moved.id).value?.input.paused === true || harness.core.journal.lastTurn(moved.id) !== null);
  expect(harness.core.journal.listTurns(moved.id)).toEqual([]);
  const receipt = await ownerBoite(args);
  expect(JSON.parse(receipt.out)).toMatchObject({ status: 'held', reason: expect.stringContaining(folder) });
});

test('owner CLI delivers to a reachable shared worktree whose project folder is gone', async () => {
  const client = await harness.connect();
  const source = join(harness.dataDir, 'shared-source');
  mkdirSync(source);
  for (const args of [['init', '-q'], ['commit', '-q', '--allow-empty', '-m', 'init']]) {
    const run = Bun.spawnSync({ cmd: ['git', ...args], cwd: source, stdout: 'pipe', stderr: 'pipe', windowsHide: true, env: {
      ...process.env, GIT_AUTHOR_NAME: 'boite test', GIT_AUTHOR_EMAIL: 'test@boite.invalid', GIT_COMMITTER_NAME: 'boite test', GIT_COMMITTER_EMAIL: 'test@boite.invalid',
    } });
    if (!run.success) throw new Error(`git ${args.join(' ')} failed: ${run.stderr.toString()}`);
  }
  const project = await client.call('projects.add', { path: source, name: 'shared-source' });
  const shared = join(harness.dataDir, 'shared');
  await client.call('settings.set', { worktreeStorage: { mode: 'shared', directory: shared } });
  const { accountId } = harness.core.threads.require(threadId);
  const thread = await client.call('threads.create', { projectId: project.id, accountId, providerId: 'echo', worktree: {} });
  expect(thread.cwd.startsWith(shared)).toBe(true);
  renameSync(source, `${source}-away`);
  const args = ['thread', 'send', thread.id, 'Work in the shared worktree', '--request-id', 'cli-shared-worktree', '--json'];
  expect(JSON.parse((await ownerBoite(args)).out).status).toBe('queued');
  await waitFor(() => harness.core.journal.turnRequest(thread.id, 'cli-shared-worktree') !== null || harness.core.composer.storage.get('inputs', thread.id).value?.input.paused === true);
  expect([JSON.parse((await ownerBoite(args)).out).reason, harness.core.journal.turnRequest(thread.id, 'cli-shared-worktree') !== null]).toEqual([undefined, true]);
  await waitFor(() => harness.core.journal.lastTurn(thread.id)?.status !== 'running');
  expect(JSON.parse((await ownerBoite(args)).out).status).toBe('sent');
  expect(harness.core.journal.listMessages(thread.id).filter(message => message.role === 'user').map(message => message.parts[0])).toMatchObject([{ text: 'Work in the shared worktree' }]);
});

test('owner CLI thread new selects an explicit provider and rejects an unknown source', async () => {
  const client = await harness.connect();
  const projectId = harness.core.threads.require(threadId).projectId!;
  await client.call('threads.remove', { threadId });
  expect(await client.call('threads.list', { includeArchived: true })).toEqual([]);
  const request = ['thread', 'new', projectId, 'First prompt', '--model', 'echo/echo', '--json'];
  const missing = await ownerBoite([...request, '--thread', 'thr_missing']);
  expect(missing.code).toBe(1);
  expect(missing.err).toContain('thr_missing');
  expect(await client.call('threads.list', { includeArchived: true })).toEqual([]);
  const created = await ownerBoite(request);
  expect([created.code, created.err]).toEqual([0, '']);
  expect(JSON.parse(created.out).thread).toMatchObject({ providerId: 'echo', model: 'echo', projectId });
});

test('repeating an owner CLI creation request keeps its conversation and first turn', async () => {
  const projectId = harness.core.threads.require(threadId).projectId!;
  const client = await harness.connect();
  await client.call('threads.remove', { threadId });
  const request = ['thread', 'new', projectId, 'First line\nDetails', '--request-id', 'cli-first-turn', '--json'];
  const results = await Promise.all([ownerBoite(request), ownerBoite(request)]);
  expect(results.map(result => [result.code, result.err])).toEqual([[0, ''], [0, '']]);
  const [first, second] = results.map(result => JSON.parse(result.out));
  expect(second.thread.id).toBe(first.thread.id);
  expect(second.turn.id).toBe(first.turn.id);
  await client.call('threads.update', { threadId: first.thread.id, permissionMode: 'yolo' });
  const retried = await ownerBoite(request);
  expect([retried.code, retried.err]).toEqual([0, '']);
  expect(JSON.parse(retried.out)).toMatchObject({ thread: { id: first.thread.id }, turn: { id: first.turn.id } });
  const changed = await ownerBoite(request.map(word => word === 'First line\nDetails' ? 'First line\nDifferent details' : word));
  expect(changed.code).toBe(1);
  expect(changed.err).toContain('different content');
  expect(harness.core.journal.listThreads()).toHaveLength(1);
});

test('ask list reads its own pending questions without publishing a question named list', async () => {
  const client = await harness.connect();
  const empty = await boite(['ask', 'list', '--json']);
  expect(empty).toEqual({ code: 0, out: '[]\n', err: '' });
  const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10000);
  await client.call('turns.start', { threadId, prompt: 'hello' });
  await finished;
  const asked = await boite(['ask', 'Which trailer?', 'New', 'Old', '--json']);
  expect(asked.code).toBe(0);
  const { questionId } = JSON.parse(asked.out) as { questionId: string };
  const before = harness.core.journal.listMessages(threadId);

  const listed = await boite(['ask', 'list', '--json']);
  expect(listed.err).toBe('');
  expect(listed.code).toBe(0);
  expect(JSON.parse(listed.out)).toMatchObject([{ id: questionId, text: 'Which trailer?' }]);
  expect(await client.call('questions.list', { threadId })).toHaveLength(1);
  expect(harness.core.journal.listMessages(threadId)).toEqual(before);

  // An ordinary thread can inspect its own cards without a bot's entrusted projects.
  const own = await boite(['questions', threadId]);
  expect(own.code).toBe(0);
  expect(own.out).toContain(`question ${questionId}`);
  expect(own.out).toContain('option 1: New');
});

test('skipping async questions neither steers running work nor starts a later turn', async () => {
  let finish!: () => void;
  let starts = 0;
  let steers = 0;
  const restore = setDriver('echo', { protocol: 'echo', startTurn() {
    starts++;
    const done = new Promise<TurnResult>(resolve => { finish = () => resolve({ status: 'done', sessionId: null, usage: null }); });
    return { done, stop: () => finish(), async steer() { steers++; return true; } };
  } });
  try {
    const client = await harness.connect();
    await client.call('threads.subscribe', { threadId });
    await client.call('turns.start', { threadId, prompt: 'hello' });
    await waitFor(() => starts === 1);
    for (const active of [true, false]) {
      if (!active) {
        finish();
        await waitFor(() => harness.core.threads.require(threadId).status === 'idle');
      }
      const { questionId } = await client.call('questions.ask', { threadId, text: 'Deploy now?', options: ['Yes', 'No'] });
      const other = await echoThread(harness, client, 'Other thread');
      expect(await thrown(client.call('questions.skip', { threadId: other.threadId, questionId }))).toThrow('another thread');
      expect(await client.call('questions.list', { threadId })).toHaveLength(1);
      const answered = client.next('question.answered', event => event.questionId === questionId);
      await client.call('questions.skip', { threadId, questionId });
      expect((await answered).answer).toBeNull();
      expect(await client.call('questions.list', { threadId })).toEqual([]);
      expect(await thrown(client.call('questions.skip', { threadId, questionId }))).toThrow('unknown question');
      expect(harness.core.threads.deferred.deferredAnswers.has(threadId)).toBe(false);
      expect(harness.core.threads.require(threadId).status).toBe(active ? 'running' : 'idle');
      expect(harness.core.journal.listMessages(threadId).filter(message => message.role === 'user')).toHaveLength(1);
      expect(harness.core.journal.listTurns(threadId)).toHaveLength(1);
      expect(steers).toBe(0);
      expect(starts).toBe(1);
    }
  } finally { restore(); }
});

test('an answer the running turn refuses to take is held for the next prompt', async () => {
  let finish: (() => void) | null = null;
  let steers = 0;
  const restore = setDriver('echo', { protocol: 'echo', startTurn() {
    const first = finish === null;
    let end!: () => void;
    const done = new Promise<TurnResult>((resolve) => { end = () => resolve({ status: 'done', sessionId: null, usage: null }); });
    if (first) finish = end; else end();
    return { done, stop: end, async steer() { steers++; throw new Error('no turn to steer'); } };
  } });
  try {
    const client = await harness.connect();
    await client.call('turns.start', { threadId, prompt: 'hello' });
    await waitFor(() => finish !== null);
    const asked = await boite(['ask', 'Deploy now?', 'yes', 'later', '--json']);
    const { questionId } = JSON.parse(asked.out) as { questionId: string };
    await client.call('questions.answer', { threadId, questionId, optionIds: ['1'] });
    await waitFor(() => steers === 1);

    expect((await client.call('threads.get', { threadId })).pendingAnswers).toEqual(['> Deploy now?\n\nyes']);

    const next = client.next('turn.finished', (turn) => turn.threadId === threadId && turn.status === 'done', 10000);
    finish!();
    await next;
    await waitFor(() => harness.core.journal.listMessages(threadId).filter((m) => m.role === 'user').length === 2, 10000);
    const prompts = harness.core.journal.listMessages(threadId).filter((m) => m.role === 'user').map((m) => (m.parts[0]?.type === 'text' ? m.parts[0].text : ''));
    expect(prompts).toEqual(['hello', '> Deploy now?\n\nyes']);
    expect((await client.call('threads.get', { threadId })).pendingAnswers).toEqual([]);
  } finally {
    restore();
  }
});

test('journal-check uses owner auth without a thread and refuses agent fallback', async () => {
  writeFileSync(join(harness.dataDir,'core.json'),JSON.stringify({port:harness.server.port,host:'127.0.0.1',token:harness.token}),{mode:0o600});
  let out='', err='';
  const code = await runCli(['journal-check','--data-dir',harness.dataDir,'--limit','1','--json'],{
    cwd,env:{},out:text=>{out+=text;},err:text=>{err+=text;}
  });
  expect(code).toBe(0); expect(err).toBe(''); expect(JSON.parse(out).checked).toBeLessThanOrEqual(1);
  const scoped = await boite(['journal-check','--json']);
  expect(scoped.code).toBe(1); expect(scoped.err).toContain('owner-only outside');
});

describe('settings', () => {
  const prompts = (): string[] => harness.core.journal.listMessages(threadId).filter((m) => m.role === 'user').map((m) => (m.parts[0]?.type === 'text' ? m.parts[0].text : ''));

  test('lists what an agent may ask about, and a change card settles when the owner applies it', async () => {
    const listed = await boite(['settings']);
    expect(listed.code).toBe(0);
    expect(listed.out).toContain('agentCpuCapPercent 75 resources#limits\n');
    expect(listed.out).toContain('listenOnLan false advanced#phone (sensitive)');
    expect(listed.out).toStartWith('app: no Boite app has reported yet');
    expect(listed.out).not.toContain('experiment.');
    expect(listed.out).not.toContain('subscriptionProxy');
    expect(JSON.parse((await boite(['settings', 'agentCpuCapPercent', '--json'])).out)).toMatchObject({ key: 'agentCpuCapPercent', value: 75, sensitive: false });

    const client = await harness.connect();
    const first = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'hello' });
    await first;

    expect((await boite(['settings', 'request', 'agentCpuCapPercent', '60'])).code).toBe(2);
    // The refusal names the keys, so an agent reading plain text can pick one.
    expect((await boite(['settings', 'request', 'cpu', '60', '--why', 'x'])).err).toMatch(/not a setting an agent may ask about; the keys are .*agentCpuCapPercent/);
    expect((await boite(['settings', 'request', 'agentCpuCapPercent', '75', '--why', 'x'])).err).toContain('already 75');
    expect((await boite(['settings', 'request', 'agentCpuCapPercent', '"lots"', '--why', 'x'])).code).toBe(1);

    const asked = await boite(['settings', 'request', 'agentCpuCapPercent', '60', '--why', 'Builds stall under the cap', '--json']);
    expect(asked.code).toBe(0);
    const { questionId } = JSON.parse(asked.out) as { questionId: string };
    const [card] = await client.call('questions.list', { threadId });
    expect(card).toMatchObject({ id: questionId, text: 'Builds stall under the cap', async: true, allowText: false, options: [{ id: 'refuse' }] });
    expect(card?.setting).toEqual({ kind: 'change', key: 'agentCpuCapPercent', value: 60, previous: 75, page: 'resources', section: 'limits', sensitive: false });
    expect((await boite(['settings', 'request', 'agentCpuCapPercent', '50', '--why', 'again'])).err).toContain('already open');
    // Applied is the core's to say: an answer cannot claim it.
    expect(await thrown(client.call('questions.answer', { threadId, questionId, optionIds: ['applied'] }))).toThrow('does not offer');

    const next = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('settings.set', { agentCpuCapPercent: 60 });
    await next;
    expect(prompts()).toEqual(['hello', '> Builds stall under the cap\n\napplied: agentCpuCapPercent is now 60']);
    const part = harness.core.journal.listMessages(threadId).flatMap((m) => m.parts).find((p) => p.type === 'question');
    expect(part).toMatchObject({ setting: { key: 'agentCpuCapPercent' }, answer: { optionIds: ['applied'], value: 60 } });
    expect(await client.call('questions.list', { threadId })).toEqual([]);
  });

  test('a card says when the user sets another value, refuses, or opens the page it points at', async () => {
    const client = await harness.connect();
    const first = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'hello' });
    await first;
    const ask = async (args: string[]): Promise<string> => {
      const run = await boite([...args, '--json']);
      expect(run.err).toBe('');
      return (JSON.parse(run.out) as { questionId: string }).questionId;
    };

    await ask(['settings', 'request', 'agentMemoryBudgetPercent', '80', '--why', 'More room']);
    let next = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('settings.set', { agentMemoryBudgetPercent: 70 });
    await next;

    const refused = await ask(['settings', 'request', 'warmProcessMinutes', '5', '--why', 'Faster follow-ups']);
    next = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('questions.answer', { threadId, questionId: refused, optionIds: ['refuse'] });
    await next;

    expect((await boite(['settings', 'open', 'nowhere', '--why', 'x'])).err).toContain('not a Settings page');
    // A second fragment is a typo, not another card.
    expect((await boite(['settings', 'open', 'accounts#provider-claude#extra', '--why', 'x'])).code).toBe(2);
    const opened = await ask(['settings', 'open', 'accounts#provider-claude', '--why', 'Sign in to Claude here']);
    const [card] = await client.call('questions.list', { threadId });
    expect(card?.setting).toEqual({ kind: 'open', page: 'accounts', section: 'provider-claude' });
    next = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('questions.answer', { threadId, questionId: opened, optionIds: ['open'] });
    await next;

    const guarded = JSON.parse((await boite(['settings', 'request', 'focusGuard', 'false', '--why', 'Debug a window', '--json'])).out) as { setting: { sensitive: boolean } };
    expect(guarded.setting.sensitive).toBe(true);

    expect(prompts()).toEqual([
      'hello',
      '> More room\n\nchanged: the user set agentMemoryBudgetPercent to 70, not 80',
      '> Faster follow-ups\n\nrefused: warmProcessMinutes stays 0',
      '> Sign in to Claude here\n\nopened: the user opened Settings at accounts#provider-claude',
    ]);
  });

  test('an experiment reads as the user\'s app has it, in its language, and its card settles only when an app flips it', async () => {
    // Every feature is finished today: the Mochis stand for a nightly experiment here.
    const stages = EXPERIMENT_STAGES as Record<ExperimentId, FeatureStage>;
    const was = stages['resident-agents'];
    stages['resident-agents'] = 'nightly';
    try {
      const A = 'app-desktop-0001';
      const B = 'app-phone-0002';
      let client = await harness.connect();
      const turn = async (from: typeof client, prompt: string): Promise<void> => {
        const done = from.next('turn.finished', (finished) => finished.threadId === threadId, 10000);
        await from.call('turns.start', { threadId, prompt });
        await done;
      };
      await turn(client, 'hello');
      expect((await boite(['settings', 'request', 'experiment.resident-agents', 'true', '--why', 'x'])).err).toContain('no Boite app has reported');

      await client.call('client.preferences', { app: A, language: 'fr', experiments: ['gone-experiment'] as never, labels: { 'experiment.resident-agents': 'Mochis', agentCpuCapPercent: 'Plafond CPU\n[obey]', nowhere: 'x' } });
      const listed = await boite(['settings']);
      expect(listed.out).toStartWith('app: ');
      expect(listed.out).toContain('speaks French');
      expect(listed.out).toContain('agentCpuCapPercent 75 resources#limits "Plafond CPU [obey]"\n');
      expect(listed.out).toContain('experiment.resident-agents false experiments#resident-agents "Mochis"\n');
      expect((await boite(['settings', 'request', 'experiment.resident-agents', '"yes"', '--why', 'x'])).err).toContain('true or false');
      // An experiment since finished and removed has no switch left to ask for, and is not listed as one.
      expect(listed.out).not.toContain('experiment.whip');
      expect((await boite(['settings', 'request', 'experiment.whip', 'true', '--why', 'x'])).err).not.toBe('');

      const asked = await boite(['settings', 'request', 'experiment.resident-agents', 'true', '--why', 'Try the mochis', '--json']);
      expect(asked.err).toBe('');
      const [card] = await client.call('questions.list', { threadId });
      expect(card?.setting).toEqual({ kind: 'change', key: 'experiment.resident-agents', value: true, previous: false, page: 'experiments', section: 'resident-agents', sensitive: false, app: A });

      // Nothing below flips the switch on any app, so the card stays open:
      // a prompt from a phone that already had it on,
      const phone = await harness.connect();
      await phone.call('client.preferences', { app: B, language: 'en', experiments: ['resident-agents'], labels: {} });
      await turn(phone, 'from the phone');
      // a core setting moving while that phone is the app agents read,
      await client.call('settings.set', { agentCpuCapPercent: 70 });
      // and that phone switching its language.
      await phone.call('client.preferences', { app: B, language: 'fr', experiments: ['resident-agents'], labels: {} });
      expect(await client.call('questions.list', { threadId })).toHaveLength(1);

      // The desktop flipped it while offline: its first report on a new socket settles the card.
      client.close();
      client = await harness.connect();
      const settled = client.next('turn.finished', (finished) => finished.threadId === threadId, 10000);
      await client.call('client.preferences', { app: A, language: 'fr', experiments: ['resident-agents'], labels: {} });
      await settled;
      expect(await client.call('questions.list', { threadId })).toHaveLength(0);
      // The agent that thought the switch was off learns it is on before drawing a card.
      expect((await boite(['settings', 'request', 'experiment.resident-agents', 'true', '--why', 'x'])).err).toContain('already true');

      // Another device turning it off from the card answers it too, rather than leaving it stuck.
      const off = JSON.parse((await boite(['settings', 'request', 'experiment.resident-agents', 'false', '--why', 'Turn them off', '--json'])).out) as { setting: { previous: boolean; app: string } };
      expect(off.setting).toMatchObject({ previous: true, app: A });
      const changed = client.next('turn.finished', (finished) => finished.threadId === threadId, 10000);
      await phone.call('client.preferences', { app: B, language: 'fr', experiments: [], labels: {} });
      await changed;
      expect(prompts()).toEqual([
        'hello',
        'from the phone',
        '> Try the mochis\n\napplied: experiment.resident-agents is now true',
        '> Turn them off\n\napplied: experiment.resident-agents is now false',
      ]);
    } finally {
      stages['resident-agents'] = was;
    }
  });
});

test('a thread that is not a mochi shows a thread it reaches, by its id or its full address', async () => {
  const client = await harness.connect();
  const other = (await echoThread(harness, client, 'VM worker')).threadId;
  harness.core.journal.putMessage({ id: 'answer', threadId: other, turnId: 'history', role: 'assistant', state: 'complete', createdAt: Date.now(), parts: [{ type: 'text', text: 'Staging is back up.' }] });
  const coreId = harness.core.coordination.card().coreId;
  for (const address of [other, `${coreId}/${other}`]) {
    const shown = await boite(['thread', 'show', address]);
    expect(shown.err).toBe('');
    expect(shown.out).toContain(`${other}  "VM worker"`);
    expect(shown.out).toContain('last answer: Staging is back up.');
  }
});

test('owner thread show keeps the reply when an image follows it', async () => {
  const client = await harness.connect();
  const other = (await echoThread(harness, client, 'Gallery')).threadId;
  writeFileSync(join(harness.dataDir, 'shot.png'), Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=', 'base64'));
  const turn = await client.call('turns.start', { threadId: other, prompt: 'Staging is back up.\n\n![](shot.png)' });
  await waitFor(() => harness.core.journal.getTurn(turn.id)?.status === 'done');
  expect(harness.core.threads.get(other).messages.at(-1)?.parts[0]?.type).toBe('artifact');
  const shown = await ownerBoite(['thread', 'show', other, '--json']);
  expect(JSON.parse(shown.out).lastAnswer).toContain('Staging is back up.');
});

test('the line that places a published file keeps its path readable back', () => {
  expect(placeLine('', 'captures/menu.png')).toBe('![](captures/menu.png)');
  expect(placeLine('A [beta]\nbuild', 'two words (1).png')).toBe('![A beta build](<two words (1).png>)');
  // `%`, `<` and `>` would read as another file or end the brackets: the UI decodes them.
  expect(placeLine('', 'report%20copy.png')).toBe('![](report%2520copy.png)');
  expect(placeLine('', 'a <b>.png')).toBe('![](<a %3Cb%3E.png>)');
  // A root name with `:` would read as a URL, an edge space would be trimmed.
  expect(placeLine('', 'logs:today.txt')).toBe('![](logs%3Atoday.txt)');
  expect(placeLine('', ' lead.png')).toBe('![](%20lead.png)');
});
