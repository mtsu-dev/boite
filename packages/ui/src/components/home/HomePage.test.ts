import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import { RpcErrorCode } from '@boite/contracts';
import { confirm } from '../../lib/confirm.svelte';
import { inviteShare, readInvite } from '../../lib/contact-link';
import { contactsOf } from '../../lib/contacts.svelte';
import { FakeClient } from '../../lib/fake-client';
import { RpcFailure } from '../../lib/rpc-error';
import { FAKE_CONTACT_INVITE } from '../../lib/fake-client/contacts';
import { Store, store as primary } from '../../lib/store.svelte';
import { fill, strings } from '../../lib/strings';
import { inbox } from '../../lib/inbox.svelte';
import { workspace } from '../../lib/workspace.svelte';
import RequestCard from './RequestCard.svelte';
import { setLocaleSetting } from '../../lib/i18n.svelte';
import HomePage from './HomePage.svelte';
import SidebarContacts from './SidebarContacts.svelte';
import SidebarFoot from '../SidebarFoot.svelte';
import ContactRequestNotice from './ContactRequestNotice.svelte';
import ContactInboxRows from './ContactInboxRows.svelte';

let components: ReturnType<typeof mount>[] = [];
let opened: Store | undefined;

afterEach(async () => {
  confirm.answer(false);
  for (const component of components) await unmount(component);
  components = [];
  opened?.client?.close();
  opened?.detach();
  opened = undefined;
  workspace.machines = [];
  workspace.active = primary;
  document.body.innerHTML = '';
  localStorage.clear();
});

async function connect(): Promise<Store> {
  const store = new Store();
  store.machineId = 'home';
  store.attach(new FakeClient({ delayMs: 0 }));
  await store.connect();
  opened = store;
  workspace.machines = [{ id: 'home', label: 'Home', store }];
  workspace.active = store;
  return store;
}

/** The Contacts page as App draws it; `contact` opens that contact's page first. */
async function draw(contact: string | null = null): Promise<Store> {
  const store = await connect();
  store.showHome(contact);
  components.push(mount(HomePage, { target: document.body, props: { store } }));
  await vi.waitFor(() => { flushSync(); expect(one(contact ? `contact-${contact}` : 'home-add')).not.toBeNull(); });
  return store;
}

const one = <T extends HTMLElement>(testid: string) => document.querySelector<T>(`[data-testid="${testid}"]`);

/** Opens Invite's guide once the core answered; `who` picks who has Tailscale for someone elsewhere, and `agree` gives the yes a share or Funnel waits for. */
async function guide(who?: 'both' | 'me' | 'them', agree = true) {
  await vi.waitFor(() => { flushSync(); expect(one<HTMLButtonElement>('contact-invite-start')?.disabled).toBe(false); });
  if (one('contact-invite-guide') === null) one<HTMLButtonElement>('contact-invite-start')!.click();
  flushSync();
  if (one('contact-invite-guide')!.dataset.step !== 'where') one<HTMLButtonElement>('contact-invite-back')!.click();
  // The core answered: this machine's tailnet name came with it.
  await vi.waitFor(() => { flushSync(); expect(one<HTMLButtonElement>('contact-invite-tailnet')?.disabled).toBe(false); });
  if (!who) return;
  one<HTMLButtonElement>('contact-invite-elsewhere')!.click();
  flushSync();
  one<HTMLButtonElement>(`contact-invite-who-${who}`)!.click();
  flushSync();
  const consent = one<HTMLInputElement>('contact-invite-consent');
  if (agree && consent) { consent.click(); flushSync(); }
}

test('only the asking machine offers to cancel a group request', async () => {
  const view = contactsOf(await connect());
  await view.refresh();
  const { self, requests } = view.state!;
  const seed = requests[0]!;
  for (const coreId of [self.coreId, 'other-member']) {
    const request = { ...seed, id: coreId, direction: 'out' as const, status: 'pending' as const, from: { ...seed.from, coreId } };
    components.push(mount(RequestCard, { target: document.body, props: { view, request, now: Date.now() } }));
  }
  flushSync();
  expect(one(`contact-withdraw-${self.coreId}`)).not.toBeNull();
  expect(one('contact-withdraw-other-member')).toBeNull();
});

const contacts = async (store: Store) => store.client!.call('contacts.get', {});

/** What a desktop draws around its list: the contact notice (App.svelte) and the list foot with Activity's count. */
function desktop(store: Store) {
  components.push(mount(ContactRequestNotice, { target: document.body, props: { store } }));
  components.push(mount(SidebarFoot, { target: document.body, props: { store } }));
}

test('a contact request stays visible in Settings and opens the machine that received it', async () => {
  const remote = await connect();
  const local = new Store();
  local.machineId = 'local';
  local.booted = true;
  local.page = 'settings';
  workspace.machines = [{ id: 'local', label: 'Local', store: local }, { id: 'home', label: 'Workstation', store: remote }];
  workspace.active = local;
  desktop(local);
  await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')).not.toBeNull(); });
  expect(one('contact-request-notice')!.textContent).toContain('Chris');
  expect(one('contact-request-notice')!.textContent).toContain('Workstation');
  one<HTMLButtonElement>('contact-request-review')!.click();
  await vi.waitFor(() => expect(workspace.active).toBe(remote));
  await vi.waitFor(() => expect([remote.page, remote.contact]).toEqual(['home', 'core-chris']));
  await remote.client!.call('contacts.decide', { id: 'creq-pending', accept: true, projectId: remote.projects[0]!.id });
  await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')).toBeNull(); });
});

test('two asks waiting read the machine, a spaced dot and their count on the toast', async () => {
  const store = await connect();
  store.page = 'settings';
  const client = store.client!;
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((async (method, params) => {
    const value = await call(method, params);
    if (method !== 'contacts.get') return value;
    const state = value as Awaited<ReturnType<typeof contacts>>;
    const pending = state.requests.find(request => request.status === 'pending' && request.direction === 'in')!;
    return { ...state, requests: [...state.requests, { ...pending, id: 'creq-second', createdAt: pending.createdAt + 1 }] };
  }) as typeof client.call);
  desktop(store);
  await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')?.querySelector('[data-testid=contact-request-meta]')?.textContent).toMatch(/ · 2$/); });
  expect(one('contact-request-notice')!.querySelector('[data-testid=contact-request-meta]')!.textContent).toMatch(/^\S.* · 2$/);
});

test('a dismissed request still counts on the list foot\'s Activity, which refreshes after a reconnect without an update', async () => {
  const store = await connect();
  store.page = 'settings';
  const client = store.client!;
  const call = client.call.bind(client);
  let decidedWhileOffline = false;
  vi.spyOn(client, 'call').mockImplementation((async (method, params) => {
    const value = await call(method, params);
    if (method !== 'contacts.get' || !decidedWhileOffline) return value;
    const state = value as Awaited<ReturnType<typeof contacts>>;
    return { ...state, requests: state.requests.filter(request => request.status !== 'pending') };
  }) as typeof client.call);
  desktop(store);
  const waiting = () => Number(one('rail-activity-waiting')?.textContent ?? 0);
  await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')).not.toBeNull(); });
  const before = waiting();
  one<HTMLButtonElement>('contact-request-dismiss')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')).toBeNull(); });
  expect(waiting()).toBe(before);
  store.connection = 'connecting';
  flushSync();
  decidedWhileOffline = true;
  store.connection = 'ready';
  flushSync();
  await vi.waitFor(() => { flushSync(); expect(waiting()).toBeLessThan(before); });
});

test('a message from a contact outside a shared project pops up to be read: Deliver hands it to its conversation, Refuse answers the sender, Details opens the contact', async () => {
  const store = await connect();
  store.page = 'settings';
  const sam = new FakeClient({ delayMs: 0, coreId: 'core-sam', coreName: 'Sam' });
  await sam.connect();
  try {
    const client = store.client!;
    await client.call('contacts.join', { link: (await sam.call('contacts.invite', { share: false })).link });
    for (const each of [client, sam]) await each.call('contacts.settings', { settings: { minTier: 2 } });
    // Echo in default mode reads contact mail without tools; this one may edit files, so its mail waits.
    await client.call('threads.update', { threadId: 't-trace', permissionMode: 'acceptEdits' });
    await client.call('contacts.decide', { id: 'creq-pending', accept: false, reason: 'Not now' });
    // The thread's request goes through the Operator, which forwards it; the answer comes back to the thread.
    const operator = (await client.call('agents.builtin.ensure', { kind: 'contacts' })).id;
    expect((await client.call('contacts.get', {})).bot!.agentId).toBe(operator);
    const answered = async (text: string) => {
      const asked = await client.call('collaboration.ask', { threadId: 't-trace', contact: 'core-sam', want: 'share', text });
      await sam.call('contacts.decide', { id: asked.id, accept: false, reason: `No: ${text}` });
      await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')?.dataset.kind).toBe('mail'); });
      expect(one('contact-mail-notice-text')!.textContent).toContain(`No: ${text}`);
      return (await client.call('contacts.get', {})).mail!.at(-1)!;
    };
    const status = async (id: string) => (await client.call('collaboration.get', { threadId: 't-trace' })).messages.find(letter => letter.id === id)?.status;
    desktop(store);

    const first = await answered('Which tool schedules your posts?');
    expect(one('contact-request-notice')!.textContent).toContain(fill(strings.contacts.mail.writes, { contact: 'Sam', thread: 'Finish the trace tab' }));
    expect(await status(first.id)).toBe('received');
    one<HTMLButtonElement>('contact-mail-notice-deliver')!.click();
    await vi.waitFor(async () => expect(await status(first.id)).toBe('delivered'));
    await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')).toBeNull(); });
    expect((await client.call('threads.get', { threadId: 't-trace' })).contactHold ?? null).toBeNull();

    const second = await answered('Another note');
    one<HTMLButtonElement>('contact-mail-notice-refuse')!.click();
    await vi.waitFor(async () => expect(await status(second.id)).toBe('rejected'));
    await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')).toBeNull(); });

    // Details opens the contact's page, where the whole message waits with the same two answers.
    const third = await answered('Third note');
    one<HTMLButtonElement>('contact-mail-notice-details')!.click();
    await vi.waitFor(() => expect([store.page, store.contact]).toEqual(['home', 'core-sam']));
    components.push(mount(HomePage, { target: document.body, props: { store } }));
    await vi.waitFor(() => { flushSync(); expect(one('contact-mail')?.querySelector(`[data-testid="contact-mail-${third.id}"]`)).not.toBeNull(); });
    one<HTMLButtonElement>(`contact-mail-deliver-${third.id}`)!.click();
    await vi.waitFor(async () => expect(await status(third.id)).toBe('delivered'));
    await vi.waitFor(() => { flushSync(); expect(one('contact-mail')).toBeNull(); });
    expect((await client.call('contacts.get', {})).mail).toEqual([]);
  } finally {
    sam.close();
  }
});

test('the invitation guide clears the floating notice without discarding the pending decision', async () => {
  const store = await draw();
  desktop(store);
  await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')).not.toBeNull(); });
  await guide();
  await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')).toBeNull(); });
  expect(inbox.contacts).toBe(1);
  one<HTMLButtonElement>('contact-invite-start')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')).not.toBeNull(); });
});

test('a thread request the Operator settles waits on it, not on the owner: no notice, and Accept lets the Operator connect it instead of opening a project', async () => {
  const store = await draw();
  const sam = new FakeClient({ delayMs: 0, coreId: 'core-sam', coreName: 'Sam' });
  await sam.connect();
  try {
    const client = store.client!;
    await client.call('contacts.join', { link: (await sam.call('contacts.invite', { share: false })).link });
    for (const each of [client, sam]) await each.call('contacts.settings', { settings: { minTier: 2 } });
    await client.call('agents.builtin.ensure', { kind: 'contacts' });
    await sam.call('agents.builtin.ensure', { kind: 'contacts' });
    const home = (await sam.call('contacts.get', {})).contacts.find(entry => entry.coreId !== 'core-chris')!.coreId;
    const ask = async (text: string) => {
      const asked = await sam.call('collaboration.ask', { threadId: 't-trace', contact: home, want: 'thread', text });
      await vi.waitFor(async () => expect((await contacts(store)).requests.some(entry => entry.id === asked.id)).toBe(true));
      return asked.id;
    };
    // Chris's request, with no bot behind it, is the owner's: the notice shows and the list foot's Activity counts it, then both go once it is answered.
    desktop(store);
    await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')).not.toBeNull(); });
    expect(inbox.contacts).toBe(1);
    await client.call('contacts.decide', { id: 'creq-pending', accept: false, reason: 'Not now' });
    await vi.waitFor(() => { flushSync(); expect(inbox.contacts).toBe(0); });

    // Not trusted: the Operator holds it until the owner says yes; the card offers that yes, not a project.
    const held = await ask('A thread that knows the descriptor loader');
    await vi.waitFor(() => { flushSync(); expect(one(`contact-request-${held}`)).not.toBeNull(); });
    expect(one('contact-request-notice')).toBeNull();
    expect(inbox.contacts).toBe(0);
    expect(one(`contact-accept-${held}`)).toBeNull();
    one<HTMLButtonElement>(`contact-approve-${held}`)!.click();
    await vi.waitFor(async () => {
      const request = (await contacts(store)).requests.find(entry => entry.id === held)!;
      expect([request.status, request.stage, request.approved, request.project]).toEqual(['pending', 'bot', true, undefined]);
    });
    await vi.waitFor(() => { flushSync(); expect(one(`contact-approve-${held}`)).toBeNull(); });

    // The Operator shows what it will do: the owner reads the plan, and Accept runs it with no project shared.
    const planned = await ask('A thread that knows the trace tab');
    await client.call('contacts.bot.askOwner', { threadId: (await contacts(store)).bot!.threadId, id: planned, connect: 't-trace' });
    await vi.waitFor(() => { flushSync(); expect(one(`contact-request-${planned}`)?.querySelector('[data-testid="contact-request-plan"]')?.textContent).toContain('Finish the trace tab'); });
    expect(one('contact-request-notice')).not.toBeNull();
    expect(one(`contact-accept-${planned}`)).toBeNull();
    expect(one<HTMLButtonElement>(`contact-approve-${planned}`)!.textContent).toContain(strings.contacts.requests.accept);
    one<HTMLButtonElement>(`contact-approve-${planned}`)!.click();
    await vi.waitFor(async () => {
      const request = (await contacts(store)).requests.find(entry => entry.id === planned)!;
      expect([request.status, request.decidedBy, request.relation?.local.threadId, request.project, request.plan]).toEqual(['accepted', 'owner', 't-trace', undefined, undefined]);
    });

    // The arrow beside Accept: the owner searches their conversations and picks another than the Operator's choice.
    const picked = await ask('Someone on the scheduler');
    const operator = (await contacts(store)).bot!.threadId;
    await client.call('contacts.bot.askOwner', { threadId: operator, id: picked, connect: 't-trace' });
    await vi.waitFor(() => { flushSync(); expect(one(`contact-pick-${picked}`)).not.toBeNull(); });
    one<HTMLButtonElement>(`contact-pick-${picked}`)!.click();
    await vi.waitFor(() => { flushSync(); expect(one(`contact-pick-${picked}-search`)).not.toBeNull(); });
    const rows = [...document.querySelectorAll<HTMLButtonElement>(`[data-testid="contact-pick-${picked}-list"] [data-row]`)];
    // The Operator's own thread is no choice.
    expect(rows.some(row => row.dataset.value === operator)).toBe(false);
    const other = rows.find(row => row.dataset.value !== 't-trace')!;
    other.click();
    await vi.waitFor(async () => {
      const request = (await contacts(store)).requests.find(entry => entry.id === picked)!;
      expect([request.status, request.decidedBy, request.relation?.local.threadId, request.plan]).toEqual(['accepted', 'owner', other.dataset.value, undefined]);
    });

    // Trusted: the Operator settles it alone, so nothing asks the owner.
    await client.call('contacts.update', { coreId: 'core-sam', trusted: true });
    const trusted = await ask('A thread that runs the fuzzer');
    await vi.waitFor(() => { flushSync(); expect(one(`contact-request-${trusted}`)).not.toBeNull(); });
    expect(one('contact-request-notice')).toBeNull();
    expect(inbox.contacts).toBe(0);
    expect(one(`contact-accept-${trusted}`)).toBeNull();
    expect(one(`contact-approve-${trusted}`)).toBeNull();
    expect(one(`contact-refuse-${trusted}`)).not.toBeNull();

    // Without the Operator, pending incoming requests belong to the owner again.
    const localBot = (await contacts(store)).bot!.threadId;
    await client.call('threads.archive', { threadId: localBot });
    const withoutBot = await contacts(store);
    expect(withoutBot.bot).toBeNull();
    expect(withoutBot.requests.find(request => request.id === trusted)?.stage).toBeUndefined();
    const project = store.projects.find(entry => entry.kind !== 'drafts' && !entry.archived)!;
    const opened = await client.call('contacts.decide', { id: trusted, accept: true, projectId: project.id });
    expect(opened).toMatchObject({ status: 'accepted', decidedBy: 'owner', project: { id: project.id } });
  } finally {
    sam.close();
  }
});

function type(input: HTMLInputElement, value: string) {
  input.value = value;
  input.dispatchEvent(new Event('input', { bubbles: true }));
  flushSync();
}

test('the list under the projects shows Chris and what he asks; a row opens his page, Add the page without one, and the fold is kept', async () => {
  const store = await connect();
  components.push(mount(SidebarContacts, { target: document.body, props: { store, machines: workspace.machines } }));
  await vi.waitFor(() => { flushSync(); expect(one('sidebar-contact')).not.toBeNull(); });
  const row = one<HTMLButtonElement>('sidebar-contact')!;
  expect([row.dataset.coreId, row.dataset.link]).toEqual(['core-chris', 'connected']);
  expect(row.textContent).toContain('Chris');
  expect(row.textContent).toContain('1');

  row.click();
  await vi.waitFor(() => expect([store.page, store.contact]).toEqual(['home', 'core-chris']));
  flushSync();
  expect(one('sidebar-contact')!.getAttribute('aria-current')).toBe('page');

  one<HTMLButtonElement>('sidebar-contacts-add')!.click();
  await vi.waitFor(() => expect([store.page, store.contact]).toEqual(['home', null]));

  // Folded, the title alone says something waits, and a second visit finds it folded.
  expect(one('sidebar-contacts-waiting')).toBeNull();
  one<HTMLButtonElement>('sidebar-contacts-toggle')!.click();
  flushSync();
  expect(one('sidebar-contacts-toggle')!.getAttribute('aria-expanded')).toBe('false');
  expect(one('sidebar-contacts-waiting')!.textContent).toBe(fill(strings.contacts.waiting, { count: '1' }));
  expect(localStorage.getItem('boite.contacts-folded')).toBe('1');
});

test('his page draws the link, both ways of sharing and the check words; rename, trust and read go to the core', async () => {
  const store = await draw('core-chris');
  expect(one('contact-link')!.textContent).toBe(strings.contacts.link.connected);
  expect(one('contact-shared')!.querySelector('[data-testid^="contact-grant-"]')?.textContent).toContain('boite');
  expect(one('contact-offer-chris-website')!.textContent).toContain('website');
  expect(one('contact-words')!.querySelectorAll('li')).toHaveLength(8);
  // Only what he asks shows on his page, and nothing of the page that adds a contact.
  expect(one('contact-requests')!.querySelector('[data-testid="contact-request-creq-pending"]')).not.toBeNull();
  expect(one('home-add')).toBeNull();

  one<HTMLButtonElement>('contact-name')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-name-input')).not.toBeNull(); });
  const field = one<HTMLInputElement>('contact-name-input')!;
  type(field, 'Chris B');
  field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
  await vi.waitFor(() => { flushSync(); expect(one('contact-name')?.textContent).toContain('Chris B'); });

  one<HTMLInputElement>('contact-trusted')!.click();
  one<HTMLInputElement>('contact-read-p-boite')!.click();
  await vi.waitFor(async () => {
    const chris = (await contacts(store)).contacts[0]!;
    expect([chris.name, chris.trusted, chris.grants[0]!.readThreads]).toEqual(['Chris B', true, true]);
  });
});

test('a shared project shows its board as four counts that follow its cards; a click opens the board in its last conversation', async () => {
  const store = await draw('core-chris');
  const tallies = () => [...one('contact-board-p-boite')?.querySelectorAll('[data-column]') ?? []].map(node => node.textContent);
  // To do, In progress, In review, Done: one card open, one claimed, one confirmed.
  await vi.waitFor(() => { flushSync(); expect(tallies()).toEqual(['1', '0', '1', '1']); });
  await store.client!.call('todos.add', { threadId: 't-trace', text: 'Show Chris the board' });
  await vi.waitFor(() => { flushSync(); expect(tallies()).toEqual(['2', '0', '1', '1']); });

  one<HTMLButtonElement>('contact-board-p-boite')!.click();
  await vi.waitFor(() => expect([store.page, store.openThread?.projectId, store.boardShown]).toEqual(['chat', 'p-boite', true]));
});

test('the counts read again after a reconnect that may have missed an update, and after a first read that failed', async () => {
  const store = new Store();
  store.machineId = 'home';
  const client = new FakeClient({ delayMs: 0 });
  const call = client.call.bind(client);
  let refuse = true;
  vi.spyOn(client, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'todos.list' && refuse) { refuse = false; return Promise.reject(new Error('dropped')); }
    return call(method as never, params as never);
  }) as typeof client.call);
  store.attach(client);
  await store.connect();
  opened = store;
  workspace.machines = [{ id: 'home', label: 'Home', store }];
  workspace.active = store;
  store.showHome('core-chris');
  components.push(mount(HomePage, { target: document.body, props: { store } }));
  const tallies = () => [...one('contact-board-p-boite')?.querySelectorAll('[data-column]') ?? []].map(node => node.textContent);
  await vi.waitFor(() => { flushSync(); expect(tallies()).toEqual(['0', '0', '0', '0']); });
  expect(refuse).toBe(false);

  const reconnect = async () => { store.connection = 'connecting'; flushSync(); store.connection = 'ready'; flushSync(); };
  await reconnect();
  await vi.waitFor(() => { flushSync(); expect(tallies()).toEqual(['1', '0', '1', '1']); });

  // What the core holds moved while the link was down, and no update came.
  store.todos = { ...store.todos, 'p-boite': [] };
  await vi.waitFor(() => { flushSync(); expect(tallies()).toEqual(['0', '0', '0', '0']); });
  await reconnect();
  await vi.waitFor(() => { flushSync(); expect(tallies()).toEqual(['1', '0', '1', '1']); });
});

test("a board asked for from a contact's page stays hidden when another page is picked while its conversation opens", async () => {
  const store = await draw('core-chris');
  await vi.waitFor(() => { flushSync(); expect(one('contact-board-p-boite')).not.toBeNull(); });
  let release!: () => void;
  const gate = new Promise<void>(resolve => { release = resolve; });
  const open = store.open.bind(store);
  vi.spyOn(store, 'open').mockImplementation(async (...args) => { const opening = open(...args); await gate; return opening; });

  one<HTMLButtonElement>('contact-board-p-boite')!.click();
  await vi.waitFor(() => expect(store.openThread?.projectId).toBe('p-boite'));
  store.showSettings();
  release();
  await new Promise(resolve => setTimeout(resolve, 0));
  expect([store.page, store.boardShown]).toEqual(['settings', false]);
});

test('accept shares the project picked in the row menu; refuse waits for a reason; remove asks first and goes back to the page that adds one', async () => {
  const store = await draw();
  expect(one('home-waiting')).not.toBeNull();
  // The decided one is folded under its count, with who decided.
  expect(one<HTMLDetailsElement>('home-decided')!.open).toBe(false);
  expect(one('contact-request-creq-done')!.querySelector('[data-by="match"]')).not.toBeNull();

  one<HTMLButtonElement>('contact-refuse-creq-pending')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-refuse-reason')).not.toBeNull(); });
  expect(one<HTMLButtonElement>('contact-refuse-send')!.disabled).toBe(true);
  // Escape leaves the reason and gives Accept back.
  one('contact-refuse-reason')!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
  flushSync();
  // Accept is a plain button; another project is picked in the row's menu.
  expect(one('contact-accept-creq-pending')!.getAttribute('aria-haspopup')).toBeNull();
  one<HTMLButtonElement>('contact-accept-into-creq-pending')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-accept-into-creq-pending-menu')).not.toBeNull(); });
  one('contact-accept-into-creq-pending-menu')!.querySelector<HTMLButtonElement>('[data-value="p-notes"]')!.click();
  await vi.waitFor(async () => {
    const request = (await contacts(store)).requests.find(entry => entry.id === 'creq-pending')!;
    expect([request.status, request.project?.id]).toEqual(['accepted', 'p-notes']);
  });
  await vi.waitFor(() => { flushSync(); expect(one('home-waiting')).toBeNull(); });

  store.showHome('core-chris');
  await vi.waitFor(() => { flushSync(); expect(one('contact-remove')).not.toBeNull(); });
  one<HTMLButtonElement>('contact-remove')!.click();
  await vi.waitFor(() => expect(confirm.current?.danger).toBe(true));
  confirm.answer(true);
  await vi.waitFor(() => { flushSync(); expect(one('home-add')).not.toBeNull(); });
  expect(store.contact).toBeNull();
  expect((await contacts(store)).contacts).toEqual([]);
});

test('Elsewhere makes a link to this machine on Funnel, without a share; a tailnet outside tailscale.com invites only someone already on it', async () => {
  await draw();
  await guide('me');
  expect(one('contact-invite-self-hosted')).toBeNull();
  one<HTMLButtonElement>('contact-invite-internet')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-invite-share')?.dataset.status).toBe('funnel'); });
  const link = readInvite(one<HTMLInputElement>('contact-invite-link')!.value)!;
  expect([link.u, link.s]).toEqual(['https://boite-pc.tail4f2a.ts.net:8443', null]);
  expect(one('contact-invite')!.textContent).toContain(strings.contacts.invite.funnel);
  // The core checked the link's origin from the internet: the owner knows it is ready to send.
  await vi.waitFor(() => { flushSync(); expect(one('contact-invite-reach')?.dataset.status).toBe('ready'); });
  expect(one('contact-invite-reach')!.textContent).toBe(strings.contacts.invite.reach.ready);
  for (const component of components.splice(0)) unmount(component);
  document.body.innerHTML = '';

  // Public DNS does not know the name yet: the owner is told to wait, then what to do once a repair did not help.
  const waiting = await connect();
  const waitingCall = waiting.client!.call.bind(waiting.client!);
  let repaired = false;
  let moved = false;
  vi.spyOn(waiting.client!, 'call').mockImplementation(((method: string, params: unknown) => method === 'contacts.get'
    ? waitingCall('contacts.get', {}).then(state => ({ ...state, funnel: state.funnel && (moved
      ? { ...state.funnel, url: state.funnel.url.replace(/:\d+$/, ':10000'), status: 'ready', repaired }
      : { ...state.funnel, status: 'unpublished', repaired }) }))
    : waitingCall(method as never, params as never)) as typeof waitingCall);
  waiting.showHome(null);
  components.push(mount(HomePage, { target: document.body, props: { store: waiting } }));
  await guide('me');
  one<HTMLButtonElement>('contact-invite-internet')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-invite-reach')?.dataset.status).toBe('unpublished'); });
  expect(one('contact-invite-reach')!.textContent).toContain(strings.contacts.invite.reach.unpublished);
  repaired = true;
  await contactsOf(waiting).refresh();
  await vi.waitFor(() => { flushSync(); expect(one('contact-invite-reach')!.textContent).toContain(strings.contacts.invite.reach.stillUnpublished); });
  // A repair put Funnel on another port: the internet reaches it, but not at the port the link shown names.
  moved = true;
  await contactsOf(waiting).refresh();
  await vi.waitFor(() => { flushSync(); expect(one('contact-invite-reach')?.dataset.status).toBe('moved'); });
  expect(one('contact-invite-reach')!.textContent).toContain(strings.contacts.invite.reach.moved);
  for (const component of components.splice(0)) unmount(component);
  document.body.innerHTML = '';

  // On Headscale neither a share nor Funnel reaches another network: the page says who invites whom.
  const store = await connect();
  const call = store.client!.call.bind(store.client!);
  vi.spyOn(store.client!, 'call').mockImplementation(((method: string, params: unknown) => method === 'contacts.get'
    ? call('contacts.get', {}).then(state => ({ ...state, tailscale: { ...state.tailscale, fqdn: 'boite.net.example.com' } }))
    : call(method as never, params as never)) as typeof call);
  store.showHome(null);
  components.push(mount(HomePage, { target: document.body, props: { store } }));
  await guide('both');
  expect([one('contact-invite-self-hosted')?.textContent, one('contact-invite-create')]).toEqual([strings.contacts.invite.selfHosted, null]);
  one<HTMLButtonElement>('contact-invite-who-me')!.click();
  flushSync();
  expect([one('contact-invite-self-hosted')?.textContent, one('contact-invite-internet')]).toEqual([strings.contacts.invite.selfHosted, null]);
  // Someone already on that tailnet is still invited from here.
  await guide();
  expect(one<HTMLButtonElement>('contact-invite-tailnet')!.disabled).toBe(false);
  for (const component of components.splice(0)) unmount(component);
  document.body.innerHTML = '';

  // An older core reads only `share` and would share the machine: neither Funnel nor the local network is offered there.
  const older = await connect();
  const olderCall = older.client!.call.bind(older.client!);
  const sent: unknown[] = [];
  vi.spyOn(older.client!, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'contacts.invite') sent.push(params);
    return method === 'contacts.get' ? olderCall('contacts.get', {}).then(({ internet: _internet, lan: _lan, ...state }) => state) : olderCall(method as never, params as never);
  }) as typeof olderCall);
  older.showHome(null);
  components.push(mount(HomePage, { target: document.body, props: { store: older } }));
  await guide('both');
  expect(one('contact-invite-create')).not.toBeNull();
  one<HTMLButtonElement>('contact-invite-who-me')!.click();
  flushSync();
  expect([one('contact-invite-internet'), one('contact-invite-old')?.textContent]).toEqual([null, strings.contacts.invite.internetOld]);
  await guide();
  expect(one('contact-invite-lan')).toBeNull();
  expect(sent).toEqual([]);
});

test('Invite asks where the person is: Tailscale first, a local network link without it, and a share or Funnel only after an explicit yes', async () => {
  const store = await draw();
  const call = store.client!.call.bind(store.client!);
  const sent: unknown[] = [];
  vi.spyOn(store.client!, 'call').mockImplementation(((method: string, params: unknown) => {
    if (method === 'contacts.invite') sent.push(params);
    return call(method as never, params as never);
  }) as typeof call);
  // One entry: nothing to pick until Invite opens the guide.
  expect([one('contact-invite-guide'), one('contact-invite-tailnet')]).toEqual([null, null]);
  await guide();
  const first = one('contact-invite-guide')!.querySelector<HTMLButtonElement>('button.option')!;
  expect([first.dataset.testid, first.textContent]).toEqual(['contact-invite-tailnet', expect.stringContaining(strings.contactInvite.recommended)]);

  // Elsewhere: whoever has Tailscale invites, and a share or Funnel waits for the yes.
  await guide('both', false);
  expect(one<HTMLButtonElement>('contact-invite-create')!.disabled).toBe(true);
  one<HTMLButtonElement>('contact-invite-create')!.click();
  one<HTMLButtonElement>('contact-invite-who-me')!.click();
  flushSync();
  expect([one<HTMLInputElement>('contact-invite-consent')!.checked, one<HTMLButtonElement>('contact-invite-internet')!.disabled]).toEqual([false, true]);
  one<HTMLInputElement>('contact-invite-consent')!.click();
  flushSync();
  expect(one<HTMLButtonElement>('contact-invite-internet')!.disabled).toBe(false);
  // Another answer takes the yes back.
  one<HTMLButtonElement>('contact-invite-who-both')!.click();
  flushSync();
  expect([one<HTMLInputElement>('contact-invite-consent')!.checked, one<HTMLButtonElement>('contact-invite-create')!.disabled]).toEqual([false, true]);
  one<HTMLButtonElement>('contact-invite-who-them')!.click();
  flushSync();
  expect([one('contact-invite-they-invite')?.textContent, one('contact-invite-create'), one('contact-invite-internet')]).toEqual([strings.contactInvite.theyInvite, null, null]);
  expect(sent).toEqual([]);

  // The same Wi-Fi: a version 2 link naming this machine's private address, no share and no Funnel.
  await guide();
  one<HTMLButtonElement>('contact-invite-lan')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-invite-share')?.dataset.status).toBe('lan'); });
  const link = readInvite(one<HTMLInputElement>('contact-invite-link')!.value)!;
  expect([link.v, link.n, link.u, link.s]).toEqual([2, 'lan', 'http://192.168.1.42:8777', null]);
  expect(sent).toEqual([{ lan: true, share: false }]);
  expect([one('contact-invite-guide'), (await contacts(store)).funnel]).toEqual([null, null]);
  for (const component of components.splice(0)) unmount(component);
  document.body.innerHTML = '';

  // Windows keeps the local network closed: the answer stays, off, with what to change.
  const closed = await connect();
  const closedCall = closed.client!.call.bind(closed.client!);
  vi.spyOn(closed.client!, 'call').mockImplementation(((method: string, params: unknown) => method === 'contacts.get'
    ? closedCall('contacts.get', {}).then(state => ({ ...state, lan: { url: null, blocked: 'firewall' } }))
    : closedCall(method as never, params as never)) as typeof closedCall);
  closed.showHome(null);
  components.push(mount(HomePage, { target: document.body, props: { store: closed } }));
  await guide();
  expect([one<HTMLButtonElement>('contact-invite-lan')!.disabled, one('contact-invite-lan')!.textContent]).toEqual([true, expect.stringContaining(strings.contactInvite.lanBlocked.firewall)]);
  // On Tailscale here: Elsewhere offers no download.
  one<HTMLButtonElement>('contact-invite-elsewhere')!.click();
  flushSync();
  expect([one('contact-invite-neither')?.textContent, one('contact-invite-download')]).toEqual([expect.stringContaining(strings.contactInvite.neither), null]);
  for (const component of components.splice(0)) unmount(component);
  document.body.innerHTML = '';

  // No Tailscale on this machine: only they can invite, or the local network, and Elsewhere says where to get Tailscale.
  const off = await connect();
  const offCall = off.client!.call.bind(off.client!);
  vi.spyOn(off.client!, 'call').mockImplementation(((method: string, params: unknown) => method === 'contacts.get'
    ? offCall('contacts.get', {}).then(state => ({ ...state, tailscale: { ...state.tailscale, fqdn: null } }))
    : offCall(method as never, params as never)) as typeof offCall);
  off.showHome(null);
  components.push(mount(HomePage, { target: document.body, props: { store: off } }));
  await vi.waitFor(() => { flushSync(); expect(one<HTMLButtonElement>('contact-invite-start')?.disabled).toBe(false); });
  one<HTMLButtonElement>('contact-invite-start')!.click();
  await vi.waitFor(() => { flushSync(); expect(one<HTMLButtonElement>('contact-invite-lan')?.disabled).toBe(false); });
  expect(one<HTMLButtonElement>('contact-invite-tailnet')!.disabled).toBe(true);
  one<HTMLButtonElement>('contact-invite-elsewhere')!.click();
  flushSync();
  expect(['both', 'me', 'them'].map(id => one<HTMLButtonElement>(`contact-invite-who-${id}`)!.disabled)).toEqual([true, true, false]);
  const download = one<HTMLAnchorElement>('contact-invite-download')!;
  expect([download.href, download.target, download.textContent]).toEqual(['https://tailscale.com/download', '_blank', strings.contactInvite.download]);
});

test('a join retries an unpublished address despite a concurrent submission, and Stop ends it', async () => {
  const store = await draw();
  const call = store.client!.call.bind(store.client!);
  let refusals = 2;
  const joins = vi.fn();
  let finishFirst!: () => void;
  const firstJoin = new Promise<void>(resolve => { finishFirst = resolve; });
  vi.spyOn(store.client!, 'call').mockImplementation((async (method: string, params: unknown) => {
    if (method !== 'contacts.join') return call(method as never, params as never);
    joins();
    if (joins.mock.calls.length === 1) await firstJoin;
    if (refusals-- > 0) return Promise.reject(new RpcFailure({ code: RpcErrorCode.Unavailable, message: 'could not find NUNO: Tailscale has not published its address', data: { retryAfterMs: 150 } }));
    return call(method as never, params as never);
  }) as typeof call);
  type(one<HTMLInputElement>('contact-join-link')!, FAKE_CONTACT_INVITE);
  one<HTMLButtonElement>('contact-join')!.click();
  await vi.waitFor(() => expect(joins).toHaveBeenCalledTimes(1));
  // Another submission during the RPC must not cancel this join's retries.
  expect(await contactsOf(store).join(FAKE_CONTACT_INVITE)).toBeNull();
  expect(joins).toHaveBeenCalledTimes(1);
  finishFirst();
  await vi.waitFor(() => { flushSync(); expect(one('contact-join-waiting')).not.toBeNull(); });
  await vi.waitFor(() => { flushSync(); expect(one('contact-joined-words')?.querySelectorAll('li')).toHaveLength(8); });
  expect(joins).toHaveBeenCalledTimes(3);
  expect(one('contact-join-waiting')).toBeNull();
  one<HTMLButtonElement>('contact-joined-done')!.click();

  // Stop: no join goes again after it.
  refusals = Number.POSITIVE_INFINITY;
  joins.mockClear();
  await vi.waitFor(() => { flushSync(); expect(one('contact-join-link')).not.toBeNull(); });
  type(one<HTMLInputElement>('contact-join-link')!, FAKE_CONTACT_INVITE);
  one<HTMLButtonElement>('contact-join')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-join-waiting')).not.toBeNull(); });
  one<HTMLButtonElement>('contact-join-stop')!.click();
  flushSync();
  expect(one('contact-join-waiting')).toBeNull();
  const made = joins.mock.calls.length;
  await new Promise(resolve => setTimeout(resolve, 80));
  expect(joins).toHaveBeenCalledTimes(made);
});

test('Invite makes a link with its share; a joined link shows the eight words; Configure unfolds the key, the policy and the tier', async () => {
  const store = await draw();
  await guide('both');
  one<HTMLButtonElement>('contact-invite-create')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-invite')).not.toBeNull(); });
  const link = one<HTMLInputElement>('contact-invite-link')!.value;
  expect(link.startsWith('boite://contact#')).toBe(true);
  expect(one('contact-invite-share')!.dataset.status).toBe('created');
  expect(inviteShare(link)).not.toBeNull();

  // Someone already on this Tailscale: the link alone, no share made or asked for.
  await guide();
  one<HTMLButtonElement>('contact-invite-tailnet')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-invite-share')!.dataset.status).toBe('none'); });
  const alone = one<HTMLInputElement>('contact-invite-link')!.value;
  expect([alone === link, inviteShare(alone)]).toEqual([false, null]);
  expect(one('contact-invite')!.textContent).not.toContain(strings.contacts.invite.manual);

  // A refused invitation copies nothing: the link on screen was made for someone else.
  const writeText = vi.fn(async (_text: string) => {});
  Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
  await guide('both');
  one<HTMLButtonElement>('contact-invite-create')!.click();
  await vi.waitFor(() => expect(writeText).toHaveBeenCalledTimes(1));
  const shown = one<HTMLInputElement>('contact-invite-link')!.value;
  const call = store.client!.call.bind(store.client!);
  const refused = vi.spyOn(store.client!, 'call').mockImplementation(((method: string, params: unknown) =>
    method === 'contacts.invite' ? Promise.reject(new Error('at most 16 open invitations')) : call(method as never, params as never)) as typeof call);
  await guide();
  one<HTMLButtonElement>('contact-invite-tailnet')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('home-error')?.textContent).toContain('at most 16 open invitations'); });
  expect(writeText).toHaveBeenCalledTimes(1);
  expect(one<HTMLInputElement>('contact-invite-link')!.value).toBe(shown);
  refused.mockRestore();
  delete (navigator as { clipboard?: unknown }).clipboard;
  one<HTMLButtonElement>('home-error')?.querySelector('button')?.click();

  // A link sent too widely: Cancel them spends every open invitation, the one shown included.
  await vi.waitFor(() => { flushSync(); expect(one('contact-invites-open')?.textContent).toContain(fill(strings.contacts.invite.open, { count: '3' })); });
  one<HTMLButtonElement>('contact-invites-cancel')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-invites-open')).toBeNull(); });
  expect(one('contact-invite')).toBeNull();
  expect((await contacts(store)).invitations).toBe(0);

  // A core refuses its own link: the join takes another owner's.
  type(one<HTMLInputElement>('contact-join-link')!, FAKE_CONTACT_INVITE);
  one<HTMLButtonElement>('contact-join')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-joined-words')?.querySelectorAll('li')).toHaveLength(8); });

  // The Tailscale row says the policy is open without unfolding anything.
  expect(one('contact-policy')!.dataset.policy).toBe('open');
  expect(one('contact-key-input')).toBeNull();
  one<HTMLButtonElement>('contact-configure')!.click();
  flushSync();
  expect(one('contact-policy-fix')).not.toBeNull();
  one<HTMLButtonElement>('contact-key-clear')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-policy')!.dataset.policy).toBe('unknown'); });
  expect(one('contact-key-state')!.textContent).toBe(strings.contacts.tailscale.keyMissing);
  expect(one('contact-policy-fix')).toBeNull();

  one<HTMLButtonElement>('home-tier-3')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('home-tier-3')!.getAttribute('aria-pressed')).toBe('true'); });
  expect((await contacts(store)).settings.minTier).toBe(3);
});

test('a link that shares the inviter, pasted without an API key, offers the share first and keeps it after a join that cannot reach', async () => {
  await draw();
  // Another owner's invitation, made while that owner's key was set, carries its Tailscale share.
  const link = FAKE_CONTACT_INVITE;
  const share = inviteShare(link);
  one<HTMLButtonElement>('contact-configure')!.click();
  flushSync();
  one<HTMLButtonElement>('contact-key-clear')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-key-state')!.textContent).toBe(strings.contacts.tailscale.keyMissing); });
  expect(one('contact-join-share')).toBeNull();

  type(one<HTMLInputElement>('contact-join-link')!, link);
  const step = one<HTMLAnchorElement>('contact-join-share')!;
  expect([step.href, step.target, step.textContent]).toEqual([share, '_blank', strings.contacts.join.acceptShare]);
  one<HTMLButtonElement>('contact-join')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('home-error')?.textContent).toContain('accept its Tailscale share'); });
  expect(one('contact-join-share')).not.toBeNull();
  // Accepted meanwhile: the same link joins.
  one<HTMLButtonElement>('contact-join')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-joined-words')?.querySelectorAll('li')).toHaveLength(8); });
  expect(one('contact-join-share')).toBeNull();
});

test('with the group\'s Mochis machine offline and no Operator here, the card says where it is', async () => {
  const store = await draw();
  expect((await contacts(store)).bot).toBeFalsy();
  const self = store.group?.self ?? 'core-home';
  store.group = { id: 'grp', name: 'Home', self, cores: [{ coreId: self, name: 'Home' }, { coreId: 'core-tower', name: 'Tower' }], botsHome: 'core-tower' } as unknown as NonNullable<Store['group']>;
  await vi.waitFor(() => { flushSync(); expect(one('home-bot-away')).not.toBeNull(); });
  expect(one('home-bot-away')!.textContent).toBe(fill(strings.agents.builtin.away, { name: strings.agents.builtin.name.contacts, machine: 'Tower' }));
  // This machine as the Bots machine: it is reached, the line goes.
  store.group = { ...store.group!, botsHome: self };
  await vi.waitFor(() => { flushSync(); expect(one('home-bot-away')).toBeNull(); });
});

test('the Operator card links the mochi, lists the threads in touch with an End that asks first, and shows open flags read-only', async () => {
  const store = await draw();
  await store.client!.call('agents.builtin.ensure', { kind: 'contacts', name: strings.agents.builtin.name.contacts });
  await contactsOf(store).refresh();
  await vi.waitFor(() => { flushSync(); expect(one('home-bot-open')).not.toBeNull(); });
  const state = await contacts(store);
  const relation = state.relations![0]!;
  const flag = state.flags!.find(entry => entry.status === 'open')!;
  expect(one('home-bot')!.querySelector('[data-testid="agent-builtin-badge"]')).not.toBeNull();

  // A relation: this thread, the contact and its thread.
  const row = one(`contact-relation-${relation.id}`)!;
  expect(row.textContent).toContain(relation.local.title);
  expect(row.textContent).toContain(relation.contact);
  expect(row.textContent).toContain(relation.remote.title);
  // An open flag: its kind, its reason and its contact, with no way to settle it here.
  const flagged = one(`contact-flag-${flag.id}`)!;
  expect(flagged.textContent).toContain(strings.contacts.bot.kind[flag.kind]);
  expect(flagged.textContent).toContain(flag.reason);
  expect(flagged.textContent).toContain(flag.contact);
  expect([...flagged.querySelectorAll('button')].map(button => button.textContent?.trim())).toEqual([strings.contacts.bot.open]);
  // It opens the Operator's conversation, where the bot decides.
  one<HTMLButtonElement>(`contact-flag-open-${flag.id}`)!.click();
  await vi.waitFor(() => expect(store.openThread?.id).toBe(state.bot!.threadId));
  store.showHome(null);
  await vi.waitFor(() => { flushSync(); expect(one(`contact-relation-end-${relation.id}`)).not.toBeNull(); });

  // End asks in the app's dialog; a refusal keeps the relation.
  one<HTMLButtonElement>(`contact-relation-end-${relation.id}`)!.click();
  await vi.waitFor(() => expect(confirm.current?.danger).toBe(true));
  expect(confirm.current!.body).toContain(relation.remote.title);
  confirm.answer(false);
  await new Promise(resolve => setTimeout(resolve, 20));
  expect((await contacts(store)).relations!.map(entry => entry.id)).toContain(relation.id);
  one<HTMLButtonElement>(`contact-relation-end-${relation.id}`)!.click();
  await vi.waitFor(() => expect(confirm.current).not.toBeNull());
  confirm.answer(true);
  await vi.waitFor(() => { flushSync(); expect(one(`contact-relation-${relation.id}`)).toBeNull(); });
  const after = await contacts(store);
  expect(after.relations!.map(entry => entry.id)).not.toContain(relation.id);
  // Its flags go with it.
  expect(after.flags!.find(entry => entry.id === flag.id)?.status).toBe('cut');
  await vi.waitFor(() => { flushSync(); expect(one(`contact-flag-${flag.id}`)).toBeNull(); });
  expect(one('home-relations')!.textContent).toContain(strings.contacts.bot.none);

  // The link opens the bot on the Bots page, which Contacts never goes without.
  one<HTMLButtonElement>('home-bot-open')!.click();
  expect(store.page).toBe('agents');
});

test('the policy line says a stored key that did not read the policy, not a missing key', async () => {
  const store = await draw();
  one<HTMLButtonElement>('contact-configure')!.click();
  flushSync();
  one<HTMLButtonElement>('contact-key-clear')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-key-state')!.textContent).toBe(strings.contacts.tailscale.keyMissing); });
  expect(one('contact-policy-tip')!.textContent).toBe(strings.contacts.tailscale.stateTip.noKey);
  // A key of the right form the tailnet refuses: stored, the policy still unread.
  const call = store.client!.call.bind(store.client!);
  vi.spyOn(store.client!, 'call').mockImplementation((async (method: string, params: unknown) => {
    const result = await call(method as never, params as never);
    return method === 'contacts.tailscaleKey' ? { ...(result as object), policy: 'unknown', policyFix: undefined } : result;
  }) as never);
  type(one<HTMLInputElement>('contact-key-input')!, 'tskey-api-k123456789012');
  one<HTMLButtonElement>('contact-key-save')!.click();
  await vi.waitFor(() => { flushSync(); expect(one('contact-key-state')!.textContent).toBe(strings.contacts.tailscale.keyStored); });
  expect(one('contact-policy')!.dataset.policy).toBe('unknown');
  expect(one('contact-policy-tip')!.textContent).toBe(strings.contacts.tailscale.stateTip.unread);
  expect(one('contact-policy')!.title).toBe(strings.contacts.tailscale.stateTip.unread);
});

test('an invitation refused for want of Tailscale says so in the page language, offers Get Tailscale, and its button turns while it waits', async () => {
  const store = await draw();
  const call = store.client!.call.bind(store.client!);
  let refuse!: (error: unknown) => void;
  vi.spyOn(store.client!, 'call').mockImplementation(((method: string, params: unknown) => method === 'contacts.invite'
    ? new Promise((_resolve, reject) => { refuse = reject; })
    : call(method as never, params as never)) as typeof call);
  await guide();
  one<HTMLButtonElement>('contact-invite-tailnet')!.click();
  flushSync();
  expect(one('contact-invite-tailnet')!.getAttribute('aria-busy')).toBe('true');
  expect(one('contact-invite-tailnet')!.querySelector('.spinner')).not.toBeNull();
  expect(one('contact-invite-elsewhere')!.querySelector('.spinner')).toBeNull();
  refuse(new RpcFailure({ code: RpcErrorCode.Unavailable, message: 'contacts.invite: this machine is not on a tailnet; connect it to Tailscale, then invite again' }));
  await vi.waitFor(() => { flushSync(); expect(one('home-error')?.textContent).toContain(strings.contacts.invite.noTailnet); });
  expect(one('home-error')!.textContent).not.toContain('contacts.invite');
  expect(one('contact-invite-tailnet')!.querySelector('.spinner')).toBeNull();
  expect(one<HTMLAnchorElement>('home-get-tailscale')!.href).toBe('https://tailscale.com/download');
  await setLocaleSetting('fr');
  try {
    flushSync();
    expect(one('home-error')!.textContent).toContain('Cette machine n\'est pas sur un réseau Tailscale.');
    expect(one('home-get-tailscale')!.textContent).toBe('Obtenir Tailscale');
  } finally { await setLocaleSetting('en'); }
  // Any other refusal keeps its words and offers nothing to install.
  one<HTMLButtonElement>('contact-invite-tailnet')!.click();
  refuse(new RpcFailure({ code: RpcErrorCode.Unavailable, message: 'contacts.invite: Tailscale Funnel could not be turned on' }));
  await vi.waitFor(() => { flushSync(); expect(one('home-error')?.textContent).toContain('Tailscale Funnel could not be turned on'); });
  expect(one('home-get-tailscale')).toBeNull();
});

test('an unknown policy says why beside the badge without a hover', async () => {
  const store = await draw();
  const call = store.client!.call.bind(store.client!);
  vi.spyOn(store.client!, 'call').mockImplementation(((method: string, params: unknown) => method === 'contacts.get'
    ? call('contacts.get', {}).then(state => ({ ...state, tailscale: { ...state.tailscale, policy: 'unknown', apiKey: false, policyFix: undefined } }))
    : call(method as never, params as never)) as typeof call);
  await contactsOf(store).refresh();
  await vi.waitFor(() => { flushSync(); expect(one('contact-policy-why')?.textContent).toBe(strings.contacts.tailscale.stateTip.noKey); });
  // Configure unfolds the same sentence under Policy: said once.
  one<HTMLButtonElement>('contact-configure')!.click();
  flushSync();
  expect(one('contact-policy-why')).toBeNull();
  expect(one('contact-policy-tip')!.textContent).toBe(strings.contacts.tailscale.stateTip.noKey);
});

test('a request Activity shows loses its bubble and lights its row instead; leaving Activity brings the bubble back', async () => {
  const store = await connect();
  store.page = 'settings';
  desktop(store);
  await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')).not.toBeNull(); });
  // Activity draws the same request: one alert, on its row.
  const rows = mount(ContactInboxRows, { target: document.body, props: { store } });
  await vi.waitFor(() => { flushSync(); expect(one('activity-contact')).not.toBeNull(); });
  await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')).toBeNull(); });
  expect(one('activity-contact')!.dataset.flash).toBe('true');
  expect(inbox.flash).toBe('home:creq-pending');
  // A phone keeps Activity mounted, covered by the conversation.
  await unmount(rows);
  const hidden = mount(ContactInboxRows, { target: document.body, props: { store, visible: false } });
  await vi.waitFor(() => { flushSync(); expect(one('activity-contact')).not.toBeNull(); });
  expect(inbox.listed.size).toBe(0);
  // Elsewhere the bubble alerts again.
  await unmount(hidden);
  await vi.waitFor(() => { flushSync(); expect(one('contact-request-notice')).not.toBeNull(); });
  expect(inbox.flash).toBeNull();
});
