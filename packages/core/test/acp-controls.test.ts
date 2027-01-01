// The model, effort and mode of an ACP thread: what a probe reads, what a turn sends, what the agent refuses.
// Apart from acp.test.ts so neither file nears the runner's five-minute file deadline (docs/internals/ci.md).
import { spawn } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, spyOn, test } from 'bun:test';
import type { SessionNotification } from '@agentclientprotocol/sdk/unstable';
import { createAcpDriver } from '../src/drivers/acp.ts';
import type { AcpSdk } from '../src/drivers/acp/protocol.ts';
import { setDriver } from '../src/drivers/index.ts';
import { startTurn, waitFor } from './harness.ts';
import { countLogLines, countProcesses } from './scripted-provider.ts';
import { thrown } from './settle.ts';
import { acpAccount, acpThread, closeAcpCore, fakeLog, harness, releaseHarness, replaceDriver, setModeCount, startCore, startThread, collectLogs, configCount, finishTurn, initializeCount, runTurn } from './acp-fixture.ts';

afterEach(closeAcpCore);

/**
 * The real SDK with one seam: the `session/update` handler the driver registers
 * is kept, so a test can hand it a notification at a moment the fake agent
 * cannot reach through the wire, such as between two turns of a warm session.
 * Everything else, the agent process included, stays exactly what it was.
 */
async function sdkWithUpdateSeam(): Promise<{ sdk: AcpSdk; send: (notification: SessionNotification) => void }> {
  const real = await import('@agentclientprotocol/sdk/unstable');
  let handler: ((context: { params: unknown }) => void) | null = null;
  let parse: (params: unknown) => unknown = (params) => params;
  const sdk = {
    ...real,
    client: (options?: Parameters<typeof real.client>[0]) => {
      const app = real.client(options);
      const register = app.onNotification.bind(app);
      app.onNotification = ((method: string, ...given: unknown[]) => {
        if (method === 'session/update') {
          // `(method, handler)`, or `(method, params parser, handler)`.
          handler = given.at(-1) as (context: { params: unknown }) => void;
          if (given.length > 1) parse = given[0] as (params: unknown) => unknown;
        }
        return (register as (...args: unknown[]) => typeof app)(method, ...given);
      }) as typeof app.onNotification;
      return app;
    },
  } as unknown as AcpSdk;
  return {
    sdk,
    send: (notification) => {
      if (handler === null) throw new Error('the driver registered no session/update handler');
      handler({ params: parse(notification) });
    },
  };
}

describe('acp driver', () => {
  test('the thread model becomes a config option, and a dropped session is loaded back', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, 'fake-smart');

    await runTurn(client, threadId, 'first');
    const first = await client.call('threads.get', { threadId });
    const sessionId = first.sessionId ?? '';
    expect(sessionId).not.toBe('');
    await waitFor(() => fakeLog().includes('set_config_option model fake-smart'));

      // The session went with the turn, so the second one resumes through session/load.
      harness!.core.providers.load();
      const { forgetProbes } = await import('../src/drivers/index.ts');
      forgetProbes();
      await runTurn(client, threadId, 'second');
    await waitFor(() => fakeLog().includes(`loaded:${sessionId}`));
    expect((await client.call('threads.get', { threadId })).sessionId).toBe(sessionId);
    // A loaded session is put on the thread's model too: the agent keeps the
    // one it was saved with otherwise, and the thread would silently answer on it.
    await waitFor(() => configCount('model fake-smart') === 2);
  });

  test('a warm session follows a model and an effort change without starting a second process', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-fast');
    const counted = countProcesses(client, threadId);

    await runTurn(client, threadId, 'first');

    await client.call('threads.update', { threadId, effort: 'high' });
    await runTurn(client, threadId, 'second');
    await client.call('threads.update', { threadId, model: 'fake-smart' });
    await runTurn(client, threadId, 'third');

    await waitFor(() => configCount('model fake-smart') === 1);
    await waitFor(() => configCount('thought_level high') === 1);
    // Neither is part of the session key any more, so the same agent kept the turn.
    expect(counted.started).toHaveLength(1);
    expect(counted.exited).toHaveLength(0);
    // Only what moved went out: the session opened on fake-fast, so that model is never sent.
    expect(configCount('model fake-fast')).toBe(0);
  });

  test('on an agent that resets the effort with the model, the effort goes again, and none puts it back on its default', async () => {
    process.env['ACP_FAKE_OPENCODE2'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-fast');
    // What the thread's own session was sent during a turn; probes reading a model's scale log too.
    const sentDuring = async (prompt: string, line: string): Promise<number> => {
      const before = configCount(line);
      await runTurn(client, threadId, prompt);
      return configCount(line) - before;
    };
    await client.call('threads.update', { threadId, effort: 'high' });
    expect(await sentDuring('first', 'thought_level high')).toBe(1);

    // A new model clears the thread's effort and the user picks high again. OpenCode 2 put
    // itself back on its default with the model: high has to go out again.
    await client.call('threads.update', { threadId, model: 'fake-smart' });
    await client.call('threads.update', { threadId, effort: 'high' });
    expect(await sentDuring('second', 'thought_level high')).toBe(1);

    // No effort is the agent's own level, which it does not take back by itself.
    await client.call('threads.update', { threadId, effort: null });
    expect(await sentDuring('third', 'thought_level default')).toBe(1);

    // Neither does it go back to its own model: the one it opened on is asked for.
    await client.call('threads.update', { threadId, model: 'default' });
    expect(await sentDuring('fourth', 'model fake-fast')).toBe(1);
    expect(configCount('model default')).toBe(0);
  });

  test('a cold resume reads the controls from session/load, and a probe deletes the session it opened', async () => {
    process.env['ACP_FAKE_OPENCODE2'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, 'fake-smart');
    const { forgetProbes } = await import('../src/drivers/index.ts');
    const created = (): string[] => fakeLog().split('\n').filter((line) => line.startsWith('new:'));
    const deleted = (): string[] => fakeLog().split('\n').filter((line) => line.startsWith('delete:'));

    // The probe behind the thread's model check opened a session to read the catalog, then deleted it.
    expect(deleted()).toEqual(created().map((line) => line.replace('new:', 'delete:')));
    const probes = created().length;
    await runTurn(client, threadId, 'first');
    forgetProbes();
    await runTurn(client, threadId, 'second');
    // One session for the thread, no throwaway before the load: the load answered the options.
    expect(created()).toHaveLength(probes + 1);
    expect(fakeLog().split('\n').filter((line) => line.startsWith('loaded:'))).toHaveLength(1);
  });

  test('Vibe: the thinking category is the effort scale, and its three modes map', async () => {
    process.env['ACP_FAKE_VIBE'] = '1';
    const client = await startCore({ warmProcessMinutes: 5 });
    const threadId = await acpThread(client, 'fake-fast', 'default');
    const { accountId } = await client.call('threads.get', { threadId });

    const probed = await client.call('providers.probe', { providerId: 'acp-fake', accountId });
    expect(probed.models.find((model) => model.id === 'fake-fast')?.effort).toEqual({
      levels: [
        { id: 'off', label: 'Off' },
        { id: 'high', label: 'High' },
      ],
      default: 'off',
    });

    await client.call('threads.update', { threadId, effort: 'high' });
    await runTurn(client, threadId, 'first');
    await waitFor(() => configCount('thinking high') === 1);
    // Vibe opens in accept-edits; Boite's default is its ask mode.
    await waitFor(() => setModeCount('ask') === 1);

    await client.call('threads.update', { threadId, permissionMode: 'bypassPermissions' });
    await runTurn(client, threadId, 'second');
    await waitFor(() => setModeCount('auto-approve') === 1);
    expect(fakeLog()).not.toContain('set_mode:refused');
  });

  test('a thread on the model "default" lets the agent keep its own', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, 'default');

    await runTurn(client, threadId, 'first');
    const thread = await client.call('threads.get', { threadId });
    expect(thread.model).toBe('default');
    // The fake offers `default` as a real model value, so a log with no
    // set_config_option line is the driver skipping the call, not missing it.
    expect(fakeLog()).not.toContain('set_config_option');
  });

  test('a probe lists the models the agent offers, the current one flagged', async () => {
    const client = await startCore();
    const { accountId } = await acpAccount(client);

    const probed = client.next(
      'providers.probed',
      (event) => event.providerId === 'acp-fake' && event.accountId === accountId,
      20000,
    );
    const result = await client.call('providers.probe', { providerId: 'acp-fake', accountId });

    expect(result.models.map((model) => model.id)).toEqual(['default', 'fake-fast', 'fake-smart']);
    // The descriptor's own model stays first and never claims to be the default.
    expect(result.models[0]).toMatchObject({ id: 'default', name: 'Agent default', default: false });
    expect(result.models.find((model) => model.default === true)?.id).toBe('fake-fast');
    // A session scale only describes its current model.
    expect(result.models[0]?.effort).toBeUndefined();
    expect(result.models.find(model => model.id === 'fake-smart')?.effort).toBeUndefined();
    for (const model of result.models.filter(model => model.id === 'fake-fast')) {
      expect(model.effort).toEqual({
        levels: [
          { id: 'low', label: 'Low' },
          { id: 'medium', label: 'Medium' },
          { id: 'high', label: 'High' },
        ],
        default: 'medium',
      });
    }
    expect(result.probedAt).toBeGreaterThan(0);

    // A second client learns the same list from the event.
    expect((await probed).models.map((model) => model.id)).toEqual(['default', 'fake-fast', 'fake-smart']);

    // The agent process is gone: nothing is left running for a probe.
    await waitFor(() => harness?.core.procs.liveCount(`probe:acp-fake:${accountId}`) === 0);
    const trace = await client.call('trace.get', { threadId: `probe:acp-fake:${accountId}` });
    expect(trace).toHaveLength(1);
    expect(trace[0]?.exitedAt).not.toBeNull();
  });

  test('two probes of one account asked together both answer, one after the other', async () => {
    const client = await startCore();
    const { accountId } = await acpAccount(client);

    // The picker's probe and a model's effort probe leave the UI in the same tick.
    const [plain, named] = await Promise.all([
      client.call('providers.probe', { providerId: 'acp-fake', accountId, refresh: true }),
      client.call('providers.probe', { providerId: 'acp-fake', accountId, model: 'fake-smart', refresh: true }),
    ]);
    expect(plain.models.map((model) => model.id)).toContain('fake-smart');
    expect(named.models.find((model) => model.id === 'fake-smart')?.effort?.default).toBe('high');
  });

  test('a probe naming a model reads the scale the agent gives that model', async () => {
    const client = await startCore();
    const { accountId, projectId } = await acpAccount(client);

    const plain = await client.call('providers.probe', { providerId: 'acp-fake', accountId });
    expect(plain.models.find((model) => model.id === 'fake-smart')?.effort).toBeUndefined();

    const named = await client.call('providers.probe', { providerId: 'acp-fake', accountId, model: 'fake-smart' });
    expect(named.models.find((model) => model.id === 'fake-smart')?.effort).toEqual({
      levels: [
        { id: 'low', label: 'Low' },
        { id: 'high', label: 'High' },
        { id: 'max', label: 'Max' },
      ],
      default: 'high',
    });
    // The scale read first stays with its model.
    expect(named.models.find((model) => model.id === 'fake-fast')?.effort?.default).toBe('medium');
    expect(fakeLog()).toContain('set_config_option model fake-smart');

    // Asked again, the same model costs no third agent process.
    await client.call('providers.probe', { providerId: 'acp-fake', accountId, model: 'fake-smart' });
    expect(initializeCount()).toBe(2);

    // The effort the model offers is now accepted on a thread.
    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'acp-fake',
      accountId,
      model: 'fake-smart',
      effort: 'max',
      title: 'a scale of its own',
    });
    expect(thread.effort).toBe('max');

    // A restart forgets the probed scales. The effort the thread carries was
    // checked when it was chosen, so its next turn still runs.
    await client.call('providers.reload', {});
    const finished = client.next('turn.finished', (turn) => turn.threadId === thread.id, 20000);
    await client.call('turns.start', { threadId: thread.id, prompt: 'hello' });
    expect((await finished).status).toBe('done');

    expect(await thrown(client.call('providers.probe', { providerId: 'acp-fake', accountId, model: '' }))).toThrow(/model must be a non-empty string/);
  });

  test('a second probe answers from the cache, an unchanged reload keeps it, and refresh reads again', async () => {
    const client = await startCore();
    const { accountId } = await acpAccount(client);

    const first = await client.call('providers.probe', { providerId: 'acp-fake', accountId });
    const second = await client.call('providers.probe', { providerId: 'acp-fake', accountId });
    expect(second.probedAt).toBe(first.probedAt);
    // One agent process for the two calls: the fake logs one line per process.
    expect(initializeCount()).toBe(1);

    // A reload that changes no descriptor tells nobody, so the Accounts page
    // checking on focus keeps the model lists it already read.
    await client.call('providers.reload', {});
    expect((await client.call('providers.probe', { providerId: 'acp-fake', accountId })).probedAt).toBe(first.probedAt);
    expect(initializeCount()).toBe(1);

    const third = await client.call('providers.probe', { providerId: 'acp-fake', accountId, refresh: true });
    expect(third.probedAt).toBeGreaterThanOrEqual(first.probedAt);
    expect(initializeCount()).toBe(2);
  });

  test('creating an ACP thread discovers the model and its selected effort scale', async () => {
    const client = await startCore();
    const { projectId, accountId } = await acpAccount(client);

    const thread = await client.call('threads.create', {
      projectId,
      providerId: 'acp-fake',
      accountId,
      title: 'after the probe',
      model: 'fake-smart',
    });
    expect(thread.model).toBe('fake-smart');
    expect(thread.effort).toBeNull();
    expect((await client.call('threads.update', { threadId: thread.id, effort: 'high' })).effort).toBe('high');
    expect(await thrown(client.call('threads.update', { threadId: thread.id, effort: 'unsupported' }))).toThrow(/does not offer this reasoning effort/);
  });

  test('the thread permission mode becomes a session mode, and the one the agent is on sends nothing', async () => {
    const { client, threadId } = await startThread(undefined, undefined, 'acceptEdits');

    await runTurn(client, threadId, 'first');
    // The fake spells it `accept_edits`; the mapping is what finds it.
    await waitFor(() => setModeCount('accept_edits') === 1);
    expect(fakeLog()).not.toContain('set_mode:refused');

    await harness?.stop();
    releaseHarness();

    const plain = await startCore();
    const plainThread = await acpThread(plain);
    await runTurn(plain, plainThread, 'first');
    // The agent already reports `default`: nothing to ask for.
    expect(fakeLog()).not.toContain('set_mode');
  });

  test.each(['bypassPermissions', 'yolo'] as const)('%s lands on the agent mode yolo', async mode => {
    const { client, threadId } = await startThread(undefined, undefined, mode);
    await runTurn(client, threadId, 'first');
    await waitFor(() => setModeCount('yolo') === 1);

    await harness?.stop();
    releaseHarness();

    const strict = await startCore();
    const strictThread = await acpThread(strict, undefined, 'dontAsk');
    await runTurn(strict, strictThread, 'first');
    await waitFor(() => setModeCount('yolo') === 1);
    expect(fakeLog()).not.toContain('set_mode:refused');
  });

  test('a warm session follows a mode change without starting a second process', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    const counted = countProcesses(client, threadId);

    await runTurn(client, threadId, 'first');
    expect(fakeLog()).not.toContain('set_mode');

    await client.call('threads.update', { threadId, permissionMode: 'plan' });
    await runTurn(client, threadId, 'second');

    await waitFor(() => setModeCount('plan') === 1);
    // The mode is not part of the session key, so the same agent kept the turn.
    expect(counted.started).toHaveLength(1);
    expect(counted.exited).toHaveLength(0);
  });

  test('a session loaded back is put in the thread mode again', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, undefined, 'acceptEdits');

    await runTurn(client, threadId, 'first');
    const sessionId = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(sessionId).not.toBe('');
    await waitFor(() => setModeCount('accept_edits') === 1);

    // The process went with the turn, so the second one resumes through
    // session/load, which does not reliably keep the mode.
    await runTurn(client, threadId, 'second');
    await waitFor(() => fakeLog().includes(`loaded:${sessionId}`));
    await waitFor(() => setModeCount('accept_edits') === 2);
  });

  test('an agent that switched on its own is put back on the next turn', async () => {
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    const logs = collectLogs(client);

    await runTurn(client, threadId, '[mode-switch yolo]drifting');
    // Nothing was sent yet: the thread and the agent both started on `default`.
    expect(fakeLog()).not.toContain('set_mode ');
    await waitFor(() => logs.some((line) => line.includes('the agent switched to the session mode yolo')));

    await runTurn(client, threadId, 'back to work');
    await waitFor(() => setModeCount('default') === 1);
  });

  test('a mode the agent announces between two turns is not dropped', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    const seam = await sdkWithUpdateSeam();
    replaceDriver(setDriver('acp', createAcpDriver({ loadSdk: () => Promise.resolve(seam.sdk) })));
    const threadId = await acpThread(client);
    const logs = collectLogs(client);

    await runTurn(client, threadId, 'first');
    // The thread and the agent both started on `default`: nothing was sent.
    expect(fakeLog()).not.toContain('set_mode');

    // The agent switches on its own with no prompt in flight, which is where a
    // `session/update` lands between two turns of a warm session.
    const sessionId = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(sessionId).not.toBe('');
    seam.send({ sessionId, update: { sessionUpdate: 'current_mode_update', currentModeId: 'yolo' } });

    // The next turn has to put the agent back: dropping the update leaves the
    // driver believing `default` is live, and the whole turn runs unattended.
    await runTurn(client, threadId, 'second');
    expect(setModeCount('default')).toBe(1);
    expect(logs.some((line) => line.includes('the agent switched to the session mode yolo'))).toBe(true);
  });

  test('a model of a provider the core injected is asked for though the agent lists none, and again while it loads', async () => {
    const client = await startCore();
    const { projectId, accountId, dataDir } = await acpAccount(client);
    // What the subscription proxy does for OpenCode 2: the account's environment names the
    // prefix of the injected models, and the provider list carries one of them.
    const file = join(dataDir, 'providers', 'acp-fake.json');
    const descriptor = JSON.parse(readFileSync(file, 'utf8')) as { profiles: Record<string, { env?: Record<string, string> }>; models: unknown[] };
    for (const profile of Object.values(descriptor.profiles)) profile.env = { BOITE_SUBSCRIPTION_PROXY_PREFIX: 'gateway/' };
    descriptor.models.push({ id: 'gateway/kimi', name: 'Kimi' }, { id: 'elsewhere/kimi', name: 'Kimi elsewhere' });
    writeFileSync(file, JSON.stringify(descriptor));
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    process.env['ACP_FAKE_LATE_MODEL'] = '2';
    const logs = collectLogs(client);

    const thread = await client.call('threads.create', { projectId, providerId: 'acp-fake', accountId, title: 'gateway', model: 'gateway/kimi' });
    await client.call('threads.subscribe', { threadId: thread.id });
    await runTurn(client, thread.id, 'first');
    // Refused twice while the agent loads the provider, taken the third time, and nothing is warned about.
    expect(configCount('model gateway/kimi')).toBe(3);
    expect(logs.filter((line) => line.includes('gateway/kimi'))).toEqual([]);

    // A model outside the injected prefix that the agent does not list is never
    // sent, and the prompt does not run on the previous model instead.
    await client.call('threads.update', { threadId: thread.id, model: 'elsewhere/kimi' });
    const prompts = countLogLines(fakeLog(), 'session/prompt');
    const refused = await finishTurn(client, thread.id, 'second');
    expect(refused.status).toBe('error');
    expect(refused.error).toStartWith('thread.model: Fake ACP agent offers no model elsewhere/kimi; it offers default, fake-fast, fake-smart');
    expect(configCount('model elsewhere/kimi')).toBe(0);
    expect(countLogLines(fakeLog(), 'session/prompt')).toBe(prompts);
  });

  test('an injected model the agent keeps refusing fails each turn before its prompt', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId, dataDir } = await acpAccount(client);
    const file = join(dataDir, 'providers', 'acp-fake.json');
    const descriptor = JSON.parse(readFileSync(file, 'utf8')) as { profiles: Record<string, { env?: Record<string, string> }>; models: unknown[] };
    for (const profile of Object.values(descriptor.profiles)) profile.env = { BOITE_SUBSCRIPTION_PROXY_PREFIX: 'gateway/' };
    descriptor.models.push({ id: 'gateway/gone', name: 'Gone' });
    writeFileSync(file, JSON.stringify(descriptor));
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    process.env['ACP_FAKE_LATE_MODEL'] = '99';
    const logs = collectLogs(client);

    const thread = await client.call('threads.create', { projectId, providerId: 'acp-fake', accountId, title: 'gone', model: 'gateway/gone' });
    for (const prompt of ['first', 'second']) {
      const refused = await finishTurn(client, thread.id, prompt);
      expect(refused.status).toBe('error');
      expect(refused.error).toStartWith('thread.model: Fake ACP agent refused the model gateway/gone: ');
    }
    // One call and its four retries while the agent might still be loading the
    // provider, on each turn: a refusal is never remembered as an answer.
    expect(configCount('model gateway/gone')).toBe(10);
    expect(countLogLines(fakeLog(), 'session/prompt')).toBe(0);
    // The turn's error says it; no warning claims the turn ran anyway.
    expect(logs.filter((line) => line.startsWith('warn acp:'))).toEqual([]);
  }, 20000);

  test('an agent that lists no model is still asked for one while its list loads, and the refusal names the empty list', async () => {
    // Both threads start while the agent still lists its models, as they did when the model was picked.
    const { client, threadId } = await startThread(undefined, 'fake-smart');
    const other = await acpThread(client, 'fake-smart');
    process.env['ACP_FAKE_EMPTY_MODELS'] = '2';
    // Refused twice while the list loads, taken the third time, and the prompt runs on it.
    await runTurn(client, threadId, 'first');
    expect(configCount('model fake-smart')).toBe(3);

    process.env['ACP_FAKE_EMPTY_MODELS'] = '99';
    const prompts = countLogLines(fakeLog(), 'session/prompt');
    const refused = await finishTurn(client, other, 'second');
    expect(refused.status).toBe('error');
    // Whatever model is picked, the agent listed none: the error says so instead of blaming the model.
    expect(refused.error).toStartWith('thread.model: Fake ACP agent lists no models at all, so its model list did not load');
    expect(refused.error).toContain('Asking for fake-smart anyway failed: Invalid params: model not found: fake-smart');
    expect(countLogLines(fakeLog(), 'session/prompt')).toBe(prompts);
  }, 20000);

  test('a listed model the agent refuses on a warm session fails the turn, and the same model runs once it is taken', async () => {
    process.env['ACP_FAKE_REFUSE_SMART'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, 'on the default');

    await client.call('threads.update', { threadId, model: 'fake-smart' });
    const prompts = countLogLines(fakeLog(), 'session/prompt');
    const refused = await finishTurn(client, threadId, 'on the smart one');
    expect(refused.status).toBe('error');
    expect(refused.error).toBe('thread.model: Fake ACP agent refused the model fake-smart: Internal error: route to fake-smart is down');
    expect(countLogLines(fakeLog(), 'session/prompt')).toBe(prompts);

    // Asked again on the next turn, taken, and only then does a prompt go out.
    await runTurn(client, threadId, 'again');
    expect(configCount('model fake-smart')).toBe(2);
    expect(countLogLines(fakeLog(), 'session/prompt')).toBe(prompts + 1);
  });

  test('a stop while the agent has not answered a model switch ends the turn as stopped', async () => {
    process.env['ACP_FAKE_HANG_SMART'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 });
    await runTurn(client, threadId, 'on the default');

    await client.call('threads.update', { threadId, model: 'fake-smart' });
    const { finished } = await startTurn(client, threadId, 'never switched', 20000);
    await waitFor(() => configCount('model fake-smart') === 1, 10000);

    expect(await client.call('turns.stop', { threadId })).toEqual({ stopped: true });
    const done = await finished;
    expect(done.status).toBe('stopped');
    expect(done.error).toBeNull();
  });

  test('an agent that lists its modes as a config option is moved through that option', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    process.env['ACP_FAKE_MODE_OPTION'] = '1';
    const threadId = await acpThread(client);
    const logs = collectLogs(client);

    // `default` is the agent's `build`, which it is already in: nothing goes out.
    await runTurn(client, threadId, 'first');
    expect(configCount('mode build')).toBe(0);

    await client.call('threads.update', { threadId, permissionMode: 'plan' });
    await runTurn(client, threadId, 'second');
    await waitFor(() => configCount('mode plan') === 1);

    // Still in plan: the option's own current value says so, and nothing is sent again.
    await runTurn(client, threadId, 'third');
    expect(configCount('mode plan')).toBe(1);

    // It has no mode of that name: the thread leaves plan for the agent's plain mode, never stays in plan.
    await client.call('threads.update', { threadId, permissionMode: 'acceptEdits' });
    await runTurn(client, threadId, 'fourth');
    await waitFor(() => configCount('mode build') === 1);
    expect(logs.filter((line) => line.includes('no session mode matches'))).toEqual([]);
    expect(fakeLog()).not.toContain('set_mode');
  });

  test('an agent that leaves plan through its mode option is put back on the next turn', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    process.env['ACP_FAKE_MODE_OPTION'] = '1';
    const threadId = await acpThread(client, undefined, 'plan');

    await runTurn(client, threadId, 'first');
    await waitFor(() => configCount('mode plan') === 1);

    // The agent goes back to build by itself and says so with its options.
    await runTurn(client, threadId, '[mode-switch build]drifting');
    expect(configCount('mode plan')).toBe(1);

    // The thread still says plan: the mode is sent again instead of trusting the value kept from before.
    await runTurn(client, threadId, 'still planning');
    await waitFor(() => configCount('mode plan') === 2);
  });

  test('an option update for another session of the same connection does not touch the mode kept for this one', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    process.env['ACP_FAKE_MODE_OPTION'] = '1';
    const seam = await sdkWithUpdateSeam();
    replaceDriver(setDriver('acp', createAcpDriver({ loadSdk: () => Promise.resolve(seam.sdk) })));
    const threadId = await acpThread(client, undefined, 'plan');
    await runTurn(client, threadId, 'first');
    await waitFor(() => configCount('mode plan') === 1);
    const sessionId = (await client.call('threads.get', { threadId })).sessionId ?? '';
    expect(sessionId).not.toBe('');
    const options = (mode: string): SessionNotification['update'] => ({
      sessionUpdate: 'config_option_update',
      configOptions: [{ type: 'select', id: 'mode', category: 'mode', name: 'Mode', currentValue: mode, options: [{ value: 'build', name: 'Build' }, { value: 'plan', name: 'Plan' }] }],
    });

    // The session the options were discovered on says build, late: it is not this thread's.
    seam.send({ sessionId: `${sessionId}-discovery`, update: options('build') });
    await runTurn(client, threadId, 'second');
    expect(configCount('mode plan')).toBe(1);

    // This thread's own session says build: the next turn puts plan back.
    seam.send({ sessionId, update: options('build') });
    await runTurn(client, threadId, 'third');
    await waitFor(() => configCount('mode plan') === 2);
  });

  test('an agent with no modes at all is one warning, and the turn still runs', async () => {
    const client = await startCore();
    process.env['ACP_FAKE_NO_MODES'] = '1';
    const threadId = await acpThread(client);
    const logs = collectLogs(client);

    await runTurn(client, threadId, 'first');
    expect(fakeLog()).not.toContain('set_mode');
    await waitFor(() =>
      logs.some(
        (line) => line === 'warn acp: no session mode matches the permission mode default; the agent offers none',
      ),
    );
  });

  test('a council member whose agent lists no plan mode, or refuses it, fails before any prompt instead of running outside read-only', async () => {
    const client = await startCore();
    spyOn(harness!.core.council, 'owns').mockReturnValue(true);
    process.env['ACP_FAKE_NO_MODES'] = '1';
    const unlisted = await finishTurn(client, await acpThread(client, undefined, 'plan'), 'first');
    expect(unlisted.status).toBe('error');
    expect(unlisted.error).toContain('native agent offers no exact mode for plan');
    delete process.env['ACP_FAKE_NO_MODES'];
    process.env['ACP_FAKE_REFUSE_MODES'] = '1';
    const refused = await finishTurn(client, await acpThread(client, undefined, 'plan'), 'first');
    expect(refused.status).toBe('error');
    expect(refused.error).toContain('native agent refused plan');
    expect(fakeLog()).not.toContain('session/prompt');
    // Outside plan, where Boite refuses its permissions instead, the turn runs.
    delete process.env['ACP_FAKE_REFUSE_MODES'];
    process.env['ACP_FAKE_NO_MODES'] = '1';
    expect((await finishTurn(client, await acpThread(client), 'first')).status).toBe('done');
  });

  test('a council member refused its plan mode while the turn warms its process names the mode, not the exit code of the process Boite closed', async () => {
    const client = await startCore();
    spyOn(harness!.core.council, 'owns').mockReturnValue(true);
    process.env['ACP_FAKE_NO_MODES'] = '1';
    // A Git project takes a code checkpoint, and the process is prepared beside it.
    const { accountId } = await acpAccount(client);
    const repo = mkdtempSync(join(tmpdir(), 'boite-acp-council-'));
    const init = spawn('git', ['init', '-q', repo], { stdio: 'ignore' });
    await new Promise((resolve) => init.once('exit', resolve));
    const project = await client.call('projects.add', { path: repo, name: 'council' });
    const thread = await client.call('threads.create', { projectId: project.id, providerId: 'acp-fake', accountId, title: 'council member', permissionMode: 'plan' });
    await client.call('threads.subscribe', { threadId: thread.id });
    const logs = collectLogs(client);
    const finished = await finishTurn(client, thread.id, 'first');
    expect(logs.some((line) => line.includes('preparing the turn failed'))).toBe(true);
    expect(finished.status).toBe('error');
    expect(finished.error).toContain('native agent offers no exact mode for plan');
    expect(finished.error).not.toContain('exited with code');
  });
});
