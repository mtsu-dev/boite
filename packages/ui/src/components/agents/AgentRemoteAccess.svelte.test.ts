import { flushSync, mount, unmount } from 'svelte';
import { expect, vi } from 'vitest';
import { AgentsView } from '../../lib/agents.svelte';
import { confirm } from '../../lib/confirm.svelte';
import { followDesktopOf } from '../../lib/experiments';
import { strings } from '../../lib/strings';
import { test } from '../../test/fake-client';
import AgentRemoteAccess from './AgentRemoteAccess.svelte';

const element = <T extends HTMLElement = HTMLElement>(id: string) => document.querySelector<T>(`[data-testid="${id}"]`)!;
const click = (id: string) => flushSync(() => element(id).click());
const type = (id: string, value: string) => flushSync(() => {
  const input = element<HTMLInputElement>(id);
  input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
});

test('Remote access stays hidden until its experiment is on, then creates an access, shows its token once, saves its notice and tests it', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  // The experiment is a machine one: the primary machine's settings turn it on.
  followDesktopOf(store);
  const view = new AgentsView(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const component = mount(AgentRemoteAccess, { target: document.body, props: { view, agentId: nova.id } });
  const stored = async () => (await client.call('agents.snapshot', {})).remoteAccesses!.filter(access => access.agentId === nova.id);
  try {
    expect(element('agent-remote')).toBeNull();
    await expect(client.call('agents.remote.save', { value: { agentId: nova.id, name: 'Early', enabled: true, notifyUrl: null, onReply: true } })).rejects.toThrow('remoteAccess is off');

    await client.call('settings.set', { remoteAccess: true });
    await vi.waitFor(() => expect(element('agent-remote')).not.toBeNull());
    expect(element('agent-remote').textContent).toContain('No remote access yet.');
    click('remote-add');
    type('remote-name', 'Juniper');
    click('remote-create');
    await vi.waitFor(() => expect(element('remote-token')).not.toBeNull());
    const [access] = await stored();
    expect(access).toMatchObject({ name: 'Juniper', enabled: true, notify: { url: null, hasHeader: false, onReply: true } });
    const first = element('remote-token').querySelector('input')!.value;
    expect(first).toMatch(/^[0-9a-f]{64}$/);
    // No public address yet: the path alone, and how to reach it.
    expect(element<HTMLInputElement>('remote-address').value).toBe(`/mcp/mochi/${access!.id}`);
    expect(element('remote-path-hint')).not.toBeNull();
    expect(element<HTMLButtonElement>('remote-test').disabled).toBe(true);
    await client.call('settings.set', { publicUrl: 'https://boite.example.com' });
    await vi.waitFor(() => expect(element<HTMLInputElement>('remote-address').value).toBe(`https://boite.example.com/mcp/mochi/${access!.id}`));
    expect(element('remote-path-hint')).toBeNull();

    // A header Boite sets itself is refused under the fields, which keep what was typed.
    type('remote-notify-url', 'https://hooks.example/wake');
    type('remote-notify-header', 'Host: hooks.example');
    click('remote-save');
    await vi.waitFor(() => expect(element('remote-error').textContent).toContain('Host is set by Boite'));
    expect(element<HTMLInputElement>('remote-notify-url').value).toBe('https://hooks.example/wake');

    type('remote-notify-header', 'Authorization: Bearer abc');
    click('remote-save');
    await vi.waitFor(async () => expect((await stored())[0]!.notify).toEqual({ url: 'https://hooks.example/wake', hasHeader: true, onReply: true }));
    await vi.waitFor(() => expect(element('remote-save')).toBeNull());
    expect(element<HTMLInputElement>('remote-notify-header').value).toBe('');
    expect(element<HTMLInputElement>('remote-notify-header').placeholder).toBe('Set');
    expect(element('remote-last-call').textContent).toBe('No call yet');

    click('remote-test');
    await vi.waitFor(() => expect(element('remote-last-notice').textContent).toMatch(/^Last notice: delivered · /));

    // The token shows once: hidden, it is gone; Rotate token asks, then shows the new one.
    flushSync(() => element('remote-token').querySelector<HTMLButtonElement>('button[aria-label="Hide token"]')!.click());
    expect(element('remote-token')).toBeNull();
    click('remote-rotate');
    await vi.waitFor(() => expect(confirm.current?.title).toBe('Rotate the token of Juniper?'));
    confirm.answer(true);
    await vi.waitFor(() => expect(element('remote-token')).not.toBeNull());
    expect(element('remote-token').querySelector('input')!.value).not.toBe(first);

    click('remote-header-clear');
    expect(element('remote-settings').textContent).toContain('The header is removed when you save.');
    click('remote-save');
    await vi.waitFor(async () => expect((await stored())[0]!.notify.hasHeader).toBe(false));

    click('remote-enabled');
    await vi.waitFor(async () => expect((await stored())[0]!.enabled).toBe(false));

    click('remote-remove');
    await vi.waitFor(() => expect(confirm.current?.title).toBe('Remove "Juniper"?'));
    confirm.answer(true);
    await vi.waitFor(async () => expect(await stored()).toEqual([]));
    await vi.waitFor(() => expect(element('agent-remote').textContent).toContain('No remote access yet.'));
  } finally {
    if (confirm.current) confirm.answer(false);
    await unmount(component);
    view.close();
    followDesktopOf(null);
  }
});

test('a remote access edit goes through a notice stamped since, and refuses to overwrite an edit made elsewhere', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  followDesktopOf(store);
  await client.call('settings.set', { remoteAccess: true });
  const view = new AgentsView(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const { access } = await client.call('agents.remote.save', { value: { agentId: nova.id, name: 'Juniper', enabled: true, notifyUrl: 'https://hooks.example/wake', onReply: true } });
  await view.refresh();
  const component = mount(AgentRemoteAccess, { target: document.body, props: { view, agentId: nova.id } });
  const latest = async () => (await client.call('agents.snapshot', {})).remoteAccesses!.find(row => row.id === access.id)!;
  try {
    await vi.waitFor(() => expect(element(`remote-${access.id}`)).not.toBeNull());
    expect(element('remote-token')).toBeNull();
    click('remote-on-reply');
    // A notice moves the revision, not the settings: the edit still lands.
    await client.call('agents.remote.testNotice', { accessId: access.id });
    await view.refresh();
    click('remote-save');
    await vi.waitFor(async () => expect((await latest()).notify.onReply).toBe(false));

    type('remote-notify-url', 'https://hooks.example/other');
    const now = await latest();
    await client.call('agents.remote.save', { id: access.id, expectedRevision: now.revision, value: { agentId: nova.id, name: 'Renamed', enabled: true, notifyUrl: now.notify.url, onReply: false } });
    await view.refresh();
    click('remote-save');
    await vi.waitFor(() => expect(element('remote-error').textContent).toBe('This remote access changed elsewhere. Reopen the settings to see the latest.'));
    expect((await latest())).toMatchObject({ name: 'Renamed', notify: { url: 'https://hooks.example/wake' } });
    expect(element<HTMLInputElement>('remote-notify-url').value).toBe('https://hooks.example/other');
  } finally {
    await unmount(component);
    view.close();
    followDesktopOf(null);
  }
});

test('the switch keeps the conflict of a header saved elsewhere, and Cancel shows what was saved elsewhere', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  followDesktopOf(store);
  await client.call('settings.set', { remoteAccess: true });
  const view = new AgentsView(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const { access } = await client.call('agents.remote.save', { value: { agentId: nova.id, name: 'Juniper', enabled: true, notifyUrl: 'https://hooks.example/wake', onReply: true } });
  await view.refresh();
  const component = mount(AgentRemoteAccess, { target: document.body, props: { view, agentId: nova.id } });
  const latest = async () => (await client.call('agents.snapshot', {})).remoteAccesses!.find(row => row.id === access.id)!;
  try {
    await vi.waitFor(() => expect(element(`remote-${access.id}`)).not.toBeNull());
    type('remote-notify-url', 'https://hooks.example/other');
    // Only the write-only header changes elsewhere: every field the card shows stays the same.
    const now = await latest();
    await client.call('agents.remote.save', { id: access.id, expectedRevision: now.revision, value: { agentId: nova.id, name: 'Juniper', enabled: true, notifyUrl: now.notify.url, onReply: true, notifyHeader: 'X-Key: elsewhere' } });
    await view.refresh();
    click('remote-enabled');
    await vi.waitFor(async () => expect((await latest()).enabled).toBe(false));
    await view.refresh();
    click('remote-save');
    await vi.waitFor(() => expect(element('remote-error').textContent).toBe('This remote access changed elsewhere. Reopen the settings to see the latest.'));
    expect((await latest()).notify.url).toBe('https://hooks.example/wake');

    const renamed = await latest();
    await client.call('agents.remote.save', { id: access.id, expectedRevision: renamed.revision, value: { agentId: nova.id, name: 'Renamed', enabled: false, notifyUrl: renamed.notify.url, onReply: true } });
    await view.refresh();
    click('remote-cancel');
    expect(element<HTMLInputElement>('remote-name-edit').value).toBe('Renamed');
    expect(element<HTMLInputElement>('remote-notify-url').value).toBe('https://hooks.example/wake');
  } finally {
    await unmount(component);
    view.close();
    followDesktopOf(null);
  }
});

test('over a link others can read, a new remote access rests: its token would cross it', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true, link: 'plain' });
  followDesktopOf(store);
  await client.call('settings.set', { remoteAccess: true });
  const view = new AgentsView(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const component = mount(AgentRemoteAccess, { target: document.body, props: { view, agentId: nova.id } });
  try {
    await vi.waitFor(() => expect(element('agent-remote')).not.toBeNull());
    click('remote-add');
    type('remote-name', 'Juniper');
    expect(element<HTMLButtonElement>('remote-create').disabled).toBe(true);
    expect(element('link-note').textContent).toContain(strings.mcp.plainLinkSecrets);
  } finally {
    await unmount(component);
    view.close();
    followDesktopOf(null);
  }
});
