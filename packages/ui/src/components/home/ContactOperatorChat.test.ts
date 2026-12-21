import { afterEach, expect, vi } from 'vitest';
import { flushSync, mount, tick, unmount } from 'svelte';
import type { Contact, ContactMessage } from '@boite/contracts';
import { test } from '../../test/fake-client';
import { ContactDraft, contactsOf } from '../../lib/contacts.svelte';
import type { FakeClient } from '../../lib/fake-client';
import { fill, strings } from '../../lib/strings';
import { workspace } from '../../lib/workspace.svelte';
import ContactChat, { mentions, withoutMentions } from './ContactChat.svelte';
import ContactPage from './ContactPage.svelte';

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
const labels = strings.contacts.chat;
const chat = () => document.querySelector<HTMLElement>('[data-testid="contact-chat"]')!;
const one = <T extends HTMLElement = HTMLElement>(id: string) => document.querySelector<T>(`[data-testid="${id}"]`);
const editor = () => chat().querySelector<HTMLTextAreaElement>('textarea')!;
const submit = () => chat().querySelector<HTMLButtonElement>('button[type="submit"]')!;
function type(text: string) {
  editor().value = text;
  editor().dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
}

const at = Date.now();
const SHARED = { sharedProjects: 1, humanLetters: 1, directMessages: 1, contactsBot: 1, operatorChat: 1 } as const;

/** A direct inbox the test owns: history pages from it, each sent message lands in it. */
function inboxOf(client: FakeClient, messages: ContactMessage[], fail = { next: false }) {
  const call = client.call.bind(client);
  return vi.spyOn(client, 'call').mockImplementation((async (method: string, params: unknown) => {
    if (method === 'contacts.history') return { messages: structuredClone(messages), more: false };
    if (method === 'contacts.read') return { ok: true };
    if (method === 'contacts.message') {
      if (fail.next) { fail.next = false; throw new Error('Link dropped'); }
      const { requestId, text, chat } = params as { requestId: string; text: string; chat?: ContactMessage['chat'] };
      const row: ContactMessage = { seq: messages.length + 1, id: requestId, direction: 'out', text, at, status: 'pending', ...(chat ? { chat } : {}) };
      messages.push(row);
      return row;
    }
    return call(method as never, params as never);
  }) as typeof client.call);
}
const sent = (calls: ReturnType<typeof inboxOf>) => calls.mock.calls.filter(([method]) => method === 'contacts.message').map(([, params]) => params as Record<string, unknown>);

test('@operator and @standardiste call the Operator in either language, as a word only', () => {
  expect(mentions('@Operator can you look?')).toBe(true);
  expect(mentions('Hey @standardiste, une question')).toBe(true);
  expect(mentions('(@OPERATOR)')).toBe(true);
  expect(mentions('mail me at a@operator.dev')).toBe(false);
  expect(mentions('@operators')).toBe(false);
  expect(mentions('@operator-support')).toBe(false);
  expect(mentions('bun add @operator/client')).toBe(false);
  expect(mentions('@standardiste.example')).toBe(false);
  expect(mentions('Ask @Operator.')).toBe(true);
  expect(mentions('@operator\u2026')).toBe(true);
  expect(mentions('@standardiste\u2014can you check?')).toBe(true);
  expect(mentions('the operator')).toBe(false);
  expect(withoutMentions('@Operator can you look?')).toBe('can you look?');
  expect(withoutMentions('Hey @standardiste, une question')).toBe('Hey , une question');
});

test('a shared chat says both Operators read it, writes to the person by default and calls their Operator by button, typing or reply', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact: Contact = { ...view.state!.contacts[0]!, link: 'connected', capabilities: SHARED };
  const legacy: ContactMessage = { seq: 1, id: 'old-1', direction: 'in', text: 'Before sharing', at, status: 'delivered' };
  const theirs: ContactMessage = { seq: 2, id: 'op-in', direction: 'in', text: 'I can book it for Thursday.', at, status: 'delivered', chat: 'operator' };
  const mine: ContactMessage = { seq: 3, id: 'op-out', direction: 'out', text: 'Noted on my side.', at, status: 'delivered', chat: 'operator' };
  const asked: ContactMessage = { seq: 4, id: 'ask-1', direction: 'out', text: '@Operator what is free?', at, status: 'delivered', chat: 'mention' };
  const calls = inboxOf(client, [legacy, theirs, mine, asked]);
  const draft = new ContactDraft();
  component = mount(ContactChat, { target: document.body, props: { view, contact, now: at, draft } });
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(4); });

  // The note stays above the history, and says what an older message is.
  const note = one('contact-chat-shared')!;
  expect(note.textContent).toContain(fill(labels.operator.shared, { name: contact.name }));
  expect(note.textContent).toContain(labels.operator.sharedLegacy);
  expect(chat().querySelector('[role="log"]')!.contains(note)).toBe(false);
  const [old, operatorIn, operatorOut, mention] = [...chat().querySelectorAll<HTMLElement>('.letter')];
  expect(old!.dataset['chat']).toBe('private');
  expect(old!.querySelector('.tag.private')?.textContent).toBe(labels.operator.private);
  // Each Operator is named by its side.
  expect(operatorIn!.querySelector('.author')!.textContent).toBe(fill(labels.operator.theirs, { name: contact.name }));
  expect(operatorOut!.querySelector('.author')!.textContent).toBe(labels.operator.mine);
  expect(operatorOut!.classList.contains('mine')).toBe(true);
  expect(mention!.querySelector('.tag.called')?.textContent).toBe(labels.operator.called);
  expect(chat().querySelector('[aria-pressed]')!.getAttribute('aria-pressed')).toBe('false');

  // Plain text goes to the person.
  type('Lunch on Thursday?');
  submit().click();
  await vi.waitFor(() => expect(sent(calls)).toHaveLength(1));
  expect(sent(calls)[0]).toMatchObject({ coreId: contact.coreId, text: 'Lunch on Thursday?', chat: 'human' });
  await vi.waitFor(() => expect(draft.busy).toBe(false));

  // The @ button calls their Operator for this message only.
  one<HTMLButtonElement>('contact-chat-mention')!.click();
  flushSync();
  expect(one('contact-chat-mention')!.getAttribute('aria-pressed')).toBe('true');
  expect(one('contact-chat-calling')!.textContent).toBe(fill(labels.operator.calling, { name: contact.name }));
  expect(editor().placeholder).toBe(fill(labels.operator.ask, { name: contact.name }));
  type('Which slots are free?');
  submit().click();
  await vi.waitFor(() => expect(sent(calls)).toHaveLength(2));
  expect(sent(calls)[1]).toMatchObject({ text: 'Which slots are free?', chat: 'mention' });
  await vi.waitFor(() => expect(draft.busy).toBe(false));
  expect(draft.mention).toBe(false);
  expect(one('contact-chat-calling')).toBeNull();

  // Typed in French, it calls too; the button takes the word back out.
  type('@standardiste tu peux regarder ?');
  expect(one('contact-chat-mention')!.getAttribute('aria-pressed')).toBe('true');
  one<HTMLButtonElement>('contact-chat-mention')!.click();
  flushSync();
  expect(editor().value).toBe('tu peux regarder ?');
  expect(one('contact-chat-mention')!.getAttribute('aria-pressed')).toBe('false');
  type('@standardiste tu peux regarder ?');
  submit().click();
  await vi.waitFor(() => expect(sent(calls)).toHaveLength(3));
  expect(sent(calls)[2]).toMatchObject({ text: '@standardiste tu peux regarder ?', chat: 'mention' });

  // Reply sits on their Operator's message only, and answers it.
  await vi.waitFor(() => expect(draft.busy).toBe(false));
  const replies = chat().querySelectorAll<HTMLButtonElement>('[data-testid="contact-operator-reply"]');
  expect(replies).toHaveLength(1);
  expect(operatorIn!.contains(replies[0]!)).toBe(true);
  replies[0]!.click();
  flushSync();
  expect(document.activeElement).toBe(editor());
  type('Thursday works');
  submit().click();
  await vi.waitFor(() => expect(sent(calls)).toHaveLength(4));
  expect(sent(calls)[3]).toMatchObject({ text: 'Thursday works', chat: 'mention' });
});

test('a retry keeps its request id while the text and the call stay the same, and takes a new one when the call changes', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact: Contact = { ...view.state!.contacts[0]!, link: 'connected', capabilities: SHARED };
  const fail = { next: true };
  const calls = inboxOf(client, [], fail);
  const draft = new ContactDraft();
  component = mount(ContactChat, { target: document.body, props: { view, contact, now: at, draft } });
  await settle();
  type('Are you there?');
  submit().click();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelector('[role="alert"]')?.textContent).toBe('Link dropped'); });
  expect(editor().value).toBe('Are you there?');
  fail.next = true;
  submit().click();
  await vi.waitFor(() => expect(sent(calls)).toHaveLength(2));
  expect(sent(calls)[1]!['requestId']).toBe(sent(calls)[0]!['requestId']);
  await settle();
  one<HTMLButtonElement>('contact-chat-mention')!.click();
  flushSync();
  submit().click();
  await vi.waitFor(() => expect(sent(calls)).toHaveLength(3));
  expect(sent(calls)[2]).toMatchObject({ text: 'Are you there?', chat: 'mention' });
  expect(sent(calls)[2]!['requestId']).not.toBe(sent(calls)[0]!['requestId']);
  await settle();
  expect(editor().value).toBe('');
});

test('a failed mention can still be cancelled on touch after losing shared chat', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact: Contact = { ...view.state!.contacts[0]!, link: 'connected', bot: undefined, capabilities: { ...SHARED, operatorChat: undefined } };
  const draft = new ContactDraft();
  draft.text = 'Available?';
  draft.mention = true;
  draft.attempt = { explicit: true, message: { text: draft.text, requestId: 'previous', chat: 'mention' } };
  inboxOf(client, []);
  component = mount(ContactChat, { target: document.body, props: { view, contact, now: at, draft } });
  await settle();
  expect(submit().disabled).toBe(true);
  one<HTMLButtonElement>('contact-chat-mention')!.click();
  flushSync();
  expect(one('contact-chat-calling')).toBeNull();
  expect(editor().value).toBe('Available?');
  expect(submit().disabled).toBe(false);
});

test('a lost private receipt stays private on retry after an upgrade', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact: Contact = { ...view.state!.contacts[0]!, link: 'connected', capabilities: { ...SHARED, operatorChat: undefined } };
  const draft = new ContactDraft();
  const calls = inboxOf(client, [], { next: true });
  component = mount(ContactChat, { target: document.body, props: { view, contact, now: at, draft } });
  await settle();
  type('@operator are you there?');
  submit().click();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelector('[role="alert"]')?.textContent).toBe('Link dropped'); });
  await unmount(component, { outro: false });
  component = mount(ContactChat, { target: document.body, props: { view, contact: { ...contact, capabilities: SHARED }, now: at, draft } });
  await settle();
  submit().click();
  await vi.waitFor(() => expect(sent(calls)).toHaveLength(2));
  expect(sent(calls)[1]).toEqual(sent(calls)[0]);
  expect(sent(calls)[1]).not.toHaveProperty('chat');
});

test('a contact whose core has no shared chat keeps private messages: no note, no @ button, nothing marked, no chat field sent', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact: Contact = { ...view.state!.contacts[0]!, link: 'connected', capabilities: { sharedProjects: 1, humanLetters: 1, directMessages: 1 } };
  const calls = inboxOf(client, [{ seq: 1, id: 'in-1', direction: 'in', text: 'Hello', at, status: 'delivered' }]);
  component = mount(ContactChat, { target: document.body, props: { view, contact, now: at, draft: new ContactDraft() } });
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(1); });
  expect(one('contact-chat-shared')).toBeNull();
  expect(one('contact-chat-mention')).toBeNull();
  expect(chat().querySelector('.tag')).toBeNull();
  type('@operator are you there?');
  expect(one('contact-chat-calling')).toBeNull();
  submit().click();
  await vi.waitFor(() => expect(sent(calls)).toHaveLength(1));
  expect(sent(calls)[0]).toEqual({ coreId: contact.coreId, requestId: expect.any(String), text: '@operator are you there?' });
});

test('an empty shared chat explains who reads it; an empty older one stays personal', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const seeded = view.state!.contacts[0]!;
  inboxOf(client, []);
  component = mount(ContactChat, { target: document.body, props: { view, contact: { ...seeded, capabilities: SHARED }, now: at, draft: new ContactDraft() } });
  await vi.waitFor(() => { flushSync(); expect(chat().querySelector('.empty')?.textContent).toContain(fill(labels.operator.emptyShared, { name: seeded.name })); });
  expect(one('contact-chat-shared')!.textContent).not.toContain(labels.operator.sharedLegacy);
  await unmount(component, { outro: false });
  component = mount(ContactChat, { target: document.body, props: { view, contact: { ...seeded, capabilities: { ...SHARED, operatorChat: undefined } }, now: at, draft: new ContactDraft() } });
  await vi.waitFor(() => { flushSync(); expect(chat().querySelector('.empty')?.textContent).toContain(labels.personal); });
});

test('the header opens the drawer at each section, Escape and Close give the focus back, and topics still switch', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  // Nothing waits: the page opens on the chat, the drawer closed.
  for (const request of view.state!.requests.filter(entry => entry.status === 'pending')) await client.call('contacts.decide', { id: request.id, accept: false, reason: 'Done already.' });
  await view.refresh();
  expect(view.state!.mail ?? []).toEqual([]);
  const contact: Contact = view.state!.contacts[0]!;
  component = mount(ContactPage, { target: document.body, props: { view, contact, now: at } });
  await settle();
  const drawer = one('contact-drawer')!;
  expect(drawer.inert).toBe(true);
  expect(one('contact-show-requests')).toBeNull();
  expect(drawer.contains(one('contact-shared'))).toBe(true);

  const projects = one<HTMLButtonElement>('contact-show-projects')!;
  projects.focus();
  projects.click();
  await settle();
  expect(drawer.inert).toBe(false);
  expect(drawer.querySelector('.drawer-head h2')?.textContent).toBe(labels.projects);
  expect(projects.getAttribute('aria-pressed')).toBe('true');
  expect(drawer.contains(document.activeElement)).toBe(true);
  drawer.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  await settle();
  expect(drawer.inert).toBe(true);
  expect(document.activeElement).toBe(projects);

  const details = one<HTMLButtonElement>('contact-show-details')!;
  details.click();
  await settle();
  expect(details.getAttribute('aria-pressed')).toBe('true');
  one<HTMLButtonElement>('contact-drawer-close')!.click();
  await settle();
  expect(drawer.inert).toBe(true);
  expect(document.activeElement).toBe(details);

  const topic = view.state!.relations![0]!;
  one<HTMLButtonElement>(`contact-topic-${topic.id}`)!.click();
  await settle();
  expect(one(`contact-topic-${topic.id}`)!.getAttribute('aria-pressed')).toBe('true');
  expect(chat().textContent).toContain(topic.remote.title);
  one<HTMLButtonElement>('contact-private')!.click();
  await settle();
  expect(one('contact-private')!.getAttribute('aria-pressed')).toBe('true');
});

test('a contact page opened with something waiting shows it first, and its count stays in the header once closed', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact = view.state!.contacts[0]!;
  expect(view.state!.requests.some(request => request.coreId === contact.coreId && request.status === 'pending')).toBe(true);
  component = mount(ContactPage, { target: document.body, props: { view, contact, now: at } });
  await settle();
  const drawer = one('contact-drawer')!;
  expect(drawer.inert).toBe(false);
  expect(one('contact-show-requests')!.getAttribute('aria-pressed')).toBe('true');
  expect(drawer.contains(one('contact-requests'))).toBe(true);
  // Opened by the page itself, the focus stays where the owner left it.
  expect(drawer.contains(document.activeElement)).toBe(false);
  expect(one('contact-waiting')).toBeNull();
  one<HTMLButtonElement>('contact-drawer-close')!.click();
  await settle();
  expect(drawer.inert).toBe(true);
  expect(one('contact-show-requests')!.textContent).toMatch(/\d/);
  const waiting = one('contact-waiting')!;
  waiting.querySelector('button')!.click();
  await settle();
  expect(drawer.inert).toBe(false);
});

test('a contact with no chat on this machine shows its cards in the page, with no drawer to close', async ({ ready }) => {
  const { store } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact: Contact = { ...view.state!.contacts[0]!, heldBy: 'Builder' } as Contact;
  component = mount(ContactPage, { target: document.body, props: { view, contact, now: at } });
  await settle();
  expect(one('contact-chat')).toBeNull();
  expect(one('contact-drawer')!.inert).toBe(false);
  expect(one('contact-drawer-close')).toBeNull();
  expect(one('contact-words')).not.toBeNull();
});

test('a delivered mention says it waits for their Operator until that Operator answers', async ({ ready }) => {
  const { store, client } = await ready({ delayMs: 0 });
  workspace.active = store;
  const view = contactsOf(store);
  await view.refresh();
  const contact: Contact = { ...view.state!.contacts[0]!, link: 'connected', bot: view.state!.contacts[0]!.bot ?? { threadId: 'thr-op', title: 'Operator' }, capabilities: SHARED };
  const asked: ContactMessage = { seq: 1, id: 'ask-1', direction: 'out', text: '@Operator run the tests', at, status: 'delivered', chat: 'mention' };
  const human: ContactMessage = { seq: 2, id: 'human-1', direction: 'in', text: 'Good idea', at, status: 'delivered', chat: 'human' };
  const messages = [asked, human];
  inboxOf(client, messages);
  const open = () => { component = mount(ContactChat, { target: document.body, props: { view, contact, now: at, draft: new ContactDraft() } }); };
  const stamp = () => chat().querySelector('.letter .stamp')!.textContent;
  open();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(2); });
  expect(stamp(), 'the person answering is not the Operator').toContain(labels.operator.waiting);

  await unmount(component!, { outro: false });
  messages.push({ ...asked, seq: 3, id: 'ask-2', status: 'cancelled' });
  open();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(3); });
  expect(stamp(), 'a later mention that never left changes nothing').toContain(labels.operator.waiting);

  await unmount(component!, { outro: false });
  messages.push({ ...asked, seq: 4, id: 'ask-3' });
  open();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(4); });
  expect(stamp(), 'a second mention leaves the first one waiting too').toContain(labels.operator.waiting);

  await unmount(component!, { outro: false });
  messages.push({ seq: 5, id: 'op-1', direction: 'in', text: 'Started.', at, status: 'delivered', chat: 'operator' });
  open();
  await vi.waitFor(() => { flushSync(); expect(chat().querySelectorAll('.letter')).toHaveLength(5); });
  expect(stamp()).toContain(labels.status.delivered);
  expect(stamp()).not.toContain(labels.operator.waiting);
});
