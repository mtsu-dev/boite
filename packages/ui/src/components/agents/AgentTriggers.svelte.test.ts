import { groupRelayUrl, type Group } from '@boite/contracts';
import { flushSync, mount, unmount } from 'svelte';
import { expect, vi } from 'vitest';
import { triggerWebhookUrl } from '../../lib/agent-trigger';
import { AgentsView } from '../../lib/agents.svelte';
import { strings } from '../../lib/strings';
import { test } from '../../test/fake-client';
import AgentSheet from './AgentSheet.svelte';
import AgentTriggers from './AgentTriggers.svelte';
import TriggerForm from './TriggerForm.svelte';

const element = <T extends HTMLElement = HTMLElement>(id: string) => document.querySelector<T>(`[data-testid="${id}"]`)!;

test('a file trigger edit keeps brace globs, survives a trigger run, and refuses to overwrite a concurrent edit', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = new AgentsView(store);
  await view.refresh();
  const agent = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const source = { kind: 'file' as const, projectId: store.projects.find(project => project.kind !== 'drafts' && !project.archived)!.id, patterns: ['src'], debounceMs: 100 };
  const { trigger } = await client.call('agents.trigger.save', { value: {
    agentId: agent.id, source, name: 'Code changes', prompt: 'Review changes.', enabled: true, cooldownSeconds: 60,
  } });
  await view.refresh();
  const component = mount(AgentTriggers, { target: document.body, props: { view, agentId: agent.id } });
  const click = (id: string) => flushSync(() => element(id).click());
  const patterns = (value: string) => {
    const input = element<HTMLInputElement>('trigger-patterns');
    input.value = value;
    input.dispatchEvent(new Event('input', { bubbles: true }));
  };
  const snapshotTrigger = async () => (await client.call('agents.snapshot', {})).triggers!.find(row => row.id === trigger.id)!;
  try {
    expect(element('trigger-edit').getAttribute('aria-label')).toBe('Edit Code changes');
    click('trigger-edit');
    patterns('src/**/*.{ts,tsx}, package.json, src/items[,].txt');
    await client.call('agents.trigger.test', { triggerId: trigger.id, requestId: 'test-while-editing' });
    const afterTest = await snapshotTrigger();
    expect(afterTest.lastOutcome).toBe('queued');
    expect(afterTest.lastOutcomeAt).not.toBeNull();
    expect(afterTest.lastFiredAt).toBeNull();
    await view.refresh();
    click('trigger-save');
    await vi.waitFor(async () => expect((await snapshotTrigger()).source).toMatchObject({
      patterns: ['src/**/*.{ts,tsx}', 'package.json', 'src/items[,].txt'],
    }));
    expect((await snapshotTrigger())).toMatchObject({ lastOutcome: 'skipped', lastFiredAt: null });
    await vi.waitFor(() => expect(element('trigger-form')).toBeNull());

    click('trigger-edit');
    patterns('local.ts');
    const stored = await snapshotTrigger();
    await client.call('agents.trigger.save', { id: stored.id, expectedRevision: stored.revision, value: { ...stored, name: 'Edited elsewhere' } });
    await view.refresh();
    click('trigger-save');
    await vi.waitFor(() => expect(view.error).toBe('This trigger changed elsewhere. Reopen it to see the latest settings.'));
    expect((await snapshotTrigger()).name).toBe('Edited elsewhere');
    expect(element<HTMLInputElement>('trigger-patterns').value).toBe('local.ts');

    const latest = await snapshotTrigger();
    await client.call('agents.trigger.save', { id: latest.id, expectedRevision: latest.revision, value: { ...latest, enabled: false } });
    await client.call('projects.archive', { projectId: source.projectId });
    await expect(client.call('agents.trigger.save', { value: { ...latest, source } })).rejects.toThrow('source.projectId');
    await view.refresh();
    flushSync(() => document.querySelector<HTMLButtonElement>('[data-testid="trigger-form"] button[type="button"].ghost')?.click());
    click('trigger-edit');
    expect(element<HTMLButtonElement>('trigger-save').disabled).toBe(false);
    patterns('kept.ts');
    click('trigger-save');
    await vi.waitFor(async () => expect((await snapshotTrigger()).source).toMatchObject({ patterns: ['kept.ts'] }));
  } finally { await unmount(component); view.close(); }
});

test('a relayed mochi copies its own webhook address or shows only the path when its address is unavailable', () => {
  const member = 'a'.repeat(64);
  const endpoint = groupRelayUrl('https://relay.example', member);
  const path = '/hooks/mochi/trigger';
  const group: Group = {
    id: 'group', name: 'Machines', self: member, devices: [],
    cores: [{ coreId: member, name: 'Worker', epoch: 1, addresses: ['https://worker.example', 'http://10.0.0.2:8777'] }],
  };
  expect(triggerWebhookUrl(path, endpoint, null, group, 'https://page.example')).toBe('https://worker.example' + path);
  expect(triggerWebhookUrl(path, endpoint, 'https://hooks.example', group, 'https://page.example')).toBe('https://hooks.example' + path);
  expect(triggerWebhookUrl(path, endpoint, null, null, 'https://page.example')).toBeNull();
  expect(triggerWebhookUrl(path, 'ws://127.0.0.1:8777', null, null, 'https://page.example')).toBe('http://127.0.0.1:8777' + path);
});

test('a file trigger over the watch limit shows the actionable folder-cap warning', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = new AgentsView(store);
  await view.refresh();
  const agent = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const source = { kind: 'file' as const, projectId: store.projects.find(project => project.kind !== 'drafts' && !project.archived)!.id, patterns: [], debounceMs: 100 };
  const { trigger } = await client.call('agents.trigger.save', { value: {
    agentId: agent.id, source, name: 'Huge tree', prompt: 'Watch files.', enabled: true, cooldownSeconds: 60,
  } });
  await view.refresh();
  const row = view.snapshot!.triggers!.find(item => item.id === trigger.id)!;
  row.watchUnavailable = true;
  row.watchUnavailableReason = 'limit';
  const component = mount(AgentTriggers, { target: document.body, props: { view, agentId: agent.id } });
  try {
    expect(document.body.textContent).toContain('Too many folders to watch (over 512)');
  } finally { await unmount(component); view.close(); }
});

test('a compact webhook card shows the local-only warning, renders non-firing outcomes via lastOutcomeAt, and refuses padded names over 80 characters', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = new AgentsView(store);
  await view.refresh();
  const agent = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  await expect(client.call('agents.trigger.save', { value: {
    agentId: agent.id, source: { kind: 'webhook' }, name: ` ${'a'.repeat(80)} `, prompt: 'Check hook.', enabled: true, cooldownSeconds: 60,
  } })).rejects.toThrow('trigger:');
  const { trigger } = await client.call('agents.trigger.save', { value: {
    agentId: agent.id, source: { kind: 'webhook' }, name: 'Local hook', prompt: 'Check hook.', enabled: true, cooldownSeconds: 60,
  } });
  await view.refresh();
  const row = view.snapshot!.triggers!.find(item => item.id === trigger.id)!;
  row.lastFiredAt = null;
  row.lastOutcome = 'queued';
  row.lastOutcomeAt = Date.now();
  const component = mount(AgentTriggers, { target: document.body, props: { view, agentId: agent.id, compact: true } });
  try {
    expect(document.body.textContent).toContain('Queued · ');
    expect(document.body.textContent).not.toContain('Queued at');
    expect(document.body.textContent).toContain('Local address only');
    expect(element('trigger-test').classList.contains('ghost')).toBe(true);
  } finally { await unmount(component); view.close(); }
});

test('AgentSheet pins view.error, dismisses it, preserves errors across snapshots while closed, and clears on close or agent switch', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0, agentsDemo: true });
  const view = new AgentsView(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const mira = view.snapshot!.profiles.find(profile => profile.name === 'Mira')!;
  const props = $state<{ view: AgentsView; agent: typeof nova; pane: 'settings' | null; onclose: () => void }>({
    view, agent: nova, pane: null, onclose: () => {},
  });
  const component = mount(AgentSheet, { target: document.body, props });
  try {
    flushSync();
    view.error = 'Desk action failed.';
    // A fresh snapshot copy of the same agent while the sheet is closed must not wipe Desk/Page errors.
    props.agent = { ...nova };
    flushSync();
    expect(view.error).toBe('Desk action failed.');

    props.pane = 'settings';
    flushSync();
    view.error = 'This trigger changed elsewhere. Reopen it to see the latest settings.';
    flushSync();
    const sheet = element('agent-sheet');
    expect(sheet.textContent).toContain('This trigger changed elsewhere. Reopen it to see the latest settings.');
    expect(sheet.querySelector('.agent-sheet-error')).not.toBeNull();
    flushSync(() => sheet.querySelector<HTMLButtonElement>('.agent-sheet-error button')?.click());
    expect(view.error).toBe('');

    view.error = 'Stale error';
    flushSync();
    props.agent = mira;
    flushSync();
    expect(view.error).toBe('');

    view.error = 'Close clears me';
    flushSync();
    props.pane = null;
    flushSync();
    expect(view.error).toBe('');
  } finally { await unmount(component); view.close(); }
});

test('an enabled file trigger warns when its project is archived, and switching agent closes an open form', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = new AgentsView(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const mira = view.snapshot!.profiles.find(profile => profile.name === 'Mira')!;
  const projectId = store.projects.find(project => project.kind !== 'drafts' && !project.archived)!.id;
  const { trigger } = await client.call('agents.trigger.save', { value: {
    agentId: nova.id, source: { kind: 'file', projectId, patterns: [], debounceMs: 100 },
    name: 'Watch project', prompt: 'Inspect edits.', enabled: true, cooldownSeconds: 60,
  } });
  await client.call('projects.archive', { projectId });
  await view.refresh();
  const props = $state({ view, agentId: nova.id });
  const component = mount(AgentTriggers, { target: document.body, props });
  try {
    expect(element(`trigger-${trigger.id}`).textContent).toContain(strings.agents.triggers.projectUnavailable);
    flushSync(() => element('trigger-edit').click());
    expect(element('trigger-form')).not.toBeNull();
    props.agentId = mira.id;
    flushSync();
    expect(element('trigger-form')).toBeNull();
  } finally { await unmount(component); view.close(); }
});

test('converting an existing webhook trigger to file asks for confirmation before deleting its secret', async ({ ready }) => {
  const { confirm } = await import('../../lib/confirm.svelte');
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = new AgentsView(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const { trigger } = await client.call('agents.trigger.save', { value: {
    agentId: nova.id, source: { kind: 'webhook' }, name: 'Hook to file', prompt: 'Handle event.', enabled: true, cooldownSeconds: 60,
  } });
  await view.refresh();
  const component = mount(AgentTriggers, { target: document.body, props: { view, agentId: nova.id } });
  const latest = async () => (await client.call('agents.snapshot', {})).triggers!.find(row => row.id === trigger.id)!;
  try {
    flushSync(() => element('trigger-edit').click());
    flushSync(() => element('trigger-kind-file').click());
    flushSync(() => element('trigger-save').click());
    await vi.waitFor(() => expect(confirm.current?.title).toBe('Remove the webhook secret?'));
    confirm.answer(false);
    await vi.waitFor(() => expect(confirm.current).toBeNull());
    expect((await latest()).hasSecret).toBe(true);
    expect(element('trigger-form')).not.toBeNull();

    flushSync(() => element('trigger-save').click());
    await vi.waitFor(() => expect(confirm.current?.title).toBe('Remove the webhook secret?'));
    confirm.answer(true);
    await vi.waitFor(async () => expect((await latest()).source.kind).toBe('file'));
    expect((await latest()).hasSecret).toBe(false);
  } finally {
    if (confirm.current) confirm.answer(false);
    await unmount(component);
    view.close();
  }
});

test('the owner connects a mailbox from the Mail form, pasting a client when Boite holds none, and its card links it again at once once it is down', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0, agentsDemo: true });
  const opened = vi.spyOn(window, 'open').mockReturnValue(null);
  const view = new AgentsView(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const component = mount(AgentTriggers, { target: document.body, props: { view, agentId: nova.id } });
  const click = (id: string) => flushSync(() => element(id).click());
  const type = (id: string, value: string) => {
    const input = element<HTMLInputElement>(id);
    input.value = value;
    input.dispatchEvent(new Event('input', { bubbles: true }));
  };
  try {
    click('trigger-add');
    click('trigger-kind-mail');
    expect(element('trigger-project')).toBeNull();
    expect(element('trigger-mailbox').textContent).toBe('Not connected yet');
    expect(element('trigger-form').textContent).toContain('Read through the Gmail server in Settings > MCP Servers, read-only: no sending, deleting or labels.');
    expect(element('trigger-mail-filter').textContent).toContain('All but Gmail\'s Promotions');
    expect(element('trigger-form').textContent).toContain('Gmail files most newsletters under Promotions');
    expect(element<HTMLButtonElement>('trigger-save').disabled).toBe(true);
    expect(element('trigger-save-hint').textContent).toBe('Connect the mailbox first: Save waits for it.');
    expect(element<HTMLTextAreaElement>('trigger-prompt').placeholder).toBe('For example: tell me which mails need an answer today, one line each.');

    // No client yet: the owner pastes the one made in Google's console, then Google's page opens.
    click('trigger-mail-connect');
    await vi.waitFor(() => expect(element('trigger-mail-client-hint')).not.toBeNull());
    expect(element('trigger-mail-redirect').textContent).toBe('http://127.0.0.1:53682/callback');
    expect(element('trigger-mail-redirect-copy')).not.toBeNull();
    expect(opened).not.toHaveBeenCalled();
    expect(element<HTMLButtonElement>('trigger-mail-connect').disabled).toBe(true);
    // A wrong ID is said under the client fields, in the form's words, and goes once the ID changes.
    type('trigger-mail-client-id', 'not-a-google-id');
    type('trigger-mail-client-secret', 'GOCSPX-ui-test-only-0001');
    flushSync();
    click('trigger-mail-connect');
    await vi.waitFor(() => expect(element('trigger-mail-client-error')?.textContent).toBe('Enter the client ID Google shows: it ends in .apps.googleusercontent.com.'));
    expect(view.error).toBe('');
    type('trigger-mail-client-id', '123456789012-uitestclient0001.apps.googleusercontent.com');
    flushSync();
    expect(element('trigger-mail-client-error')).toBeNull();
    type('trigger-mail-client-secret', 'GOCSPX-ui-test-only-0001');
    expect(element<HTMLInputElement>('trigger-mail-client-secret').type).toBe('password');
    click('trigger-mail-connect');
    await vi.waitFor(() => expect(opened).toHaveBeenCalledTimes(1));
    expect(String(opened.mock.calls[0]![0])).toMatch(/^https:\/\/auth\.example\.test\/authorize\?.*scope=https%3A%2F%2Fwww\.googleapis\.com%2Fauth%2Fgmail\.readonly/);
    expect(element('trigger-mail-client-hint')).toBeNull();
    // The sign-in in progress is the Gmail server's, as Connectors shows it: its page and Cancel, no second Connect.
    await vi.waitFor(() => expect(element('trigger-mail-cancel')).not.toBeNull());
    expect(element('trigger-mail-open').getAttribute('href')).toMatch(/^https:\/\/auth\.example\.test\/authorize/);
    expect(element('trigger-mail-connect')).toBeNull();
    expect(element('trigger-mail-sign-in-hint').textContent).toBe('Finish on Google\'s page, in your browser.');
    // Until Google's page finishes, the mailbox is not read: it never says read-only.
    await view.refresh();
    flushSync();
    expect(element('trigger-mailbox').textContent).toBe('Gmail, not connected');
    await vi.waitFor(async () => { await view.refresh(); expect(element('trigger-mail-disconnect')).not.toBeNull(); }, { timeout: 4000 });
    expect(element('trigger-mailbox').textContent).toBe('Gmail, read-only');

    type('trigger-name', 'Mail that matters');
    const prompt = element<HTMLTextAreaElement>('trigger-prompt');
    prompt.value = 'Tell me when a mail matters.';
    prompt.dispatchEvent(new Event('input', { bubbles: true }));
    click('trigger-save');
    await vi.waitFor(() => expect(element('trigger-form')).toBeNull());
    const saved = view.snapshot!.triggers!.find(row => row.name === 'Mail that matters')!;
    const mailboxId = view.snapshot!.mailboxes!.find(box => box.agentId === nova.id)!.id;
    expect(saved.source).toEqual({ kind: 'mail', mailboxId, filter: 'no-bulk' });
    const card = element(`trigger-${saved.id}`);
    expect(card.textContent).toContain('Mail · Gmail, read-only');
    expect(card.querySelector('[data-testid="trigger-mail-connect"]')).toBeNull();

    // Disconnected, the card says no mail wakes the mochi; the connector is still signed in, so Connect links it again without a page.
    await view.call('agents.mail.disconnect', { mailboxId });
    flushSync();
    expect(element('trigger-mailbox-state').textContent).toBe('Mailbox not connected: no mail wakes the mochi.');
    expect(card.textContent).not.toContain('read-only');
    click('trigger-mail-connect');
    await vi.waitFor(async () => { await view.refresh(); expect(element('trigger-mailbox-state')).toBeNull(); }, { timeout: 4000 });
    expect(opened).toHaveBeenCalledTimes(1);
  } finally {
    opened.mockRestore();
    await unmount(component);
    view.close();
  }
});

test('a Mail trigger whose mailbox lost its connection says so and offers Reconnect', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = new AgentsView(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const { mailbox } = await client.call('agents.mail.connect', { agentId: nova.id, client: { clientId: '123456789012-uitestclient0002.apps.googleusercontent.com', clientSecret: 'GOCSPX-ui-test-only-0002' } });
  await client.call('agents.mail.disconnect', { mailboxId: mailbox.id });
  await view.refresh();
  // The fake connects no mailbox here: a lost one is what the core reports once the connector lost its access.
  view.snapshot!.mailboxes!.find(box => box.id === mailbox.id)!.status = 'lost';
  view.snapshot!.triggers = [{
    id: 'mail-trigger', revision: 1, createdAt: 1, updatedAt: 1, agentId: nova.id, name: 'Inbox', prompt: 'Read it.', enabled: true, cooldownSeconds: 60,
    source: { kind: 'mail', mailboxId: mailbox.id, filter: 'all' }, webhookPath: null, hasSecret: false, lastFiredAt: null, lastOutcome: null,
  }];
  const component = mount(AgentTriggers, { target: document.body, props: { view, agentId: nova.id } });
  try {
    expect(element('trigger-mailbox-state').textContent).toBe('The Gmail connector lost its access: reconnect it, here or in MCP Servers.');
    expect(element('trigger-mail-connect').textContent).toContain('Reconnect');
    expect(element('trigger-mail-connect').getAttribute('aria-label')).toBe('Connect the mailbox for Inbox');
  } finally { await unmount(component); view.close(); }
});
test('a Mail trigger may sort first with a model of the mochi, small ones listed first, and its card lists the mails the sort set aside', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = new AgentsView(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const { mailbox } = await client.call('agents.mail.connect', { agentId: nova.id, client: { clientId: '123456789012-uitestclient0003.apps.googleusercontent.com', clientSecret: 'GOCSPX-ui-test-only-0003' } });
  await vi.waitFor(async () => { await view.refresh(); expect(view.snapshot!.mailboxes!.find(box => box.id === mailbox.id)!.status).toBe('connected'); }, { timeout: 4000 });
  const { models } = await client.call('agents.mail.models', { agentId: nova.id });
  expect(models.length).toBeGreaterThan(1);
  const component = mount(AgentTriggers, { target: document.body, props: { view, agentId: nova.id } });
  const click = (id: string) => flushSync(() => element(id).click());
  const rows = (menu: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid="${menu}-menu"] [role=menuitemradio]`)];
  try {
    click('trigger-add');
    click('trigger-kind-mail');
    expect(element('trigger-mail-sort').textContent).toContain('Each mail wakes the mochi');
    expect(element('trigger-mail-sort-model')).toBeNull();
    click('trigger-mail-sort');
    flushSync(() => rows('trigger-mail-sort').find(row => row.textContent?.includes('A small model sorts first'))!.click());
    // The mochi's models, small families first, the first one picked.
    await vi.waitFor(() => expect(element('trigger-mail-sort-model').textContent).toContain(models[0]!.name));
    expect(element('trigger-form').textContent).toContain('In doubt or on failure, the mail wakes it.');
    click('trigger-mail-sort-model');
    expect(rows('trigger-mail-sort-model').map(row => row.textContent?.trim())).toEqual(models.map(entry => expect.stringContaining(entry.name)));
    const small = models.map(entry => entry.small);
    expect(small).toEqual([...small].sort((a, b) => Number(b) - Number(a)));
    flushSync(() => rows('trigger-mail-sort-model')[1]!.click());
    const name = element<HTMLInputElement>('trigger-name');
    name.value = 'Sorted mail';
    name.dispatchEvent(new Event('input', { bubbles: true }));
    const prompt = element<HTMLTextAreaElement>('trigger-prompt');
    prompt.value = 'Tell me when a mail matters.';
    prompt.dispatchEvent(new Event('input', { bubbles: true }));
    click('trigger-save');
    await vi.waitFor(() => expect(element('trigger-form')).toBeNull());
    const saved = view.snapshot!.triggers!.find(row => row.name === 'Sorted mail')!;
    const { providerId, accountId, model } = models[1]!;
    expect(saved.source).toEqual({ kind: 'mail', mailboxId: mailbox.id, filter: 'no-bulk', triage: { providerId, accountId, model } });
    expect(element(`trigger-${saved.id}`).textContent).toContain(`sorted by ${model}`);
    // The demo sort sets a promotion aside: the card lists it with its reason.
    await vi.waitFor(async () => { await view.refresh(); expect(element('trigger-set-aside')).not.toBeNull(); }, { timeout: 4000 });
    const list = element('trigger-set-aside');
    expect(list.querySelector('summary')!.textContent).toBe('Set aside by the sort (1)');
    expect(list.textContent).toContain('Spring sale: 30% off everything');
    expect(list.textContent).toContain('An advertisement: nothing the prompt asks about.');
  } finally {
    await unmount(component);
    view.close();
  }
});
test('the sorting models are asked for once: no "no model" before the answer, and a failure waits for Try again', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = new AgentsView(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const original = client.call.bind(client);
  const asked: { resolve: (value: { models: [] }) => void; reject: (error: Error) => void }[] = [];
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method !== 'agents.mail.models') return original(method as never, params as never);
    return new Promise<{ models: [] }>((resolve, reject) => { asked.push({ resolve, reject }); });
  }) as typeof client.call);
  const component = mount(AgentTriggers, { target: document.body, props: { view, agentId: nova.id } });
  const click = (id: string) => flushSync(() => element(id).click());
  const rows = (menu: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid="${menu}-menu"] [role=menuitemradio]`)];
  try {
    click('trigger-add');
    click('trigger-kind-mail');
    click('trigger-mail-sort');
    // An error the list has nothing to do with stays while the list is asked for.
    view.error = 'Desk action failed.';
    flushSync(() => rows('trigger-mail-sort').find(row => row.textContent?.includes('A small model sorts first'))!.click());
    expect(asked).toHaveLength(1);
    expect(view.error).toBe('Desk action failed.');
    // Still waiting: the field says so, and claims no empty list.
    expect(element('trigger-mail-no-models')).toBeNull();
    expect(element('trigger-mail-models-loading').textContent).toBe('Listing the models');
    asked[0]!.reject(new Error('the core is busy'));
    await vi.waitFor(() => expect(element('trigger-mail-models-retry')).not.toBeNull());
    expect(view.error).toContain('the core is busy');
    expect(element('trigger-mail-no-models')).toBeNull();
    // No new call until the user asks for one.
    await new Promise(resolve => setTimeout(resolve, 50));
    flushSync();
    expect(asked).toHaveLength(1);
    click('trigger-mail-models-retry');
    expect(asked).toHaveLength(2);
    asked[1]!.resolve({ models: [] });
    await vi.waitFor(() => expect(element('trigger-mail-no-models').textContent).toBe('This mochi may run no model for a sort.'));
    expect(element('trigger-mail-models-retry')).toBeNull();
    expect(asked).toHaveLength(2);
    // Listed at last: the failure it reported is gone from the banner too.
    expect(view.error).toBe('');
  } finally {
    await unmount(component);
    view.close();
  }
});
test('Save waits until the trigger form holds what the core accepts, instead of a browser bubble', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = new AgentsView(store);
  await view.refresh();
  const agent = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  await client.call('agents.trigger.save', { value: { agentId: agent.id, source: { kind: 'webhook' }, name: 'Deploys', prompt: 'Check the deploy.', enabled: true, cooldownSeconds: 60 } });
  await view.refresh();
  const component = mount(AgentTriggers, { target: document.body, props: { view, agentId: agent.id } });
  const set = (id: string, value: string) => {
    const field = element<HTMLInputElement>(id);
    field.value = value;
    flushSync(() => field.dispatchEvent(new Event('input', { bubbles: true })));
  };
  try {
    flushSync(() => element('trigger-edit').click());
    const save = element<HTMLButtonElement>('trigger-save');
    expect(save.disabled).toBe(false);
    // Each source says in one plain line what wakes the mochi.
    expect(element('trigger-kind-hint').textContent).toBe(strings.agents.triggers.kindHints.webhook);
    flushSync(() => element('trigger-kind-pr').click());
    expect(element('trigger-kind-hint').textContent).toBe(strings.agents.triggers.kindHints.pr);
    flushSync(() => element('trigger-kind-webhook').click());
    // "60e" reaches the page as an empty number field.
    set('trigger-cooldown', '');
    expect(save.disabled).toBe(true);
    set('trigger-cooldown', '1.5');
    expect(save.disabled).toBe(true);
    set('trigger-cooldown', '90');
    expect(save.disabled).toBe(false);
    set('trigger-name', '  ');
    expect(save.disabled).toBe(true);
  } finally { await unmount(component); view.close(); }
});

test('over a link others can read, Save rests when a secret would cross it: a new webhook\'s, or a mail client not sent yet', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0, agentsDemo: true, link: 'plain' });
  const view = new AgentsView(store);
  await view.refresh();
  const agent = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const component = mount(TriggerForm, { target: document.body, props: { view, agentId: agent.id, ondone() {}, oncancel() {} } });
  const set = (id: string, value: string) => {
    const field = element<HTMLInputElement>(id);
    field.value = value;
    flushSync(() => field.dispatchEvent(new Event('input', { bubbles: true })));
  };
  try {
    flushSync(() => element('trigger-kind-webhook').click());
    set('trigger-name', 'Deploys');
    set('trigger-prompt', 'Check the deploy.');
    const save = element<HTMLButtonElement>('trigger-save');
    expect(save.disabled).toBe(true);
    expect(element('link-note').textContent).toContain(strings.mcp.plainLinkSecrets);
    flushSync(() => element('trigger-kind-file').click());
    expect(element('link-note')).toBeNull();
    expect(save.disabled).toBe(false);
    flushSync(() => element('trigger-kind-mail').click());
    flushSync(() => element('trigger-mail-connect').click());
    await vi.waitFor(() => expect(element('trigger-mail-client-hint')).not.toBeNull());
    // The mailbox is there from this first try on: Save alone would send its client.
    await view.refresh();
    flushSync();
    expect(save.disabled).toBe(false);
    set('trigger-mail-client-id', '123456789012-uitestclient0001.apps.googleusercontent.com');
    set('trigger-mail-client-secret', 'GOCSPX-ui-test-only-0001');
    expect(save.disabled).toBe(true);
    expect(element('link-note').textContent).toContain(strings.mcp.plainLinkSecrets);
    set('trigger-mail-client-secret', '');
    expect(save.disabled).toBe(false);
  } finally { await unmount(component); view.close(); }
});

test('Escape cancels the trigger form, asking first once something was typed, and leaves the sheet around it open', async ({ ready }) => {
  const { confirm } = await import('../../lib/confirm.svelte');
  const { store } = await ready({ delayMs: 0, agentsDemo: true });
  const view = new AgentsView(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const outer = vi.fn();
  document.body.addEventListener('keydown', outer);
  // The sheet around the form, as AgentSheet listens for Escape.
  const host = document.body.appendChild(document.createElement('div'));
  const component = mount(AgentTriggers, { target: host, props: { view, agentId: nova.id } });
  const escape = () => element('trigger-name').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
  try {
    flushSync(() => element('trigger-add').click());
    escape();
    flushSync();
    expect(element('trigger-form')).toBeNull();
    expect(outer).not.toHaveBeenCalled();

    flushSync(() => element('trigger-add').click());
    const name = element<HTMLInputElement>('trigger-name');
    name.value = 'Important mails';
    flushSync(() => name.dispatchEvent(new Event('input', { bubbles: true })));
    escape();
    await vi.waitFor(() => expect(confirm.current?.title).toBe('Discard this trigger?'));
    confirm.answer(false);
    await vi.waitFor(() => expect(confirm.current).toBeNull());
    expect(element<HTMLInputElement>('trigger-name').value).toBe('Important mails');
    escape();
    await vi.waitFor(() => expect(confirm.current?.title).toBe('Discard this trigger?'));
    confirm.answer(true);
    await vi.waitFor(() => expect(element('trigger-form')).toBeNull());
  } finally {
    if (confirm.current) confirm.answer(false);
    document.body.removeEventListener('keydown', outer);
    await unmount(component);
    host.remove();
    view.close();
  }
});

test('a saved trigger stays in view where its form was, and the cooldown says what it does', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0, agentsDemo: true });
  const view = new AgentsView(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const scrolled: string[] = [];
  Object.defineProperty(HTMLElement.prototype, 'scrollIntoView', { configurable: true, value: function(this: HTMLElement) { scrolled.push(this.dataset.testid ?? ''); } });
  const component = mount(AgentTriggers, { target: document.body, props: { view, agentId: nova.id } });
  const set = (id: string, value: string) => {
    const field = element<HTMLInputElement>(id);
    field.value = value;
    flushSync(() => field.dispatchEvent(new Event('input', { bubbles: true })));
  };
  try {
    flushSync(() => element('trigger-add').click());
    expect(element('trigger-form').textContent).toContain(strings.agents.triggers.cooldownHint);
    set('trigger-name', 'Deploys');
    set('trigger-prompt', 'Check the deploy.');
    flushSync(() => element('trigger-save').click());
    await vi.waitFor(() => expect(element('trigger-form')).toBeNull());
    const saved = view.snapshot!.triggers!.find(row => row.name === 'Deploys')!;
    await vi.waitFor(() => expect(scrolled).toContain(`trigger-${saved.id}`));
  } finally {
    delete (HTMLElement.prototype as { scrollIntoView?: unknown }).scrollIntoView;
    await unmount(component);
    view.close();
  }
});

test('a personal mochi watches any active project of its machine, drafts and archived aside; a builtin mochi none', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0, agentsDemo: true });
  const view = new AgentsView(store);
  await view.refresh();
  const nova = view.snapshot!.profiles.find(profile => profile.name === 'Nova')!;
  const active = store.projects.filter(project => project.kind !== 'drafts' && !project.archived);
  const archived = active.at(-1)!;
  await client.call('projects.archive', { projectId: archived.id });
  await vi.waitFor(() => expect(store.projects.find(project => project.id === archived.id)?.archived).toBe(true));
  const shown = active.filter(project => project.id !== archived.id).map(project => project.name);
  const drafts = store.projects.filter(project => project.kind === 'drafts').map(project => project.name);
  const open = async (agentId: string, from: AgentsView) => {
    const component = mount(TriggerForm, { target: document.body, props: { view: from, agentId, ondone() {}, oncancel() {} } });
    flushSync(() => element('trigger-kind-file').click());
    return component;
  };
  let component = await open(nova.id, view);
  try {
    expect(nova.projectIds ?? []).toEqual([]);
    expect(shown.length).toBeGreaterThan(0);
    flushSync(() => element('trigger-project').click());
    const items = Array.from(document.querySelectorAll('[data-testid="trigger-project-menu"] [role^="menuitem"]')).map(item => item.textContent?.trim());
    expect(items).toEqual(shown);
    for (const name of [archived.name, ...drafts]) expect(items).not.toContain(name);
    await unmount(component);
    const contacts = await client.call('agents.builtin.ensure', { kind: 'contacts', name: 'Desk' });
    await view.refresh();
    expect(view.snapshot!.profiles.find(profile => profile.id === contacts.id)?.builtin).toBe('contacts');
    component = await open(contacts.id, view);
    expect(document.querySelector('[data-testid="trigger-project"]')).toBeNull();
    expect(element('trigger-form').textContent).toContain(strings.agents.triggers.noProjects);
  } finally { await unmount(component); view.close(); }
});
