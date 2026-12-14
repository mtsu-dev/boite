import { afterEach, expect, vi } from 'vitest';
import { createRawSnippet, flushSync, mount, tick, unmount } from 'svelte';
import { test } from '../test/fake-client';
import ProjectChoice from './ProjectChoice.svelte';
import { workspace } from '../lib/workspace.svelte';

let component: Record<string, unknown> | undefined;
afterEach(async () => {
  if (component) await unmount(component, { outro: false });
  component = undefined;
  workspace.machines = [];
  document.body.innerHTML = '';
});

async function settle() { for (let index = 0; index < 5; index++) { await tick(); await Promise.resolve(); } flushSync(); }

test('the project dropdown lists projects where the sidebar draws them, and a rename moves the row', async ({ createStore }) => {
  const { store, client } = createStore();
  store.attach(client); await store.connect();
  workspace.machines = [{ id: 'machine-a', label: 'Machine A', store }]; workspace.active = store;
  // Added in this order, with no conversation: the sidebar's No threads fold lists them by name.
  const zed = await client.call('projects.add', { path: '/workspace/zed' });
  const alpha = await client.call('projects.add', { path: '/workspace/alpha' });
  await vi.waitFor(() => expect(store.projects.some(project => project.id === alpha.id)).toBe(true));
  component = mount(ProjectChoice, { target: document.body, props: { store, testid: 'draft-project', children: createRawSnippet(() => ({ render: () => '<span>Project</span>' })) } });
  const listed = async () => {
    document.querySelector<HTMLButtonElement>('[data-testid=draft-project]')!.click(); await settle();
    const ids = Array.from(document.querySelectorAll<HTMLElement>('[data-testid=draft-project-list] [data-row]')).map(row => JSON.parse(row.dataset['value']!)[1] as string | null);
    document.querySelector<HTMLButtonElement>('[data-testid=draft-project]')!.click(); await settle();
    return ids;
  };
  let ids = await listed();
  expect(ids.indexOf(alpha.id)).toBeLessThan(ids.indexOf(zed.id));
  await client.call('projects.rename', { projectId: zed.id, name: 'Aardvark' });
  await vi.waitFor(() => expect(store.projects.find(project => project.id === zed.id)?.name).toBe('Aardvark'));
  ids = await listed();
  expect(ids.indexOf(zed.id)).toBeLessThan(ids.indexOf(alpha.id));
});
