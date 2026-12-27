import { afterEach, expect, test } from 'vitest';
import { FakeClient } from '../fake-client';
import { fakeCore } from './coordination';

/* The in-memory client follows the core's lifecycle of a thread moved to another machine. */

const clients: FakeClient[] = [];
afterEach(() => { for (const client of clients.splice(0)) client.close(); });

async function machine(id: string): Promise<FakeClient> {
  const client = new FakeClient({ delayMs: 0, coreId: id, coreName: id, publicUrl: `https://${id}.test` });
  clients.push(client);
  await client.connect();
  return client;
}

test('a transfer in flight fences archive, pin and delete, a queued message refuses the move, and a moved source is pinned, archived and deleted keeping its link', async () => {
  const desk = await machine('desk'), pc = await machine('pc');
  await desk.call('group.create', { name: 'Home' });
  await pc.call('group.join', { invite: (await desk.call('group.invite', {})).invite });
  await pc.call('settings.set', { groupThreads: true });
  const [target] = await desk.call('threads.moveMachines', { threadId: 't-trace' });
  if (!target) throw Error('no matching project on pc');
  const move = { threadId: 't-trace', coreId: target.coreId, projectId: target.projectId };
  // A confirmation the destination never acknowledged: it may already be live there.
  const source = fakeCore('desk')!.thread('t-trace');
  source.machineMove = { status: 'confirming', target, reason: '' };
  for (const call of [desk.call('threads.archive', { threadId: 't-trace' }), desk.call('threads.pin', { threadId: 't-trace' }), desk.call('threads.remove', { threadId: 't-trace' })]) {
    await expect(call).rejects.toThrow('This thread is moving to another machine');
  }
  expect(source).toMatchObject({ archived: false, machineMove: { status: 'confirming' } });
  source.machineMove = null;

  await desk.call('threads.subscribe', { threadId: 't-trace' });
  const held = new Promise<string>(resolve => { const off = desk.on('permission.requested', card => { if (card.threadId === 't-trace') { off(); resolve(card.id); } }); });
  await desk.call('turns.start', { threadId: 't-trace', prompt: '[permission]' });
  const requestId = await held;
  await desk.call('composer.enqueue', { threadId: 't-trace', prompt: 'Queued before the move.', clientRequestId: 'queued-before-move' });
  await expect(desk.call('threads.moveToMachine', move)).rejects.toThrow('Send or clear the queued messages before moving this thread');
  expect((await desk.call('threads.get', { threadId: 't-trace' })).machineMove ?? null).toBeNull();
  await desk.call('permissions.answer', { requestId, decision: 'allow' });
  await expect.poll(async () => (await desk.call('composer.get', { section: 'inputs', id: 't-trace' })).value?.input.queued.length ?? 0).toBe(0);
  await expect.poll(async () => (await desk.call('threads.get', { threadId: 't-trace' })).status).toBe('idle');

  const moved = await desk.call('threads.moveToMachine', move);
  if (moved.machineMove?.status !== 'moved') throw Error(JSON.stringify(moved.machineMove));
  const link = moved.machineMove;
  expect(await desk.call('threads.pin', { threadId: 't-trace', pinned: !moved.pinned })).toMatchObject({ machineMove: link });
  expect(await desk.call('threads.archive', { threadId: 't-trace' })).toMatchObject({ archived: true, machineMove: link });
  expect(await desk.call('threads.archive', { threadId: 't-trace', archived: false })).toMatchObject({ archived: false, machineMove: link });
  await desk.call('threads.remove', { threadId: 't-trace' });
  expect(await desk.call('threads.restore', { threadId: 't-trace' })).toMatchObject({ machineMove: link });
  await expect(desk.call('turns.start', { threadId: 't-trace', prompt: 'Restored, still read-only' })).rejects.toThrow('moved');
});
