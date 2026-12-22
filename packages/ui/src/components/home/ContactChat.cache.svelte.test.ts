import { afterEach, beforeEach, expect, vi, type Mock } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import type { AgentLetter, Contact, ContactMessage } from '@boite/contracts';
import { test } from '../../test/fake-client';
import { ContactDraft, contactsOf } from '../../lib/contacts.svelte';
import { keptChat } from '../../lib/contact-chat-cache';
import type { FakeClient, FakeClientOptions } from '../../lib/fake-client';
import type { Store } from '../../lib/store.svelte';
import { strings } from '../../lib/strings';
import { workspace } from '../../lib/workspace.svelte';
import ContactChat from './ContactChat.svelte';

type HistoryParams = { coreId: string; before?: number; after?: number; pending?: number[] };
let component: Record<string, unknown> | undefined;
const scrolled = new WeakMap<Element, number>();
const descriptors = ['scrollTop', 'scrollHeight', 'clientHeight'].map(name => [name, Object.getOwnPropertyDescriptor(Element.prototype, name)] as const);
beforeEach(() => {
  // jsdom lays nothing out: the history is 1000px tall in a 200px window.
  Object.defineProperties(Element.prototype, {
    scrollHeight: { configurable: true, get: () => 1000 },
    clientHeight: { configurable: true, get: () => 200 },
    scrollTop: { configurable: true, get(this: Element) { return scrolled.get(this) ?? 0; }, set(this: Element, value: number) { scrolled.set(this, Math.max(0, Math.min(800, value))); } },
  });
});
afterEach(async () => {
  if (component) await unmount(component, { outro: false });
  component = undefined;
  workspace.machines = [];
  document.body.innerHTML = '';
  for (const [name, descriptor] of descriptors) {
    if (descriptor) Object.defineProperty(Element.prototype, name, descriptor);
    else delete (Element.prototype as unknown as Record<string, unknown>)[name];
  }
  vi.restoreAllMocks();
});
async function settle() {
  for (let index = 0; index < 6; index++) { await tick(); await Promise.resolve(); }
  flushSync();
}
const chat = () => document.querySelector<HTMLElement>('[data-testid="contact-chat"]')!;
const history = () => chat().querySelector<HTMLElement>('[role="log"]')!;
const texts = () => [...chat().querySelectorAll('.bubble')].map(bubble => bubble.textContent);
const stamps = () => [...chat().querySelectorAll('.letter')].map(letter => letter.querySelector('.stamp')!.textContent!.trim());
const earlier = () => [...chat().querySelectorAll<HTMLButtonElement>('button')].find(button => button.textContent === strings.contacts.chat.earlier);
const note = (seq: number, status: ContactMessage['status'] = 'delivered', direction: ContactMessage['direction'] = 'out'): ContactMessage =>
  ({ seq, id: `m-${seq}`, direction, text: `Note ${seq}`, at: Date.now(), status });

/**
 * A core's private inbox: the 40 latest before `before`; with `after`, up to
 * 40 newer ones oldest first and the status of each `pending` row. `legacy`
 * is an older core, which ignores both and answers its latest page.
 */
function inboxOf(client: FakeClient, all: ContactMessage[], options: { legacy?: boolean; hold?: Promise<void> } = {}) {
  // A later inbox replaces the earlier one rather than calling through it.
  if (vi.isMockFunction(client.call)) (client.call as Mock).mockRestore();
  const reads: Omit<HistoryParams, 'coreId'>[] = [];
  const call = client.call.bind(client);
  const calls = vi.spyOn(client, 'call').mockImplementation((async (method: string, params: HistoryParams) => {
    if (method === 'contacts.read') return { ok: true };
    if (method !== 'contacts.history') return call(method as never, params as never);
    const { coreId: _coreId, ...cursor } = params;
    reads.push(cursor);
    await options.hold;
    if (options.legacy || cursor.after === undefined) {
      const older = all.filter(row => cursor.before === undefined || row.seq < cursor.before);
      return { messages: structuredClone(older.slice(-40)), more: older.length > 40 };
    }
    const newer = all.filter(row => row.seq > cursor.after!);
    const updates = (cursor.pending ?? []).flatMap(seq => all.filter(row => row.seq === seq).map(row => ({ seq, status: row.status, ...(row.inboxFull ? { inboxFull: true as const } : {}) })));
    return { messages: structuredClone(newer.slice(0, 40)), more: newer.length > 40, updates };
  }) as typeof client.call);
  return { reads, calls };
}

/** What the core's `contacts.updated` does to the chat mounted after this call. */
function updates(client: FakeClient) {
  const on = vi.spyOn(client, 'on');
  return () => { for (const [name, handler] of on.mock.calls) if (name === 'contacts.updated') (handler as (payload: unknown) => void)({}); };
}

async function opened(ready: (options?: FakeClientOptions) => Promise<{ store: Store; client: FakeClient }>) {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact: Contact = { ...view.state!.contacts[0]!, link: 'connected' };
  const open = () => { component = mount(ContactChat, { target: document.body, props: { view, contact, now: Date.now(), draft: new ContactDraft() } }); };
  const close = async () => { await unmount(component!, { outro: false }); component = undefined; };
  return { store, client, view, contact, open, close };
}

test('reopening the direct chat shows the kept rows at once, where the reader left them, then reads only what changed', async ({ ready }) => {
  const { client, open, close } = await opened(ready);
  const all = Array.from({ length: 60 }, (_, index) => note(index + 1));
  all[49]!.status = 'pending';
  const { reads } = inboxOf(client, all);
  open();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(40); });
  expect(history().scrollTop, 'a first opening follows the newest message').toBe(800);
  history().scrollTop = 120;
  history().dispatchEvent(new Event('scroll'));
  await close();

  // Away, the waiting one went out and two arrived; the answer is held to show the kept rows come first.
  all[49]!.status = 'delivered';
  all.push(note(61, 'delivered', 'in'), note(62));
  let release!: () => void;
  const held = inboxOf(client, all, { hold: new Promise(resolve => { release = resolve; }) });
  open();
  flushSync();
  expect(chat().querySelectorAll('.letter')).toHaveLength(40);
  expect(stamps()[29]).toContain(strings.contacts.chat.status.pending);
  expect(history().scrollTop).toBe(120);
  release();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(42); });
  expect(held.reads).toEqual([{ after: 60, pending: [50] }]);
  expect(stamps()[29]).toContain(strings.contacts.chat.status.delivered);
  expect(texts().slice(-2)).toEqual(['Note 61', 'Note 62']);
  expect(history().scrollTop, 'a reader scrolled up stays put').toBe(120);
  expect(held.calls).toHaveBeenCalledWith('contacts.read', expect.objectContaining({ through: 61 }));
  // Earlier pages still page from the oldest kept row.
  earlier()!.click();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(62); });
  expect(held.reads.at(-1)).toEqual({ before: 21 });
  expect(reads.every(read => read.after === undefined)).toBe(true);
});

test('a reconnect reads after the newest row; an empty history asks after 0', async ({ ready }) => {
  const { client, open } = await opened(ready);
  const all: ContactMessage[] = [];
  const { reads } = inboxOf(client, all);
  open();
  await settle();
  expect(chat().querySelector('.empty')).not.toBeNull();
  client.drop();
  all.push(note(1, 'delivered', 'in'));
  await client.restore();
  await vi.waitFor(() => { flushSync(); expect(texts()).toEqual(['Note 1']); });
  client.drop();
  all.push(note(2, 'pending'));
  await client.restore();
  await vi.waitFor(() => { flushSync(); expect(texts()).toEqual(['Note 1', 'Note 2']); });
  client.drop();
  all[1]!.status = 'pending';
  all[1]!.inboxFull = true;
  await client.restore();
  await vi.waitFor(() => { flushSync(); expect(stamps()[1]).toContain(strings.contacts.chat.status.inboxFull); });
  expect(reads).toEqual([{}, { after: 0, pending: [] }, { after: 1, pending: [] }, { after: 2, pending: [2] }]);
});

test('a reconnect spanning pages fills the gap without dropping the cached prefix or fetching it again', async ({ ready }) => {
  const { client, open } = await opened(ready);
  const all = [note(1), note(2)];
  const { reads } = inboxOf(client, all);
  open();
  await vi.waitFor(() => { flushSync(); expect(texts()).toEqual(['Note 1', 'Note 2']); });
  client.drop();
  all.push(...Array.from({ length: 50 }, (_, index) => note(index + 3)));
  await client.restore();
  await vi.waitFor(() => { flushSync(); expect(texts()).toEqual(all.map(row => row.text)); });
  expect(earlier()).toBeUndefined();
  expect(reads).toEqual([{}, { after: 2, pending: [] }, { after: 42, pending: [] }]);
});

test('an older core that ignores the cursor keeps its latest-page reload', async ({ ready }) => {
  const { client, open, close } = await opened(ready);
  const all = Array.from({ length: 45 }, (_, index) => note(index + 1));
  all[2]!.status = 'pending';
  const { reads } = inboxOf(client, all, { legacy: true });
  open();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(40); });
  earlier()!.click();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(45); });
  await close();
  all[2]!.status = 'delivered';
  all.push(note(46));
  reads.length = 0;
  open();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(46); });
  await settle();
  expect(stamps()[2]).toContain(strings.contacts.chat.status.delivered);
  // The ignored cursor's answer is the latest page, then one page ending at the waiting row.
  expect(reads).toEqual([{ after: 45, pending: [3] }, { before: 4 }]);
});

test('removing a contact clears its cached messages even with the chat closed', async ({ ready }) => {
  const { client, store, view, contact, open, close } = await opened(ready);
  inboxOf(client, [note(1)]);
  open();
  await vi.waitFor(() => { flushSync(); expect(texts()).toEqual(['Note 1']); });
  await close();
  expect(keptChat(store, contact)?.rows).toHaveLength(1);
  await view.remove(contact.coreId);
  expect(view.state!.contacts.some(c => c.coreId === contact.coreId)).toBe(false);
  expect(keptChat(store, contact)).toBeUndefined();
});

test('a kept chat stays with its machine and its contact; removing the contact forgets it', async ({ ready }) => {
  const first = await opened(ready);
  inboxOf(first.client, [note(1, 'delivered', 'in')]);
  first.open();
  await vi.waitFor(() => { flushSync(); expect(texts()).toEqual(['Note 1']); });
  await first.close();

  // Another machine knows the same contact.
  const second = await opened(ready);
  let release!: () => void;
  inboxOf(second.client, [], { hold: new Promise(resolve => { release = resolve; }) });
  second.open();
  flushSync();
  expect(texts()).toEqual([]);
  release();
  await second.close();

  // The same contact removed then added again starts empty.
  const again = { ...first.contact, addedAt: first.contact.addedAt + 1 };
  const held = inboxOf(first.client, [], { hold: new Promise(() => {}) });
  component = mount(ContactChat, { target: document.body, props: { view: first.view, contact: again, now: Date.now(), draft: new ContactDraft() } });
  flushSync();
  expect(texts()).toEqual([]);
  await settle();
  expect(held.reads, 'a fresh opening, no cursor').toEqual([{}]);
  await first.close();

  // Removed while open: the chat is forgotten, even by the read still running.
  let late!: () => void;
  const removal = inboxOf(first.client, [note(1, 'delivered', 'in')], { hold: new Promise(resolve => { late = resolve; }) });
  first.open();
  first.view.state!.contacts = first.view.state!.contacts.filter(entry => entry.coreId !== first.contact.coreId);
  flushSync();
  late();
  await settle();
  await first.close();
  first.view.state!.contacts = [...first.view.state!.contacts, first.contact];
  inboxOf(first.client, [], { hold: new Promise(() => {}) });
  first.open();
  flushSync();
  expect(texts()).toEqual([]);
  expect(removal.reads).toEqual([{}]);
});

test('a read answered after the chat closed changes nothing kept, and a hidden window marks nothing read', async ({ ready }) => {
  const { client, open, close } = await opened(ready);
  const all = [note(1, 'delivered', 'in')];
  inboxOf(client, all);
  open();
  await vi.waitFor(() => { flushSync(); expect(texts()).toEqual(['Note 1']); });
  await close();

  all.push(note(2, 'delivered', 'in'));
  let release!: () => void;
  inboxOf(client, all, { hold: new Promise(resolve => { release = resolve; }) });
  open();
  await close();
  release();
  await settle();

  vi.spyOn(document, 'hidden', 'get').mockReturnValue(true);
  let reopen!: () => void;
  const { calls } = inboxOf(client, all, { hold: new Promise(resolve => { reopen = resolve; }) });
  open();
  flushSync();
  expect(texts(), 'the late answer was dropped').toEqual(['Note 1']);
  reopen();
  await vi.waitFor(() => { flushSync(); expect(texts()).toEqual(['Note 1', 'Note 2']); });
  expect(calls.mock.calls.some(([method]) => method === 'contacts.read')).toBe(false);
});

test('scrolling to the top loads earlier messages, and a message arriving meanwhile loses neither read', async ({ ready }) => {
  const { client, open } = await opened(ready);
  const all = Array.from({ length: 60 }, (_, index) => note(index + 1));
  const first = inboxOf(client, all);
  const notify = updates(client);
  open();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(40); });
  await settle();
  expect(first.reads, 'the newest page alone, until the reader goes up').toEqual([{}]);

  let release!: () => void;
  const held = inboxOf(client, all, { hold: new Promise(resolve => { release = resolve; }) });
  history().scrollTop = 20;
  history().dispatchEvent(new Event('scroll'));
  history().dispatchEvent(new Event('scroll'));
  await settle();
  all.push(note(61, 'delivered', 'in'));
  notify();
  await settle();
  release();
  await vi.waitFor(() => { flushSync(); expect(texts()).toEqual(all.map(row => row.text)); });
  expect(held.reads).toEqual([{ before: 21 }, { after: 60, pending: [] }]);
  expect(earlier()).toBeUndefined();
});

test('a failed read clears its error once the next one answers', async ({ ready }) => {
  const { client, open } = await opened(ready);
  const all = [note(1)];
  inboxOf(client, all);
  const notify = updates(client);
  open();
  await vi.waitFor(() => { flushSync(); expect(texts()).toEqual(['Note 1']); });
  (client.call as Mock).mockImplementationOnce(async () => { throw new Error('gone for a moment'); });
  notify();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelector('[role="alert"]')).not.toBeNull(); });
  notify();
  await settle();
  expect(chat().querySelector('[role="alert"]')).toBeNull();
});

test('an agent topic keeps both reads when its relation is refreshed meanwhile', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const relation = view.state!.relations![0]!;
  const contact: Contact = { ...view.state!.contacts[0]!, link: 'connected' };
  const letter = (seq: number): { seq: number; letter: AgentLetter } => ({ seq, letter: {
    id: `l-${seq}`, origin: 'agent', from: { coreId: 'core-self', threadId: relation.local.threadId }, to: { coreId: contact.coreId, threadId: relation.remote.threadId },
    toTitle: relation.remote.title, text: `Letter ${seq}`, replyTo: null, createdAt: Date.now(), expiresAt: Date.now() + 60_000, status: 'delivered', error: null
  } as unknown as AgentLetter });
  const all = Array.from({ length: 60 }, (_, index) => letter(index + 1));
  let hold: Promise<void> | undefined;
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: HistoryParams) => {
    if (method !== 'contacts.topicHistory') return call(method as never, params as never);
    const older = all.filter(row => params.before === undefined || row.seq < params.before);
    const page = { messages: structuredClone(older.slice(-40)), more: older.length > 40 };
    await hold;
    return page;
  }) as typeof client.call);
  const notify = updates(client);
  const props = $state({ view, contact, relation, now: Date.now(), draft: new ContactDraft() });
  component = mount(ContactChat, { target: document.body, props });
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(40); });
  await settle();
  let release!: () => void;
  hold = new Promise(resolve => { release = resolve; });
  history().scrollTop = 20;
  history().dispatchEvent(new Event('scroll'));
  all.push(letter(61));
  notify();
  // The refreshed contacts hand the chat an equal relation, not the same object.
  props.relation = structuredClone($state.snapshot(relation));
  await settle();
  release();
  await vi.waitFor(() => { flushSync(); expect(texts()).toEqual(all.map(row => row.letter.text)); });
});

test('a read queued before the chat was covered does not cancel the one that reopens it', async ({ ready }) => {
  const { client, view, contact } = await opened(ready);
  const all = Array.from({ length: 60 }, (_, index) => note(index + 1));
  inboxOf(client, all);
  const notify = updates(client);
  const props = $state({ view, contact, now: Date.now(), draft: new ContactDraft(), covered: false });
  component = mount(ContactChat, { target: document.body, props });
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(40); });
  await settle();
  let release!: () => void;
  const held = inboxOf(client, all, { hold: new Promise(resolve => { release = resolve; }) });
  notify();
  await settle();
  history().scrollTop = 20;
  history().dispatchEvent(new Event('scroll'));
  props.covered = true;
  flushSync();
  all.push(note(61, 'delivered', 'in'));
  props.covered = false;
  flushSync();
  await settle();
  release();
  await vi.waitFor(() => { flushSync(); expect(texts().at(-1)).toBe('Note 61'); });
  expect(held.reads.some(read => read.before !== undefined), 'the queued read is void').toBe(false);
});

test('a failed read leaves the reason a send was refused', async ({ ready }) => {
  const { client, open } = await opened(ready);
  inboxOf(client, [note(1)]);
  const notify = updates(client);
  open();
  await vi.waitFor(() => { flushSync(); expect(texts()).toEqual(['Note 1']); });
  const field = chat().querySelector('textarea')!;
  field.value = 'Hello';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  (client.call as Mock).mockImplementationOnce(async () => { throw new Error('refused'); });
  chat().querySelector<HTMLButtonElement>('button[type="submit"]')!.click();
  await settle();
  const alert = () => chat().querySelector('[role="alert"]')?.textContent;
  const refused = alert();
  expect(refused).toBeTruthy();
  (client.call as Mock).mockImplementationOnce(async () => { throw new Error('gone for a moment'); });
  notify();
  await settle();
  notify();
  await settle();
  expect(alert()).toBe(refused);
});

test('the composer is free once the core took the message, even behind an earlier page still loading', async ({ ready }) => {
  const { client, open } = await opened(ready);
  const all = Array.from({ length: 60 }, (_, index) => note(index + 1));
  inboxOf(client, all);
  open();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(40); });
  await settle();
  const held = inboxOf(client, all, { hold: new Promise(() => {}) });
  history().scrollTop = 20;
  history().dispatchEvent(new Event('scroll'));
  await settle();
  expect(held.reads).toEqual([{ before: 21 }]);
  const field = chat().querySelector('textarea')!;
  field.value = 'Hello';
  field.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
  chat().querySelector<HTMLButtonElement>('button[type="submit"]')!.click();
  await vi.waitFor(() => { flushSync(); expect(field.value).toBe(''); });
  await settle();
  expect(field.readOnly).toBe(false);
});
