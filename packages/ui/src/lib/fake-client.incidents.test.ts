import { expect } from 'vitest';
import { RpcErrorCode, type RpcEvents } from '@boite/contracts';
import { test } from '../test/fake-client';

test('the fake incidents register follows the contract: off, create, take, resolve with an explanation, reopen', async ({ seeded: { client } }) => {
  const threadId = 't-trace';
  await expect(client.call('incidents.list', { threadId })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  await client.call('settings.set', { incidents: true });
  const heard: RpcEvents['incidents.changed'][] = [];
  client.on('incidents.changed', (event) => heard.push(event));

  const { incident, duplicate } = await client.call('incidents.create', { threadId, title: 'Disk full', priority: 'P0', tags: ['Disk'] });
  expect(duplicate).toBe(false);
  expect(incident).toMatchObject({ id: 1, status: 'open', priority: 'P0', tags: ['disk'], reporter: { kind: 'owner' } });
  expect((await client.call('incidents.create', { threadId, title: 'disk  full' })).duplicate).toBe(true);

  const taken = await client.call('incidents.update', { threadId, incidentId: 1, assign: 'self' });
  expect(taken.status).toBe('in_progress');
  await expect(client.call('incidents.update', { threadId, incidentId: 1, status: 'resolved', resolution: 'ok' })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  const resolved = await client.call('incidents.update', { threadId, incidentId: 1, status: 'resolved', resolution: 'Freed the build cache.' });
  expect(resolved.resolution?.text).toBe('Freed the build cache.');
  await expect(client.call('incidents.update', { threadId, incidentId: 1, status: 'open' })).rejects.toMatchObject({ code: RpcErrorCode.Refused });
  const reopened = await client.call('incidents.update', { threadId, incidentId: 1, status: 'open', note: 'Full again' });
  expect(reopened).toMatchObject({ status: 'open', resolution: null });

  const listed = await client.call('incidents.list', { threadId, ids: [1, 99] });
  expect(listed.incidents.map((one) => one.id)).toEqual([1]);
  expect(listed.counts).toEqual({ open: 1, in_progress: 0, resolved: 0 });
  expect(heard.map((event) => event.change)).toEqual(['created', 'reported-again', 'assigned', 'resolved', 'reopened']);
  expect(heard[0]!.critical).toBe(true);
});
