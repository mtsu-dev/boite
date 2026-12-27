import { expect, vi } from 'vitest';
import { test } from '../test/fake-client';
import { makeFolderProject } from './thread-move.svelte';

test('a folder whose conversation could not move leaves no project behind, unless it was one', async ({ ready }) => {
  const { store, client } = await ready();
  const thread = store.threads.find(row => row.id === 't-trace')!;
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: never) => method === 'threads.move'
    ? Promise.reject(new Error('the folder is busy')) : call(method as never, params)) as typeof client.call);
  const before = store.projects.map(project => project.id);
  const draft = { ...thread, cwd: '/home/dev/drafts/plan' };
  expect(await makeFolderProject(store, draft)).toBe(false);
  expect(store.error).toBe('the folder is busy');
  expect((await client.call('projects.list', {})).map(project => project.id)).toEqual(before);
  expect(store.projects.map(project => project.id)).toEqual(before);
  // A project that was already there stays, with no conversation in it too.
  const empty = (await store.addProject('/home/dev/drafts/plan', { navigate: false }))!;
  expect(await makeFolderProject(store, draft)).toBe(false);
  expect(store.projects.map(project => project.id)).toContain(empty.id);
});

test('a machine changed during the move is asked nothing about the project of the other', async ({ ready, createClient }) => {
  const { store, client } = await ready();
  const thread = { ...store.threads.find(row => row.id === 't-trace')!, cwd: '/home/dev/drafts/plan' };
  const other = await createClient({ delayMs: 0 });
  const asked = vi.spyOn(other, 'call');
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: never) => {
    if (method !== 'threads.move') return call(method as never, params);
    store.attach(other);
    return Promise.reject(new Error('the connection changed'));
  }) as typeof client.call);
  expect(await makeFolderProject(store, thread)).toBe(false);
  expect(asked.mock.calls.filter(([method, params]) => method === 'projects.remove' || (method === 'threads.list' && 'projectId' in params))).toEqual([]);
});
