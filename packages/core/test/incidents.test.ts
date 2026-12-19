/*
 * The private incident register: off until the owner turns it on, one number
 * sequence per project, the actor always the core's word, the explanation
 * required to resolve, secrets masked, and nothing of a project reaching an
 * agent of another project, before and after a restart.
 */

import { afterEach, describe, expect, test } from 'bun:test';
import type { CoreClient } from '../src/client.ts';
import { connect } from '../src/client.ts';
import { incidentsGuide } from '../src/incidents.ts';
import { echoThread, removeDir, startTestCore } from './harness.ts';
import type { TestCore } from './harness.ts';
import { mkdirSync, mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { rejection } from './settle.ts';

async function failure(promise: PromiseLike<unknown>): Promise<string> {
  const { reason } = await rejection(promise);
  return reason instanceof Error ? reason.message : String(reason);
}

let harness: TestCore | undefined;
afterEach(async () => { await harness?.stop(); harness = undefined; });

async function agentOf(h: TestCore, threadId: string): Promise<CoreClient> {
  return await connect(h.url, h.core.agents.tokenFor(threadId), { client: { name: 'boite-cli', version: 'test' } });
}

describe('incidents', () => {
  test('refused while the experiment is off, and absent from the prompt', async () => {
    harness = await startTestCore();
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    expect(await failure(owner.call('incidents.list', { threadId }))).toContain('incidents are off');
    expect(incidentsGuide(harness.core)).toBeNull();
  });

  test('the panel only includes agent creations and resolutions, even after reopening', async () => {
    harness = await startTestCore({ settings: { incidents: true } });
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    const agent = await agentOf(harness, threadId);
    const mine = async () => (await owner.call('incidents.list', { threadId, participated: true, beforeId: 0 })).incidents.map(row => row.id);
    const first = await owner.call('incidents.create', { threadId, title: 'The runner froze' });
    const incidentId = first.incident.id;
    await agent.call('incidents.update', { threadId, incidentId, assign: 'self' });
    await agent.call('incidents.create', { threadId, title: 'The runner froze' });
    expect(await mine()).toEqual([]);
    await agent.call('incidents.update', { threadId, incidentId, status: 'resolved', resolution: 'Fixed the job timeout' });
    expect(await mine()).toEqual([1]);
    await owner.call('incidents.update', { threadId, incidentId, status: 'open', note: 'Still happens on Linux' });
    await agent.call('incidents.create', { threadId, title: 'A new report' });
    expect((await mine()).sort()).toEqual([1, 2]);
    const earlier = await owner.call('incidents.list', { threadId, participated: true, beforeId: 2 });
    expect(earlier.incidents.map(row => row.id)).toEqual([1]);
    expect(earlier.nextBeforeId).toBeUndefined();
    agent.close();
  });

  test('report, dedup, take, resolve with an explanation, reopen, across a restart', async () => {
    // An explicit directory survives the stop, as a real restart does; removed at the end.
    const dataDir = mkdtempSync(join(tmpdir(), 'boite-incidents-'));
    harness = await startTestCore({ dataDir, settings: { incidents: true } });
    const owner = await harness.connect();
    const { threadId } = await echoThread(harness, owner);
    const agent = await agentOf(harness, threadId);
    const changed = owner.next<'incidents.changed'>('incidents.changed');
    const first = await agent.call('incidents.create', { threadId, title: 'Build  fails', body: 'token=abcd1234efgh and sk-ant-0123456789abcdefghij', priority: 'P1', tags: ['Build'] });
    expect(first.duplicate).toBe(false);
    expect(first.incident.id).toBe(1);
    expect(first.incident.reporter.kind).toBe('agent');
    expect(first.incident.reporter.threadId).toBe(threadId);
    expect(first.incident.body).not.toContain('abcd1234efgh');
    expect(first.incident.body).not.toContain('sk-ant-0123');
    expect(first.incident.tags).toEqual(['build']);
    const event = await changed;
    expect(event.critical).toBe(true);
    expect(event.incident.id).toBe(1);

    const again = await agent.call('incidents.create', { threadId, title: 'build fails' });
    expect(again.duplicate).toBe(true);
    expect(again.incident.id).toBe(1);
    expect(again.incident.reports).toBe(2);

    const taken = await agent.call('incidents.update', { threadId, incidentId: 1, assign: 'self' });
    expect(taken.status).toBe('in_progress');
    expect(taken.assignee?.threadId).toBe(threadId);
    expect(await failure(agent.call('incidents.update', { threadId, incidentId: 1, status: 'resolved' }))).toContain('needs resolution');
    const resolved = await agent.call('incidents.update', { threadId, incidentId: 1, status: 'resolved', resolution: 'pinned the linker version in the lockfile' });
    expect(resolved.resolution?.by.kind).toBe('agent');
    expect(await failure(owner.call('incidents.update', { threadId, incidentId: 1, status: 'open' }))).toContain('needs note');
    const reopened = await owner.call('incidents.update', { threadId, incidentId: 1, status: 'open', note: 'fails again on a clean checkout' });
    expect(reopened.resolution).toBeNull();
    expect(reopened.resolverThreadIds).toEqual([threadId]);
    expect(reopened.history.map(entry => entry.action)).toContain('reopened');
    // A resolved incident never takes a new report: same title after resolution opens !2.
    await owner.call('incidents.update', { threadId, incidentId: 1, status: 'resolved', resolution: 'cleaned the cache directory too' });
    expect((await agent.call('incidents.create', { threadId, title: 'build fails' })).incident.id).toBe(2);
    agent.close();

    await harness.stop();
    harness = await startTestCore({ dataDir });
    const back = await harness.connect();
    const list = await back.call('incidents.list', { threadId });
    expect(list.incidents.map(row => [row.id, row.status])).toEqual([[2, 'open'], [1, 'resolved']]);
    expect(list.counts).toEqual({ open: 1, in_progress: 0, resolved: 1 });
    expect((await back.call('incidents.create', { threadId, title: 'third' })).incident.id).toBe(3);
    expect(incidentsGuide(harness.core)).toContain('!123');
    await harness.stop();
    harness = undefined;
    await removeDir(dataDir);
  });

  test('an agent never reads or hears another project, and cannot name another thread', async () => {
    harness = await startTestCore({ settings: { incidents: true } });
    const owner = await harness.connect();
    const a = await echoThread(harness, owner, 'project a');
    const otherDir = join(harness.dataDir, 'other');
    mkdirSync(otherDir);
    const other = await owner.call('projects.add', { path: otherDir, name: 'other' });
    const account = (await owner.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
    const b = { threadId: (await owner.call('threads.create', { projectId: other.id, providerId: 'echo', accountId: account.id, title: 'project b' })).id };
    expect(harness.core.threads.require(a.threadId).projectId).not.toBe(harness.core.threads.require(b.threadId).projectId);
    await owner.call('incidents.create', { threadId: a.threadId, title: 'secret plan of project a' });
    const agentB = await agentOf(harness, b.threadId);
    const heard: unknown[] = [];
    agentB.on('incidents.changed', payload => heard.push(payload));
    expect((await agentB.call('incidents.list', { threadId: b.threadId, ids: [1] })).incidents).toEqual([]);
    expect(await failure(agentB.call('incidents.list', { threadId: a.threadId }))).toContain('is for thread');
    const projectA = harness.core.threads.require(a.threadId).projectId;
    expect(await failure(agentB.call('incidents.list', { projectId: projectA } as never))).toContain('is for thread');
    await owner.call('incidents.create', { threadId: a.threadId, title: 'another one in a' });
    await owner.call('incidents.create', { threadId: b.threadId, title: 'one in b' });
    await new Promise(resolve => setTimeout(resolve, 100));
    expect(heard.map(payload => (payload as { incident: { title: string } }).incident.title)).toEqual(['one in b']);
    agentB.close();
  });
});
