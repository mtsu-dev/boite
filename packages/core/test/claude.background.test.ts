import { afterEach, describe, expect, test } from 'bun:test';
import type { SDKMessage } from '@anthropic-ai/claude-agent-sdk';
import { AUTO_CONTINUE } from '../src/threads/auto-continue.ts';
import { SessionTasks } from '../src/drivers/claude/tasks.ts';
import type { SessionContext } from '../src/drivers/types.ts';
import type { SpawnedChild } from '../src/procs.ts';
import { waitFor } from './harness.ts';
import {
  answerEach,
  assistant,
  calls,
  claudeThread,
  harness,
  init,
  queries,
  runTurn,
  scripted,
  sdk,
  success,
  toolResult,
  useClaudeHarness,
} from './fixtures/claude-query.ts';

useClaudeHarness();

const carryOn = { ...AUTO_CONTINUE, delaysMs: [...AUTO_CONTINUE.delaysMs] };
afterEach(() => {
  Object.assign(AUTO_CONTINUE, { ...carryOn, delaysMs: [...carryOn.delaysMs] });
});

describe('claude driver: questions and background work', () => {
  test('a prompt sent during Claude CLI exit drainage uses a fresh process and carries its lost work', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const sessionId = 'sess-draining-crash';
    const exited = Promise.withResolvers<void>();
    const closed = Promise.withResolvers<void>();
    let child: SpawnedChild | undefined;
    scripted((fake, options) => {
      if (queries.length > 1) return;
      const spawned = options.spawnClaudeCodeProcess!({
        command: process.execPath,
        args: ['-e', "process.stdin.once('data', () => process.exit(3)); process.stdin.resume()"],
        env: { ...process.env },
        signal: new AbortController().signal,
      }) as SpawnedChild;
      child = spawned;
      const emit = spawned.emit.bind(spawned);
      spawned.emit = ((event: string | symbol, ...args: unknown[]) => {
        if (event !== 'close') return emit(event, ...args);
        void closed.promise.then(() => emit(event, ...args));
        return true;
      }) as SpawnedChild['emit'];
      spawned.once('exit', () => {
        fake.exitError = 'Claude Code process exited with code 3';
        fake.end();
        exited.resolve();
      });
    }, (fake, prompt, index) => {
      if (prompt.endsWith('start work')) {
        fake.emit(init(sessionId));
        fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId,
          tasks: [{ task_id: 'monitor', task_type: 'monitor', description: 'Watch the test build' }] }));
        fake.emit(success(sessionId));
      } else answerEach(sessionId)(fake, prompt, index);
    });

    expect(await runTurn(client, threadId, 'start work')).toBe('done');
    child!.stdin.write('exit');
    await exited.promise;
    const started = client.next('turn.started', turn => turn.threadId === threadId, 2500);
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 2500);
    try {
      await client.call('turns.start', { threadId, prompt: 'continue manually' });
      await started;
      // The SDK received exit before this turn started. Its stderr still has
      // time to drain while the core arrives at prompt composition.
      await Bun.sleep(100);
    } finally { closed.resolve(); }
    expect((await finished).status).toBe('done');
    expect(calls.map(call => call.prompts.length)).toEqual([1, 1]);
    expect(calls[1]?.prompts[0]).toContain('Background work did not finish before the agent process exited: "Watch the test build".');
    expect(harness.core.threads.backgroundLosses.owed(threadId)).toBe(false);
  });

  test.each(['wake crashes', 'Stop cancels the wake'])('%s leaves the notice for the next successful prompt', async (scenario) => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const sessionId = 'sess-lost-wake';
    const lostWork = 'Follow the test build';
    AUTO_CONTINUE.delaysMs = [20];
    scripted((fake, options) => {
      if (scenario !== 'wake crashes' || options.resume !== sessionId || queries.length !== 2) return;
      fake.exitError = 'Claude Code process exited with code 137';
      fake.end();
    }, (fake, prompt, index) => {
      if (prompt.endsWith('start work')) {
        fake.emit(init(sessionId));
        fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId,
          tasks: [{ task_id: 'monitor', task_type: 'monitor', description: lostWork }] }));
        fake.emit(success(sessionId));
      } else answerEach(sessionId)(fake, prompt, index);
    });

    expect(await runTurn(client, threadId, 'start work')).toBe('done');
    const notice = client.next('message.started', message => message.threadId === threadId && message.role === 'system'
      && message.parts.some(part => part.type === 'text' && part.text.includes(lostWork)), 2500);
    const woke = scenario === 'wake crashes'
      ? client.next('turn.finished', turn => turn.threadId === threadId && turn.execution?.backgroundRecovery === true, 2500)
      : null;
    queries[0]!.exitError = 'Claude Code process exited with code 137';
    queries[0]!.end();
    await notice;

    if (woke) expect((await woke).status).toBe('error');
    else expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    await Bun.sleep(350);
    expect(harness.core.journal.listTurns(threadId)).toHaveLength(woke ? 2 : 1);
    expect(await runTurn(client, threadId, 'continue manually')).toBe('done');
    expect(calls.at(-1)?.prompts.at(-1)).toContain(lostWork);
    expect(await runTurn(client, threadId, 'follow up')).toBe('done');
    expect(calls.at(-1)?.prompts.at(-1)).not.toContain(lostWork);
  });

  test('a background shell keeps the CLI after the turn, and what it writes when done opens a turn of its own', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const sessionId = 'sess-bg';
    scripted((fake) => {
      fake.emit(init(sessionId));
      fake.emit(assistant(sessionId, [{ type: 'tool_use', id: 'toolu_bg', name: 'Bash', input: { command: 'sleep 25', run_in_background: true } }]));
      fake.emit(sdk({ type: 'system', subtype: 'task_started', session_id: sessionId, task_id: 'bash-1', tool_use_id: 'toolu_bg', description: 'sleep 25', task_type: 'local_bash', is_backgrounded: true }));
      fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId, tasks: [
        { task_id: 'bash-1', task_type: 'local_bash', description: 'sleep 25' },
        { task_id: 'watch-1', task_type: 'monitor', description: 'file watcher', ambient: true },
      ] }));
      fake.emit(toolResult(sessionId, 'toolu_bg', 'Command running in background with ID: bash-1'));
      fake.emit(assistant(sessionId, [{ type: 'text', text: 'started' }]));
      fake.emit(success(sessionId));
    });
    const background = client.next('thread.background', (event) => event.threadId === threadId && event.tasks.length > 0, 10000);
    expect(await runTurn(client, threadId, 'run it in the background')).toBe('done');
    const running = await background;
    expect(running.tasks).toEqual([{ id: 'bash-1', kind: 'shell', description: 'sleep 25', toolId: 'toolu_bg', startedAt: expect.any(Number) }]);
    expect((await client.call('threads.get', { threadId })).background).toHaveLength(1);
    // warmProcessMinutes is 0, and still the CLI stays: closing it kills the shell.
    await Bun.sleep(300);
    expect(queries[0]!.closes).toBe(0);
    expect((queries[0] as unknown as { ended: boolean }).ended).toBe(false);

    const cleared = client.next('thread.background', (event) => event.threadId === threadId && event.tasks.length === 0, 10000);
    const woke = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    const fake = queries[0]!;
    fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId, tasks: [] }));
    fake.emit(sdk({ type: 'system', subtype: 'task_notification', session_id: sessionId, task_id: 'bash-1', tool_use_id: 'toolu_bg', status: 'completed', output_file: '', summary: 'sleep 25 finished' }));
    fake.emit(init(sessionId));
    fake.emit(sdk({ type: 'system', subtype: 'api_retry', session_id: sessionId, attempt: 1, max_retries: 10, retry_delay_ms: 500, error_status: 529, error: 'overloaded' }));
    fake.emit(assistant(sessionId, [{ type: 'text', text: 'FINISHED' }]));
    fake.emit(success(sessionId));
    await cleared;
    const turn = await woke;
    // Output adopted before its turn opened is diagnosed once, not again when handed over.
    expect(await harness.core.logs.select(record => record.event === 'driver.api.retry' && record.threadId === threadId, 10)).toHaveLength(1);
    expect(turn.status).toBe('done');
    expect(turn.execution?.operation).toBe('background');
    const messages = harness.core.journal.listMessages(threadId).filter((m) => m.turnId === turn.id);
    expect(messages.map((m) => m.role)).toEqual(['system', 'assistant']);
    expect(messages[0]?.parts[0]).toMatchObject({ type: 'text', displayText: 'Background work finished' });
    expect(messages[1]?.parts).toEqual([{ type: 'text', text: 'FINISHED' }]);
    // The background turn sent no prompt; the CLI went on by itself.
    expect(calls[0]!.prompts).toHaveLength(1);
    // Nothing left to keep it for: the cold rule closes it now.
    await waitFor(() => (queries[0] as unknown as { ended: boolean }).ended);
  });

  test('a run the CLI starts by itself and retries before any output holds the CLI and fails its turn visibly', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const sessionId = 'sess-bg-retry';
    scripted((fake) => {
      fake.emit(init(sessionId));
      fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId, tasks: [{ task_id: 'mon-ci', task_type: 'monitor', description: 'watch CI' }] }));
      fake.emit(success(sessionId));
    });
    expect(await runTurn(client, threadId, 'watch the CI')).toBe('done');
    const fake = queries[0]!;
    const opened = client.next('turn.started', (turn) => turn.threadId === threadId, 5000);
    const woke = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    // The monitor ends, the CLI answers its notification, and the API refuses:
    // no output until every retry is spent, which takes minutes for real.
    fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId, tasks: [] }));
    fake.emit(sdk({ type: 'system', subtype: 'task_notification', session_id: sessionId, task_id: 'mon-ci', status: 'completed', output_file: '', summary: 'CI failed' }));
    fake.emit(sdk({ type: 'system', subtype: 'api_retry', session_id: sessionId, attempt: 1, max_retries: 10, retry_delay_ms: 500, error_status: 503, error: 'server_error' }));
    // The wake turn opens on the retry alone and keeps the CLI from the idle window.
    expect((await opened).execution?.operation).toBe('background');
    expect(fake.closes).toBe(0);
    const said = 'API Error: 503 no available subscription for this model';
    fake.emit(sdk({ ...(success(sessionId) as object), is_error: true, result: said, api_error_status: 503 }));
    const turn = await woke;
    expect(turn.status).toBe('error');
    expect(turn.error).toContain('no available subscription');
  });

  test('a resume that reports the dead background work of the previous CLI still answers the prompt', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const sessionId = 'sess-dead-bg';
    // CLI 2.1.284, probed on 2026-09-30: a resumed process first reports each
    // background task the previous process left running, closes that report
    // with an empty result of its own, then runs the prompt.
    scripted((fake, options) => {
      if (options.resume !== sessionId) return;
      fake.emit(sdk({ type: 'system', subtype: 'task_notification', session_id: sessionId, task_id: 'bash-old', tool_use_id: 'toolu_old', status: 'stopped', output_file: '', summary: "Background shell command didn't finish before the previous session ended" }));
      fake.emit(init(sessionId));
      fake.emit(sdk({ ...(success(sessionId) as object), num_turns: 0, duration_api_ms: 0, stop_reason: null, total_cost_usd: 0, result: '', usage: { input_tokens: 0, output_tokens: 0, cache_read_input_tokens: 0, cache_creation_input_tokens: 0 } }));
    }, answerEach(sessionId));

    expect(await runTurn(client, threadId, 'start it')).toBe('done');
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'merge' });
    const turn = await finished;
    expect(turn.status).toBe('done');
    expect(turn.usage?.outputTokens).toBe(3);
    expect(calls.map((call) => call.options.resume ?? null)).toEqual([null, sessionId]);
    const answer = harness.core.journal.listMessages(threadId).filter((m) => m.turnId === turn.id && m.role === 'assistant');
    expect(answer.flatMap((m) => m.parts)).toEqual([{ type: 'text', text: 'answer 0' }]);
  });

  test('Stop on an idle thread, an archive and an account switch sweep what the released CLI left', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const swept: string[] = [];
    harness.core.procs.sweepSoon = (id: string): void => {
      swept.push(id);
    };
    const withBackground = (sessionId: string): void => scripted((fake) => {
      fake.emit(init(sessionId));
      fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId, tasks: [{ task_id: 'bash-1', task_type: 'local_bash', description: 'npm run dev' }] }));
      fake.emit(success(sessionId));
    });

    withBackground('sess-sweep');
    expect(await runTurn(client, threadId, 'start the dev server')).toBe('done');
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    expect(swept).toEqual([threadId]);

    const echo = (await client.call('accounts.list', {})).find((account) => account.providerId === 'echo')!;
    await client.call('threads.update', { threadId, accountId: echo.id });
    expect(swept).toEqual([threadId, threadId]);

    await client.call('threads.archive', { threadId, archived: true });
    expect(swept).toEqual([threadId, threadId, threadId]);
  });

  test("a subagent's own messages stay off the main message, and its API error does not fail the turn", async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const sessionId = 'sess-sub';
    /** What a subagent writes: the same shapes, tagged with the Agent call that runs it. */
    const sub = (type: 'assistant' | 'user', body: Record<string, unknown>): SDKMessage =>
      sdk({ type, session_id: sessionId, parent_tool_use_id: 'toolu_task', ...body });
    scripted((fake, options) => {
      fake.emit(init(sessionId));
      fake.emit(assistant(sessionId, [{ type: 'tool_use', id: 'toolu_task', name: 'Agent', input: { prompt: 'look around' } }]));
      // The hooks fire for the subagent's tools too, tagged with its agent id.
      const pre = options.hooks!.PreToolUse![0]!.hooks[0]!;
      void pre({ hook_event_name: 'PreToolUse', agent_id: 'agent-1', session_id: sessionId, transcript_path: '', cwd: harness.dataDir, tool_use_id: 'toolu_hooked', tool_name: 'Read', tool_input: {} }, 'toolu_hooked', { signal: new AbortController().signal });
      fake.emit(sub('assistant', { message: { id: 'msg_sub1', role: 'assistant', content: [
        { type: 'text', text: 'SUBAGENT THINKING ALOUD' },
        { type: 'tool_use', id: 'toolu_grep', name: 'Grep', input: { pattern: 'x' } },
      ], usage: { input_tokens: 50000 } } }));
      fake.emit(sdk({ type: 'stream_event', session_id: sessionId, parent_tool_use_id: 'toolu_task', event: { type: 'message_start', message: { id: 'msg_sub2' } } }));
      fake.emit(sdk({ type: 'stream_event', session_id: sessionId, parent_tool_use_id: 'toolu_task', event: { type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: 'SUBAGENT STREAM' } } }));
      fake.emit(sub('user', { message: { role: 'user', content: [{ type: 'tool_result', tool_use_id: 'toolu_grep', content: 'hit' }] } }));
      fake.emit(sub('assistant', { error: 'rate_limit', message: { id: 'msg_sub3', role: 'assistant', content: [{ type: 'text', text: 'API Error: 429' }] } }));
      fake.emit(toolResult(sessionId, 'toolu_task', 'the subagent report'));
      fake.emit(sdk({ type: 'assistant', session_id: sessionId, parent_tool_use_id: null, message: { id: 'msg_main', role: 'assistant', content: [{ type: 'text', text: 'MAIN ANSWER' }], usage: { input_tokens: 120, cache_read_input_tokens: 30 } } }));
      fake.emit(success(sessionId));
      fake.end();
    });

    expect(await runTurn(client, threadId, 'explore')).toBe('done');
    const thread = await client.call('threads.get', { threadId });
    const parts = thread.messages.filter((message) => message.role === 'assistant').flatMap((message) => message.parts);
    expect(parts.some((part) => part.type === 'error')).toBe(false);
    expect(parts.filter((part) => part.type === 'tool').map((part) => part.type === 'tool' ? part.toolId : '')).toEqual(['toolu_task']);
    const texts = parts.filter((part) => part.type === 'text').map((part) => part.type === 'text' ? part.text : '');
    expect(texts).toEqual(['MAIN ANSWER']);
    // The meter is the main loop's last request, never the subagent's prompt.
    expect(thread.context?.tokens).toBe(150);
  });

  test('a background subagent talking after the turn opens no turn of its own', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const sessionId = 'sess-bg-sub';
    scripted((fake) => {
      fake.emit(init(sessionId));
      fake.emit(assistant(sessionId, [{ type: 'tool_use', id: 'toolu_agent', name: 'Agent', input: { prompt: 'dig', run_in_background: true } }]));
      fake.emit(sdk({ type: 'system', subtype: 'task_started', session_id: sessionId, task_id: 'agent-1', tool_use_id: 'toolu_agent', description: 'dig', task_type: 'local_agent', is_backgrounded: true }));
      fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId, tasks: [{ task_id: 'agent-1', task_type: 'local_agent', description: 'dig' }] }));
      fake.emit(toolResult(sessionId, 'toolu_agent', 'Async agent launched'));
      fake.emit(success(sessionId));
    });
    expect(await runTurn(client, threadId, 'dig in the background')).toBe('done');
    const team = await client.call('delegation.get', { threadId });
    expect(team.nativeAgents).toHaveLength(1);
    expect(team.nativeAgents[0]).toMatchObject({ toolId: 'toolu_agent', task: 'dig', status: 'running' });

    queries[0]!.emit(sdk({ type: 'assistant', session_id: sessionId, parent_tool_use_id: 'toolu_agent', message: { id: 'msg_bg', role: 'assistant', content: [{ type: 'text', text: 'still digging' }] } }));
    await Bun.sleep(300);
    expect(harness.core.journal.listTurns(threadId)).toHaveLength(1);
    expect((await client.call('threads.get', { threadId })).status).toBe('idle');
    await client.call('turns.stop', { threadId });
    expect((await client.call('delegation.get', { threadId })).nativeAgents[0]?.status).toBe('unknown');
  });

  test('output the CLI writes while the last turn is still closing opens its turn right after', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const sessionId = 'sess-bg-race';
    scripted((fake) => {
      fake.emit(init(sessionId));
      fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId, tasks: [{ task_id: 'bash-3', task_type: 'local_bash', description: 'sleep 1' }] }));
      fake.emit(assistant(sessionId, [{ type: 'text', text: 'started' }]));
      fake.emit(success(sessionId));
      // Before the core saved that turn: the task ends and the CLI goes on by itself.
      fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId, tasks: [] }));
      fake.emit(assistant(sessionId, [{ type: 'text', text: 'ON ITS OWN' }]));
      fake.emit(success(sessionId));
    });
    const woke = client.next('turn.finished', (turn) => turn.threadId === threadId && turn.execution?.operation === 'background', 10000);
    expect(await runTurn(client, threadId, 'run it')).toBe('done');
    const turn = await woke;
    expect(turn.status).toBe('done');
    const texts = (turnId: string) => harness.core.journal.listMessages(threadId).filter((m) => m.turnId === turnId && m.role === 'assistant').flatMap((m) => m.parts).map((p) => (p.type === 'text' ? p.text : ''));
    expect(texts(turn.id)).toEqual(['ON ITS OWN']);
    const first = harness.core.journal.listMessages(threadId).find((m) => m.role === 'user')!.turnId;
    expect(texts(first)).toEqual(['started']);
  });

  test('a turn of the user that takes over a run the CLI started by itself is not closed by that run', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const sessionId = 'sess-bg-takeover';
    harness.core.settings.set({ warmProcessMinutes: 5 });
    scripted((fake) => {
      fake.emit(init(sessionId));
      fake.emit(success(sessionId));
    });
    expect(await runTurn(client, threadId, 'first')).toBe('done');
    // The core is told the output is there, but the user's prompt gets in first.
    const fake = queries[0]!;
    const threads = harness.core.threads.deferred;
    const wake = threads.wake.bind(threads);
    const woken = Promise.withResolvers<void>();
    threads.wake = () => woken.resolve();
    fake.emit(assistant(sessionId, [{ type: 'text', text: 'ON ITS OWN' }]));
    await woken.promise;
    threads.wake = wake;
    await client.call('threads.update', { threadId, model: 'claude-opus-5' });
    const control = Promise.withResolvers<void>();
    const changing = Promise.withResolvers<void>();
    const setModel = fake.setModel.bind(fake);
    fake.setModel = async model => {
      changing.resolve();
      await control.promise;
      await setModel(model);
    };
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    const turn = await client.call('turns.start', { threadId, prompt: 'second' });
    await changing.promise;
    try {
      // A follow-up must not pass the initial prompt while its settings are pending.
      expect(calls[0]!.prompts).toEqual(['first']);
      expect(await client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'follow-up', clientRequestId: 'claude_takeover_01' })).toEqual({ accepted: false });
      expect(calls[0]!.prompts).toEqual(['first']);
    } finally {
      control.resolve();
    }
    await waitFor(() => calls[0]?.prompts.length === 2);
    expect(calls[0]!.prompts).toEqual(['first', 'second']);
    expect(await client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'follow-up', clientRequestId: 'claude_takeover_01' })).toEqual({ accepted: true });
    await waitFor(() => calls[0]?.prompts.length === 3);
    expect(calls[0]!.prompts).toEqual(['first', 'second', 'follow-up']);
    // The CLI's own run ends: that result is not the user's.
    fake.emit(success(sessionId));
    await Bun.sleep(100);
    expect((await client.call('threads.get', { threadId })).status).toBe('running');
    fake.emit(assistant(sessionId, [{ type: 'text', text: 'answer to second' }]));
    fake.emit(success(sessionId));
    expect((await finished).status).toBe('done');
    harness.core.settings.set({ warmProcessMinutes: 0 });
  });

  test('a prompt the CLI folds into the run a monitor event started ends with that run, stopped tasks and all', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const sessionId = 'sess-bg-folded';
    harness.core.settings.set({ warmProcessMinutes: 5 });
    scripted((fake) => {
      fake.emit(init(sessionId));
      fake.emit(sdk({ type: 'system', subtype: 'task_started', session_id: sessionId, task_id: 'mon-pr', description: 'watch PR', task_type: 'monitor' }));
      fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId, tasks: [{ task_id: 'mon-pr', task_type: 'monitor', description: 'watch PR' }] }));
      fake.emit(assistant(sessionId, [{ type: 'text', text: 'watching' }]));
      fake.emit(success(sessionId));
    });
    expect(await runTurn(client, threadId, 'first')).toBe('done');
    // A monitor event starts a run of the CLI's own; the core hears of it as
    // the next turn comes in.
    const fake = queries[0]!;
    const threads = harness.core.threads.deferred;
    const wake = threads.wake.bind(threads);
    const woken = Promise.withResolvers<void>();
    threads.wake = () => woken.resolve();
    fake.emit(init(sessionId));
    fake.emit(assistant(sessionId, [{ type: 'tool_use', id: 'toolu_gh', name: 'Bash', input: { command: 'gh pr checks' } }]));
    await woken.promise;
    threads.wake = wake;
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'answer in json' });
    await waitFor(() => calls[0]?.prompts.length === 2);
    // The CLI takes the prompt between tool rounds, stops its monitor and
    // answers: one result, which names the prompt it folded in.
    fake.emit(toolResult(sessionId, 'toolu_gh', 'pending'));
    fake.emit(assistant(sessionId, [{ type: 'tool_use', id: 'toolu_stop', name: 'TaskStop', input: { task_id: 'mon-pr' } }]));
    fake.emit(sdk({ type: 'system', subtype: 'task_notification', session_id: sessionId, task_id: 'mon-pr', status: 'stopped', output_file: '', summary: 'stopped' }));
    fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId, tasks: [] }));
    fake.emit(toolResult(sessionId, 'toolu_stop', 'Successfully stopped task: mon-pr'));
    fake.emit(assistant(sessionId, [{ type: 'text', text: '{"status":"pending"}' }]));
    fake.emit(sdk({ ...(success(sessionId) as object), user_message_uuid: calls[0]!.ids[1], user_message_uuids: [calls[0]!.ids[1]] }));
    expect((await finished).status).toBe('done');
    expect((await client.call('threads.get', { threadId })).status).not.toBe('running');
    harness.core.settings.set({ warmProcessMinutes: 0 });
  });

  test('Stop on an idle thread ends the work it still runs in the background', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    scripted((fake) => {
      fake.emit(init('sess-stop-bg'));
      fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: 'sess-stop-bg', tasks: [{ task_id: 'bash-2', task_type: 'local_bash', description: 'npm run dev' }] }));
      fake.emit(success('sess-stop-bg'));
    });
    expect(await runTurn(client, threadId, 'serve')).toBe('done');
    await waitFor(() => (harness.core.threads.get(threadId).background ?? []).length === 1);
    const cleared = client.next('thread.background', (event) => event.threadId === threadId && event.tasks.length === 0, 10000);
    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    await cleared;
    await waitFor(() => (queries[0] as unknown as { ended: boolean }).ended);
  });

  test('a monitor left past the turn reaches every row, and the row forgets it once it ends', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    scripted((fake) => {
      fake.emit(init('sess-monitor'));
      fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: 'sess-monitor', tasks: [{ task_id: 'mon-1', task_type: 'monitor', description: 'watch CI' }] }));
      fake.emit(success('sess-monitor'));
    });
    const watching = client.next('thread.updated', (summary) => summary.id === threadId && (summary.backgroundWork?.kinds.length ?? 0) > 0, 10000);
    expect(await runTurn(client, threadId, 'watch CI')).toBe('done');
    const row = await watching;
    expect(row.backgroundWork).toEqual({ kinds: ['monitor'], since: expect.any(Number) });
    await waitFor(() => harness.core.journal.getThread(threadId)?.status === 'idle');
    // A client that connects later reads it from the list, not from an event it missed.
    const listed = (await client.call('threads.list', {})).find((summary) => summary.id === threadId);
    expect(listed?.status).toBe('idle');
    expect(listed?.backgroundWork?.kinds).toEqual(['monitor']);

    const ended = client.next('thread.updated', (summary) => summary.id === threadId && summary.backgroundWork === null, 10000);
    queries[0]!.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: 'sess-monitor', tasks: [] }));
    expect((await ended).backgroundWork).toBeNull();
    await client.call('turns.stop', { threadId }).catch(() => undefined);
  });

  test('a CLI that answers a task notification it got at the end of the turn keeps running and gets its wake turn', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const sessionId = 'sess-bg-late';
    scripted((fake) => {
      fake.emit(init(sessionId));
      fake.emit(assistant(sessionId, [{ type: 'tool_use', id: 'toolu_wait', name: 'Bash', input: { command: 'sleep 20', run_in_background: true } }]));
      fake.emit(sdk({ type: 'system', subtype: 'task_started', session_id: sessionId, task_id: 'bash-w', tool_use_id: 'toolu_wait', description: 'sleep 20', task_type: 'local_bash', is_backgrounded: true }));
      fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId, tasks: [{ task_id: 'bash-w', task_type: 'local_bash', description: 'sleep 20' }] }));
      fake.emit(toolResult(sessionId, 'toolu_wait', 'Command running in background with ID: bash-w'));
      fake.emit(assistant(sessionId, [{ type: 'text', text: 'waiting on the job' }]));
      // The task ends in the same second as the turn: the CLI says so before the turn's result.
      fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId, tasks: [] }));
      fake.emit(sdk({ type: 'system', subtype: 'task_notification', session_id: sessionId, task_id: 'bash-w', tool_use_id: 'toolu_wait', status: 'completed', output_file: '', summary: 'sleep 20 finished' }));
      fake.emit(success(sessionId));
    });
    expect(await runTurn(client, threadId, 'wait for the job')).toBe('done');
    // warmProcessMinutes is 0, yet the CLI gets its moment to answer the notification.
    await Bun.sleep(300);
    expect(queries[0]!.closes).toBe(0);
    expect((queries[0] as unknown as { ended: boolean }).ended).toBe(false);
    const woke = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    const fake = queries[0]!;
    fake.emit(init(sessionId));
    fake.emit(assistant(sessionId, [{ type: 'tool_use', id: 'toolu_tail', name: 'Bash', input: { command: 'tail job.log' } }]));
    fake.emit(toolResult(sessionId, 'toolu_tail', 'job ok'));
    fake.emit(assistant(sessionId, [{ type: 'text', text: 'JOB DONE' }]));
    fake.emit(success(sessionId));
    const turn = await woke;
    expect(turn.status).toBe('done');
    expect(turn.execution?.operation).toBe('background');
    const messages = harness.core.journal.listMessages(threadId).filter((m) => m.turnId === turn.id);
    expect(messages.at(-1)?.parts.at(-1)).toEqual({ type: 'text', text: 'JOB DONE' });
    expect(calls).toHaveLength(1);
    await waitFor(() => (queries[0] as unknown as { ended: boolean }).ended);
  });

  test('an idle CLI exit names unfinished work in the thread and wakes the agent once', async () => {
    AUTO_CONTINUE.delaysMs = [30, 30];
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const sessionId = 'sess-bg-crash';
    scripted((fake) => {
      // The CLI the resume opens answers it.
      if (queries.length > 1) { fake.emit(init(sessionId)); fake.emit(assistant(sessionId, [{ type: 'text', text: 'relaunched the waiter' }])); fake.emit(success(sessionId)); return; }
      fake.emit(init(sessionId));
      fake.emit(assistant(sessionId, [{ type: 'tool_use', id: 'toolu_ci', name: 'Bash', input: { command: 'gh run watch', run_in_background: true } }]));
      fake.emit(sdk({ type: 'system', subtype: 'task_started', session_id: sessionId, task_id: 'bash-ci', tool_use_id: 'toolu_ci', description: 'gh run watch', task_type: 'local_bash', is_backgrounded: true }));
      fake.emit(sdk({ type: 'system', subtype: 'background_tasks_changed', session_id: sessionId, tasks: [
        { task_id: 'bash-ci', task_type: 'local_bash', description: 'gh run watch' },
        { task_id: 'mon-ci', task_type: 'monitor', description: 'watch test CI' },
        { task_id: 'review', run_id: 'run-2', task_type: 'local_agent', description: 'review test patch' },
        { task_id: 'ambient', task_type: 'monitor', description: 'internal watcher', ambient: true },
      ] }));
      fake.emit(sdk({ type: 'system', subtype: 'task_notification', session_id: sessionId, task_id: 'review',
        run_id: 'run-1', status: 'completed', summary: 'The previous run finished' }));
      fake.emit(sdk({ type: 'system', subtype: 'task_started', session_id: sessionId, task_id: 'ambient', description: 'internal watcher', task_type: 'monitor', is_backgrounded: true, ambient: true }));
      fake.emit(toolResult(sessionId, 'toolu_ci', 'Command running in background with ID: bash-ci'));
      fake.emit(success(sessionId));
    });
    expect(await runTurn(client, threadId, 'wait for CI')).toBe('done');
    // The CLI stays for its task, then dies with it.
    await Bun.sleep(100);
    const cleared = client.next('thread.background', (event) => event.threadId === threadId && event.tasks.length === 0, 10000);
    const notice = client.next('message.started', message => message.threadId === threadId && message.role === 'system'
      && message.parts.some(part => part.type === 'text' && part.text.includes('watch test CI')), 2500);
    const woke = client.next('turn.finished', turn => turn.threadId === threadId && turn.execution?.backgroundRecovery === true, 5000);
    void woke.catch(() => undefined);
    const before = performance.now();
    queries[0]!.exitError = 'Claude Code process exited with code 137';
    queries[0]!.end();
    await cleared;
    const line = 'Background work did not finish before the agent process exited: "gh run watch", "watch test CI", "review test patch".';
    expect((await notice).parts).toEqual([{ type: 'text', text: line, displayText: line, backgroundLost: true }]);
    expect((await woke).status).toBe('done');
    const elapsed = performance.now() - before;
    expect(calls[1]!.prompts[0]).toContain(line);
    const { backgroundHistory } = await client.call('threads.get', { threadId });
    expect(backgroundHistory?.find(task => task.id === 'bash-ci')).toMatchObject({ state: 'ended', reason: 'no-longer-reported' });
    await Bun.sleep(200);
    expect(harness.core.journal.listTurns(threadId)).toHaveLength(2);
    if (process.env.BOITE_MEASURE_LOST_WORK === '1') console.log(`CLI exit to completed wake: ${elapsed.toFixed(1)} ms`);
  });
});

test('a resumed task run is current by identity, whatever its ID sorts as', () => {
  const tasks = new SessionTasks();
  const ctx = {} as SessionContext;
  const system = (frame: Record<string, unknown>) => tasks.noted({ type: 'system', session_id: 's', ...frame } as unknown as Extract<SDKMessage, { type: 'system' }>, ctx);
  system({ subtype: 'background_tasks_changed', tasks: [{ task_id: 'review', run_id: 'run-b', task_type: 'local_agent', description: 'review test patch' }] });
  system({ subtype: 'task_started', task_id: 'review', run_id: 'run-a', description: 'review test patch', task_type: 'local_agent', is_backgrounded: true });
  system({ subtype: 'task_notification', task_id: 'review', run_id: 'run-a', status: 'completed', summary: 'done' });
  expect(tasks.lost()).toEqual([]);
  // The superseded run's late snapshot does not bring it back.
  system({ subtype: 'background_tasks_changed', tasks: [{ task_id: 'review', run_id: 'run-b', task_type: 'local_agent', description: 'review test patch' }] });
  expect(tasks.lost()).toEqual([]);
});
