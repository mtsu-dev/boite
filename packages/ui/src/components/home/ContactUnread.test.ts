import { afterEach, expect, test, vi } from 'vitest';
import { flushSync, mount, unmount } from 'svelte';
import type { ContactsState } from '@boite/contracts';
import { FakeClient } from '../../lib/fake-client';
import { Store, store as primary } from '../../lib/store.svelte';
import { fill, strings } from '../../lib/strings';
import { inbox } from '../../lib/inbox.svelte';
import { workspace } from '../../lib/workspace.svelte';
import SidebarContacts from './SidebarContacts.svelte';
import SidebarFoot from '../SidebarFoot.svelte';
import MobileNavigation from '../MobileNavigation.svelte';
import ContactRequestNotice from './ContactRequestNotice.svelte';

let components: ReturnType<typeof mount>[] = [];
let opened: Store | undefined;
afterEach(async () => {
  for (const component of components) await unmount(component);
  components = [];
  opened?.client?.close();
  opened?.detach();
  opened = undefined;
  workspace.machines = [];
  workspace.active = primary;
  document.body.innerHTML = '';
  localStorage.clear();
  vi.restoreAllMocks();
});
const one = <T extends HTMLElement>(testid: string) => document.querySelector<T>(`[data-testid="${testid}"]`);

/** A machine whose contacts.get gives Chris the private preview `latest`. */
async function connect(latest: () => NonNullable<ContactsState['contacts'][number]['latest']> | undefined): Promise<Store> {
  const store = new Store();
  store.machineId = 'home';
  const client = new FakeClient({ delayMs: 0 });
  const call = client.call.bind(client);
  vi.spyOn(client, 'call').mockImplementation((async (method: string, params: unknown) => {
    const value = await call(method as never, params as never);
    if (method !== 'contacts.get') return value;
    const state = value as ContactsState;
    const preview = latest();
    return { ...state, contacts: state.contacts.map(contact => { const { latest: _, ...rest } = contact; return preview ? { ...rest, latest: preview } : rest; }) };
  }) as typeof client.call);
  store.attach(client);
  await store.connect();
  opened = store;
  workspace.machines = [{ id: 'home', label: 'Home', store }];
  workspace.active = store;
  return store;
}

test('what contacts wrote and the owner has not read counts quietly on Contacts, on the desktop rail and the phone header\'s button', async () => {
  // A phone, for the header: every media query answers yes.
  vi.spyOn(window, 'matchMedia').mockImplementation(media => Object.assign(new EventTarget(), { media, matches: true, onchange: null, addListener() {}, removeListener() {} }) as never);
  let preview: { text: string; at: number; unread: number } | undefined = { text: 'See you at noon', at: Date.now(), unread: 3 };
  const store = await connect(() => preview);
  components.push(mount(ContactRequestNotice, { target: document.body, props: { store } }));
  components.push(mount(SidebarFoot, { target: document.body, props: { store } }));
  components.push(mount(MobileNavigation, { target: document.body, props: { store, screen: 'threads' } }));
  await vi.waitFor(() => { flushSync(); expect(one('rail-contacts-unread')?.textContent).toBe('3'); });
  expect(inbox.contactsUnread).toBe(3);
  expect(one('mobile-contacts-unread')!.textContent).toBe('3');
  const said = `${strings.contacts.heading}, ${fill(strings.contacts.chat.unread, { count: '3' })}`;
  expect(one('rail-contacts')!.getAttribute('aria-label')).toBe(said);
  expect(one('mobile-contacts')!.getAttribute('aria-label')).toBe(said);
  // Read elsewhere: the count goes with the next update.
  preview = { ...preview, unread: 0 };
  await store.client!.call('contacts.update', { coreId: 'core-chris', name: 'Chris' });
  await vi.waitFor(() => { flushSync(); expect(one('rail-contacts-unread')).toBeNull(); });
  expect(one('mobile-contacts-unread')).toBeNull();
  expect(one('rail-contacts')!.getAttribute('aria-label')).toBe(strings.contacts.heading);
});

test('a phone\'s contact row says what is unread first, then what waits, then a short preview, as the desktop column does', async () => {
  let preview: { text: string; at: number; unread: number } | undefined = { text: 'See you at noon', at: Date.now(), unread: 2 };
  const store = await connect(() => preview);
  components.push(mount(SidebarContacts, { target: document.body, props: { store, machines: workspace.machines } }));
  const row = () => one<HTMLButtonElement>('sidebar-contact')!;
  await vi.waitFor(() => { flushSync(); expect(row()?.textContent).toContain(fill(strings.contacts.chat.unread, { count: '2' })); });
  preview = { ...preview, unread: 0 };
  await store.client!.call('contacts.update', { coreId: 'core-chris', name: 'Chris' });
  // Chris's seeded request waits on the owner: it comes before the preview.
  await vi.waitFor(() => { flushSync(); expect(row().textContent).toContain(fill(strings.contacts.waiting, { count: '1' })); });
  const requests = (await store.client!.call('contacts.get', {})).requests.filter(request => request.direction === 'in' && request.status === 'pending');
  for (const request of requests) await store.client!.call('contacts.decide', { id: request.id, accept: false, reason: 'Not now' });
  await vi.waitFor(() => { flushSync(); expect(row().querySelector('[data-testid="sidebar-contact-preview"]')?.textContent).toBe('See you at noon'); });
  preview = undefined;
  await store.client!.call('contacts.update', { coreId: 'core-chris', name: 'Chris' });
  await vi.waitFor(() => { flushSync(); expect(row().querySelector('[data-testid="sidebar-contact-preview"]')).toBeNull(); });
});

test('a folded phone Contacts section counts unread messages on its title and says so to a screen reader', async () => {
  let preview: { text: string; at: number; unread: number } | undefined = { text: 'See you at noon', at: Date.now(), unread: 4 };
  const store = await connect(() => preview);
  localStorage.setItem('boite.contacts-folded', '1');
  components.push(mount(SidebarContacts, { target: document.body, props: { store, machines: workspace.machines } }));
  const toggle = () => one<HTMLButtonElement>('sidebar-contacts-toggle')!;
  const unread = fill(strings.contacts.chat.unread, { count: '4' });
  await vi.waitFor(() => { flushSync(); expect(one('sidebar-contacts-unread')?.textContent).toBe(unread); });
  expect(one('sidebar-contacts-waiting')!.textContent).toBe(fill(strings.contacts.waiting, { count: '1' }));
  expect(toggle().getAttribute('aria-label')).toContain(`${strings.contacts.heading}, ${unread}`);
  // Open, the rows say it.
  toggle().click();
  flushSync();
  expect(one('sidebar-contacts-unread')).toBeNull();
  expect(toggle().getAttribute('aria-label')).toBe(strings.contacts.heading);
  toggle().click();
  preview = { ...preview, unread: 0 };
  await store.client!.call('contacts.update', { coreId: 'core-chris', name: 'Chris' });
  await vi.waitFor(() => { flushSync(); expect(one('sidebar-contacts-unread')).toBeNull(); });
  expect(toggle().getAttribute('aria-label')).not.toContain(unread);
});
