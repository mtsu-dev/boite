import { expect, test } from 'bun:test';
import { writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { AGENT_ENV, type PanelApp } from '@boite/contracts';
import { runCli } from '../src/cli.ts';
import { echoDriver } from '../src/drivers/echo.ts';
import { setDriver } from '../src/drivers/index.ts';
import { echoThread, startTestCore, waitFor } from './harness.ts';

test('app help is available offline and explains the frame and source approvals', async () => {
  for (const argv of [['app'], ['app', '--help'], ['help', 'app'], ['app', 'help']]) {
    let help = '';
    expect(await runCli(argv, { cwd: '.', env: {}, out: text => { help += text; }, err: () => {} })).toBe(0);
    expect(help).toContain('window.boiteApp.save(state)');
    expect(help).toContain('Only the owner can approve');
  }
});

test('boite app runs as the maintaining agent, reads a file or stdin, and checks both versions', async () => {
  const h = await startTestCore();
  try {
    const owner = await h.connect();
    const { threadId } = await echoThread(h, owner);
    const env = { [AGENT_ENV.threadId]: threadId, [AGENT_ENV.coreUrl]: h.url, [AGENT_ENV.token]: h.core.agents.tokenFor(threadId) };
    const call = async (args: string[], code = 0) => {
      let output = '';
      const write = (text: string) => { output += text; };
      const actual = await runCli(['app', ...args, '--json'], { cwd: h.dataDir, env, stdin: async () => '<p>Second</p>', out: write, err: write });
      expect(actual, output).toBe(code);
      return output;
    };
    expect(await call(['list'], 1)).toContain('off');
    h.core.settings.set({ panelApps: true });
    writeFileSync(join(h.dataDir, 'first.html'), '<p>First</p>');
    const create = ['create', 'Board', 'first.html'];
    expect(await call(create, 2)).toContain('--mission');
    const app: PanelApp = JSON.parse(await call([...create, '--mission', 'Track tasks', '--state', '{"n":1}']));
    expect(app).toMatchObject({ html: '<p>First</p>', state: { n: 1 }, threadId });
    const id = app.id;
    expect(JSON.parse(await call(['list']))).toMatchObject([{ id, version: 1 }]);
    expect(JSON.parse(await call(['open', id]))).toMatchObject({ id });
    expect(JSON.parse(await call(['pin', id]))).toMatchObject({ pinned: true });
    expect(JSON.parse(await call(['unpin', id]))).toMatchObject({ pinned: false });
    expect(await call(['update', id, '-'], 2)).toContain('--version');
    expect(JSON.parse(await call(['update', id, '-', '--name', 'Items', '--mission', 'Count items', '--version', '1']))).toMatchObject({
      html: '<p>Second</p>', name: 'Items', mission: 'Count items', version: 2,
    });
    expect(await call(['restore', id, '1'], 2)).toContain('--version');
    expect(JSON.parse(await call(['restore', id, '1', '--version', '2']))).toMatchObject({ html: '<p>First</p>', version: 3 });
    const save = ['save', id, '--version', '3'];
    expect(await call([...save, '--state', 'null'], 2)).toContain('--state-version');
    save.push('--state-version', '1', '--state');
    expect(await call([...save, 'bad'], 2)).toContain('JSON');
    expect(JSON.parse(await call([...save, '[1,2]']))).toMatchObject({ state: [1, 2], stateVersion: 2 });
    expect(await call([...save, 'null'], 1)).toContain('stateVersion');
    for (const spec of [['thread'], ['file', 'items.json'], ['https', 'https://example.org/items']]) {
      const updated: PanelApp = JSON.parse(await call(['request', id, ...spec]));
      const source = updated.sources[0]!;
      expect(source).toMatchObject({ approved: false, spec: { kind: spec[0] } });
      expect(await call(['allow', id, source.id], 2)).toContain('owner');
      expect(JSON.parse(await call(['revoke', id, source.id]))).toMatchObject({ sources: [] });
    }
    expect(JSON.parse(await call(['read', id]))).toMatchObject({ state: [1, 2], html: '<p>First</p>' });
    expect(await call(['remove', id], 2)).toContain('--version');
    expect(JSON.parse(await call(['remove', id, '--version', '3']))).toEqual({ removed: true });
    expect(JSON.parse(await call(['list']))).toEqual([]);
  } finally { await h.stop(); }
});

test('only the maintaining thread gets app missions on change, resume, compaction and a fresh session', async () => {
  const h = await startTestCore({ boiteGuide: true });
  const prompts: string[] = [];
  let directive = 'Hello';
  const restore = setDriver('echo', { ...echoDriver, startTurn(ctx) {
    prompts.push(ctx.prompt);
    return echoDriver.startTurn({ ...ctx, prompt: directive });
  } });
  try {
    const owner = await h.connect();
    const { threadId } = await echoThread(h, owner);
    const run = async (play = 'Hello', target = threadId) => {
      directive = play;
      const turn = await owner.call('turns.start', { threadId: target, prompt: 'Hello' });
      await waitFor(() => h.core.journal.getTurn(turn.id)?.status === (play === '[error]' ? 'error' : 'done'));
      return prompts.at(-1)!;
    };
    expect(await run()).not.toContain('boite app --help');
    h.core.settings.set({ panelApps: true });
    expect(await run()).toContain('boite app --help');
    expect(await run()).not.toContain('boite app --help');
    const app = await owner.call('panelApps.create', { threadId, name: 'Board', mission: 'Track tasks', html: '<p>private HTML</p>', state: 'private state' });
    await owner.call('panelApps.pin', { threadId, id: app.id, pinned: true });
    await owner.call('panelApps.request', { threadId, id: app.id, spec: { kind: 'file', path: 'private.json' } });
    const prompt = await run();
    expect(prompt).toContain('Track tasks');
    expect(prompt).toContain(app.id);
    expect(prompt).not.toContain('private');
    const other = await echoThread(h, owner);
    expect(await run('Hello', other.threadId)).not.toContain(app.id);
    expect(await run()).not.toContain(app.id);
    await owner.call('panelApps.update', { threadId, id: app.id, version: 1, mission: 'Review items' });
    expect(await run()).toContain('Review items');
    expect(await run('[compact]')).not.toContain(app.id);
    expect(await run()).toContain('Review items');
    expect(await run('[error]')).not.toContain(app.id);
    directive = 'Hello';
    const turnId = h.core.journal.listTurns(threadId).at(-1)!.id;
    const resumed = await owner.call('turns.resume', { threadId, turnId });
    await waitFor(() => h.core.journal.getTurn(resumed.id)?.status === 'done');
    expect(prompts.at(-1)).toContain('Review items');
    expect(await run()).not.toContain(app.id);
    const spare = await owner.call('accounts.add', { providerId: 'echo', label: 'Spare' });
    await owner.call('threads.update', { threadId, accountId: spare.id });
    expect(await run()).toContain('Review items');
    h.core.settings.set({ panelApps: false });
    expect(await run('[compact]')).not.toContain(app.id);
    expect(await run()).not.toContain('boite app --help');
  } finally {
    restore();
    await h.stop();
  }
});
