import { INITIAL_PAGE_BYTES, RpcErrorCode } from '@boite/contracts';
import { GroupLinks } from './group-links.svelte';
import { RpcFailure } from './rpc-error';
import type { Store } from './store.svelte';
import { strings } from './strings';
import type { Workspace } from './workspace.svelte';

/** Resolve an answer's thread address on its owning machine, including an unlisted archive. */
export async function openThreadLink(workspace: Workspace, owner: Store, from: string | undefined, where: string | null, threadId: string, current: () => boolean): Promise<void> {
  const client = owner.client;
  const core = where !== null && /^[0-9a-f]{64}$/.test(where) ? where : null;
  const slug = (name: string) => name.trim().replace(/\s+/g, '-').toLowerCase();
  const names = (name: string) => where === null || where === 'here' || slug(name) === where.toLowerCase()
    || (/^[0-9a-f]{6,}$/.test(where) && name.startsWith(where));
  const connected = workspace.machines.filter(machine => machine.store.connection === 'ready');
  const named = connected.filter(machine => core !== null ? machine.store.core?.coreId === core
    : names(machine.label) || names(machine.store.core?.coreId ?? ''));
  const target = where === null || where === 'here' ? owner : named.length === 1 ? named[0]!.store : undefined;
  if (!current()) return;
  if (where !== null && where !== 'here' && named.length > 1) { owner.error = strings.agentMessages.threadMissing; return; }
  // The member this click woke: an agent link it resolves to there does not wake it a second time.
  let woken: string | undefined;
  if (where !== null && where !== 'here' && target === undefined) {
    const members = new Set<string>();
    for (const machine of workspace.machines) {
      const id = GroupLinks.coreOf(machine);
      if (id !== undefined && (core === id || (core === null && names(machine.label)))) members.add(id);
      for (const member of machine.store.group?.cores ?? []) {
        if (core !== null ? member.coreId === core : names(member.name) || names(member.coreId)) members.add(member.coreId);
      }
    }
    if (members.size === 1) workspace.groups.retry(woken = [...members][0]!);
  } else if (target === owner && owner.connection !== 'ready') {
    const machine = workspace.machines.find(entry => entry.store === owner);
    const id = machine === undefined ? undefined : GroupLinks.coreOf(machine);
    if (id !== undefined) workspace.groups.retry(woken = id);
  }
  if (target?.client && target.connection === 'ready') {
    const targetClient = target.client, targetNavigation = target.navigationGeneration;
    const targetCurrent = () => current() && target.client === targetClient && target.connection === 'ready'
      && target.navigationGeneration === targetNavigation;
    try {
      // The active list excludes archives. Probe only the contextual owner, without navigating or subscribing.
      if (!target.threads.some(thread => thread.id === threadId))
        await targetClient.call('threads.get', { threadId, limit: 1, maxBytes: INITIAL_PAGE_BYTES,
          compactTools: true, compactFiles: true, compactImages: true, compactToolParts: true });
      if (targetCurrent()) await workspace.select(target, threadId);
      return;
    } catch (error) {
      if (!targetCurrent()) return;
      if (!(error instanceof RpcFailure) || error.code !== RpcErrorCode.NotFound) {
        owner.error = error instanceof Error ? error.message : String(error);
        return;
      }
      // A resolved explicit owner stays authoritative even if a directory repeats its name elsewhere.
      if (where !== null) { owner.error = strings.agentMessages.threadMissing; return; }
    }
  }
  // An offline source can open an explicit ready target, but cannot resolve another address.
  if (owner.connection !== 'ready') return;
  // An unqualified address can still name the sole known remote holder after local NotFound.
  const holders = workspace.machines.filter(machine => machine.store.connection === 'ready'
    && machine.store.threads.some(thread => thread.id === threadId));
  if (where === null && holders.length === 1) { await workspace.select(holders[0]!.store, threadId); return; }
  if (client && from) {
    try {
      const [{ self }, { agents }] = await Promise.all([client.call('collaboration.get', { threadId: from }), client.call('collaboration.directory', { threadId: from })]);
      if (!current() || owner.connection !== 'ready') return;
      const found = agents.filter(agent => agent.threadId === threadId && (core !== null ? agent.coreId === core
        : where === 'here' ? agent.coreId === self.coreId : names(agent.machine) || names(agent.coreId)));
      if (found.length === 1) { await workspace.openAgentThread(owner, self, found[0]!, woken); return; }
    } catch { /* Coordination off on this thread: no contact names the core. */ }
  }
  if (current() && owner.connection === 'ready') {
    owner.error = target === undefined && woken !== undefined
      ? strings.coordination.machineNotConnected : strings.agentMessages.threadMissing;
  }
}
