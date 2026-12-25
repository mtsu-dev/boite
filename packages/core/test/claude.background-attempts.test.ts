// A `background` turn and its prompt: only the first attempt of a turn the CLI opened by itself goes without one.
import { afterEach, beforeEach, describe, expect, spyOn, test } from 'bun:test';
import type { Turn } from '@boite/contracts';
import type { CoreClient } from '../src/client.ts';
import { refused } from '../src/errors.ts';
import { resumeAfterUpdate } from '../src/providers/update-resume.ts';
import { CAPACITY_CONTINUE_PROMPT, CAPACITY_RETRY } from '../src/threads/turn-attempts.ts';
import { waitFor } from './harness.ts';
import {
  assistant,
  calls,
  failure,
  harness,
  init,
  openClaudeThread,
  queries,
  runTurn,
  scripted,
  sdk,
  success,
  toolResult,
  useClaudeHarness,
} from './fixtures/claude-query.ts';
import type { FakeQuery } from './fixtures/claude-query.ts';

useClaudeHarness();

const SESSION = 'sess-own-run';
const WAKE_LABEL = 'Background work finished';
const delays = CAPACITY_RETRY.delaysMs;
beforeEach(() => { CAPACITY_RETRY.delaysMs = [20, 20, 20]; });
afterEach(() => { CAPACITY_RETRY.delaysMs = delays; });

const say = (fake: FakeQuery, text: string): void => fake.emit(assistant(SESSION, [{ type: 'text', text }]));
const overloaded = (fake: FakeQuery): void => {
  const text = 'API Error: 529 Overloaded';
  fake.emit(sdk({ type: 'assistant', session_id: SESSION, parent_tool_use_id: null, error: 'overloaded', message: { id: 'msg_err', role: 'assistant', model: 'claude-opus-5', content: [{ type: 'text', text }] } }));
  fake.emit(sdk({ ...(success(SESSION) as object), is_error: true, result: text }));
};

/** The user's turn leaves a shell in the background; `answer` writes what every later prompt gets. */
function shellThenAnswers(answer: (fake: FakeQuery, prompt: string) => void = fake => say(fake, 'finished the task')): void {
  scripted(() => undefined, (fake, prompt) => {
    fake.emit(init(SESSION));
    if (prompt.endsWith('start work')) {
      fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: SESSION, tasks: [{ task_id: 'bash-1', task_type: 'local_bash', description: 'run the tests' }] }));
    } else answer(fake, prompt);
    fake.emit(success(SESSION));
  });
}

/** The shell ends and the CLI goes on by itself, up to a tool call it still runs. */
function goesOnByItself(fake: FakeQuery): void {
  fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: SESSION, tasks: [] }));
  fake.emit(sdk({ type: 'system', subtype: 'task_notification', session_id: SESSION, task_id: 'bash-1', status: 'completed', output_file: '', summary: 'run the tests finished' }));
  fake.emit(init(SESSION));
  fake.emit(assistant(SESSION, [{ type: 'tool_use', id: 'toolu_read', name: 'Bash', input: { command: 'cat tests.log' } }]));
}

/** A thread whose CLI opened a turn by itself and is in a tool call of it. */
async function ownTurn(client: CoreClient, threadId: string): Promise<{ turn: Turn; finished: Promise<Turn> }> {
  expect(await runTurn(client, threadId, 'start work')).toBe('done');
  const started = client.next('turn.started', turn => turn.threadId === threadId, 5000);
  const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10000);
  void finished.catch(() => undefined);
  goesOnByItself(queries[0]!);
  const turn = await started;
  expect(turn.execution?.operation).toBe('background');
  await waitFor(() => harness.core.threads.handoff.toolsRunning(threadId) === 1);
  return { turn, finished };
}

const answers = (turn: Turn): string[] => harness.core.journal.listMessages(turn.threadId)
  .filter(message => message.turnId === turn.id && message.role === 'assistant')
  .flatMap(message => message.parts).flatMap(part => part.type === 'text' ? [part.text] : []);
const nothingToTake = (threadId: string) => harness.core.logs.select(record => record.event === 'driver.wake.gone' && record.threadId === threadId, 10);

describe('a later attempt of a turn the CLI opened by itself sends its prompt', () => {
  test('after an agent update, the new CLI resumes the session, reads the note and finishes the turn', async () => {
    const { client, threadId } = await openClaudeThread();
    shellThenAnswers();
    const { turn, finished } = await ownTurn(client, threadId);
    const { updates } = harness.core;
    const note = resumeAfterUpdate('Claude Code', '2.1.0', '2.1.1', false);
    spyOn(updates, 'wantsPause').mockReturnValue(true);
    spyOn(updates, 'resumeOf').mockImplementation(async () => { await Bun.sleep(50); return note; });
    expect(harness.core.threads.runner.requestPause(threadId, 'claude')).toBe(true);
    // The tool call runs to its end; the pause comes between it and the next one.
    await Bun.sleep(50);
    expect(queries[0]!.interrupts).toBe(0);
    queries[0]!.emit(toolResult(SESSION, 'toolu_read', '2 failed'));
    await waitFor(() => harness.core.threads.runner.isPaused(threadId));
    spyOn(updates, 'wantsPause').mockReturnValue(false);

    const done = await finished;
    expect(done).toMatchObject({ id: turn.id, status: 'done', execution: { operation: 'background' } });
    expect(calls.map(call => call.options.resume ?? null)).toEqual([null, SESSION]);
    expect(calls[1]!.prompts).toEqual([expect.stringContaining(note.prompt)]);
    expect(answers(done)).toEqual(['finished the task']);
    expect(await nothingToTake(threadId)).toEqual([]);
  });

  test.each([
    ['closed, after output', 0, true], ['closed, before any output', 0, false],
    ['kept warm, after output', 5, true], ['kept warm, before any output', 5, false],
  ] as const)('after the model was at capacity, its CLI %s', async (_, warmProcessMinutes, wrote) => {
    const { client, threadId } = await openClaudeThread();
    harness.core.settings.set({ warmProcessMinutes });
    shellThenAnswers();
    let finished: Promise<Turn>;
    if (wrote) {
      ({ finished } = await ownTurn(client, threadId));
      queries[0]!.emit(toolResult(SESSION, 'toolu_read', '2 failed'));
    } else {
      expect(await runTurn(client, threadId, 'start work')).toBe('done');
      finished = client.next('turn.finished', turn => turn.threadId === threadId, 10000);
      queries[0]!.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: SESSION, tasks: [] }));
    }
    overloaded(queries[0]!);

    const done = await finished;
    expect(done).toMatchObject({ status: 'done', execution: { operation: 'background' } });
    expect(answers(done).at(-1)).toBe('finished the task');
    // The session holds what the CLI was answering: the label of the turn is no request to send.
    expect(calls.flatMap(call => call.prompts).slice(1)).toEqual([CAPACITY_CONTINUE_PROMPT]);
    expect(calls).toHaveLength(warmProcessMinutes === 0 ? 2 : 1);
  });

  test('after a permission mode change its CLI refused', async () => {
    const { client, threadId } = await openClaudeThread();
    shellThenAnswers();
    const { finished } = await ownTurn(client, threadId);
    queries[0]!.refuse = 'setPermissionMode';
    await client.call('threads.update', { threadId, permissionMode: 'plan' });

    const done = await finished;
    expect(done).toMatchObject({ status: 'done', execution: { operation: 'background', permissionMode: 'plan' } });
    expect(calls.map(call => call.options.resume ?? null)).toEqual([null, SESSION]);
    expect(calls[1]!.prompts).toEqual([expect.stringContaining('The user set permission mode to plan. Resume where you stopped')]);
    expect(answers(done)).toEqual(['finished the task']);
  });

  test('after the session it resumes turns out to be gone, on a fresh one with the history', async () => {
    const { client, threadId } = await openClaudeThread();
    scripted(() => undefined, (fake, prompt) => {
      if (calls.length === 2) {
        fake.emit(sdk({ ...(failure(SESSION) as object), errors: [`No conversation found with session ID: ${SESSION}`] }));
        return;
      }
      fake.emit(init(calls.length === 1 ? SESSION : 'sess-fresh'));
      if (prompt.endsWith('start work')) fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: SESSION, tasks: [{ task_id: 'bash-1', task_type: 'local_bash', description: 'run the tests' }] }));
      else say(fake, 'finished the task');
      fake.emit(success(calls.length === 1 ? SESSION : 'sess-fresh'));
    });
    const { finished } = await ownTurn(client, threadId);
    queries[0]!.refuse = 'setPermissionMode';
    await client.call('threads.update', { threadId, permissionMode: 'plan' });

    const done = await finished;
    expect(done.status).toBe('done');
    expect(calls.map(call => call.options.resume ?? null)).toEqual([null, SESSION, null]);
    expect(calls[2]!.prompts).toHaveLength(1);
    expect(calls[2]!.prompts[0]).toContain('start work');
    expect(answers(done)).toEqual(['finished the task']);
  });
});

describe('a turn BoiteOS opened on a job that ended sends its prompt', () => {
  test.each([['closed', 0], ['kept warm', 5]] as const)('with the CLI %s and nothing written by it', async (_, warmProcessMinutes) => {
    const { client, threadId } = await openClaudeThread();
    harness.core.settings.set({ warmProcessMinutes });
    scripted(() => undefined, (fake, prompt) => {
      fake.emit(init(SESSION));
      say(fake, prompt.includes('Job j1:') ? 'read the build' : 'started the job');
      fake.emit(success(SESSION));
    });
    expect(await runTurn(client, threadId, 'start work')).toBe('done');
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10000);
    expect(await client.call('threads.jobWake', { threadId, job: 'j1', text: 'build failed: exit 2' })).toMatchObject({ outcome: 'started' });
    const done = await finished;
    expect(done).toMatchObject({ status: 'done', execution: { operation: 'background' } });
    expect(calls.flatMap(call => call.prompts)[1]).toContain('Job j1:\nbuild failed: exit 2');
    expect(answers(done)).toEqual(['read the build']);
  });

  test('beside output the CLI wrote by itself, which the turn shows first', async () => {
    const { client, threadId } = await openClaudeThread();
    harness.core.settings.set({ warmProcessMinutes: 5 });
    scripted(() => undefined, (fake, prompt) => {
      fake.emit(init(SESSION));
      say(fake, prompt.includes('Job j1:') ? 'read the build' : 'started the job');
      fake.emit(success(SESSION));
    });
    expect(await runTurn(client, threadId, 'start work')).toBe('done');
    // The CLI goes on by itself, and the job's end reaches the thread before that turn opens.
    const woken = Promise.withResolvers<void>();
    spyOn(harness.core.threads.deferred, 'wake').mockImplementationOnce(() => woken.resolve());
    say(queries[0]!, 'the tests passed');
    queries[0]!.emit(success(SESSION));
    await woken.promise;
    await Bun.sleep(20);
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10000);
    expect(await client.call('threads.jobWake', { threadId, job: 'j1', text: 'build failed: exit 2' })).toMatchObject({ outcome: 'started' });
    const done = await finished;
    expect(done.status).toBe('done');
    expect(calls).toHaveLength(1);
    expect(calls[0]!.prompts).toHaveLength(2);
    // The scripted messages share one id, so both texts land in one part.
    expect(answers(done).join('')).toBe('the tests passedread the build');
  });
});

describe('a turn the CLI opened by itself whose output is gone ends without a prompt, and the log says why', () => {
  test('when the CLI exited before the turn opened', async () => {
    const { client, threadId } = await openClaudeThread();
    harness.core.settings.set({ warmProcessMinutes: 5 });
    shellThenAnswers();
    expect(await runTurn(client, threadId, 'start work')).toBe('done');
    const { deferred } = harness.core.threads;
    const wake = deferred.wake.bind(deferred);
    const woken = Promise.withResolvers<void>();
    spyOn(deferred, 'wake').mockImplementationOnce(() => woken.resolve());
    goesOnByItself(queries[0]!);
    await woken.promise;
    harness.core.threads.releaseAgent(threadId);
    await waitFor(() => (queries[0] as unknown as { ended: boolean }).ended);
    await Bun.sleep(20);
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10000);
    wake(threadId, WAKE_LABEL);
    const done = await finished;
    expect(done).toMatchObject({ status: 'done', usage: null, execution: { operation: 'background' } });
    expect(answers(done)).toEqual([]);
    expect(calls.map(call => call.prompts.length)).toEqual([1]);
    expect(await nothingToTake(threadId)).toMatchObject([{ level: 'info', turnId: done.id }]);
  });

  test('when the thread moved on before the turn opened, so another CLI would serve it', async () => {
    const { client, threadId } = await openClaudeThread();
    shellThenAnswers();
    expect(await runTurn(client, threadId, 'start work')).toBe('done');
    const { deferred } = harness.core.threads;
    const wake = deferred.wake.bind(deferred);
    const woken = Promise.withResolvers<void>();
    spyOn(deferred, 'wake').mockImplementationOnce(() => woken.resolve());
    goesOnByItself(queries[0]!);
    await woken.promise;
    const thread = harness.core.threads.require(threadId);
    harness.core.journal.putThread({ ...thread, sessionGeneration: (thread.sessionGeneration ?? 0) + 1 });
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10000);
    wake(threadId, WAKE_LABEL);
    const done = await finished;
    expect(done).toMatchObject({ status: 'done', usage: null });
    expect(calls.map(call => call.prompts.length)).toEqual([1]);
    expect(await nothingToTake(threadId)).toMatchObject([{ level: 'info', turnId: done.id }]);
  });

  test.each(['still there', 'gone'] as const)('a wake held while the agent could not run, its CLI %s once it may', async cli => {
    const { client, threadId } = await openClaudeThread();
    shellThenAnswers();
    expect(await runTurn(client, threadId, 'start work')).toBe('done');
    const { agentRuntime } = harness.core;
    const held = Promise.withResolvers<() => void>();
    spyOn(agentRuntime, 'admit').mockImplementationOnce(() => { throw refused('Held: the agent is paused.', { reason: 'agent-held', threadId }); });
    spyOn(agentRuntime, 'whenAdmitted').mockImplementationOnce((_threadId, _key, retry) => held.resolve(retry));
    goesOnByItself(queries[0]!);
    queries[0]!.emit(toolResult(SESSION, 'toolu_read', 'all passed'));
    say(queries[0]!, 'the tests passed');
    queries[0]!.emit(success(SESSION));
    const retry = await held.promise;
    await Bun.sleep(20);
    if (cli === 'gone') {
      harness.core.threads.releaseAgent(threadId);
      await waitFor(() => (queries[0] as unknown as { ended: boolean }).ended);
      await Bun.sleep(20);
    }
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 10000);
    retry();
    const done = await finished;
    expect(done.status).toBe('done');
    // The CLI wrote that output: a prompt would ask for it twice.
    expect(calls.map(call => call.prompts.length)).toEqual([1]);
    expect(answers(done)).toEqual(cli === 'gone' ? [] : ['the tests passed']);
    expect(await nothingToTake(threadId)).toHaveLength(cli === 'gone' ? 1 : 0);
  });
});
