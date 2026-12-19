import { afterEach, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { connect } from '../src/client.ts';
import { maintainedApps } from '../src/panel-apps.ts';
import { echoThread, removeDir, startTestCore, type TestCore } from './harness.ts';

let harness: TestCore | undefined;
afterEach(async () => { await harness?.stop(); harness = undefined; });

const clock = { name: 'Sundial', mission: 'Keep solar time', html: '<canvas></canvas>', state: { hours: 2 } };
const score = { name: 'Score', mission: 'Count matches', html: '<button>Point</button>', state: 3 };

test('off by default and held off in Release', async () => {
  for (const version of ['2.1.0', '2.1.0-nightly.20261219.1', '2.1.0-dev']) {
    harness = await startTestCore({ version, agentDefaults: 'boot' });
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    await expect(owner.call('panelApps.create', { threadId, ...clock })).rejects.toThrow();
    if (version === '2.1.0') await expect(owner.call('settings.set', { panelApps: true })).rejects.toThrow();
    else {
      await owner.call('settings.set', { panelApps: true });
      expect(await owner.call('panelApps.list', { threadId })).toEqual([]);
    }
    await harness.stop();
    harness = undefined;
  }
});

test('two independent apps, concurrent writers, restoration, pin scope and removal', async () => {
  harness = await startTestCore({ settings: { panelApps: true } });
  const owner = await harness.connect();
  const { threadId, accountId } = await echoThread(harness, owner);
  const agent = await connect(harness.url, harness.core.agents.tokenFor(threadId));
  try {
    const opened = owner.next('panelApps.changed', e => e.change === 'open');
    const a = await agent.call('panelApps.create', { threadId, ...clock });
    expect((await opened).id).toBe(a.id);
    const b = await agent.call('panelApps.create', { threadId, ...score });
    const key = { threadId, id: a.id };
    const next = { ...key, version: 1, html: '<svg></svg>' };
    await owner.call('panelApps.save', { ...key, version: 1, stateVersion: 1, state: { hours: 5 } });
    await expect(agent.call('panelApps.save', { ...key, version: 1, stateVersion: 1, state: null })).rejects.toThrow('stateVersion');
    expect((await agent.call('panelApps.update', next)).state).toEqual({ hours: 5 });
    await expect(agent.call('panelApps.update', next)).rejects.toThrow('version');
    await expect(owner.call('panelApps.save', { ...key, version: 1, stateVersion: 2, state: null })).rejects.toThrow('version');
    expect(await agent.call('panelApps.update', { threadId, id: b.id, version: 1, html: '<output>Score</output>' })).toMatchObject({ state: 3, version: 2 });
    expect(await agent.call('panelApps.restore', { ...key, version: 2, restore: 1 })).toMatchObject({ html: clock.html, version: 3, state: { hours: 5 } });
    expect(maintainedApps(harness.core, threadId).map(app => app.name)).toEqual(['Sundial', 'Score']);
    const sibling = await echoThread(harness, owner, 'Sibling');
    const siblingKey = { threadId: sibling.threadId, id: a.id };
    await expect(owner.call('panelApps.read', siblingKey)).rejects.toThrow('id');
    await agent.call('panelApps.pin', { ...key, pinned: true });
    expect((await owner.call('panelApps.read', siblingKey)).threadId).toBe(threadId);
    await expect(agent.call('panelApps.read', siblingKey)).rejects.toThrow('thread');
    const other = await connect(harness.url, harness.core.agents.tokenFor(sibling.threadId));
    try { await expect(other.call('panelApps.read', siblingKey)).rejects.toThrow('id'); }
    finally { other.close(); }
    const path = join(harness.dataDir, 'unrelated');
    mkdirSync(path);
    const project = await owner.call('projects.add', { path, name: 'Other' });
    const outside = await owner.call('threads.create', { accountId, projectId: project.id, providerId: 'echo', title: 'Outside' });
    await expect(owner.call('panelApps.read', { threadId: outside.id, id: a.id })).rejects.toThrow('id');
    await agent.call('panelApps.remove', { ...key, version: 3 });
    expect((await owner.call('panelApps.list', { threadId })).map(row => row.id)).toEqual([b.id]);
    expect(harness.core.journal.getSetting('panel-code:' + a.id + ':1')).toBeUndefined();
  } finally { agent.close(); }
});

test('approved file refreshes without a viewer, survives restart and can be revoked', async () => {
  const dataDir = mkdtempSync(join(tmpdir(), 'panel-test-'));
  try {
    harness = await startTestCore({ dataDir, settings: { panelApps: true } });
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    const app = await owner.call('panelApps.create', { threadId, ...score });
    const key = { threadId, id: app.id };
    const path = 'points.json';
    writeFileSync(join(dataDir, path), '[1]');
    const request = await owner.call('panelApps.request', { ...key, spec: { kind: 'file', path } });
    const grant = { ...key, sourceId: request.sources[0]!.id };
    expect(request.sources[0]!.value).toBeUndefined();
    const agent = await connect(harness.url, harness.core.agents.tokenFor(threadId));
    try {
      await expect(agent.call('panelApps.allow', grant)).rejects.toThrow('agent');
      await expect(agent.call('panelApps.request', { ...key, spec: { kind: 'file', path: '../points.json' } })).rejects.toThrow('path');
    } finally { agent.close(); }
    await owner.call('panelApps.allow', grant);
    await owner.next('panelApps.changed', e => e.id === app.id);
    expect((await owner.call('panelApps.read', key)).sources[0]!.value).toEqual([1]);
    const refreshed = owner.next('panelApps.changed', e => e.id === app.id, 9000);
    writeFileSync(join(dataDir, path), '[2]');
    await refreshed;
    expect((await owner.call('panelApps.read', key)).sources[0]!.value).toEqual([2]);
    await harness.stop();
    harness = await startTestCore({ dataDir });
    const back = await harness.connect();
    const saved = await back.call('panelApps.read', key);
    expect(saved).toMatchObject(score);
    expect(saved.sources[0]!.value).toEqual([2]);
    expect((await back.call('panelApps.revoke', grant)).sources).toEqual([]);
    await back.call('settings.set', { panelApps: false });
    expect(maintainedApps(harness.core, threadId)).toEqual([]);
    await expect(back.call('panelApps.read', key)).rejects.toThrow('off');
  } finally {
    await harness?.stop();
    harness = undefined;
    await removeDir(dataDir);
  }
}, 18_000);
