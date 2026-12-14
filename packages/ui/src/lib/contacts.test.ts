import { expect, test } from 'vitest';
import { RpcErrorCode } from '@boite/contracts';
import { ContactsView, contactRows, type MachineContacts } from './contacts.svelte';
import { RpcFailure } from './rpc-error';
import { strings } from './strings';
import { setLocaleSetting } from './i18n.svelte';
import type { Store } from './store.svelte';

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
