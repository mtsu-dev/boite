import { expect, test } from 'vitest';
import { RpcErrorCode, type ContactRequest, type Project, type ThreadSummary } from '@boite/contracts';
import { ContactsView, contactRows, type MachineContacts } from './contacts.svelte';
import { RpcFailure } from './rpc-error';
import { strings } from './strings';
import { setLocaleSetting } from './i18n.svelte';
import type { Store } from './store.svelte';
import { acceptItems, acceptProject } from './contact-accept';
import { mergeAsks } from './contact-inbox';
import { threadList } from '../test/thread-list';

/** A machine and what its core answered to `contacts.get`. */
function holding(id: string, group: { id: string; self: string; botsHome?: string } | null, contacts: string[], asks: string[] = []): MachineContacts {
  return {
    machine: { id, label: id, store: { group } },
    view: { state: { contacts: contacts.map(coreId => ({ coreId, name: coreId.toUpperCase(), link: 'connected' })), requests: asks.map((coreId, n) => ({ id: `${id}-${n}`, coreId, direction: 'in', status: 'pending' })), mail: [] } }
  } as unknown as MachineContacts;
}

test('a contact two machines of one group hold is listed once, on the Mochis machine when it holds it, with what waits on both', () => {
  const group = { id: 'grp' };
  const rows = contactRows([
    holding('pc', { ...group, self: 'core-pc', botsHome: 'core-srv' }, ['alice', 'bob'], ['alice']),
    holding('srv', { ...group, self: 'core-srv', botsHome: 'core-srv' }, ['alice'], ['alice']),
  ]);
  expect(rows.map(row => [row.contact.coreId, row.machine.id, row.waiting])).toEqual([['alice', 'srv', 2], ['bob', 'pc', 0]]);
  // Without a Bots machine the first listed copy stays; machines of no group, or of two groups, keep their own rows.
  const plain = contactRows([holding('pc', { ...group, self: 'core-pc' }, ['alice']), holding('srv', { ...group, self: 'core-srv' }, ['alice'])]);
  expect(plain.map(row => row.machine.id)).toEqual(['pc']);
  const apart = contactRows([holding('pc', null, ['alice']), holding('srv', null, ['alice']), holding('lab', { id: 'other', self: 'core-lab' }, ['alice'])]);
  expect(apart.map(row => row.machine.id)).toEqual(['pc', 'srv', 'lab']);
});

test('a contact link the core cannot read, or one that expired, is said in plain words; any other refusal keeps its own', async () => {
  const refusal = (message: string) => new RpcFailure({ code: RpcErrorCode.InvalidParams, message, data: { field: message.split(':')[0] } });
  let next = refusal('link: expected base64url JSON after the prefix');
  const store = { client: { call: async () => { throw next; } } } as unknown as Store;
  const view = new ContactsView(store);
  expect(await view.join('boite-contact:%%%')).toBeNull();
  expect(view.error).toBe(strings.contacts.linkInvalid);
  next = refusal('link: this invitation expired; ask for a new one');
  await view.join('boite-contact:abc');
  expect(view.error).toBe(strings.contacts.linkExpired);
  next = refusal('link.url: studio.example resolves to 1.2.3.4, outside the tailnet');
  await view.join('boite-contact:abc');
  expect(view.error).toBe('link.url: studio.example resolves to 1.2.3.4, outside the tailnet');
});

test('a refused contact link reads in the language the page speaks when it is shown, not the one it was refused in', async () => {
  const store = { client: { call: async () => { throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'link: expected base64url JSON after the prefix', data: { field: 'link' } }); } } } as unknown as Store;
  const view = new ContactsView(store);
  await view.join('boite://contact#abc');
  expect(view.error).toBe(strings.contacts.linkInvalid);
  await setLocaleSetting('fr');
  try {
    expect(view.error).toBe(strings.contacts.linkInvalid);
    expect(view.error).toMatch(/^Ce lien/);
  } finally { await setLocaleSetting('en'); }
});

const project = (id: string, name: string, extra: Partial<Project> = {}) => ({ id, name, path: `/src/${name}`, createdAt: 0, ...extra }) as Project;
const thread = (id: string, projectId: string, lastUserMessageAt: number) => ({ id, projectId, lastUserMessageAt, archived: false }) as unknown as ThreadSummary;
const store = (projects: Project[], threads: ThreadSummary[]) => ({ projects, ...threadList(threads) }) as unknown as Store;
const request = (extra: Partial<ContactRequest> = {}) => ({ id: 'r', from: { project: 'website' }, ...extra }) as ContactRequest;

const projects = [project('p-drafts', 'Drafts', { kind: 'drafts' }), project('p-old', 'old', { archived: true } as Partial<Project>), project('p-notes', 'notes'), project('p-site', 'Website'), project('p-boite', 'boite')];
const threads = [thread('t-boite', 'p-boite', 20), thread('t-notes', 'p-notes', 10)];

test('a plain Accept shares the named thread\'s project, then the one named like the remote or the asker\'s project, then the last worked in', () => {
  const here = store(projects, threads);
  expect(acceptProject(here, request({ target: { threadId: 't-notes' } as ContactRequest['target'] }))?.id).toBe('p-notes');
  expect(acceptProject(here, request({ gitRemote: 'git@github.com:chris/boite.git' }))?.id).toBe('p-boite');
  expect(acceptProject(here, request())?.id).toBe('p-site');
  expect(acceptProject(here, request({ from: { project: 'elsewhere' } } as Partial<ContactRequest>))?.id).toBe('p-boite');
  // Never the drafts folder or an archived project.
  expect(acceptProject(store([projects[0]!, projects[1]!], []), request())).toBeNull();
});

test('the row menu lists every project it can open, the plain Accept\'s one checked', () => {
  const items = acceptItems(store(projects, threads), projects[4]!);
  expect(items.map(item => [item.id, item.checked])).toEqual([['p-notes', false], ['p-site', false], ['p-boite', true]]);
});

// An agent that retried, or asked each of the owner's machines, filled Activity with copies of one fact.
test('identical asks merge into one row led by the newest, across machines; other words or contacts stay apart', () => {
  const ask = (id: string, at: number, coreId = 'core-chris', text = 'Open boite?', machine = 'local') =>
    ({ machine: { id: machine }, createdAt: at, request: { id, coreId, contact: 'Chris', text } as unknown as ContactRequest });
  const rows = [ask('b', 2), ask('a', 1), ask('c', 3, 'core-chris', ' Open boite? '), ask('d', 4, 'core-sam'), ask('e', 5, 'core-chris', 'Other'), ask('f', 6, 'core-chris', 'Open boite?', 'pc')];
  const merged = mergeAsks(rows);
  expect(merged.map(entry => [entry.row.request.id, entry.same.map(row => row.request.id)])).toEqual([
    ['f', ['a', 'b', 'c', 'f']], ['d', ['d']], ['e', ['e']],
  ]);
});
