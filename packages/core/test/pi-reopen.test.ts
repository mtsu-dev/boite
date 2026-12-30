import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';
import { afterEach, describe, expect, spyOn, test } from 'bun:test';
import type { ImageAttachment, RpcEvents } from '@boite/contracts';
import { forgetProbes, getDriver } from '../src/drivers/index.ts';
import { linuxStartKey } from '../src/platform/linux-load.ts';
import { setPiReadDeadlineForTests, setPiStopDeadlineForTests } from '../src/drivers/pi/session.ts';
import { forgetSavedCatalog } from '../src/providers/saved-catalogs.ts';
import * as selection from '../src/threads/selection.ts';
import { startTurn, waitFor } from './harness.ts';
import { thrown } from './settle.ts';
import { harness, startCore, stopCore, fakeLog, argvLines, settle, piAccount, startThread, piSessionFile, runTurn, closePiCore } from './pi-fixture.ts';

afterEach(closePiCore);

// A pi reopened for a pair it gained, images on warm pi, and core shutdown during a turn.
describe('pi driver', () => {
  test('a pair pi listed only after the warm process started opens a new process on it, in the same session', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_NO_TEAM'] = '1';
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, model: 'fake-a/team/base', effort: 'high' });
    await client.call('threads.update', { threadId, title: 'refreshed' });
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, '[read-effort]');
    // pi's models gain `base` on `fake-a/team`, which the catalog then keeps for that text: the running pi read its
    // models at start and would refuse it.
    delete process.env['PI_FAKE_NO_TEAM'];
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    await runTurn(client, threadId, '[read-effort]');
    const launched = argvLines().filter((line) => !line.includes('sessionId= '));
    expect(launched).toHaveLength(2);
    expect(launched[0]).toContain('model=fake-a/team/base provider=fake-a thinking=');
    expect(launched[1]).toContain('model=fake-a/team/base provider=fake-a/team thinking=');
    expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual(['prompt effort high', 'prompt effort high']);
    expect(launched[1]!.split(' ')[1]).toBe(launched[0]!.split(' ')[1]!);
    expect(fakeLog()).not.toContain('model fake-a/team base\n');
  });

  test.skipIf(process.platform !== 'linux')('closing a reopened Pi stops tools left by its previous process', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_NO_TEAM'] = '1';
    process.env['PI_FAKE_SLOW_EXIT'] = '30';
    const { client, threadId } = await startThread({ warmProcessMinutes: 5 }, 'fake-a/team/base');
    const { core } = harness!;
    const { accountId } = core.threads.require(threadId);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    await runTurn(client, threadId, '[lingering-tool] Open a tool');
    const pid = Number(fakeLog().match(/^lingering tool (\d+)$/m)?.[1]);
    const birth = linuxStartKey(pid);
    const alive = () => {
      if (birth === null || linuxStartKey(pid) !== birth) return false;
      try { return !/\) Z /.test(readFileSync(`/proc/${pid}/stat`, 'utf8')); } catch { return false; }
    };
    try {
      expect(alive()).toBe(true);
      delete process.env['PI_FAKE_NO_TEAM'];
      await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
      await runTurn(client, threadId, 'Use the replacement');
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(2);
      expect(alive()).toBe(true);
      getDriver('pi').releaseThread?.(threadId);
      await waitFor(() => core.procs.liveCount(threadId) === 0);
      expect(await thrown(waitFor(() => !alive(), 750))).not.toThrow();
    } finally {
      if (alive()) process.kill(pid, 'SIGKILL');
    }
  });

  test('a reopen waits for the old pi to exit, and a stop meanwhile opens no new one', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_NO_TEAM'] = '1';
    // Long enough that the old pi is still shutting down at the last negative check on a busy runner.
    process.env['PI_FAKE_SLOW_EXIT'] = '3000';
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const thread = async (title: string): Promise<string> => {
      const { id } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title, model: 'fake-a/team/base' });
      await client.call('threads.subscribe', { threadId: id });
      await runTurn(client, id, 'first');
      return id;
    };
    const waited = await thread('waited'), stopped = await thread('stopped');
    delete process.env['PI_FAKE_NO_TEAM'];
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    const session = harness!.core.threads.require(waited).sessionId;
    // pi's shutdown hooks may still write the session file: the new process opens it once the old one has exited.
    await runTurn(client, waited, 'second');
    expect(harness!.core.threads.require(waited).sessionId).toBe(session);
    // The whole log in the message when the old process's exit is missing.
    expect(fakeLog()).toContain(`exited ${session}\n`);
    const lines = fakeLog().split('\n');
    expect(lines.indexOf(`exited ${session}`)).toBeLessThan(lines.findLastIndex(line => line.startsWith(`argv sessionId=${session} `)));
    const launched = argvLines().length;
    const { finished } = await startTurn(client, stopped, 'second', 20_000);
    const other = harness!.core.threads.require(stopped).sessionId;
    await waitFor(() => fakeLog().includes(`shutting down ${other}`));
    await client.call('turns.stop', { threadId: stopped });
    // The stop ends the turn while the old pi finishes shutting down.
    expect((await finished).status).toBe('stopped');
    expect(fakeLog()).not.toContain(`exited ${other}`);
    await new Promise(resolve => setTimeout(resolve, 300));
    expect(argvLines()).toHaveLength(launched);
    // A turn that waits for that exit stops at once too, and its session, closed before it launched pi, still holds
    // the next one behind the old pi's exit.
    const waiting = await startTurn(client, stopped, 'third', 20_000);
    await new Promise(resolve => setTimeout(resolve, 150));
    const stoppedAt = Date.now();
    await client.call('turns.stop', { threadId: stopped });
    expect((await waiting.finished).status).toBe('stopped');
    expect(Date.now() - stoppedAt).toBeLessThan(500);
    expect(fakeLog()).not.toContain(`exited ${other}`);
    expect(argvLines()).toHaveLength(launched);
    await runTurn(client, stopped, 'fourth');
    const after = fakeLog().split('\n');
    expect(after.indexOf(`exited ${other}`)).toBeGreaterThan(-1);
    expect(after.indexOf(`exited ${other}`)).toBeLessThan(after.findLastIndex(line => line.startsWith(`argv sessionId=${other} `)));
  }, 20_000);

  test('a reopen whose old pi outlives the deadline opens that session only once it has exited', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    process.env['PI_FAKE_NO_TEAM'] = '1';
    process.env['PI_FAKE_SLOW_EXIT'] = '2000';
    setPiStopDeadlineForTests(400);
    try {
      const client = await startCore({ warmProcessMinutes: 5 });
      const { projectId, accountId } = await piAccount(client);
      await client.call('providers.probe', { providerId: 'pi-fake', accountId });
      const { id } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'stuck', model: 'fake-a/team/base' });
      await client.call('threads.subscribe', { threadId: id });
      await runTurn(client, id, 'first');
      const session = harness!.core.threads.require(id).sessionId;
      const first = fakeLog().split('\n').length - 1;
      delete process.env['PI_FAKE_NO_TEAM'];
      await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
      // The old pi still runs its shutdown hooks past the deadline: a turn meanwhile fails rather than open its session
      // file beside it, unless a slow machine gave it time to exit first.
      for (const prompt of ['second', 'third']) {
        const { finished } = await startTurn(client, id, prompt, 20_000);
        const ended = await finished;
        if (ended.status !== 'done') expect(ended.error).toContain('did not exit');
      }
      await waitFor(() => fakeLog().includes(`exited ${session}`));
      await runTurn(client, id, 'fourth');
      const lines = fakeLog().split('\n');
      const opened = lines.flatMap((line, index) => index >= first && line.startsWith(`argv sessionId=${session} `) ? [index] : []);
      expect(opened.length).toBeGreaterThan(0);
      expect(Math.min(...opened)).toBeGreaterThan(lines.indexOf(`exited ${session}`));
    } finally {
      setPiStopDeadlineForTests(null);
    }
  }, 20_000);

  test('a plain prompt reaches a text-only pi model when the conversation it carries holds images', async () => {
    const client = await startCore();
    const { projectId, accountId } = await piAccount(client);
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'history', model: 'fake-a/smart' });
    // A title the user typed: the call that would find one carries the image too, and may come before the count.
    await client.call('threads.update', { threadId, title: 'history' });
    await client.call('threads.subscribe', { threadId });
    // A real picture, which the carried history keeps as its preview.
    const image: ImageAttachment = { kind: 'image', name: 'dot.png', mimeType: 'image/png', data: 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==' };
    const shown = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
    await client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] });
    expect(await shown).toMatchObject({ status: 'done', error: null });
    // Another account starts a new session, which gets the conversation, its image included; pi replaces it for a model that reads none.
    const other = await client.call('accounts.add', { providerId: 'pi-fake', label: 'Other', useDefaultLocation: true });
    await client.call('providers.probe', { providerId: 'pi-fake', accountId: other.id });
    await client.call('threads.update', { threadId, accountId: other.id, model: 'fake-b/plain' });
    const asked = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
    await client.call('turns.start', { threadId, prompt: 'What did it say?' });
    expect(await asked).toMatchObject({ status: 'done', error: null });
    expect(fakeLog().split('\n').filter(line => line.startsWith('image image/png'))).toHaveLength(2);
  });

  test('input steered while the driver checks that the running pi reads images waits for the next turn', async () => {
    process.env['PI_FAKE_SLOW_STATE'] = '600';
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'checking', model: 'fake-b/plain' });
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, 'first');
    process.env['PI_FAKE_PLAIN_IMAGES'] = '1';
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    const asked = fakeLog().split('\n').filter(line => line === 'state asked').length;
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
    const turn = await client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] });
    await waitFor(() => fakeLog().split('\n').filter(line => line === 'state asked').length > asked);
    // The old process is about to be replaced: what it accepted now would go with it.
    expect(await client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'Also this', clientRequestId: 'pi_checking_steer' })).toEqual({ accepted: false });
    expect(await finished).toMatchObject({ status: 'done', error: null });
    expect(fakeLog()).not.toContain('steering Also this');
  }, 20_000);

  test('an image steer whose turn ends while pi reads the model leaves no unconfirmed delivery behind', async () => {
    process.env['PI_FAKE_SLOW_STATE'] = '2000';
    const { client, threadId } = await startThread(undefined, 'fake-a/smart');
    const turn = await client.call('turns.start', { threadId, prompt: '[slow] Deploy' });
    await waitFor(() => fakeLog().includes('waiting for abort'));
    const asked = fakeLog().split('\n').filter(line => line === 'state asked').length;
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    const steered = client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'Use this', attachments: [image], clientRequestId: 'pi_cut_state' });
    await waitFor(() => fakeLog().split('\n').filter(line => line === 'state asked').length > asked);
    const ended = client.next('turn.finished', done => done.id === turn.id, 20_000);
    await client.call('turns.stop', { threadId });
    await ended;
    expect(await steered).toEqual({ accepted: false });
    expect(harness!.core.journal.db.query('SELECT 1 FROM turn_requests WHERE request_id = ?').all('pi_cut_state')).toEqual([]);
    expect(fakeLog()).not.toContain('steering Use this');
  }, 20_000);

  test('an image steer whose run pi ends while it reads the model is not sent', async () => {
    const ended = join(tmpdir(), `pi-end-on-state-${process.pid}-${Date.now()}`);
    process.env['PI_FAKE_SLOW_STATE'] = '200';
    process.env['PI_FAKE_END_ON_STATE'] = ended;
    try {
      const { client, threadId } = await startThread(undefined, 'fake-a/smart');
      // pi's stats hang after the run, so the turn is over in pi but not yet settled in Boite when the state comes.
      const finished = client.next('turn.finished', done => done.threadId === threadId, 20_000);
      const started = await client.call('turns.start', { threadId, prompt: '[hang-stats] [slow] Deploy' });
      await waitFor(() => fakeLog().includes('waiting for abort'));
      writeFileSync(ended, '');
      const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
      const steered = await client.call('turns.steer', { threadId, turnId: started.id, prompt: 'Use this', attachments: [image], clientRequestId: 'pi_ended_run' });
      expect(steered).toEqual({ accepted: false });
      expect(fakeLog()).not.toContain('steer without a run');
      expect(harness!.core.journal.db.query('SELECT 1 FROM turn_requests WHERE request_id = ?').all('pi_ended_run')).toEqual([]);
      await finished;
    } finally {
      rmSync(ended, { force: true });
    }
  }, 20_000);

  test('an image steer refused because pi gave no state in time leaves no unconfirmed delivery behind', async () => {
    process.env['PI_FAKE_SLOW_STATE'] = '600';
    try {
      const { client, threadId } = await startThread(undefined, 'fake-a/smart');
      const asked = () => fakeLog().split('\n').filter(line => line === 'state asked').length;
      const before = asked();
      const turn = await client.call('turns.start', { threadId, prompt: '[slow] Deploy' });
      // The run is up and the state read after its prompt went out on the default deadline: only the steer's own
      // read gets the short one. A short deadline from the start fails the turn itself once a loaded runner is late.
      await waitFor(() => fakeLog().includes('waiting for abort') && asked() > before);
      setPiReadDeadlineForTests(100);
      const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
      expect(await client.call('turns.steer', { threadId, turnId: turn.id, prompt: 'Use this', attachments: [image], clientRequestId: 'pi_late_state' })).toEqual({ accepted: false });
      expect(harness!.core.journal.db.query('SELECT 1 FROM turn_requests WHERE request_id = ?').all('pi_late_state')).toEqual([]);
      const ended = client.next('turn.finished', done => done.id === turn.id, 20_000);
      await client.call('turns.stop', { threadId });
      await ended;
    } finally {
      setPiReadDeadlineForTests(null);
    }
  }, 20_000);

  test('images reach a pair that gained them after the warm process started through a new process, and wait while a run holds the old one', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'gained', model: 'fake-b/plain' });
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, 'first');
    process.env['PI_FAKE_PLAIN_IMAGES'] = '1';
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    // A run cannot change its process: the image waits for the next turn.
    const held = await client.call('turns.start', { threadId, prompt: '[slow] Read this' });
    await waitFor(() => fakeLog().includes('waiting for abort'));
    expect(await client.call('turns.steer', { threadId, turnId: held.id, prompt: 'Use this', attachments: [image], clientRequestId: 'pi_gained_steer' })).toEqual({ accepted: false });
    const ended = client.next('turn.finished', turn => turn.id === held.id, 20_000);
    await client.call('turns.stop', { threadId });
    await ended;
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
    await client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] });
    expect(await finished).toMatchObject({ status: 'done', error: null });
    const launched = argvLines().filter((line) => !line.includes('sessionId= '));
    expect(launched).toHaveLength(2);
    expect(launched[1]).toContain('model=fake-b/plain provider=fake-b');
    expect(fakeLog()).toContain('image image/png');
  });

  test.each(['path', 'file URL'] as const)('images reach warm pi after models.json changes, with its agent dir given as a %s', async (kind) => {
    const client = await startCore({ warmProcessMinutes: 5 });
    const agentDir = join(harness!.dataDir, 'pi agent');
    process.env['PI_CODING_AGENT_DIR'] = kind === 'file URL' ? pathToFileURL(agentDir).href : agentDir;
    mkdirSync(agentDir, { recursive: true });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'edited', model: 'fake-b/plain' });
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, 'first');
    process.env['PI_FAKE_PLAIN_IMAGES'] = '1';
    writeFileSync(join(agentDir, 'models.json'), '{}');
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
    await client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] });
    expect(await finished).toMatchObject({ status: 'done', error: null });
    const launched = argvLines().filter((line) => !line.includes('sessionId= '));
    expect(launched).toHaveLength(2);
    // The list read under the old file may name a pair pi no longer has: the new process gets the text to resolve.
    expect(launched[0]).toContain('model=fake-b/plain provider=fake-b ');
    expect(launched[1]).toContain('model=fake-b/plain provider= ');
    expect(fakeLog()).toContain('image image/png');
  });

  test('a prepared image turn drops its captured catalog when warm pi has to reopen', async () => {
    const client = await startCore({ warmProcessMinutes: 5 });
    const agentDir = join(harness!.dataDir, 'pi-agent');
    process.env['PI_CODING_AGENT_DIR'] = agentDir;
    mkdirSync(agentDir, { recursive: true });
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'taken', model: 'fake-a/smart' });
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, 'first');
    const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
    // The turn has captured the old list when the file changes, before the driver reopens the process.
    const readCatalog = selection.piCatalogOf;
    const catalog = spyOn(selection, 'piCatalogOf').mockImplementationOnce((...args) => {
      const captured = readCatalog(...args);
      writeFileSync(join(agentDir, 'models.json'), '{}');
      return captured;
    });
    try {
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
      await client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] });
      expect(await finished).toMatchObject({ status: 'done', error: null });
    } finally { catalog.mockRestore(); }
    const launched = argvLines().filter(line => !line.includes('sessionId= '));
    expect(launched).toHaveLength(2);
    expect(launched[0]).toContain('model=fake-a/smart provider=fake-a ');
    expect(launched[1]).toContain('model=fake-a/smart provider= ');
  });

  test('an image admitted on a list a later attempt no longer runs fails that attempt instead of reaching a text-only pi', async () => {
    process.env['PI_FAKE_LITERAL'] = '1';
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    // The list an attempt is given (a retry's, after a refresh) keeps `base` on `fake-a/team`, which reads no images,
    // while admission read the one where `fake-a/team/base` is `team/base` on `fake-a`, which does.
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const given = selection.piCatalogOf(harness!.core, harness!.core.providers.require('pi-fake'), accountId);
    process.env['PI_FAKE_NO_TEAM'] = '1';
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    delete process.env['PI_FAKE_NO_TEAM'];
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'attempt', model: 'fake-a/team/base' });
    await client.call('threads.subscribe', { threadId });
    const catalog = spyOn(selection, 'piCatalogOf').mockImplementation(() => given);
    try {
      const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
      await client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] });
      expect(await finished).toMatchObject({ status: 'error', error: expect.stringContaining('Fake Base takes no images') });
    } finally {
      catalog.mockRestore();
    }
    expect(argvLines().find(line => line.includes('provider=fake-a/team '))).toBeDefined();
    expect(fakeLog()).not.toContain('image image/png');
  });

  test.each([
    ['get_available_models', 'fake-a/quick'],
    // pi answers `set_model` once its `model_select` hooks ran.
    ['set_model', 'fake-a/quick'],
  ])('a warm switch whose %s pi never answers takes no steer, fails the turn and drops the process', async (command, model) => {
    process.env['PI_FAKE_LITERAL'] = '1';
    const silent = join(tmpdir(), `pi-silent-${process.pid}-${Date.now()}`);
    process.env['PI_FAKE_SILENT'] = silent;
    setPiReadDeadlineForTests(1_000);
    setPiStopDeadlineForTests(1_000);
    try {
      const client = await startCore({ warmProcessMinutes: 5 });
      const { projectId, accountId } = await piAccount(client);
      await client.call('providers.probe', { providerId: 'pi-fake', accountId });
      const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'silent', model: 'fake-a/smart' });
      await client.call('threads.subscribe', { threadId });
      await runTurn(client, threadId, 'first');
      writeFileSync(silent, command);
      await client.call('threads.update', { threadId, model });
      const finished = client.next('turn.finished', done => done.threadId === threadId, 20_000);
      const started = await client.call('turns.start', { threadId, prompt: 'second' });
      // pi has no run yet: a steer now would open one of its own beside the prompt.
      await waitFor(() => fakeLog().includes(`${command} unanswered`));
      expect(await client.call('turns.steer', { threadId, turnId: started.id, prompt: 'Also this', clientRequestId: `pi_switch_${command}` })).toEqual({ accepted: false });
      expect(harness!.core.journal.db.query('SELECT 1 FROM turn_requests WHERE request_id = ?').all(`pi_switch_${command}`)).toEqual([]);
      expect(await finished).toMatchObject({ status: 'error', error: expect.stringContaining('timed out') });
      expect(fakeLog()).not.toContain('steer without a run');
      // The process went with the turn: the next one starts a new pi.
      rmSync(silent, { force: true });
      const launched = argvLines().filter(line => !line.includes('sessionId= ')).length;
      await runTurn(client, threadId, 'third');
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(launched + 1);
    } finally {
      setPiReadDeadlineForTests(null);
      setPiStopDeadlineForTests(null);
      rmSync(silent, { force: true });
    }
  }, 20_000);

  test('a warm process pi launched on the text keeps its level when a probe names the pair it already runs', async () => {
    process.env['PI_FAKE_CURRENT'] = 'smart';
    const client = await startCore({ warmProcessMinutes: 5 });
    const { projectId, accountId } = await piAccount(client);
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'unprobed', model: 'fake-a/smart' });
    await client.call('threads.subscribe', { threadId });
    forgetProbes({ providerId: 'pi-fake', accountId });
    forgetSavedCatalog(harness!.core, accountId);
    const turnProcesses = () => argvLines().filter((line) => !line.includes('sessionId= '));
    await runTurn(client, threadId, 'first');
    expect(turnProcesses()[0]).toContain('model=fake-a/smart provider= thinking=');
    await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
    await runTurn(client, threadId, 'second');
    expect(turnProcesses()).toHaveLength(1);
    expect(fakeLog()).not.toContain('model fake-a smart\n');
  });

  test('core shutdown during a turn pi never settles ends it before the journal closes', async () => {
    const { client, threadId } = await startThread();
    const finished: { status: string; error: string | null }[] = [];
    const logs: string[] = [];
    harness!.core.bus.onAny((name, payload) => {
      if (name === 'core.log') logs.push((payload as RpcEvents['core.log']).message);
      if (name !== 'turn.finished') return;
      const turn = payload as RpcEvents['turn.finished'];
      if (turn.threadId === threadId) finished.push({ status: turn.status, error: turn.error });
    });
    const uncaught: string[] = [];
    const onUncaught = (error: unknown): void => {
      uncaught.push(error instanceof Error ? error.message : String(error));
    };
    process.on('uncaughtException', onUncaught);
    process.on('unhandledRejection', onUncaught);
    try {
      await client.call('turns.start', { threadId, prompt: '[deaf]' });
      await waitFor(() => fakeLog().includes('waiting forever'));
      // Nothing may write to the closed journal once the child's close lands.
      await stopCore();
      await new Promise((resolve) => setTimeout(resolve, 500));
    } finally {
      process.off('uncaughtException', onUncaught);
      process.off('unhandledRejection', onUncaught);
    }
    // The drain stops the turn, pi ignores the abort, and the driver shutdown
    // ends it stopped while the bus and the journal are still open.
    expect(finished).toEqual([{ status: 'stopped', error: null }]);
    expect(uncaught).toEqual([]);
    expect(logs.filter((line) => /closed database|database is closed/i.test(line))).toEqual([]);
  }, 20000);

  test('core shutdown before the stop deadline keeps a stopped pi turn stopped', async () => {
    const { client, threadId } = await startThread();
    const statuses: string[] = [];
    harness!.core.bus.onAny((name, payload) => {
      if (name !== 'turn.finished') return;
      const turn = payload as RpcEvents['turn.finished'];
      if (turn.threadId === threadId) statuses.push(turn.status);
    });
    await client.call('turns.start', { threadId, prompt: '[deaf]' });
    await waitFor(() => fakeLog().includes('waiting forever'));
    await client.call('turns.stop', { threadId });
    await waitFor(() => fakeLog().includes('abort ignored'));
    // The 15 s stop deadline has not run: the shutdown is what closes pi.
    await stopCore();
    expect(statuses).toEqual(['stopped']);
  }, 20000);

  test.each([
    { source: 'explicit profile', profile: true, silent: false, level: 'high' },
    { source: 'state after all hooks', profile: false, silent: false, level: 'low' },
    { source: 'exact pair report on timeout', profile: false, silent: true, level: 'medium' },
  ])('a launch pi resolved to another case switches to the catalog\'s pair with effort from $source', async ({ profile, silent, level }) => {
    process.env['PI_FAKE_CASE'] = '1';
    if (!silent) process.env['PI_FAKE_AFTER_MODEL_EFFORT'] = 'low';
    try {
      const client = await startCore();
      const { projectId, accountId } = await piAccount(client);
      if (profile) {
        // Pi reads the first `--thinking` as prompt text and warns about the invalid value after `high`.
        const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
        const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { launch: { args: string[] } }> };
        for (const entry of Object.values(descriptor.profiles)) entry.launch.args.push('--append-system-prompt', '--thinking', '--thinking', 'high', '--thinking', 'typo');
        writeFileSync(descriptorFile, JSON.stringify(descriptor));
        expect((await client.call('providers.reload', {})).rejected).toEqual([]);
      }
      await client.call('providers.probe', { providerId: 'pi-fake', accountId });
      if (silent) {
        process.env['PI_FAKE_SILENT_MODEL_STATE'] = '1';
        // Long enough for the reads pi answers on a loaded runner, the title process's included; the silent one still runs out.
        setPiReadDeadlineForTests(1_000);
      }
      const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, model: 'fake-b/plain' });
      expect((await client.call('threads.get', { threadId })).effort).toBeNull();
      await client.call('threads.subscribe', { threadId });
      await runTurn(client, threadId, 'hello');
      await settle(() => harness!.core.threads.require(threadId).titleSource === 'agent');
      // pi started on `fake-b/Plain`, which reads images; the thread and image admission are on `fake-b/plain`. The
      // title, a process of its own, goes to the same pair at its own effort.
      const prompts = fakeLog().split('\n').filter(line => line.startsWith('prompt on '));
      expect(fakeLog()).toContain(`model fake-b plain\n${silent ? '' : 'later hook effort low\n'}get_state\n`);
      if (silent) expect(fakeLog()).toContain('get_state\nmodel state unanswered\n');
      expect(prompts).toEqual([`prompt on fake-b/plain ${level}`, 'prompt on fake-b/plain low one-shot']);
    } finally {
      delete process.env['PI_FAKE_CASE'];
      delete process.env['PI_FAKE_SILENT_MODEL_STATE'];
      setPiReadDeadlineForTests(null);
    }
  }, 20_000);

  test.each([
    { source: 'persisted effort', prior: 'high', startup: false, later: false, expected: 'medium' },
    { source: 'model hook after persisted effort', prior: 'high', startup: false, later: true, expected: 'low' },
    { source: 'startup hook', prior: null, startup: true, later: false, expected: 'high' },
    { source: 'startup hook reselecting the stored effort', prior: 'high', startup: true, later: false, expected: 'high' },
    { source: 'profile effort', prior: 'high', startup: true, later: false, expected: 'low', profile: true },
  ])('a case correction on cold resume distinguishes $source', async ({ prior, startup, later, expected, profile }) => {
    process.env['PI_FAKE_CASE'] = 'reasoning';
    process.env['PI_FAKE_INHERIT_EFFORT'] = '1';
    process.env['PI_FAKE_PERSIST_EFFORT'] = '1';
    try {
      const client = await startCore({ warmProcessMinutes: 0 });
      const { projectId, accountId } = await piAccount(client);
      await client.call('providers.probe', { providerId: 'pi-fake', accountId });
      const { id: threadId } = await client.call('threads.create', { projectId, accountId, providerId: 'pi-fake', title: 'Case', model: 'fake-b/plain', effort: prior });
      await client.call('threads.subscribe', { threadId });
      await runTurn(client, threadId, 'First');
      const path = piSessionFile(threadId);
      const original = readFileSync(path, 'utf8');
      expect(original).toContain(`"thinkingLevel":"${prior ?? 'medium'}"`);
      const priorLog = fakeLog().length;
      if (startup) process.env['PI_FAKE_STARTUP_EFFORT'] = 'high';
      if (later) process.env['PI_FAKE_AFTER_MODEL_EFFORT'] = 'low';
      if (profile) {
        const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
        const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { launch: { args: string[] } }> };
        for (const entry of Object.values(descriptor.profiles)) entry.launch.args.push('--thinking', 'low', '-e', 'first.mjs', '--extension', 'second.mjs');
        writeFileSync(descriptorFile, JSON.stringify(descriptor));
        expect((await client.call('providers.reload', {})).rejected).toEqual([]);
      }
      await client.call('threads.update', { threadId, effort: null });
      await runTurn(client, threadId, 'Resumed');
      const resumedLog = fakeLog().slice(priorLog);
      expect(resumedLog).toContain(`prompt on fake-b/plain ${expected}`);
      if (profile) {
        expect(resumedLog).not.toContain('startup native effort');
        expect(resumedLog).toMatch(/extension .*pi-effort-default\.mjs\nextension first\.mjs\nextension second\.mjs\n/);
      }
      else {
        const hookLog = startup ? 'startup hook effort high\n' : '';
        expect(resumedLog).toContain(`startup native effort medium\n${hookLog}get_commands\nget_state\n`);
        expect(resumedLog).not.toContain('set_thinking_level');
      }
      expect(piSessionFile(threadId)).toBe(path);
      expect(readFileSync(path, 'utf8').startsWith(original)).toBe(true);
    } finally {
      delete process.env['PI_FAKE_CASE'];
    }
  });

  test.each([
    { source: 'thinking suffix', model: 'fake-a/smart:high ', expectedModel: 'smart', expected: 'low' },
    { source: 'literal model id', model: 'fake-a/smart:high ', literal: true, expectedModel: 'smart:high', expected: 'medium' },
    { source: 'partial match', model: 'fake-a/smart:high ', partial: true, expectedModel: 'smart:high-preview', expected: 'medium' },
    { source: 'suffix on a literal id', model: 'smart:high:high ', literal: true, flags: ['--provider', 'fake-a'], expectedModel: 'smart:high', expected: 'low' },
    { source: 'explicit --thinking', model: 'fake-a/smart:high ', flags: ['--thinking', 'minimal'], expectedModel: 'smart', expected: 'minimal' },
  ])("a cold resume follows Pi's $source when the profile model has trailing space", async ({ model, literal, partial, flags, expectedModel, expected }) => {
    process.env['PI_FAKE_PERSIST_EFFORT'] = '1';
    const { client, threadId } = await startThread({ warmProcessMinutes: 0 }, 'fake-a/smart', 'high');
    await runTurn(client, threadId, 'First');
    const path = piSessionFile(threadId);
    expect(readFileSync(path, 'utf8')).toContain('"thinkingLevel":"high"');

    if (literal) process.env['PI_FAKE_LITERAL'] = '1';
    if (partial) process.env['PI_FAKE_PARTIAL_SUFFIX'] = '1';
    process.env['PI_FAKE_STARTUP_EFFORT_FROM'] = 'high';
    process.env['PI_FAKE_STARTUP_EFFORT'] = 'low';
    const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
    const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { launch: { args: string[] } }> };
    for (const entry of Object.values(descriptor.profiles)) entry.launch.args.push('--model', model, ...(flags ?? []));
    writeFileSync(descriptorFile, JSON.stringify(descriptor));
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    await client.call('threads.update', { threadId, model: 'default', effort: null });
    await runTurn(client, threadId, '[read-effort] Resumed');

    expect(argvLines().filter(line => !line.includes('sessionId= ')).at(-1)).toContain(`model=${model} provider=`);
    expect(piSessionFile(threadId)).toBe(path);
    expect(fakeLog().match(/^prompt effort .*$/gm)).toEqual([`prompt effort ${expected}`]);
    expect(fakeLog().match(/^prompt on .*$/gm)).toEqual([`prompt on fake-a/${expectedModel} ${expected}`]);
  });

  test('a process reopened for a pair that gained images lands on the catalog\'s case of the id', async () => {
    process.env['PI_FAKE_CASE'] = '1';
    try {
      const client = await startCore({ warmProcessMinutes: 5 });
      const { projectId, accountId } = await piAccount(client);
      await client.call('providers.probe', { providerId: 'pi-fake', accountId });
      const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'case', model: 'fake-b/plain' });
      await client.call('threads.subscribe', { threadId });
      await runTurn(client, threadId, 'first');
      process.env['PI_FAKE_PLAIN_IMAGES'] = '1';
      await client.call('providers.probe', { providerId: 'pi-fake', accountId, refresh: true });
      const image: ImageAttachment = { kind: 'image', name: 'sample.png', mimeType: 'image/png', data: 'aGVsbG8=' };
      const finished = client.next('turn.finished', turn => turn.threadId === threadId, 20_000);
      await client.call('turns.start', { threadId, prompt: 'Read this', attachments: [image] });
      expect(await finished).toMatchObject({ status: 'done', error: null });
      // The new process also started on `fake-b/Plain`, which reads images too: the picture goes to `fake-b/plain`.
      expect(argvLines().filter(line => !line.includes('sessionId= '))).toHaveLength(2);
      expect(fakeLog().split('\n').filter(line => line.startsWith('prompt on ') && !line.endsWith(' one-shot'))).toEqual(['prompt on fake-b/plain medium', 'prompt on fake-b/plain medium']);
    } finally {
      delete process.env['PI_FAKE_CASE'];
      delete process.env['PI_FAKE_PLAIN_IMAGES'];
    }
  }, 20_000);

  test('a launch on another case of an id pi no longer lists fails the turn and asks a side question on pi\'s own model', async () => {
    const client = await startCore();
    const { projectId, accountId } = await piAccount(client);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'gone', model: 'fake-b/plain' });
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, 'first');
    // A `models.json` edited since the probe: pi lists `fake-b/Plain` alone, and `--model fake-b/plain` starts on it.
    process.env['PI_FAKE_CASE'] = 'only';
    try {
      // The title of the conversation may be asked for meanwhile, without its session.
      const shots = () => fakeLog().split('\n').filter(line => line.startsWith('one-shot [')).map(line => JSON.parse(line.slice('one-shot '.length)) as string[]).filter(args => args.includes('--session'));
      const before = shots().length;
      const answered = client.next('thread.btw', event => event.requestId === 'side_gone');
      await client.call('threads.btw', { threadId, question: 'What did we add?', requestId: 'side_gone' });
      expect((await answered).error).toBeNull();
      // The side question goes again without the model, as for one pi refuses at startup.
      expect(shots().slice(before).map(args => args.includes('--model'))).toEqual([true, false]);
      expect(fakeLog()).not.toContain('prompt on fake-b/Plain');
      const { finished } = await startTurn(client, threadId, 'second', 20000);
      expect((await finished).error).toContain('pi started on fake-b/Plain and does not list fake-b/plain: its models changed');
      expect(fakeLog()).not.toContain('prompt on fake-b/Plain');
    } finally {
      delete process.env['PI_FAKE_CASE'];
    }
  });

  // A profile pinning the provider with another of its models leaves pi's own model to that one, which answers a side
  // question; one pinning the model itself starts pi on the same custom model again, which never gets the question.
  test.each([
    { pin: ['--provider', 'fake-b', '--model', 'fake-b/spare'], side: null },
    { pin: ['--model', 'fake-b/plain'], side: 'pi does not list fake-b/plain' },
  ])('a launch on an id pi no longer lists, which pi runs as a custom model of that id, fails the turn (profile $pin)', async ({ pin, side }) => {
    process.env['PI_FAKE_SPARE'] = '1';
    try {
    const client = await startCore();
    const { projectId, accountId } = await piAccount(client);
    const descriptorFile = join(harness!.dataDir, 'providers', 'pi-fake.json');
    const descriptor = JSON.parse(readFileSync(descriptorFile, 'utf8')) as { profiles: Record<string, { launch: { args: string[] } }> };
    for (const profile of Object.values(descriptor.profiles)) profile.launch.args.push(...pin);
    writeFileSync(descriptorFile, JSON.stringify(descriptor));
    expect((await client.call('providers.reload', {})).rejected).toEqual([]);
    await client.call('providers.probe', { providerId: 'pi-fake', accountId });
    const { id: threadId } = await client.call('threads.create', { projectId, providerId: 'pi-fake', accountId, title: 'gone', model: 'fake-b/plain' });
    await client.call('threads.subscribe', { threadId });
    await runTurn(client, threadId, 'first');
    // A `models.json` edited since the probe: pi reports `fake-b/plain` as the model it runs, with other capabilities.
    process.env['PI_FAKE_GONE'] = 'fake-b/plain';
      // The title of the conversation may be asked for meanwhile, without its session.
      const shots = () => fakeLog().split('\n').filter(line => line.startsWith('one-shot [')).map(line => JSON.parse(line.slice('one-shot '.length)) as string[]).filter(args => args.includes('--session'));
      const before = shots().length;
      const answered = client.next('thread.btw', event => event.requestId === 'side_custom');
      await client.call('threads.btw', { threadId, question: 'What did we add?', requestId: 'side_custom' });
      const error = (await answered).error;
      if (side === null) expect(error).toBeNull();
      else expect(error).toContain(side);
      // The fallback keeps the profile's own `--model`.
      expect(shots().slice(before).map(args => args.includes('--model'))).toEqual([true, true]);
      if (side === null) expect(fakeLog()).toContain('prompt on fake-b/spare medium one-shot');
      const { finished } = await startTurn(client, threadId, 'hello', 20000);
      expect((await finished).error).toContain('pi does not list fake-b/plain: its models changed or its provider is no longer signed in; refresh the models list');
      expect(fakeLog()).not.toContain('prompt on fake-b/plain');
    } finally {
      delete process.env['PI_FAKE_GONE'];
      delete process.env['PI_FAKE_SPARE'];
    }
  });
});
