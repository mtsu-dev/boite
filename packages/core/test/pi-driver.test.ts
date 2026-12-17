import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, describe, expect, test } from 'bun:test';
import { TOOL_FREE_CONTEXT } from '@boite/contracts';
import type { MessagePart } from '@boite/contracts';
import { forgetProbes, getDriver, probedModelsOf } from '../src/drivers/index.ts';
import { setPiStopDeadlineForTests } from '../src/drivers/pi/session.ts';
import { readSavedCatalog } from '../src/providers/saved-catalogs.ts';
import { BACKGROUND_COMPACT } from '../src/threads/background-compact.ts';
import { startTurn, waitFor, recordReadings } from './harness.ts';
import { countProcesses } from './scripted-provider.ts';
import { harness, startCore, stopCore, fakeLog, argvLines, compactionLines, countLines, settle, writeLateDialogAgent, piAccount, piThread, startThread, threadOnAgent, collectLogs, runTurn, closePiCore } from './pi-fixture.ts';

afterEach(closePiCore);

// The pi driver over a fake pi: prompts, tools, dialogs, stops, probes and compaction.
describe('pi driver', () => {
  test('getDriver returns the pi driver', () => {
    expect(getDriver('pi').protocol).toBe('pi');
  });

  test('a plain prompt streams back as one text part, and the session id is kept', async () => {
    const { client, threadId } = await startThread();

    const deltas: string[] = [];
    client.on('message.delta', (event) => {
      if (event.threadId === threadId) deltas.push(event.text);
    });

    const prompt = 'the fake pi agent echoes this back';
    const { finished } = await startTurn(client, threadId, prompt, 20000);

    const done = await finished;
    expect(done.error).toBeNull();
    expect(done.status).toBe('done');
    expect(deltas.length).toBeGreaterThan(0);
    expect(deltas.join('')).toBe(prompt);

    const thread = await client.call('threads.get', { threadId });
    // The driver minted a uuid and launched pi on it; it is the thread's session.
    expect(thread.sessionId).toMatch(/^[0-9a-f-]{36}$/);
    expect(thread.messages[1]?.parts).toEqual([{ type: 'text', text: prompt }]);
    expect(fakeLog()).toContain('prompt\n');
    expect(argvLines()).toHaveLength(1);
    expect(argvLines()[0]).toContain(`sessionId=${thread.sessionId ?? ''}`);
  });

  test('get_commands lists the agent commands once the process is up', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, 'hello', 20000);
    expect((await finished).status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    expect(thread.commands).toEqual([
      { name: 'fake-report', description: 'Write a status report', hint: null },
      { name: 'skill:fake-search', description: 'Search fake docs', hint: null },
    ]);
    expect(fakeLog()).toContain('get_commands\n');
  });

  test('an image attachment rides the prompt command as an images entry', async () => {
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

    // The fake logs the mimeType and the length of the string it got, which
    // proves pi received the base64 data itself, not a reference to it.
    expect(fakeLog()).toContain(`image image/png ${PNG.length}`);
  });

  test('the session directory is the thread s own, under the account s location', async () => {
    const { client, threadId } = await startThread();
    await runTurn(client, threadId, 'first');

    // The account is on the provider's own location, so the transcript lives
    // under the core's data directory and never in the user's real `~/.pi`.
    const expected = join(harness?.dataDir ?? '', 'pi-sessions', threadId);
    expect(argvLines()[0]).toContain(`sessionDir=${expected}`);
    expect(existsSync(expected)).toBe(true);
  });

  test('the model goes on the command line and the explicit effort reaches the first prompt', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_EFFORT_DEFAULTS'] = '{"defaultThinkingLevel":"low"}';
    const { client, threadId } = await startThread(undefined, 'anthropic/claude-sonnet-5', 'high');
    await runTurn(client, threadId, '[read-effort]');
    // A model no probe listed goes as its text, without a `:high` tail pi may read as an id.
    expect(argvLines()[0]).toContain('model=anthropic/claude-sonnet-5 provider= thinking=');
    // A listed model goes as its exact pair: `fake-a/smart` with `high` is not the text-only `fake-a` + `smart:high`,
    // and `fake-a/team/base` is `base` on `fake-a/team`, the pair the catalog keeps.
    const { accountId } = harness!.core.threads.require(threadId);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    for (const [model, line] of [['fake-a/smart', 'model=fake-a/smart provider=fake-a thinking='], ['fake-a/team/base', 'model=fake-a/team/base provider=fake-a/team thinking=']] as const) {
      const id = await piThread(client, model, 'high');
      await runTurn(client, id, '[read-effort]');
      expect(argvLines().find(entry => entry.startsWith(`argv sessionId=${harness!.core.threads.require(id).sessionId} `))).toContain(line);
    }
    // A thread made before a restart runs before the next probe on the list saved before, as image admission does.
    const { projectId } = harness!.core.threads.require(threadId);
    const onAccount = async (model: string, restart = false): Promise<string> => {
      const { id } = await client.call('threads.create', { projectId: projectId!, providerId: 'pi-fake', accountId, model, effort: 'high' });
      await client.call('threads.update', { threadId: id, title: 'pi thread' });
      await client.call('threads.subscribe', { threadId: id });
      if (restart) forgetProbes({ providerId: 'pi-fake', accountId });
      if (restart) expect(probedModelsOf('pi', 'pi-fake', accountId)).toBeNull();
      await runTurn(client, id, '[read-effort]');
      return argvLines().find(entry => entry.startsWith(`argv sessionId=${harness!.core.threads.require(id).sessionId} `)) ?? '';
    };
    expect(await onAccount('fake-a/team/base', true)).toContain('model=fake-a/team/base provider=fake-a/team thinking=');
    // That list holds for the configuration folder pi read it in: another one, which the core's own environment may
    // name after a restart, sets it aside until a probe reads that folder.
    expect(readSavedCatalog(harness!.core, 'pi-fake', accountId)).not.toBeNull();
    process.env['PI_CODING_AGENT_DIR'] = join(harness!.dataDir, 'another-pi');
    expect(readSavedCatalog(harness!.core, 'pi-fake', accountId)).toBeNull();
    delete process.env['PI_CODING_AGENT_DIR'];
    // A relative configuration folder: the probe read another folder's providers, so the model goes as its text.
    const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
    const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { env?: Record<string, string> }> };
    for (const profile of Object.values(descriptor.profiles)) profile.env = { ...profile.env, PI_CODING_AGENT_DIR: 'relative-pi' };
    writeFileSync(descriptorFile, JSON.stringify(descriptor));
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    // On the probed account itself: `piThread` would rewrite the descriptor and add an unprobed account.
    expect(await onAccount('fake-a/smart')).toContain('model=fake-a/smart provider= thinking=');
    expect(fakeLog().split('\n').filter(line => line.startsWith('prompt effort '))).toEqual(Array<string>(5).fill('prompt effort high'));
  });

  test('a conversation that must run no tool starts pi with none, and no extension, context file, skill or template', async () => {
    const client = await startCore();
    const parent = harness!.core.threads.require(await piThread(client));
    // An ordinary thread keeps them.
    await runTurn(client, parent.id, 'first');
    const plain = (await client.call('trace.get', { threadId: parent.id })).find(process => process.commandLine?.includes('--session-id'));
    expect(plain?.commandLine).not.toContain('--no-tools');
    const child = harness!.core.delegation.createChild(parent, { id: 'memory', name: 'Memory', providerId: 'pi-fake', accountId: parent.accountId, model: parent.model, effort: null },
      'Memory', () => {}, undefined, false, { contextMode: TOOL_FREE_CONTEXT, permissionMode: 'plan' });
    await client.call('threads.subscribe', { threadId: child });
    await runTurn(client, child, 'Rewrite the memory');
    const launched = (await client.call('trace.get', { threadId: child })).find(process => process.commandLine?.includes('--session-id'));
    for (const flag of ['--no-tools', '--no-extensions', '--no-context-files', '--no-skills', '--no-prompt-templates']) expect(launched?.commandLine).toContain(flag);
  });

  test('a mochi starts pi without the user\'s context files, skills or templates and keeps its tools and extensions; a thread keeps them all', async () => {
    const client = await startCore();
    const plain = await piThread(client);
    await runTurn(client, plain, 'first');
    const launch = async (threadId: string) => (await client.call('trace.get', { threadId })).find(process => process.commandLine?.includes('--session-id'));
    const ordinary = await launch(plain);
    expect(ordinary?.commandLine).toBeDefined();
    for (const flag of ['--no-context-files', '--no-skills', '--no-prompt-templates']) expect(ordinary?.commandLine).not.toContain(flag);
    const { accountId } = harness!.core.threads.require(plain);
    const agent = await client.call('agents.profile.save', { value: {
      name: 'Ada', domain: '', instructions: 'Keep notes.', avatar: '', status: 'active', projectIds: [],
      selection: { providerId: 'pi-fake', accountId, model: null, effort: null, permissionMode: 'default' },
    } });
    const self = harness!.core.workforce.sessionOf(agent.id)!.threadId;
    await waitFor(() => harness!.core.journal.listTurns(self).some(turn => turn.status !== 'queued' && turn.status !== 'running'), 20000);
    const own = await launch(self);
    for (const flag of ['--no-context-files', '--no-skills', '--no-prompt-templates']) expect(own?.commandLine).toContain(flag);
    // Its extensions carry its MCP servers and the guards with the hooks: they stay.
    for (const flag of ['--no-tools', '--no-extensions']) expect(own?.commandLine).not.toContain(flag);
  });

  test('a thinking delta becomes a thinking part ahead of the answer', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, '[thought]the answer', 20000);
    expect((await finished).status).toBe('done');

    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages[1]?.parts).toEqual([
      { type: 'thinking', text: 'thinking about it', startedAt: expect.any(Number), finishedAt: expect.any(Number) },
      { type: 'text', text: 'the answer' },
    ]);
  });

  test('a tool execution arrives running, then done with its output', async () => {
    const { client, threadId } = await startThread();

    const parts: MessagePart[] = [];
    client.on('message.part', (event) => {
      if (event.threadId === threadId) parts.push(event.part);
    });

    const { finished } = await startTurn(client, threadId, '[tool]', 20000);
    expect((await finished).status).toBe('done');

    const tools = parts.filter((part) => part.type === 'tool');
    expect(tools).toHaveLength(2);
    expect(tools[0]).toMatchObject({ name: 'bash', status: 'running', output: null });
    expect(tools[0]).toMatchObject({ input: { command: 'echo hello' } });
    expect(tools[1]).toMatchObject({ name: 'bash', status: 'done', output: 'ok' });
  });

  test('the turn usage carries the tokens and the price the agent reported', async () => {
    const { client, threadId } = await startThread();

    const { finished } = await startTurn(client, threadId, '[usage]', 20000);

    const done = await finished;
    expect(done.status).toBe('done');
    expect(done.usage).toEqual({
      inputTokens: 8,
      outputTokens: 4,
      cacheReadTokens: 2,
      cacheWriteTokens: 1,
      buckets: 1,
      costUsdEquivalent: 0.03,
    });
  });

  test('stopping a turn aborts it and the agent process is gone', async () => {
    const { client, threadId } = await startThread();

    const started = client.next('process.started', (record) => record.threadId === threadId, 20000);
    const exited = client.next('process.exited', (record) => record.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[slow]', 20000);
    await started;
    await waitFor(() => fakeLog().includes('waiting for abort'));

    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    expect((await finished).status).toBe('stopped');
    await exited;

    expect(fakeLog()).toContain('abort\n');
    await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
    const trace = await client.call('trace.get', { threadId });
    expect(trace).toHaveLength(1);
    expect(trace[0]?.exitedAt).not.toBeNull();
  });

  test('an agent that dies fails the turn with its exit code and stderr, and the next turn works', async () => {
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

  test('a stderr line that comes in two chunks is quoted whole when the agent dies', async () => {
    const { client, threadId } = await startThread();
    const { finished: crashed } = await startTurn(client, threadId, '[splitcrash]', 20000);
    const failure = await crashed;
    expect(failure.status).toBe('error');
    expect(failure.error).toContain('half of a line');
  });

  test('an extension dialog draws a question and returns the answer', async () => {
    const { client, threadId } = await startThread();
    const requested = client.next('question.asked', (request) => request.threadId === threadId);

    const { finished } = await startTurn(client, threadId, '[ask]', 20000);
    const request = await requested;
    await client.call('questions.answer', { threadId, questionId: request.id, optionIds: ['yes'] });
    const done = await finished;
    expect(done.status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    const parts = thread.messages[thread.messages.length - 1]?.parts ?? [];
    const text = parts.find((part) => part.type === 'text');
    expect(text?.type === 'text' ? text.text : '').toBe('dialog answered');
  });

  for (const method of ['select', 'input', 'editor']) {
    test(`the ${method} dialog returns the value pi expects`, async () => {
      const { client, threadId } = await startThread();
      const asked = client.next('question.asked', (request) => request.threadId === threadId);
      const { finished } = await startTurn(client, threadId, `[${method}]`);
      const request = await asked;
      const value = method === 'select' ? 'Second choice' : 'replacement text';
      await client.call('questions.answer', { threadId, questionId: request.id,
        optionIds: method === 'select' ? ['1'] : [], ...(method === 'select' ? {} : { text: value }) });
      expect((await finished).status).toBe('done');
      const thread = await client.call('threads.get', { threadId });
      expect(thread.messages.at(-1)?.parts.some((part) => part.type === 'text' && part.text === value)).toBe(true);
    });
  }

  test('a question on a warm session is filed under the turn that asked it', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });

    const turnIds: string[] = [];
    client.on('turn.started', (turn) => {
      if (turn.threadId === threadId) turnIds.push(turn.id);
    });

    await runTurn(client, threadId, 'first');

    const asked = client.next('question.asked', (request) => request.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[ask]', 20000);
    const request = await asked;
    await client.call('questions.answer', { threadId, questionId: request.id, optionIds: ['yes'] });
    expect((await finished).status).toBe('done');

    // One process for the two turns, so the event handler still carries the
    // first turn's context: the question belongs to the second one all the same.
    expect(argvLines()).toHaveLength(1);
    expect(turnIds).toHaveLength(2);
    expect(request.turnId).toBe(turnIds[1] ?? '');
  });

  test('a dialog raised outside a turn is refused on its id, not dropped', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    const threadId = await threadOnAgent(client, writeLateDialogAgent(harness?.dataDir ?? ''));
    const logs = collectLogs(client);
    const refusal = client.next('core.log', (entry) => entry.message.includes('confirm dialog late-1 is refused'));

    await runTurn(client, threadId, 'first');
    // Raise the late dialog after final stats and turn cleanup have finished.
    writeFileSync(join(harness!.dataDir, 'pi-late-dialog-ready'), 'ready');

    // The process stays warm, so the extension's dialog lands with no turn to
    // draw a card on. Unanswered, it blocks that extension for the life of the
    // process and the agent waits on an id nobody holds.
    await settle(() => fakeLog().includes('late-answer'));
    // The child can write its answer before the socket delivers the warning.
    await refusal;
    expect(fakeLog()).toContain('late-answer late-1 cancelled=true');
    expect(logs.some((line) => line.includes('confirm') && line.includes('late-1'))).toBe(true);
  }, 20_000);

  test('stopping while a dialog waits cancels it and clears the question', async () => {
    const { client, threadId } = await startThread();
    const asked = client.next('question.asked', (request) => request.threadId === threadId);
    const { finished } = await startTurn(client, threadId, '[ask]');
    await asked;
    await client.call('turns.stop', { threadId });
    expect((await finished).status).toBe('stopped');
    expect(await client.call('questions.list', { threadId })).toEqual([]);
  });

  test('a warm thread keeps one agent process for two turns, a cold one starts a second', async () => {
    const warmClient = await startCore({ warmProcessMinutes: 5 });
    const warmThread = await piThread(warmClient);
    const warm = countProcesses(warmClient, warmThread);
    await runTurn(warmClient, warmThread, 'first');
    expect(warm.started).toHaveLength(1);
    expect(warm.exited).toHaveLength(0);
    await runTurn(warmClient, warmThread, 'second');
    expect(warm.started).toHaveLength(1);
    expect(warm.exited).toHaveLength(0);
    // One process, so one argv line for the two turns.
    expect(argvLines()).toHaveLength(1);
    await stopCore();

    const coldClient = await startCore({ warmProcessMinutes: 0 });
    const coldThread = await piThread(coldClient);
    const cold = countProcesses(coldClient, coldThread);
    await runTurn(coldClient, coldThread, 'first');
    await runTurn(coldClient, coldThread, 'second');
    expect(cold.started).toHaveLength(2);
  });

  test('a dropped session is reopened on the id and the directory the first turn used', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 });

    await runTurn(client, threadId, 'first');
    const sessionId = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(sessionId).not.toBe('');

    // The process went with the turn, so the second one is a new pi launched on
    // the very same id and directory, which is how pi reopens its transcript.
    await runTurn(client, threadId, 'second');
    const lines = argvLines();
    expect(lines).toHaveLength(2);
    expect(lines[1]).toBe(lines[0]);
    expect(lines[0]).toContain(`sessionId=${sessionId}`);
    expect((await client.call('threads.get', { threadId })).sessionId).toBe(sessionId);
  });

  test('a probe lists the models pi offers, each with the levels that model supports', async () => {
    const client = await startCore();
    const { accountId } = await piAccount(client);

    const probed = client.next(
      'providers.probed',
      (event) => event.providerId === 'pi-fake' && event.accountId === accountId,
      20000,
    );
    const result = await client.call('providers.probe', { providerId: 'pi-fake', accountId });

    // The id is what `--model` takes, and the name carries the provider.
    expect(result.models.map((model) => model.id)).toEqual([
      'default',
      'fake-a/smart',
      'fake-a/quick',
      'fake-b/plain',
    ]);
    expect(result.models[0]).toEqual({ id: 'default', name: 'pi default', default: false });
    expect(result.models[1]?.name).toBe('Fake-a / Fake Smart');
    expect(result.models.map((model) => model.images)).toEqual([undefined, undefined, undefined, false]);
    // pi reports one model as current; that is the one the picker opens on.
    expect(result.models.find((model) => model.default === true)?.id).toBe('fake-a/smart');

    // The two opt-in levels are there only for the model that maps them, and the
    // session's own level is the default of the model it is on, and of no other.
    expect(result.models[1]?.effort).toEqual({
      levels: [
        { id: 'off', label: 'Off' },
        { id: 'minimal', label: 'Minimal' },
        { id: 'low', label: 'Low' },
        { id: 'medium', label: 'Medium' },
        { id: 'high', label: 'High' },
        { id: 'xhigh', label: 'Extra high' },
        { id: 'max', label: 'Max' },
      ],
      default: 'medium',
    });
    expect(result.models[2]?.effort?.levels.map((level) => level.id)).toEqual([
      'off',
      'minimal',
      'low',
      'medium',
      'high',
    ]);
    // pi keeps its own level for another model, clamped to it: the core has no default to send.
    expect(result.models[2]?.effort?.default).toBeUndefined();
    // A model without reasoning has `off` and nothing else, which is no choice.
    expect(result.models[3]?.effort).toBeUndefined();
    expect(result.probedAt).toBeGreaterThan(0);

    // A second client learns the same list from the event.
    expect((await probed).models.map((model) => model.id)).toEqual([
      'default',
      'fake-a/smart',
      'fake-a/quick',
      'fake-b/plain',
    ]);

    // The answer is cached, and the agent process is gone: a probe leaves nothing.
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    expect(countLines('get_available_models')).toBe(1);
    await waitFor(() => harness?.core.procs.liveCount(`probe:pi-fake:${accountId}`) === 0);
    const trace = await client.call('trace.get', { threadId: `probe:pi-fake:${accountId}` });
    expect(trace.length).toBeGreaterThan(0);
    expect(trace.every((row) => row.exitedAt !== null)).toBe(true);
  });

  test('creating a pi thread discovers its model and launches with its effort', async () => {
    const client = await startCore();
    const { projectId, accountId } = await piAccount(client);

    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'pi-fake',
      accountId,
      title: 'after the probe',
      model: 'fake-a/quick',
      effort: 'high',
    });
    expect(thread.model).toBe('fake-a/quick');
    expect(thread.effort).toBe('high');

    await client.call('threads.subscribe', { threadId: thread.id });
    await runTurn(client, thread.id, '[read-effort]');
    const turnProcess = argvLines().find(line => line.startsWith(`argv sessionId=${harness!.core.threads.require(thread.id).sessionId} `));
    expect(turnProcess).toContain('model=fake-a/quick provider=fake-a thinking=');
    expect(fakeLog()).toContain('prompt effort high');
  });

  test('a 529 that pi retried by itself ends the turn done, with no error card', async () => {
    const { client, threadId } = await startThread();
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 20000);
    const progress = client.next('thread.updated', thread => thread.id === threadId && thread.progress?.phase === 'retrying');
    await client.call('turns.start', { threadId, prompt: '[retry]' });
    const done = await finished;
    expect((await progress).progress?.detail).toBe('1/3');
    expect(done.status).toBe('done');
    expect(done.error).toBeNull();
    const thread = await client.call('threads.get', { threadId });
    const parts = thread.messages.flatMap((message) => message.parts);
    expect(parts.some((part) => part.type === 'error')).toBe(false);
    expect(parts.some((part) => part.type === 'text' && part.text === 'recovered answer')).toBe(true);
    expect(thread.status).toBe('idle');
  });

  test('a 529 pi gave up on after its retries fails the turn with one error card', async () => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[giveup]', 20000);
    const done = await finished;
    expect(done.status).toBe('error');
    expect(done.error).toBe('529 overloaded after 3 attempts');
    const thread = await client.call('threads.get', { threadId });
    const errors = thread.messages.flatMap((message) => message.parts).filter((part) => part.type === 'error');
    expect(errors).toEqual([{ type: 'error', message: '529 overloaded after 3 attempts' }]);
  });

  test('an extension command that starts no run ends the turn, takes no steer, and the process stays warm', async () => {
    // Each state answer waits, so a steer can come while Boite reads it.
    process.env['PI_FAKE_SLOW_STATE'] = '400';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    const { finished } = await startTurn(client, threadId, '/fake-report', 10000);
    const done = await finished;
    expect(done.status).toBe('done');
    expect(fakeLog()).toContain('extension command handled');
    expect(harness?.core.procs.liveCount(threadId)).toBe(1);
    // pi took that prompt without a run: a steer before Boite reads its state would open one of its own.
    const settled = client.next('turn.finished', ended => ended.threadId === threadId, 10_000);
    const started = await client.call('turns.start', { threadId, prompt: '/fake-report again' });
    await waitFor(() => fakeLog().split('extension command handled').length === 3);
    expect(await client.call('turns.steer', { threadId, turnId: started.id, prompt: 'Also this', clientRequestId: 'pi_handled' })).toEqual({ accepted: false });
    expect((await settled).status).toBe('done');
    expect(fakeLog()).not.toContain('steer without a run');
    // A normal turn on the same process still streams to its own agent_settled.
    await runTurn(client, threadId, '[tool] after the command');
    expect(argvLines()).toHaveLength(1);
  });

  test('a stop that pi never answers ends the turn stopped at the deadline, and the process is gone', async () => {
    setPiStopDeadlineForTests(300);
    try {
      const { client, threadId } = await startThread();
      const { finished } = await startTurn(client, threadId, '[deaf]', 10000);
      await waitFor(() => fakeLog().includes('waiting forever'));
      await client.call('turns.stop', { threadId });
      expect((await finished).status).toBe('stopped');
      expect(fakeLog()).toContain('abort ignored');
      await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
    } finally {
      setPiStopDeadlineForTests(null);
    }
  });

  test('a stop while pi never answers the prompt ends the turn stopped at the deadline', async () => {
    setPiStopDeadlineForTests(300);
    try {
      const { client, threadId } = await startThread();
      const { finished } = await startTurn(client, threadId, '[preflight]', 10000);
      await waitFor(() => fakeLog().includes('preflight never ends'));
      await client.call('turns.stop', { threadId });
      expect((await finished).status).toBe('stopped');
      await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
      expect((await client.call('threads.get', { threadId })).status).not.toBe('running');
    } finally {
      setPiStopDeadlineForTests(null);
    }
  });

  test.each(['noclear', 'hang-clear'])('Stop closes a steered pi when clear_queue is uncertain (%s)', async condition => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, `[slow][${condition}] Deploy`, 20000);
    await waitFor(() => fakeLog().includes('waiting for abort'));
    await waitFor(() => harness!.core.journal.listMessages(threadId).some((m) => m.role === 'assistant'));
    expect(await harness!.core.threads.steer(threadId, 'Boite agent coordination. Wait.')).toBe(true);
    // The turn ends well before the stop deadline, counted from the stop, not from a launch a busy runner slows.
    const stoppedAt = Date.now();
    await client.call('turns.stop', { threadId });
    expect((await finished).status).toBe('stopped');
    expect(Date.now() - stoppedAt).toBeLessThan(2000);
    expect(fakeLog()).toContain('clear_queue\n');
    expect(fakeLog()).not.toMatch(/^abort$/m);
    await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
  });

  test('a stopped pi turn settles while the context read is still unanswered', async () => {
    const { client, threadId } = await startThread();
    const { finished } = await startTurn(client, threadId, '[hang-stats] Deploy', 20000);
    await waitFor(() => fakeLog().includes('get_session_stats'));
    const stoppedAt = Date.now();
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    expect((await finished).status).toBe('stopped');
    expect(Date.now() - stoppedAt).toBeLessThan(2000);
    await waitFor(() => harness?.core.procs.liveCount(threadId) === 0);
  });

  test('a notify is drawn in the turn and no fire-and-forget method gets an answer', async () => {
    const { client, threadId } = await startThread();
    const logs = collectLogs(client);
    const { finished } = await startTurn(client, threadId, '[notify]', 20000);
    const done = await finished;
    expect(done.status).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    const parts = thread.messages.flatMap((message) => message.parts);
    expect(parts).toContainEqual({ type: 'text', text: 'pi: heads up' });
    expect(parts).toContainEqual({ type: 'error', message: 'it broke' });
    expect(fakeLog()).not.toContain('ui-response');
    expect(logs.some((line) => line.includes('refused'))).toBe(false);
  });

  test('a dialog pi gave up on after its timeout takes its card away while the turn runs', async () => {
    const { client, threadId } = await startThread();
    const asked = client.next('question.asked', (request) => request.threadId === threadId, 20000);
    const withdrawn = client.next('question.answered', (event) => event.threadId === threadId, 20000);
    const { finished } = await startTurn(client, threadId, '[timeout][slow]', 20000);
    const request = await asked;
    const answered = await withdrawn;
    expect(answered.questionId).toBe(request.id);
    expect(answered.answer).toBeNull();
    await waitFor(() => fakeLog().includes('waiting for abort'));
    expect(await client.call('questions.list', { threadId })).toEqual([]);
    expect((await client.call('threads.get', { threadId })).status).toBe('running');
    expect(fakeLog()).not.toContain('ui-response');
    await client.call('turns.stop', { threadId });
    expect((await finished).status).toBe('stopped');
  });

  test('an automatic compaction draws its divider and the turn reports the context pi counts', async () => {
    const { client, threadId } = await startThread();
    const readings = recordReadings(client, threadId);
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 20000);
    const progress = client.next('thread.updated', thread => thread.id === threadId && thread.progress?.phase === 'compacting');
    await client.call('turns.start', { threadId, prompt: '[compacted] [usage] go on' });
    expect((await finished).status).toBe('done');
    expect((await progress).progress?.phase).toBe('compacting');
    const thread = await client.call('threads.get', { threadId });
    const parts = thread.messages.flatMap((message) => message.parts);
    expect(parts).toContainEqual({ type: 'compaction', trigger: 'auto', preTokens: 180000, postTokens: 30000 });
    // pi's estimate at once, then the first answer measured on the compacted context, then pi's own count at the end.
    expect(readings).toEqual([30000, 15, 4321]);
    expect(thread.context?.tokens).toBe(4321);
    expect(thread.context?.window).toBe(200000);
  });

  test('with background compaction on, pi loads Boite\'s extension with the thread\'s setting, and a changed setting restarts it at the next turn', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5, autoCompact: { tokens: 100000, moments: [] }, backgroundCompaction: true });
    const compactionExtensions = () => fakeLog().split('\n')
      .filter(line => line.startsWith('extension ') && line.endsWith('pi-compaction.mjs'))
      .map(line => line.slice('extension '.length));
    await runTurn(client, threadId, 'first');
    await runTurn(client, threadId, 'second');
    // One process for both turns, launched with the extension and the setting it reads.
    expect(argvLines()).toHaveLength(1);
    const extensions = compactionExtensions();
    expect(extensions).toHaveLength(1);
    expect(readFileSync(extensions[0]!, 'utf8')).toContain("from '@earendil-works/pi-coding-agent'");
    expect(compactionLines()).toEqual([{ tokens: 100000, background: true, ratios: { ...BACKGROUND_COMPACT } }]);

    await client.call('settings.set', { autoCompact: { tokens: 200000, moments: [] } });
    await runTurn(client, threadId, 'third');
    expect(argvLines()).toHaveLength(2);
    expect(compactionLines().map(setting => setting.tokens)).toEqual([100000, 200000]);

    // Off: the next process runs without the compaction extension.
    await client.call('settings.set', { backgroundCompaction: false });
    await runTurn(client, threadId, 'fourth');
    expect(argvLines()).toHaveLength(3);
    expect(compactionLines()).toHaveLength(2);
    expect(compactionExtensions()).toHaveLength(2);
  });

  test('the copy Boite\'s extension hands pi draws a background divider, at a turn end or at pi\'s threshold', async () => {
    const { client, threadId } = await startThread();
    const readings = recordReadings(client, threadId);
    await runTurn(client, threadId, '[swapped] [taken] [usage] go on');
    // The copy pi swapped in names no size: the gauge waits for one instead of keeping the old count.
    expect(readings).toEqual(['pending', 40000, 15, 4321]);
    const parts = (await client.call('threads.get', { threadId })).messages.flatMap((message) => message.parts).filter(part => part.type === 'compaction');
    expect(parts).toEqual([
      { type: 'compaction', trigger: 'auto', preTokens: 100000, postTokens: null, background: true },
      { type: 'compaction', trigger: 'auto', preTokens: 170000, postTokens: 40000, background: true },
    ]);
  });

  test('a gauge a compaction left pending takes the next turn\'s first answer at once', async () => {
    const { client, threadId } = await startThread();
    await runTurn(client, threadId, '[swapped] go on');
    expect((await client.call('threads.get', { threadId })).context?.pending).toBe(true);
    const readings = recordReadings(client, threadId);
    await runTurn(client, threadId, '[usage] next');
    // 15 is the first answer's usage, written as it ends; 4321 is pi's count when the run settles.
    expect(readings).toEqual(['pending', 15, 4321]);
  });

});
