import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { RpcErrorCode } from '@boite/contracts';
import { AgentsView } from '../../lib/agents.svelte';
import { RpcFailure } from '../../lib/client';
import { FakeClient } from '../../lib/fake-client';
import { Store } from '../../lib/store.svelte';
import AgentEditor from './AgentEditor.svelte';

let cleanup: (() => Promise<void>) | null = null;
afterEach(async () => { await cleanup?.(); cleanup = null; document.body.innerHTML = ''; });
const settle = async () => { for (let i = 0; i < 20; i++) { await Promise.resolve(); flushSync(); } };
const idle = async () => { await settle(); await new Promise(resolve => setTimeout(resolve, 10)); await settle(); };
const row = (id: string) => document.querySelector<HTMLElement>(`[data-testid=agent-connector][data-server-id="${id}"]`)!;
const text = (element: Element | null) => element?.textContent?.replace(/\s+/g, ' ').trim() ?? null;
const ability = (id: string, kind: 'reads' | 'writes') => [...row(id).querySelectorAll(`[data-testid=agent-connector-${kind}] :is(dt, dd)`)].map(text);

test('a mochi\'s connectors: one switch per server of its machine, reads and writes from a test, and the way to every connector', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  const selection = { providerId: 'echo', accountId: 'echo', model: 'echo', effort: null, permissionMode: 'default' as const };
  const mochi = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const other = await client.call('agents.profile.save', { value: { name: 'Other', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const stdio = { transport: 'stdio' as const, command: 'npx', args: ['-y', '@modelcontextprotocol/server-filesystem', 'C:/tmp'], projectIds: [] };
  await client.call('mcp.save', { ...stdio, name: 'Filesystem', enabled: true, scope: 'global' });
  await client.call('mcp.save', { transport: 'http', url: 'https://mcp.example.test/v1?key=secret', name: 'Lookup', enabled: true, scope: 'projects', projectIds: [store.projects.find(project => project.kind !== 'drafts' && !project.archived)!.id] });
  const view = new AgentsView(store);
  await view.refresh();
  const profile = () => view.snapshot!.profiles.find(entry => entry.id === mochi.id)!;
  const editor = mount(AgentEditor, { target: document.body, props: { view, record: profile(), embedded: true, ondone: () => {}, oncancel: () => {} } });
  cleanup = async () => { await unmount(editor); view.close(); store.detach(); client.close(); };
  await idle();

  // Every server of the machine, in the order of Settings > MCP Servers; the mochi keeps what its thread had.
  expect([...document.querySelectorAll<HTMLElement>('[data-testid=agent-connector]')].map(entry => [entry.dataset.serverId, entry.dataset.on])).toEqual([['filesystem', 'true'], ['lookup', 'false']]);
  expect(text(document.querySelector('[data-testid=agent-connectors] h2'))).toBe('Connectors');
  expect(text(row('filesystem').querySelector('.line'))).toBe('Read and edit files inside a directory you choose.');
  // A custom server says where it runs, never its path or its query.
  expect(text(row('lookup').querySelector('.line'))).toBe('Connects to mcp.example.test.');
  expect(row('filesystem').querySelector('[role=switch]')!.getAttribute('aria-label')).toBe('Let Scout use Filesystem');

  // Untested, it offers the test; the test splits its tools by their read-only hint.
  expect(row('filesystem').querySelector('[data-testid=agent-connector-reads]')).toBeNull();
  row('filesystem').querySelector<HTMLButtonElement>('[data-testid=agent-connector-test]')!.click();
  await idle();
  expect(ability('filesystem', 'reads')).toEqual(['Reads 2', 'list_directory, read_text_file']);
  expect(ability('filesystem', 'writes')).toEqual(['Writes 1', 'write_file']);
  expect(row('filesystem').querySelector('[data-testid=agent-connector-test]')).toBeNull();

  // Its switch is the mochi's alone, and saves no profile edit around it.
  const revision = profile().revision;
  row('filesystem').querySelector<HTMLInputElement>('[role=switch]')!.click();
  await idle();
  expect(row('filesystem').dataset.on).toBe('false');
  expect(row('filesystem').querySelector<HTMLInputElement>('[role=switch]')!.checked).toBe(false);
  const listed = async (agentId: string) => (await client.call('mcp.agent.list', { agentId })).connectors.map(entry => [entry.server.id, entry.on]);
  expect(await listed(mochi.id)).toEqual([['filesystem', false], ['lookup', false]]);
  expect(await listed(other.id)).toEqual([['filesystem', true], ['lookup', false]]);
  row('lookup').querySelector<HTMLInputElement>('[role=switch]')!.click();
  await idle();
  expect(await listed(mochi.id)).toEqual([['filesystem', false], ['lookup', true]]);
  await view.refresh();
  expect(profile().revision).toBe(revision);

  // The server's own switch turns it off for everyone: the mochi's is shut and says where to turn it back on.
  await client.call('mcp.toggle', { id: 'lookup', enabled: false });
  await vi.waitFor(() => expect(row('lookup').dataset.on).toBe('false'));
  expect(row('lookup').querySelector<HTMLInputElement>('[role=switch]')!.disabled).toBe(true);
  expect(text(row('lookup'))).toContain('Turned off for every conversation.');

  // A server that signs in can be connected from here too: the owner signs in, never the mochi.
  await client.call('mcp.save', { transport: 'http', url: 'https://notes.example.test/mcp', name: 'Notes', enabled: true, scope: 'global', projectIds: [], oauth: {} });
  await vi.waitFor(() => expect(row('notes')?.querySelector<HTMLElement>('[data-testid=mcp-sign-in]')?.dataset.state).toBe('disconnected'));
  expect(text(row('notes').querySelector('[data-testid=mcp-sign-in]'))).toContain('Not connected · You sign in on a separate page: the mochi never sees your password.');
  expect(row('notes').querySelector('[aria-label="Connect Notes"]')).not.toBeNull();
  expect(row('filesystem').querySelector('[data-testid=mcp-sign-in]')).toBeNull();

  document.querySelector<HTMLButtonElement>('[data-testid=agent-connectors-all]')!.click();
  await idle();
  expect([store.page, store.settingsTab]).toEqual(['settings', 'mcp']);
});

test('a core without mochi connectors says to update it', async () => {
  const client = new FakeClient({ delayMs: 0 });
  const store = new Store();
  store.attach(client);
  await store.connect();
  const selection = { providerId: 'echo', accountId: 'echo', model: 'echo', effort: null, permissionMode: 'default' as const };
  const mochi = await client.call('agents.profile.save', { value: { name: 'Scout', domain: '', instructions: '', avatar: '', selection, status: 'active' } });
  const view = new AgentsView(store);
  await view.refresh();
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => method === 'mcp.agent.list'
    ? Promise.reject(new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'Method not found: mcp.agent.list' }))
    : call(method as never, params as never)) as typeof client.call);
  const editor = mount(AgentEditor, { target: document.body, props: { view, record: view.snapshot!.profiles.find(entry => entry.id === mochi.id)!, embedded: true, ondone: () => {}, oncancel: () => {} } });
  cleanup = async () => { await unmount(editor); view.close(); store.detach(); client.close(); };
  await idle();
  expect(text(document.querySelector('[data-testid=agent-connectors] [role=alert]'))).toBe('Update this machine\'s Boite core to choose a mochi\'s connectors.');
});
