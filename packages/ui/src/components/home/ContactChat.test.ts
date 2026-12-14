import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { afterEach, expect, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import { RpcErrorCode, type AgentLetter, type Contact, type ContactMessage, type RpcEventName } from '@boite/contracts';
import { test } from '../../test/fake-client';
import { RpcFailure } from '../../lib/client';
import { ContactDraft, contactsOf } from '../../lib/contacts.svelte';
import type { FakeClient } from '../../lib/fake-client';
import { strings } from '../../lib/strings';
import { workspace } from '../../lib/workspace.svelte';
import ContactChat from './ContactChat.svelte';

let component: Record<string, unknown> | undefined;
afterEach(async () => {
  if (component) await unmount(component, { outro: false });
  component = undefined;
  workspace.machines = [];
  document.body.innerHTML = '';
  vi.restoreAllMocks();
});
async function settle() {
  for (let index = 0; index < 6; index++) { await tick(); await Promise.resolve(); }
  flushSync();
}
const chat = () => document.querySelector<HTMLElement>('[data-testid="contact-chat"]')!;

/** The private inbox answers `history`; every other call goes to the fake core. */
function inboxOf(client: FakeClient, messages: ContactMessage[]) {
  const call = client.call.bind(client);
  return vi.spyOn(client, 'call').mockImplementation((async (method: string, params: unknown) => {
    if (method === 'contacts.history') return pageOf(messages, (params as { before?: number }).before);
    if (method === 'contacts.read') return { ok: true };
    if (method === 'contacts.cancelMessage') return { cancelled: true };
    return call(method as never, params as never);
  }) as typeof client.call);
}

/** A core's paging: the 40 latest before `before`, oldest first. */
function pageOf<T extends { seq: number }>(all: readonly T[], before?: number) {
  const older = all.filter(row => before === undefined || row.seq < before);
  return { messages: structuredClone(older.slice(-40)), more: older.length > 40 };
}
const stamps = () => [...chat().querySelectorAll('.letter')].map(letter => letter.querySelector('.stamp')!.textContent!.trim());
const earlier = () => [...chat().querySelectorAll<HTMLButtonElement>('button')].find(button => button.textContent === strings.contacts.chat.earlier);

const at = Date.now();
const incoming: ContactMessage = { seq: 1, id: 'in-1', direction: 'in', text: 'Hello from Chris', at, status: 'delivered' };
const waiting: ContactMessage = { seq: 2, id: 'out-1', direction: 'out', text: 'Still there?', at, status: 'pending' };

test('a contact that stopped offering private messages keeps its history to read, mark read and cancel; only the composer is off', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const seeded = view.state!.contacts[0]!;
  const contact: Contact = { ...seeded, capabilities: { sharedProjects: 1, humanLetters: 1, contactsBot: 1 }, latest: { text: 'Still there?', at, unread: 1 } };
  const calls = inboxOf(client, [incoming, waiting]);
  component = mount(ContactChat, { target: document.body, props: { view, contact, now: at, draft: new ContactDraft() } });
  await vi.waitFor(() => { flushSync(); expect(chat().querySelector('[role="log"]')?.textContent).toContain('Still there?'); });
  expect(chat().textContent).toContain('Hello from Chris');
  expect(calls).toHaveBeenCalledWith('contacts.read', { coreId: contact.coreId, through: 1 });
  expect(chat().textContent).toContain(strings.contacts.chat.unavailable);
  expect(chat().querySelector<HTMLTextAreaElement>('textarea')!.disabled).toBe(true);
  expect(chat().querySelector<HTMLButtonElement>('button[type="submit"]')!.disabled).toBe(true);
  const stop = [...chat().querySelectorAll<HTMLButtonElement>('.stamp button')].find(button => button.textContent === strings.contacts.chat.stop)!;
  stop.click();
  await settle();
  expect(calls).toHaveBeenCalledWith('contacts.cancelMessage', { coreId: contact.coreId, requestId: 'out-1' });
});

test('opening earlier messages clears an unread reply behind a whole page of outgoing messages', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact: Contact = { ...view.state!.contacts[0]!, latest: { text: 'Sent', at, unread: 1 } };
  const sent = Array.from({ length: 40 }, (_, i): ContactMessage => ({
    ...waiting, id: `sent-${i}`, seq: i + 2, status: 'delivered', text: 'Sent',
  }));
  const calls = inboxOf(client, [incoming, ...sent]);
  component = mount(ContactChat, { target: document.body, props: { view, contact, now: at, draft: new ContactDraft() } });
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(40); });
  expect(calls.mock.calls.some(([method]) => method === 'contacts.read')).toBe(false);
  earlier()!.click();
  await vi.waitFor(() => { flushSync(); expect(chat().textContent).toContain(incoming.text); });
  expect(calls).toHaveBeenCalledWith('contacts.read', { coreId: contact.coreId, through: incoming.seq });
});

test('a newer peer cannot enable the composer on an older local core', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact = view.state!.contacts[0]!;
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: unknown) => {
    if (method === 'contacts.history') throw new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'contacts.history' });
    return call(method as never, params as never);
  }) as typeof client.call);
  component = mount(ContactChat, { target: document.body, props: { view, contact, now: at, draft: new ContactDraft() } });
  await settle();
  expect(chat().textContent).toContain(strings.contacts.chat.unavailable);
  expect(chat().querySelector('textarea')).toBeNull();
});

test('an older core with no private inbox is never asked for one', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const { latest: _latest, ...seeded } = view.state!.contacts[0]!;
  const contact: Contact = { ...seeded, capabilities: { sharedProjects: 1, humanLetters: 1 } };
  const calls = inboxOf(client, [incoming]);
  component = mount(ContactChat, { target: document.body, props: { view, contact, now: at, draft: new ContactDraft() } });
  await settle();
  expect(chat().textContent).toContain(strings.contacts.chat.unavailable);
  expect(chat().querySelector('textarea')).toBeNull();
  expect(calls.mock.calls.filter(([method]) => method === 'contacts.history' || method === 'contacts.read')).toEqual([]);
});

test.for(['pending', 'sending'] as const)('a full inbox explains the wait for a %s message', async (status, { ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact = view.state!.contacts[0]!;
  inboxOf(client, [{ ...waiting, status, inboxFull: true }]);
  component = mount(ContactChat, { target: document.body, props: { view, contact, now: at, draft: new ContactDraft() } });
  await vi.waitFor(() => { flushSync(); expect(chat().querySelector('.stamp')?.textContent).toContain('Their inbox is full'); });
  expect(chat().querySelector('.stamp button')?.textContent).toBe(status === 'pending' ? strings.contacts.chat.stop : undefined);
});

test('a message handed over before the link dropped reads Delivery unconfirmed, and Sending while the contact is connected', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const seeded = view.state!.contacts[0]!;
  inboxOf(client, [{ ...waiting, status: 'sending' }]);
  const offline: Contact = { ...seeded, link: 'offline', latest: { text: 'Still there?', at, unread: 0 } };
  component = mount(ContactChat, { target: document.body, props: { view, contact: offline, now: at, draft: new ContactDraft() } });
  await vi.waitFor(() => { flushSync(); expect(chat().querySelector('.stamp')?.textContent).toContain(strings.contacts.chat.status.uncertain); });
  expect(chat().querySelector('.stamp')!.textContent).not.toContain(strings.contacts.chat.status.sending);
  await unmount(component, { outro: false });
  component = mount(ContactChat, { target: document.body, props: { view, contact: { ...offline, link: 'connected' }, now: at, draft: new ContactDraft() } });
  await vi.waitFor(() => { flushSync(); expect(chat().querySelector('.stamp')?.textContent).toContain(strings.contacts.chat.status.sending); });
});

test('a group topic reloads once per burst of contacts.updated and collaboration.changed on the thread owner', async ({ ready }) => {
  const host = await ready({ delayMs: 0, coreId: '0123456789abcdef' });
  const { store, client } = await ready({ delayMs: 0, coreId: 'fedcba9876543210' });
  await host.client.call('group.create', { name: 'Home' });
  await client.call('group.join', { invite: (await host.client.call('group.invite', {})).invite });
  await Promise.all([host.store.loadGroup(), store.loadGroup()]);
  workspace.machines = [{ id: 'a', label: 'Desktop', store: host.store }, { id: 'b', label: 'Builder', store }];
  workspace.active = host.store;
  const view = contactsOf(host.store);
  await view.refresh();
  const contact = view.state!.contacts[0]!;
  const seeded = view.state!.relations![0]!;
  // Both machines have this thread id. Only the member named by the alias owns the topic.
  const threadId = seeded.local.threadId;
  const relation = { ...seeded, local: { ...seeded.local, threadId: threadId + '~fedcba9876543210' } };
  const hostCalls = vi.spyOn(host.client, 'call');
  const handlers = new Map<string, ((payload: unknown) => void)[]>();
  const on = client.on.bind(client);
  vi.spyOn(client, 'on').mockImplementation(((event: RpcEventName, handler: (payload: unknown) => void) => {
    handlers.set(event, [...handlers.get(event) ?? [], handler]);
    const off = on(event, handler as never);
    return () => { handlers.set(event, (handlers.get(event) ?? []).filter(entry => entry !== handler)); off(); };
  }) as typeof client.on);
  const calls = vi.spyOn(client, 'call');
  component = mount(ContactChat, { target: document.body, props: { view, contact, relation, now: at, draft: new ContactDraft() } });
  await settle();
  const reads = () => calls.mock.calls.filter(([method]) => method === 'contacts.topicHistory').length;
  expect(reads()).toBe(1);
  expect(calls).toHaveBeenCalledWith('contacts.topicHistory', { threadId, coreId: contact.coreId, remoteThreadId: relation.remote.threadId });
  expect(hostCalls.mock.calls.some(([method]) => method === 'contacts.topicHistory')).toBe(false);
  expect(handlers.get('contacts.updated')?.length, 'a reply the core files on the contact side refreshes the topic').toBe(1);
  expect(handlers.get('collaboration.changed')?.length).toBe(1);
  for (const handler of handlers.get('contacts.updated')!) handler({});
  await settle();
  expect(reads()).toBe(2);
  for (const handler of handlers.get('contacts.updated')!) handler({});
  for (const handler of handlers.get('collaboration.changed')!) handler({ threadId });
  await settle();
  expect(reads()).toBe(3);
  // Another thread's change is not this topic's.
  for (const handler of handlers.get('collaboration.changed')!) handler({ threadId: 'elsewhere' });
  await settle();
  expect(reads()).toBe(3);
  for (const handler of handlers.get('collaboration.changed')!) handler({ threadId });
  await settle();
  expect(reads()).toBe(4);
});

test('a phone gives the chat\'s and the request\'s small buttons a full touch target', () => {
  const phone = (path: string) => {
    const css = readFileSync(resolve('src/components/home', path), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
    const style = /<style[^>]*>([\s\S]*?)<\/style>/.exec(css)![1]!;
    return style.slice(style.indexOf('@media (max-width: 720px)'));
  };
  const chat = phone('ContactChat.svelte');
  for (const selector of ['.stamp button', '.earlier', '.topic button']) expect(chat, selector).toMatch(new RegExp(`${selector.replace('.', '\\.')}[^{]*\\{[^}]*min-height: var\\(--touch-target\\)`));
  expect(phone('RequestCard.svelte')).toMatch(/\.withdraw[^{]*\{[^}]*min-height: var\(--touch-target\)/);
  const add = phone('AddContact.svelte');
  expect(add).toMatch(/\.open button[^{]*\{[^}]*min-height: var\(--touch-target\)/);
  expect(add).toMatch(/\.done[^{]*\{[^}]*min-height: var\(--touch-target\)/);
});

test('after a reconnect, a waiting message on an older page loaded before reads its new status, with the scrollback kept', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact: Contact = { ...view.state!.contacts[0]!, link: 'connected' };
  const all: ContactMessage[] = Array.from({ length: 90 }, (_, index) => ({ seq: index + 1, id: `m-${index + 1}`, direction: 'out', text: `Note ${index + 1}`, at, status: 'delivered' }));
  all[2]!.status = 'pending';
  all[44]!.status = 'sending';
  const call = client.call.bind(client);
  const reads: (number | undefined)[] = [];
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: { before?: number }) => {
    if (method === 'contacts.history') { reads.push(params.before); return pageOf(all, params.before); }
    return call(method as never, params as never);
  }) as typeof client.call);
  component = mount(ContactChat, { target: document.body, props: { view, contact, now: at, draft: new ContactDraft() } });
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(40); });
  earlier()!.click();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(80); });
  earlier()!.click();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(90); });
  expect(stamps()[2]).toContain(strings.contacts.chat.status.pending);
  expect(stamps()[44]).toContain(strings.contacts.chat.status.sending);
  // While the link was down the two went out, and two more arrived.
  client.drop();
  all[2]!.status = 'delivered';
  all[44]!.status = 'delivered';
  all.push(...[91, 92].map((seq): ContactMessage => ({ seq, id: `m-${seq}`, direction: 'out', text: `Note ${seq}`, at, status: 'delivered' })));
  reads.length = 0;
  await client.restore();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(92); });
  await settle();
  expect(stamps()[2]).toContain(strings.contacts.chat.status.delivered);
  expect(stamps()[44]).toContain(strings.contacts.chat.status.delivered);
  expect(earlier(), 'the whole history is still loaded').toBeUndefined();
  // The latest page, then one page ending at each waiting row: never the whole history again.
  expect(reads).toEqual([undefined, 46, 4]);
});

test('an agent topic stays readable on this machine when the contact no longer offers human letters; only the composer is off', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact: Contact = { ...view.state!.contacts[0]!, link: 'connected', capabilities: { sharedProjects: 1, directMessages: 1 } };
  const relation = view.state!.relations![0]!;
  const letter = (seq: number, status: AgentLetter['status']) => ({ seq, letter: {
    id: `l-${seq}`, origin: 'agent', from: { coreId: 'core-self', threadId: relation.local.threadId }, to: { coreId: contact.coreId, threadId: relation.remote.threadId },
    toTitle: relation.remote.title, text: `Letter ${seq}`, replyTo: null, createdAt: at, expiresAt: at + 60_000, status, error: null
  } as unknown as AgentLetter });
  const all = Array.from({ length: 50 }, (_, index) => letter(index + 1, index === 4 ? 'queued' : 'delivered'));
  const call = client.call.bind(client);
  const reads: (number | undefined)[] = [];
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: { before?: number }) => {
    if (method === 'contacts.topicHistory') { reads.push(params.before); return pageOf(all, params.before); }
    return call(method as never, params as never);
  }) as typeof client.call);
  component = mount(ContactChat, { target: document.body, props: { view, contact, relation, now: at, draft: new ContactDraft() } });
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(40); });
  expect(chat().textContent).toContain(strings.contacts.chat.unavailable);
  expect(chat().querySelector<HTMLTextAreaElement>('textarea')!.disabled).toBe(true);
  earlier()!.click();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(50); });
  expect(stamps()[4]).toContain(strings.contacts.chat.status.queued);
  client.drop();
  all[4] = letter(5, 'delivered');
  reads.length = 0;
  await client.restore();
  await vi.waitFor(() => { flushSync(); expect(stamps()[4]).toContain(strings.contacts.chat.status.delivered); });
  expect(chat().querySelectorAll('.letter')).toHaveLength(50);
  expect(reads).toEqual([undefined, 6]);
});

test('an older local core without topic history shows the update note and no composer', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact: Contact = { ...view.state!.contacts[0]!, capabilities: { sharedProjects: 1 } };
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: unknown) => {
    if (method === 'contacts.topicHistory') throw new RpcFailure({ code: RpcErrorCode.MethodNotFound, message: 'contacts.topicHistory' });
    return call(method as never, params as never);
  }) as typeof client.call);
  component = mount(ContactChat, { target: document.body, props: { view, contact, relation: view.state!.relations![0]!, now: at, draft: new ContactDraft() } });
  await settle();
  expect(chat().textContent).toContain(strings.contacts.chat.unavailable);
  expect(chat().querySelector('textarea')).toBeNull();
});

test('Cancel sending too late says so and shows where the message went', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact: Contact = { ...view.state!.contacts[0]!, link: 'connected' };
  const row: ContactMessage = { ...waiting };
  const call = client.call.bind(client);
  const calls = vi.spyOn(client, 'call').mockImplementation((async (method: string, params: unknown) => {
    if (method === 'contacts.history') return { messages: [structuredClone(row)], more: false };
    // It left between the click and the core's answer.
    if (method === 'contacts.cancelMessage') { row.status = 'delivered'; return { cancelled: false }; }
    return call(method as never, params as never);
  }) as typeof client.call);
  component = mount(ContactChat, { target: document.body, props: { view, contact, now: at, draft: new ContactDraft() } });
  await vi.waitFor(() => { flushSync(); expect(stamps()[0]).toContain(strings.contacts.chat.status.pending); });
  [...chat().querySelectorAll<HTMLButtonElement>('.stamp button')].find(button => button.textContent === strings.contacts.chat.stop)!.click();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelector('[role="alert"]')?.textContent).toBe(strings.contacts.chat.tooLate); });
  expect(calls).toHaveBeenCalledWith('contacts.cancelMessage', { coreId: contact.coreId, requestId: 'out-1' });
  expect(stamps()[0]).toContain(strings.contacts.chat.status.delivered);
});
