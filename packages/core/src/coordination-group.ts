import type { AgentLetter, CoordinationPeer } from '@boite/contracts';
import type { Core } from './core.ts';
import { assertContacts, contactsOff } from './contacts/switch.ts';
import { privateV4 } from './server/lan.ts';

const SETTING = 'coordination:group-reads';
type Grants = Record<string, { groupId: string; epoch: number; selfEpoch: number }>;
const grants = (core: Core): Grants => (core.journal.getSetting(SETTING) as Grants | undefined) ?? {};

/** Read grants do not confer trust: they apply only to the same live group admission. */
export function groupPeers(core: Core): CoordinationPeer[] {
  const group = core.group.view('owner');
  const allowed = grants(core);
  const selfEpoch = group?.cores.find(entry => entry.coreId === group.self)?.epoch;
  return core.group.peers().map(peer => {
    const grant = allowed[peer.coreId];
    const member = group?.cores.find(entry => entry.coreId === peer.coreId);
    return { ...peer, readThreads: grant?.groupId === group?.id && grant?.epoch === member?.epoch && grant?.selfEpoch === selfEpoch };
  });
}

export function dropGroupRead(core: Core, coreId: string): void {
  const allowed = grants(core);
  if (!(coreId in allowed)) return;
  delete allowed[coreId];
  core.journal.setSetting(SETTING, allowed);
}

/** Replace pairwise trust without losing an explicit permission for this admission. */
export function migrateGroupPeer(core: Core, peer: CoordinationPeer): void {
  const group = core.group.view('owner');
  const member = group?.cores.find(entry => entry.coreId === peer.coreId);
  const self = group?.cores.find(entry => entry.coreId === group.self);
  if (!group || !member || !self) return;
  const allowed = grants(core);
  if (peer.readThreads) allowed[peer.coreId] = { groupId: group.id, epoch: member.epoch, selfEpoch: self.epoch };
  else delete allowed[peer.coreId];
  core.journal.setSetting(SETTING, allowed);
  core.coordination.untrust(peer.coreId, true);
}

/**
 * The group routes to a peer, once the admin policy allows the way it is
 * reached: a contact link, kept here or held by another member, needs
 * `network.contacts`; a group route needs `network.groups`.
 */
export function policedRoutes(core: Core, peer: CoordinationPeer, operation?: string, dialing?: string): string[] | null {
  const routes = core.group.routes(peer.coreId);
  const direct = routes === null ? core.contacts.find(peer.coreId) : undefined;
  const contact = direct !== undefined || core.contacts.isRelayPeer(peer);
  const contactOperation = operation?.startsWith('contact.') || operation?.startsWith('relay.');
  if (contact || contactOperation === true) assertContacts(core, peer.name, direct?.lan);
  core.policy.assert(!contact && routes !== null && core.policy.networkOff('groups'), 'network.groups', peer.name);
  if (routes !== null && core.policy.networkOff('lan')) {
    // An attempt can still hold an address selected before the policy changed.
    const local = (url: string) => privateV4(new URL(url).hostname);
    core.policy.assert(dialing !== undefined && local(dialing), 'network.lan', peer.name);
    return routes.filter(url => !local(url));
  }
  return routes;
}

/** Queued direct and relayed contact mail must not outlive a policy reload. */
export function policyAllowsLetter(core: Core, letter: AgentLetter): boolean {
  if (letter.from.coreId === core.coordination.card().coreId) return true;
  // A notice of an ask this core ended itself names no contact (`answers.ts`), and waits as well while contacts are off.
  if ((letter.contact || letter.origin === 'contact') && contactsOff(core)) return false;
  const peer = core.coordination.trusted().find(peer => peer.coreId === letter.from.coreId);
  try { if (peer) policedRoutes(core, peer); return true; }
  catch { return false; }
}
