import { describe, expect, test } from 'bun:test';
import type { ChildProcess } from 'node:child_process';
import { rmSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { MessagePart, RpcEvents } from '@boite/contracts';
import { waitFor } from './harness.ts';
import {
  answerEach,
  assistant,
  calls,
  claudeThread,
  type FakeQuery,
  failure,
  harness,
  init,
  interrupted,
  queries,
  runTurn,
  scripted,
  sdk,
  streamEvent,
  success,
  useClaudeHarness,
} from './fixtures/claude-query.ts';

useClaudeHarness();

describe('claude driver', () => {
  test('a rejected Claude login updates the account and passive checks do not restore it', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const accountId = harness.core.threads.require(threadId).accountId;
    scripted(fake => {
      fake.emit(sdk({ ...(assistant('sess-expired', []) as object), error: 'authentication_failed' }));
      fake.emit(sdk({ ...(failure('sess-expired') as object), errors: ['Failed to authenticate: OAuth session expired and could not be refreshed'] }));
      fake.end();
    });
    expect(await runTurn(client, threadId, 'test')).toBe('error');
    expect(harness.core.accounts.require(accountId).status).toBe('unauthenticated');
    expect((await client.call('accounts.check', { accountId })).status).toBe('unauthenticated');
    expect((await client.call('accounts.list', {})).find(account => account.id === accountId)?.status).toBe('unauthenticated');
  });

  test.each([
    { status: 403, labelled: true, account: 'ok', said: 'Failed to authenticate. API Error: 403 Your organization does not have access to this model.' },
    { status: 401, labelled: true, account: 'unauthenticated', said: 'Failed to authenticate. API Error: 401 invalid x-api-key' },
    // A 401 the CLI reports in its result alone, in words the text matcher does not know.
    { status: 401, labelled: false, account: 'unauthenticated', said: 'invalid x-api-key' },
  ])('an HTTP $status result (labelled $labelled) leaves the account $account', async ({ status, labelled, account, said }) => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const accountId = harness.core.threads.require(threadId).accountId;
    const session = `sess-${status}`;
    scripted(fake => {
      // CLI 2.1.288 labels a 403 authentication_failed, as it does a 401; only the result names the status.
      if (labelled) fake.emit(sdk({ ...(assistant(session, []) as object), error: 'authentication_failed' }));
      fake.emit(sdk({ ...(success(session) as object), is_error: true, result: said, api_error_status: status }));
      fake.end();
    });
    expect(await runTurn(client, threadId, 'go')).toBe('error');
    expect(harness.core.accounts.require(accountId).status).toBe(account);
    const error = harness.core.journal.listTurns(threadId).at(-1)?.error;
    if (status === 403) {
      // The API's own words, and no "sign in again" a new login cannot answer.
      expect(error).toBe('Claude refused this request; the account is still signed in. API Error: 403 Your organization does not have access to this model.');
      // The next turn on the account is not refused as signed out.
      scripted(fake => {
        fake.emit(assistant('sess-next', [{ type: 'text', text: 'fine' }]));
        fake.emit(success('sess-next'));
        fake.end();
      });
      expect(await runTurn(client, threadId, 'again')).toBe('done');
    } else {
      expect(error).toBe(labelled ? 'Claude could not authenticate this account. Sign in again to reconnect.' : said);
    }
  });

  test('an API error keeps the reason the CLI wrote with it', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const said = 'Request too large (max 32MB). Accumulated images and attachments in the conversation pushed the request over the limit.';
    scripted(fake => {
      // What CLI 2.1.289 emits when a proxy answers 413 to a request carrying screenshots.
      fake.emit(sdk({ ...(assistant('sess-413', [{ type: 'text', text: said }]) as object), error: 'invalid_request', is_api_error_message: true }));
      fake.emit(sdk({ ...(success('sess-413') as object), is_error: true, result: said, api_error_status: 413 }));
      fake.end();
    });
    expect(await runTurn(client, threadId, 'show the screenshots')).toBe('error');
    expect(harness.core.journal.listTurns(threadId).at(-1)?.error).toBe(`Claude refused the request as invalid. ${said}`);
  });

  test('a context compaction cannot shrink names the instruction file that fills it and resumes nothing', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    // The project entry an agent grew into a 364 KB log of its work (2026-11-20).
    const entry = join(harness.dataDir, 'AGENTS.md');
    writeFileSync(entry, 'x'.repeat(60 * 1024));
    const said = 'Autocompact is thrashing: the context refilled to the limit within 3 turns of the previous compact, 3 times in a row. A file being read or a tool output is likely too large for the context window. Try reading in smaller chunks, or use /clear to start fresh.';
    try {
      scripted(fake => {
        // What CLI 2.1.329 emits once three compactions in a row could not hold.
        fake.emit(sdk({ ...(assistant('sess-full', [{ type: 'text', text: said }]) as object), error: 'invalid_request', is_api_error_message: true }));
        fake.emit(sdk({ ...(success('sess-full') as object), is_error: true, result: said }));
        fake.end();
      });
      expect(await runTurn(client, threadId, 'go on')).toBe('error');
      const error = harness.core.journal.listTurns(threadId).at(-1)?.error ?? '';
      expect(error).toContain('Claude could not compact this conversation');
      expect(error).toContain(`likely in every request: ${entry} (60 KB)`);
      expect(error).not.toContain('refused the request as invalid');
      await Bun.sleep(100);
      expect(harness.core.journal.listTurns(threadId)).toHaveLength(1);
      expect((await client.call('threads.get', { threadId })).retry).toBeNull();
    } finally { rmSync(entry, { force: true }); }
  });

  test('an API error the CLI cannot name shows its text, once', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const said = 'API Error: upstream stream interrupted';
    scripted(fake => {
      // A proxy cut the stream: the CLI has no code for it, only its text.
      fake.emit(sdk({ ...(assistant('sess-cut', [{ type: 'text', text: said }]) as object), error: 'unknown', is_api_error_message: true }));
      fake.emit(sdk({ ...(success('sess-cut') as object), is_error: true, result: said }));
      fake.end();
    });
    expect(await runTurn(client, threadId, 'go on')).toBe('error');
    expect(harness.core.journal.listTurns(threadId).at(-1)?.error).toBe(said);
    const thread = await client.call('threads.get', { threadId });
    const parts: MessagePart[] = thread.messages[thread.messages.length - 1]?.parts ?? [];
    expect(parts.filter(part => part.type === 'error')).toEqual([{ type: 'error', message: said }]);
  });

  test('an OAuth failure before the first prompt marks the focused account signed out', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const accountId = harness.core.threads.require(threadId).accountId;
    scripted(fake => {
      fake.emit(sdk({ ...(failure('') as object), errors: ['Failed to authenticate: OAuth session expired and could not be refreshed'] }));
      fake.end();
    });
    const updated = client.next('accounts.updated', account => account.id === accountId && account.status === 'unauthenticated', 5000);
    await client.call('threads.focus', { threadId });
    expect((await updated).status).toBe('unauthenticated');
    expect(harness.core.journal.listTurns(threadId)).toHaveLength(0);
  });

  test('stop interrupts the query and the turn ends stopped', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);

    scripted((fake) => {
      fake.emit(init('sess-stop'));
    });

    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'take your time' });
    await waitFor(() => queries.length === 1);

    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    const done = await finished;
    expect(done.status).toBe('stopped');
    expect(queries[0]?.interrupts).toBe(1);
    // The CLI's own error result for the interrupt is the stop, not a failure.
    expect(done.error).toBeNull();
    // Its usage is still counted.
    expect(done.usage?.costUsdEquivalent).toBe(0.002);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.messages.flatMap((message) => message.parts).some((part) => part.type === 'error')).toBe(false);
    expect(thread.status).toBe('idle');
  });

  // A CLI in a SessionStart hook answers no interrupt until the hook ends, and
  // its stream ends only once the process is gone, as the real SDK's does.
  test.each([
    { name: 'a SessionStart hook it reported', hook: 'before', threshold: false, interrupts: 0, within: 700 },
    { name: 'its boot, met by a SessionStart hook', hook: 'after', threshold: false, interrupts: 1, within: 700 },
    { name: 'the check of its compaction threshold', hook: 'none', threshold: true, interrupts: 0, within: 700 },
    { name: 'a hold it did not report', hook: 'none', threshold: false, interrupts: 1, within: 2_500 },
  ])('a stop the CLI cannot take during $name ends its process', async ({ hook, threshold, interrupts, within }) => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    if (threshold) await client.call('settings.set', { autoCompact: { tokens: 200_000, moments: ['cache-expiry'] } });
    let cli: ChildProcess | null = null;
    let stuck: FakeQuery | null = null;
    const hookStarted = sdk({ type: 'system', subtype: 'hook_started', hook_id: 'h1', hook_name: 'SessionStart:startup', hook_event: 'SessionStart', session_id: 'sess-hook' });
    scripted((fake, options) => {
      // The threshold's probe answers at once and runs no hook.
      if (options.persistSession === false || stuck !== null) return;
      stuck = fake;
      fake.heldInterrupt = true;
      fake.heldContextUsage = threshold;
      fake.endsOnRequest = false;
      const child = options.spawnClaudeCodeProcess!({
        command: process.execPath, args: ['-e', 'setInterval(() => {}, 1 << 30)'],
        env: { ...process.env }, signal: new AbortController().signal,
      });
      child.once('exit', () => fake.end());
      if (hook === 'before') fake.emit(hookStarted);
      cli = child as unknown as ChildProcess;
    }, (fake, prompt, index) => { if (fake !== stuck) answerEach('sess-next')(fake, prompt, index); });

    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 15000);
    await client.call('turns.start', { threadId, prompt: 'hello' });
    await waitFor(() => cli !== null);
    await Bun.sleep(50);
    const stoppedAt = Date.now();
    await client.call('turns.stop', { threadId });
    if (hook === 'after') { await Bun.sleep(100); (stuck as FakeQuery | null)?.emit(hookStarted); }
    const done = await finished;
    expect(done.status).toBe('stopped');
    expect((stuck as FakeQuery | null)?.interrupts).toBe(interrupts);
    // Without this, the 3 s grace and then the SDK's own close (2 s, 7 s on Windows).
    expect(Date.now() - stoppedAt).toBeLessThan(within);
    const exited = cli as ChildProcess | null;
    expect(exited?.exitCode !== null || exited?.signalCode !== null).toBe(true);
    // A CLI stopped before its init wrote no transcript: the next turn starts a session instead of resuming that one.
    expect(await runTurn(client, threadId, 'again')).toBe('done');
    expect(calls.at(-1)?.options.resume).toBeUndefined();
  });

  test('a stop while a tool call is still being typed closes its card', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    scripted((fake) => {
      fake.emit(init('sess-stop-tool'));
      fake.emit(streamEvent('sess-stop-tool', { type: 'message_start', message: { id: 'msg_api' } }));
      fake.emit(streamEvent('sess-stop-tool', { type: 'content_block_start', index: 0, content_block: { type: 'tool_use', id: 'tool_cut', name: 'Bash', input: {} } }));
      fake.emit(streamEvent('sess-stop-tool', { type: 'content_block_delta', index: 0, delta: { type: 'input_json_delta', partial_json: '{"command": "c' } }));
    });
    const opened = client.next('message.delta', ({ threadId: id, text }) => id === threadId && text === '{"command": "c', 5000);
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'look around' });
    await opened;
    await client.call('turns.stop', { threadId });
    expect((await finished).status).toBe('stopped');
    const thread = await client.call('threads.get', { threadId });
    const tools = thread.messages.flatMap((message) => message.parts).filter((part) => part.type === 'tool');
    expect(tools.map((part) => part.status)).toEqual(['error']);
  });

  test('the CLI exiting on its interrupt result after a stop is not reported as an error', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const errors: string[] = [];
    const off = harness.core.bus.onAny((name, payload) => {
      const log = payload as { level?: string; message?: string };
      if (name === 'core.log' && log.level === 'error') errors.push(log.message ?? '');
    });
    try {
      scripted((fake) => {
        fake.exitError = '[ede_diagnostic] result_type=user last_content_type=n/a stop_reason=tool_use';
        fake.emit(init('sess-stop-exit'));
      });
      const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
      await client.call('turns.start', { threadId, prompt: 'take your time' });
      await waitFor(() => queries.length === 1);
      await client.call('turns.stop', { threadId });
      expect((await finished).status).toBe('stopped');
      await waitFor(() => (queries[0]?.closes ?? 0) > 0 || errors.length > 0, 5000).catch(() => undefined);
      await new Promise((resolve) => setTimeout(resolve, 50));
      expect(errors).toEqual([]);
    } finally { off(); }
  });

  test('an aborted result nobody asked for is still an error', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);

    scripted((fake) => {
      fake.emit(init('sess-aborted'));
      fake.emit(interrupted());
      fake.end();
    });

    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'go' });
    const done = await finished;
    expect(done.status).toBe('error');
    expect(done.error).toContain('[ede_diagnostic]');
  });

  test('an error result ends the turn with the reason the CLI gave', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);

    scripted((fake) => {
      fake.emit(init('sess-fail'));
      fake.emit(failure('sess-fail'));
      fake.end();
    });

    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'break' });
    const done = await finished;
    expect(done.status).toBe('error');
    expect(done.error).toBe('the tool loop gave up');

    const thread = await client.call('threads.get', { threadId });
    const parts: MessagePart[] = thread.messages[thread.messages.length - 1]?.parts ?? [];
    expect(parts).toEqual([{ type: 'error', message: 'the tool loop gave up' }]);
    expect(thread.status).toBe('error');
  });

  test('a resume whose transcript is gone starts a fresh session with the history, once', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);

    // Query 1 opens the session, query 2 asks to resume it and the CLI no longer
    // has it (its answer, word for word), query 3 is the fresh start.
    scripted((fake, options) => {
      if (options.resume === 'sess-gone') {
        fake.emit(sdk({ ...(failure('sess-gone') as object), errors: ['No conversation found with session ID: sess-gone'] }));
        fake.end();
        return;
      }
      const id = calls.length === 1 ? 'sess-gone' : 'sess-fresh';
      fake.emit(init(id));
      fake.emit(assistant(id, [{ type: 'text', text: calls.length === 1 ? 'first answer' : 'second answer' }]));
      fake.emit(success(id));
      fake.end();
    });

    expect(await runTurn(client, threadId, 'first question')).toBe('done');
    expect((await client.call('threads.get', { threadId })).sessionId).toBe('sess-gone');

    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'second question' });
    const done = await finished;
    expect(done.status).toBe('done');
    expect(done.error).toBeNull();

    expect(calls.map((call) => call.options.resume ?? null)).toEqual([null, 'sess-gone', null]);
    await waitFor(() => (calls[2]?.prompts.length ?? 0) > 0);
    // The fresh session is told what the lost one knew.
    expect(calls[2]?.prompts[0]).toContain('first answer');
    expect(calls[2]?.prompts[0]).toContain('second question');

    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).toBe('sess-fresh');
    expect(thread.sessionGeneration).toBe(1);
    expect(thread.status).toBe('idle');
    const parts = thread.messages.flatMap((message) => message.parts);
    expect(parts.some((part) => part.type === 'error')).toBe(false);
    expect(thread.messages.filter((message) => message.role === 'assistant')).toHaveLength(2);
  });

  test('a CLI that never starts is stopped, then the turn runs again on a fresh session with the history', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);

    // Query 2 resumes the session and its CLI never says init, the way one
    // waiting on a server that never answers does; query 3 is the fresh start.
    let stuck: ChildProcess | null = null;
    let stuckExitedBeforeRetry = false;
    scripted((fake, options) => {
      if (options.resume === 'sess-slow') {
        stuck = options.spawnClaudeCodeProcess!({
          command: process.execPath, args: ['-e', 'setInterval(() => {}, 1 << 30)'],
          env: { ...process.env }, signal: new AbortController().signal,
        }) as unknown as ChildProcess;
        return;
      }
      if (calls.length === 3) stuckExitedBeforeRetry = stuck !== null && (stuck.exitCode !== null || stuck.signalCode !== null);
      const id = calls.length === 1 ? 'sess-slow' : 'sess-fresh';
      fake.emit(init(id));
      fake.emit(assistant(id, [{ type: 'text', text: calls.length === 1 ? 'first answer' : 'second answer' }]));
      fake.emit(success(id));
      fake.end();
    }, undefined, undefined, { startDeadlineMs: 300 });

    expect(await runTurn(client, threadId, 'first question')).toBe('done');
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'second question' });
    const done = await finished;
    expect(done.status).toBe('done');
    expect(done.error).toBeNull();

    expect(calls.map((call) => call.options.resume ?? null)).toEqual([null, 'sess-slow', null]);
    // The stuck CLI was gone before the retry started.
    expect(stuckExitedBeforeRetry).toBe(true);
    await waitFor(() => (calls[2]?.prompts.length ?? 0) > 0);
    expect(calls[2]?.prompts[0]).toContain('first answer');
    expect(calls[2]?.prompts[0]).toContain('second question');

    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).toBe('sess-fresh');
    expect(thread.sessionGeneration).toBe(1);
    expect(thread.messages.flatMap((message) => message.parts).some((part) => part.type === 'error')).toBe(false);
  });

  test('a CLI that misses its start twice fails the turn with the reason', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);

    scripted(() => undefined, undefined, undefined, { startDeadlineMs: 200 });

    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 10000);
    await client.call('turns.start', { threadId, prompt: 'hello' });
    const done = await finished;
    expect(done.status).toBe('error');
    // One fresh retry, never a third CLI.
    expect(calls.map((call) => call.options.resume ?? null)).toEqual([null, null]);
    expect(queries.every((query) => query.closes > 0)).toBe(true);

    const thread = await client.call('threads.get', { threadId });
    const errors = thread.messages.flatMap((message) => message.parts).filter((part) => part.type === 'error');
    expect(errors).toEqual([{ type: 'error', message: 'Claude Code did not start within 0.2 s' }]);
    expect(thread.status).toBe('error');
  });

  test('a resumed CLI compacting before its init outlasts the start deadline', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    // Claude Code 2.1.346 runs a `/compact` prompt before it says init (probed
    // 2026-12-14: `status: compacting` at 0.6 s, init at 67 s on a large session).
    scripted((fake, options) => {
      if (options.resume !== 'sess-big') {
        fake.emit(init('sess-big'));
        fake.emit(assistant('sess-big', [{ type: 'text', text: 'first answer' }]));
        fake.emit(success('sess-big'));
        fake.end();
        return;
      }
      fake.emit(sdk({ type: 'system', subtype: 'status', status: 'compacting', session_id: 'sess-big' }));
      setTimeout(() => {
        fake.emit(sdk({ type: 'system', subtype: 'status', status: null, compact_result: 'success', session_id: 'sess-big' }));
        fake.emit(init('sess-big'));
        fake.emit(success('sess-big'));
      }, 600);
    }, undefined, undefined, { startDeadlineMs: 200 });

    expect(await runTurn(client, threadId, 'first question')).toBe('done');
    expect(await runTurn(client, threadId, '/compact')).toBe('done');
    // The compaction ran on the saved session: nothing was replayed on a fresh one.
    expect(calls.map((call) => call.options.resume ?? null)).toEqual([null, 'sess-big']);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).toBe('sess-big');
    expect(thread.messages.flatMap((message) => message.parts).some((part) => part.type === 'error')).toBe(false);
  });

  test('a CLI that answers while it is stopped for a missed start cannot start the retry before it exited', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const procs = harness.core.procs;
    const stopChild = procs.stopChild.bind(procs);
    let stuck: ChildProcess | null = null;
    let late: FakeQuery | null = null;
    let retryBeforeExit = null as boolean | null;
    // The CLI wakes up just as it is told to stop, and takes a while to exit.
    procs.stopChild = async (child) => {
      late?.emit(init('sess-late'));
      late?.emit(success('sess-late'));
      await Bun.sleep(250);
      await stopChild(child);
    };
    scripted((fake, options) => {
      if (late === null) {
        late = fake;
        stuck = options.spawnClaudeCodeProcess!({
          command: process.execPath, args: ['-e', 'setInterval(() => {}, 1 << 30)'],
          env: { ...process.env }, signal: new AbortController().signal,
        }) as unknown as ChildProcess;
        return;
      }
      retryBeforeExit = stuck?.exitCode === null && stuck.signalCode === null;
      fake.emit(init('sess-fresh'));
      fake.emit(success('sess-fresh'));
    }, undefined, undefined, { startDeadlineMs: 100 });

    try {
      expect(await runTurn(client, threadId, 'hello')).toBe('done');
      expect(calls).toHaveLength(2);
      expect(retryBeforeExit).toBe(false);
    } finally {
      procs.stopChild = stopChild;
    }
  });

  test('a failed resume for any other reason keeps the session', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);

    scripted((fake, options) => {
      if (options.resume === 'sess-kept') {
        fake.emit(failure('sess-kept'));
        fake.end();
        return;
      }
      fake.emit(init('sess-kept'));
      fake.emit(success('sess-kept'));
      fake.end();
    });

    expect(await runTurn(client, threadId, 'first')).toBe('done');
    expect(await runTurn(client, threadId, 'second')).toBe('error');
    expect(calls).toHaveLength(2);
    const thread = await client.call('threads.get', { threadId });
    expect(thread.sessionId).toBe('sess-kept');
    expect(thread.sessionGeneration ?? 0).toBe(0);
  });

  test('a CLI that dies before it starts fails the turn with its last stderr line', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);
    const said = 'thread new: 1.8 GiB free on / under the 2.0 GiB reserve';

    scripted((fake, options) => {
      const child = options.spawnClaudeCodeProcess!({
        command: process.execPath,
        args: ['-e', `process.stderr.write(${JSON.stringify(`starting\n${said}\n`)}); process.exit(125)`],
        env: { ...process.env },
        signal: new AbortController().signal,
      });
      // The SDK rejects on exit, before the stderr pipe has necessarily drained.
      child.once('exit', () => {
        fake.exitError = 'Claude Code process exited with code 125';
        fake.end();
      });
    });

    expect(await runTurn(client, threadId, 'never starts')).toBe('error');
    expect(harness.core.journal.listTurns(threadId).at(-1)?.error).toEndWith(`Claude Code process exited with code 125: ${said}`);
  });

  test('spawnClaudeCodeProcess goes through the registry and is traced', async () => {
    const client = await harness.connect();
    const threadId = await claudeThread(client);

    scripted((fake, options) => {
      const spawn = options.spawnClaudeCodeProcess;
      if (spawn === undefined) throw new Error('the driver must pass spawnClaudeCodeProcess');
      const child = spawn({
        command: process.execPath,
        args: ['-e', "console.log('hi')"],
        env: { ...process.env },
        signal: new AbortController().signal,
      });
      child.once('exit', () => {
        fake.emit(success('sess-spawn'));
        fake.end();
      });
    });

    const started: RpcEvents['process.started'][] = [];
    client.on('process.started', (record) => {
      if (record.threadId === threadId) started.push(record);
    });
    const exited = client.next('process.exited', (record) => record.threadId === threadId, 15000);
    const finished = client.next('turn.finished', (turn) => turn.threadId === threadId, 15000);

    await client.call('turns.start', { threadId, prompt: 'spawn the cli' });
    expect((await finished).status).toBe('done');

    expect(started).toHaveLength(1);
    expect(started[0]?.commandLine).toContain("console.log('hi')");
    expect((await exited).exitCode).toBe(0);

    const trace = await client.call('trace.get', { threadId });
    expect(trace).toHaveLength(1);
    expect(trace[0]?.exitCode).toBe(0);
  });
});
