/** Coordination between threads, on this core and on the other fake cores it trusts. */
import { archivedContacts, archiveReach, contactFlagNeedsOwner, contactToolRefusal, coordinationReach, defaultCoordinationConfig, fitTranscript, foldSearch, reachRefusal, RpcErrorCode, TRANSCRIPT_ENTRY_PAGE, TRANSCRIPT_ENTRY_TEXT, TRANSCRIPT_READ_ENTRIES, transcriptStretch, type AgentAddress, type AgentContact, type AgentLetter, type AgentMatch, type AgentRelation, type Contact, type ContactRelation, type ContactRequest, type ContactsState, type CoordinationConfig, type HeldContactLetter, type CoordinationPeer, type CoordinationView, type Thread, type ThreadId } from '@boite/contracts';
import { RpcFailure } from '../client';
import { mochiWorksIn } from './checks';
import { archiveProject } from './project-archive';
import { approveContactMail, contactHistory, contactMailRoute, contactToolsHeld, holdContactMail, recordContactDelivery } from './contact-hold';
import type { FakeContext, FakeMethods } from './context';

/** Every fake core of this page by id, what a remote letter or directory reaches. */
const cores = new Map<string, FakeContext>();

/** A workflow's remote question links follow that fake machine's availability. */
function refreshWorkflowParents(coreId: string): void {
  for (const owner of cores.values()) for (const root of owner.threads.values()) {
    if (owner.workflows.childrenThere(root.id).some(child => child.coreId === coreId)) owner.emit('delegation.changed', { threadId: root.id });
  }
}

export function registerCore(ctx: FakeContext): void {
  cores.set(ctx.identity.coreId, ctx);
  refreshWorkflowParents(ctx.identity.coreId);
}

/** A fake core of this page by its id, which is how one reaches another without a network. */
export function fakeCore(coreId: string): FakeContext | undefined {
  return cores.get(coreId);
}

export function unregisterCore(ctx: FakeContext): void {
  if (cores.get(ctx.identity.coreId) === ctx) {
    cores.delete(ctx.identity.coreId);
    refreshWorkflowParents(ctx.identity.coreId);
  }
}

/** An address under this core's own id, where it says `here` or `local` as the real core reads them. */
function ownAddress(ctx: FakeContext, address: AgentAddress): AgentAddress {
  return address.coreId === 'here' || address.coreId === 'local' ? { ...address, coreId: ctx.identity.coreId } : address;
}

/** Manual links and live group admissions are the two sources of remote trust. */
function trusted(ctx: FakeContext): CoordinationPeer[] {
  const manual = [...ctx.peers.values()];
  const group = ctx.roster;
  const members = (group?.cores ?? []).filter(core => core.coreId !== ctx.identity.coreId && !ctx.peers.has(core.coreId));
  return [...manual, ...members.map(core => {
    const grant = ctx.groupReads.get(core.coreId);
    return { ...cores.get(core.coreId)?.identity, coreId: core.coreId, name: core.name, url: core.addresses[0] ?? '', publicKey: cores.get(core.coreId)?.identity.publicKey ?? '',
      readThreads: grant?.groupId === group?.id && grant?.epoch === core.epoch };
  })];
}
export const trusts = (ctx: FakeContext, coreId: string) => trusted(ctx).some(peer => peer.coreId === coreId);
const reads = (ctx: FakeContext, coreId: string) => trusted(ctx).some(peer => peer.coreId === coreId && peer.readThreads === true);

const contactStates = new WeakMap<FakeContext, { state: () => ContactsState; check: (thread: Thread) => void; starts: Set<ThreadId> }>();
export function registerContactState(ctx: FakeContext, state: () => ContactsState, check: (thread: Thread) => void): void {
  contactStates.set(ctx, { state, check, starts: new Set() });
}
export function recordFakeContactStart(ctx: FakeContext, threadId: ThreadId): void {
  contactStates.get(ctx)?.starts.add(threadId);
}
const fakeContacts = (ctx: FakeContext) => contactStates.get(ctx)?.state();
export const checkContactTier = (ctx: FakeContext, thread: Thread) => contactStates.get(ctx)?.check(thread);
const rejected = (message: string) => new RpcFailure({ code: RpcErrorCode.Refused, message });
const deliveredAt = new WeakMap<AgentLetter, number>();

/** Mirrors the core: a relation alone holds nothing, the mail it carries holds the history that read it. */
export function assertFakeContactTool(ctx: FakeContext, threadId: string, method: string): void {
  const contacts = contactStates.get(ctx);
  const bot = ctx.agents.builtinThread('contacts');
  for (const id of contactHistory(ctx, threadId)) {
    const lastFinished = ctx.threads.get(id)?.turns.findLast(turn => turn.finishedAt !== null)?.finishedAt ?? 0;
    const recent = ctx.letters.get(id)?.some(letter => letter.to.coreId === ctx.identity.coreId && letter.to.threadId === id
      && letter.contact !== undefined && (deliveredAt.get(letter) ?? letter.createdAt) >= lastFinished
      && (letter.status === 'delivered' || letter.status === 'uncertain' || letter.status === 'received' && letter.expiresAt > ctx.now()));
    if (id === bot || contacts?.starts.has(id) || contactToolsHeld(ctx, id) || recent) {
      throw new RpcFailure({ code: RpcErrorCode.Refused, message: contactToolRefusal(method), data: { threadId } });
    }
  }
}

function groupStamp(source: FakeContext, gateway: FakeContext): string | null {
  const roster = source.roster;
  if (!roster || roster !== gateway.roster) return null;
  const from = roster.cores.find(core => core.coreId === source.identity.coreId);
  const via = roster.cores.find(core => core.coreId === gateway.identity.coreId);
  return from && via ? JSON.stringify([roster.id, from.epoch, via.epoch]) : null;
}

export function fakeContactRoutes(ctx: FakeContext): { gateway: FakeContext; contact: Contact }[] {
  const result = (fakeContacts(ctx)?.contacts ?? []).map(contact => ({ gateway: ctx, contact }));
  for (const member of ctx.roster?.cores ?? []) {
    const gateway = cores.get(member.coreId);
    if (!gateway || gateway === ctx || !groupStamp(ctx, gateway)) continue;
    for (const contact of fakeContacts(gateway)?.contacts ?? []) {
      if (contact.coreId === ctx.identity.coreId || trusts(ctx, contact.coreId) || result.some(row => row.contact.coreId === contact.coreId)) continue;
      result.push({ gateway, contact });
    }
  }
  return result;
}

const routeTo = (source: FakeContext, coreId: string) => trusts(source, coreId) ? undefined : fakeContactRoutes(source).find(row => row.contact.coreId === coreId);
function openedTo(destination: FakeContext, gateway: FakeContext, thread: Thread, read = false): boolean {
  const grant = fakeContacts(destination)?.contacts.find(contact => contact.coreId === gateway.identity.coreId)?.grants.find(grant => grant.projectId === thread.projectId);
  return grant !== undefined && (!read || grant.readThreads);
}
export async function followUp(ctx: FakeContext, send: FakeMethods['collaboration.send'], relation: ContactRelation, from: AgentContact, text: string): Promise<ContactRequest> {
  const { coreId, contact, remote } = relation;
  const to = { coreId, threadId: remote.threadId };
  const letter = await send({ threadId: from.threadId, to, text, requestId: `follow-${ctx.identity.coreId}-${++ctx.seq}` });
  const now = ctx.now();
  return {
    id: `creq-${ctx.identity.coreId}-${++ctx.seq}`, direction: 'out', coreId, contact,
    from, text: text.trim(), want: 'talk', target: { threadId: remote.threadId, title: remote.title }, createdAt: now, decidedAt: now,
    followUp: { letterId: letter.id, status: letter.status },
    ...(letter.status === 'rejected' ? { status: 'refused', reason: letter.error ?? 'Rejected' } : { status: 'accepted', relation: structuredClone(relation) })
  };
}

function canWrite(destination: FakeContext, gateway: FakeContext, target: Thread, senderId: string): boolean {
  return openedTo(destination, gateway, target) || fakeContacts(destination)?.relations?.some(relation =>
    relation.coreId === gateway.identity.coreId && relation.local.threadId === target.id && relation.remote.threadId === senderId) === true;
}

interface Mailbox { id: string; gateway: FakeContext; source: FakeContext; threadId: string; contactId: string; contactAt: number; stamp: string }
const mailboxes = new WeakMap<FakeContext, Mailbox[]>();
const deliveredFrom = new WeakMap<AgentLetter, { source: FakeContext; thread: Thread; canonical: AgentLetter; allowed: () => boolean }>();

function mailbox(source: FakeContext, gateway: FakeContext, threadId: string, contactId: string): Mailbox {
  const stamp = groupStamp(source, gateway);
  if (!stamp) throw rejected('route: expected a current member of the same group');
  const records = mailboxes.get(gateway) ?? [];
  const contactAt = fakeContacts(gateway)!.contacts.find(contact => contact.coreId === contactId)!.addedAt;
  const existing = records.find(row => row.source === source && row.threadId === threadId && row.contactId === contactId && row.contactAt === contactAt && row.stamp === stamp);
  if (existing) return existing;
  const created = { id: `cmb_${++gateway.seq}`, gateway, source, threadId, contactId, contactAt, stamp };
  mailboxes.set(gateway, [...records, created]);
  return created;
}

export function contactSender(source: FakeContext, gateway: FakeContext, threadId: string, contactId: string): AgentContact {
  const from = fakeAgentContact(source, source.thread(threadId), source.identity.coreId, source.identity.name);
  return gateway === source ? from : { ...from, coreId: gateway.identity.coreId, threadId: mailbox(source, gateway, threadId, contactId).id };
}

/** Separate fake clocks must not put a reply before the letter it answers. */
function nextMailTime(ctx: FakeContext, threadId: string): number {
  return (ctx.letters.get(threadId) ?? []).reduce((at, letter) => Math.max(at, letter.createdAt + 1), ctx.now());
}

export function deliverContactAnswer(ctx: FakeContext, request: ContactRequest): void {
  const thread = ctx.threads.get(request.from.threadId);
  if (!thread || thread.archived) return;
  const responder = request.decidedBy === 'owner' ? request.contact : request.decidedBy === 'bot' ? `${request.contact}'s Operator` : `${request.contact}'s Boite${request.decidedBy === 'match' || request.decidedBy === 'concierge' ? ' automatically' : ''}`;
  // As the core: a relation names the exact thread to write to; an opened project names the project.
  const address = request.relation ? `${request.contact.replace(/\s+/g, '-')}/${request.relation.remote.threadId}` : '';
  const text = request.status !== 'accepted' ? `${responder} refused your request: ${request.reason ?? 'no reason given'}`
    : request.relation ? `${responder} put you in touch with ${JSON.stringify(request.relation.remote.title)} (${address}). Write to it with boite send ${address} <text>.`
    : `${responder} opened its project ${JSON.stringify(request.project?.name ?? '')} to you.`;
  const at = nextMailTime(ctx, thread.id);
  const letter: AgentLetter = {
    id: `contact-answer-${request.id}`, origin: 'contact', contact: { coreId: request.coreId, name: request.contact },
    from: { coreId: request.coreId, threadId: request.id, title: `Answer to your request to ${request.contact}`, machine: request.contact, resources: '', status: 'idle', mode: 'brief' },
    to: { coreId: ctx.identity.coreId, threadId: thread.id }, toTitle: thread.title,
    text, replyTo: null, createdAt: at, expiresAt: at + 86_400_000, status: 'received', error: null
  };
  ctx.letters.set(thread.id, [...(ctx.letters.get(thread.id) ?? []), letter]);
  deliverPending(ctx, thread.id);
  ctx.emit('collaboration.changed', { threadId: thread.id });
}

/** As the core's `heldMail`: contact mail waiting for this owner, oldest first, at most 50. */
export function fakeHeldMail(ctx: FakeContext): HeldContactLetter[] {
  const now = ctx.now();
  const held = [...ctx.letters].flatMap(([threadId, letters]) => {
    const thread = ctx.threads.get(threadId);
    if (!thread || thread.archived) return [];
    return letters.filter(letter => letter.status === 'received' && letter.to.coreId === ctx.identity.coreId && letter.to.threadId === threadId
      && letter.expiresAt > now && mailRoute(ctx, threadId, letter) === 'owner').map(letter => ({
      id: letter.id, coreId: letter.contact!.coreId, contact: fakeContacts(ctx)?.contacts.find(entry => entry.coreId === letter.contact!.coreId)?.name ?? letter.contact!.name,
      from: letter.from.title, threadId, thread: thread.title, text: letter.text, createdAt: letter.createdAt, expiresAt: letter.expiresAt
    }));
  });
  return held.sort((a, b) => a.createdAt - b.createdAt).slice(0, 50);
}

/** As the core's `decideMail`: the owner delivers one held letter or refuses it, which its sender reads. */
export function decideFakeMail(ctx: FakeContext, id: unknown, accept: unknown): { ok: true } {
  const invalid = (message: string, field: string) => new RpcFailure({ code: RpcErrorCode.InvalidParams, message, data: { field } });
  if (typeof id !== 'string' || id.length > 100) throw invalid('id: expected a letter id', 'id');
  if (typeof accept !== 'boolean') throw invalid('accept: expected a boolean', 'accept');
  const found = [...ctx.letters].flatMap(([threadId, letters]) => letters.filter(letter => letter.id === id).map(letter => ({ threadId, letter })))
    .find(({ threadId, letter }) => letter.status === 'received' && letter.to.coreId === ctx.identity.coreId && letter.expiresAt > ctx.now() && mailRoute(ctx, threadId, letter) === 'owner');
  if (!found) throw invalid('id: expected a contact letter waiting for the owner', 'id');
  const { threadId, letter } = found;
  const flag = fakeContacts(ctx)?.flags?.find(entry => entry.status === 'open' && entry.letterId === letter.id);
  if (flag) flag.status = accept ? 'delivered' : 'refused';
  if (accept) {
    approveContactMail(ctx, letter.id);
    deliverPending(ctx, threadId);
  } else {
    letter.status = 'rejected';
    letter.error = 'Refused by the owner';
    const forwarding = deliveredFrom.get(letter);
    if (forwarding) {
      Object.assign(forwarding.canonical, { status: letter.status, error: letter.error });
      forwarding.source.emit('collaboration.changed', { threadId: forwarding.thread.id });
    }
  }
  ctx.emit('collaboration.changed', { threadId });
  ctx.emit('contacts.updated', {});
  return { ok: true };
}

/** A contact the owner now trusts: the threads holding its mail take it. */
export function releaseFakeMail(ctx: FakeContext, coreId: string): void {
  for (const [threadId, letters] of ctx.letters) if (letters.some(letter => letter.status === 'received' && letter.contact?.coreId === coreId)) deliverPending(ctx, threadId);
}

export function migratePeer(ctx: FakeContext, coreId: string): void {
  const member = ctx.roster?.cores.find(core => core.coreId === coreId);
  const peer = ctx.peers.get(coreId);
  if (!ctx.roster || !member || !peer) return;
  if (peer.readThreads) ctx.groupReads.set(coreId, { groupId: ctx.roster.id, epoch: member.epoch });
  else ctx.groupReads.delete(coreId);
  ctx.peers.delete(coreId);
}

/** A bot's thread starts on like any other, as on the real core (`coordination.ts`). */
export function coordinationConfig(ctx: FakeContext, threadId: ThreadId): CoordinationConfig {
  ctx.thread(threadId);
  return ctx.coordination.get(threadId) ?? defaultCoordinationConfig();
}

/** The other side of each active association of a project; `shared-state.ts` fills it in, as it imports this module. */
let sharedPartners: (ctx: FakeContext, projectId: string) => { coreId: string; ownerCoreId: string; projectId: string }[] = () => [];
export function setSharedPartners(read: typeof sharedPartners): void { sharedPartners = read; }

/**
 * As the core's `Coordination.scope`: a thread's config as its own agent may
 * use it, cut to the machine's `coordinationReach`. `projects` is the other
 * projects of this machine, `machine` whether it reaches that other machine,
 * `remote` whether it reaches any. The core's exceptions hold here too: the
 * Contacts bot keeps the whole group, and a thread of a project shared with a
 * contact keeps reaching that contact, in the project linked to its own and
 * no other (`project`), as the core's `projectCoordination` scopes it.
 */
function scope(ctx: FakeContext, threadId: ThreadId): CoordinationConfig & { projects: boolean; reach: ReturnType<typeof coordinationReach>; machine(coreId: string): boolean; project(coreId: string, projectId: string | null): boolean } {
  const config = coordinationConfig(ctx, threadId);
  const reach = ctx.agents.builtinThread('contacts') === threadId ? 'group' : coordinationReach(ctx.settings);
  const projectId = ctx.threads.get(threadId)?.projectId ?? null;
  const partners = projectId === null ? [] : sharedPartners(ctx, projectId);
  const shared = (coreId: string): boolean => partners.some(remote => remote.coreId === coreId || remote.ownerCoreId === coreId);
  const machine = (coreId: string): boolean => config.remote && (reach === 'group' || shared(coreId));
  // Below the widest reach a link opens its one project of the contact's machine, not what else that contact granted.
  const project = (coreId: string, other: string | null): boolean => config.remote && (reach === 'group' || partners.some(remote => (remote.coreId === coreId || remote.ownerCoreId === coreId) && remote.projectId === other));
  return { ...config, projects: config.remote && reach !== 'project', remote: config.remote && (reach === 'group' || partners.length > 0), reach, machine, project };
}

/** The thread whose agent started this one, from the mark on its first prompt. */
function starterOf(thread: Thread): ThreadId | undefined {
  for (const part of thread.messages.find(message => message.role === 'user')?.parts ?? []) if (part.type === 'text' && part.startedBy) return part.startedBy.threadId;
  return undefined;
}

/** Whether `peer` is the session of a personal mochi and `self` a top-level thread of an active project outside drafts (the core's `over`). */
function residentOver(ctx: FakeContext, peer: Thread, self: Thread): boolean {
  if (!peer.agentSessionId || peer.archived || peer.parentThreadId || self.agentSessionId || self.parentThreadId || self.projectId === null) return false;
  if (!mochiWorksIn(ctx, self.projectId)) return false;
  const snapshot = ctx.agents.snapshot();
  const agentId = snapshot.sessions.find(session => session.id === peer.agentSessionId)?.agentId;
  const agent = snapshot.profiles.find(profile => profile.id === agentId);
  return agent !== undefined && agent.status !== 'archived' && !agent.builtin;
}

/** How `other` relates to `threadId`, worked out the way the real core's `Coordination.relation` does. */
function relationOf(ctx: FakeContext, threadId: ThreadId, other: AgentAddress): AgentRelation {
  if (other.coreId !== 'local' && other.coreId !== ctx.identity.coreId) return 'machine';
  const self = ctx.threads.get(threadId);
  const peer = ctx.threads.get(other.threadId);
  if (!self || !peer) return 'other-project';
  if (starterOf(self) === peer.id) return 'starter';
  if (starterOf(peer) === self.id) return 'started';
  if (self.parentThreadId === peer.id) return 'parent';
  if (peer.parentThreadId === self.id) return 'child';
  if (residentOver(ctx, peer, self)) return 'resident';
  return self.projectId === peer.projectId ? 'project' : 'other-project';
}

/**
 * As the core's `requests.ofThread`: what this thread asked, and on the
 * Contacts bot's thread what it forwarded and what it settled, oldest first.
 */
function fakeThreadRequests(ctx: FakeContext, threadId: ThreadId): ContactRequest[] {
  const state = fakeContacts(ctx);
  if (!state) return [];
  const self = ctx.identity.coreId;
  const bot = ctx.agents.builtinThread('contacts');
  const own = (request: ContactRequest) => request.direction === 'out' && request.from.coreId === self && request.from.threadId === threadId;
  const shown = (request: ContactRequest) => request.direction === 'out' ? request.forwardedAt !== undefined && !own(request) : request.decidedBy === 'bot';
  const at = (request: ContactRequest) => own(request) ? request.createdAt : request.direction === 'out' ? request.forwardedAt! : request.decidedAt ?? request.createdAt;
  return structuredClone(state.requests.filter(request => own(request) || (threadId === bot && shown(request))).sort((a, b) => at(a) - at(b)).slice(-50));
}

/** Tells the threads that show a request it moved: the one that asked, and the Contacts bot's. */
export function fakeRequestsChanged(ctx: FakeContext): void {
  const threads = new Set<string>();
  for (const request of fakeContacts(ctx)?.requests ?? []) if (request.direction === 'out' && request.from.coreId === ctx.identity.coreId) threads.add(request.from.threadId);
  const bot = ctx.agents.builtinThread('contacts');
  if (bot) threads.add(bot);
  for (const threadId of threads) ctx.emit('collaboration.changed', { threadId });
}

function coordinationView(ctx: FakeContext, threadId: ThreadId): CoordinationView {
  const config = coordinationConfig(ctx, threadId);
  const letters = ctx.letters.get(threadId) ?? [];
  const mine = (letter: AgentLetter) => letter.from.coreId === ctx.identity.coreId && letter.from.threadId === threadId;
  return {
    self: { coreId: ctx.identity.coreId, threadId },
    config: structuredClone(config),
    autoPaused: false,
    messages: structuredClone(letters).map(letter => ({ ...letter, relation: relationOf(ctx, threadId, mine(letter) ? letter.to : letter.from) })),
    sent: letters.filter(letter => letter.from.coreId === ctx.identity.coreId && letter.from.threadId === threadId && letter.createdAt > ctx.now() - 3_600_000).length,
    sendLimit: null,
    wakes: 0,
    wakeLimit: null,
    requests: fakeThreadRequests(ctx, threadId)
  };
}

/** A thread as other agents see it, with the fields the real core describes it by. */
export function fakeAgentContact(ctx: FakeContext, thread: Thread, coreId: string, machine: string): AgentContact {
  const config = coordinationConfig(ctx, thread.id);
  const project = ctx.projects.find(entry => entry.id === thread.projectId);
  return {
    coreId, threadId: thread.id, title: thread.title, machine, resources: config.resources, status: thread.status, mode: config.mode,
    ...(project ? { project: project.name } : {}), agent: `${thread.providerId}${thread.model ? ` ${thread.model}` : ''}`, branch: thread.branch, activeAt: thread.updatedAt,
    lastCompletedAt: thread.turns.findLast(turn => turn.status === 'done' && turn.finishedAt !== null)?.finishedAt ?? null,
    projectArchived: project?.archived === true, paused: config.paused
  };
}

function chatOf(thread: Thread): { id: string; role: Thread['messages'][number]['role']; at: number; text: string; tools: string[] }[] {
  return thread.messages.map(message => ({
    id: message.id, role: message.role, at: message.createdAt,
    text: message.parts.flatMap(part => part.type === 'text' && message.role !== 'system' ? [part.text] : []).join('\n'),
    tools: message.parts.flatMap(part => part.type === 'tool' ? [part.name] : [])
  }));
}

export function canReachLocal(ctx: FakeContext, source: string, target: string): boolean {
  return reachable(ctx, source).some(row => row.core === ctx && row.contact.threadId === target);
}

/** Every contact the thread may reach here and on trusted fake cores, with the core each lives on. */
function reachable(ctx: FakeContext, threadId: ThreadId): { contact: AgentContact; core: FakeContext }[] {
  const source = ctx.thread(threadId);
  const sourceConfig = scope(ctx, threadId);
  if (source.archived || sourceConfig.mode === 'off') return [];
  const found = [...ctx.threads.values()]
    .filter(thread => thread.id !== threadId && !thread.archived && coordinationConfig(ctx, thread.id).mode !== 'off' && (thread.projectId === source.projectId || sourceConfig.projects && coordinationConfig(ctx, thread.id).remote))
    .map(thread => ({ contact: fakeAgentContact(ctx, thread, ctx.identity.coreId, ctx.identity.name), core: ctx }));
  for (const peer of trusted(ctx)) {
    if (!sourceConfig.machine(peer.coreId)) continue;
    const target = cores.get(peer.coreId);
    if (!target || !trusts(target, ctx.identity.coreId)) continue;
    for (const thread of target.threads.values()) {
      const config = coordinationConfig(target, thread.id);
      if (!thread.archived && config.mode !== 'off' && config.remote && sourceConfig.project(peer.coreId, thread.projectId)) found.push({ contact: fakeAgentContact(target, thread, peer.coreId, peer.name), core: target });
    }
  }
  if (sourceConfig.remote) for (const { gateway, contact } of fakeContactRoutes(ctx)) {
    if (trusts(ctx, contact.coreId) || !sourceConfig.machine(contact.coreId)) continue;
    const target = cores.get(contact.coreId);
    if (!target) continue;
    for (const thread of target.threads.values()) {
      const config = coordinationConfig(target, thread.id);
      if (!thread.archived && config.mode !== 'off' && config.remote && sourceConfig.project(contact.coreId, thread.projectId) && openedTo(target, gateway, thread)) found.push({ contact: fakeAgentContact(target, thread, contact.coreId, contact.name), core: target });
    }
  }
  return found;
}

/** Fake delivery is immediate, but it still respects pauses and restores the owning project. A failed thread receives, as on the core. */
/** As the core's letter scopes: contact mail outside a shared project holds the thread before it is delivered. */
/** What the contact's trust or the owner lets through to this thread, as the core's gate decides. */
export function mailRoute(ctx: FakeContext, threadId: ThreadId, letter: AgentLetter): ReturnType<typeof contactMailRoute> {
  const state = fakeContacts(ctx);
  if (letter.contact && state?.flags?.some(flag => flag.status === 'open' && flag.letterId === letter.id && contactFlagNeedsOwner(flag))) return 'owner';
  const contact = letter.contact && state?.contacts.find(entry => entry.coreId === letter.contact!.coreId);
  return contactMailRoute(ctx, threadId, letter, contact ? contact.trusted : false);
}

function recordDelivery(ctx: FakeContext, threadId: ThreadId, letter: AgentLetter): void {
  if (letter.contact) {
    if (mailRoute(ctx, threadId, letter) === 'tool-free') holdContactMail(ctx, threadId, [letter.contact.name]);
    else recordContactDelivery(ctx, threadId);
  }
  letter.status = 'delivered';
  deliveredAt.set(letter, ctx.now());
}

/** Mail the owner was told about: the Contacts notice reads `contacts.get` again once per letter. */
const announced = new WeakSet<AgentLetter>();

function deliverPending(ctx: FakeContext, threadId: ThreadId): void {
  const thread = ctx.thread(threadId);
  const config = coordinationConfig(ctx, threadId);
  const fresh = (ctx.letters.get(threadId) ?? []).filter(letter => letter.status === 'received' && !announced.has(letter) && mailRoute(ctx, threadId, letter) === 'owner');
  for (const letter of fresh) announced.add(letter);
  if (fresh.length) ctx.emit('contacts.updated', {});
  if (thread.archived || config.mode === 'off' || config.paused || ['waiting', 'queued'].includes(thread.status)) return;
  for (const letter of ctx.letters.get(threadId) ?? []) {
    if (letter.status !== 'received' || letter.to.coreId !== ctx.identity.coreId || letter.to.threadId !== threadId) continue;
    const forwarding = deliveredFrom.get(letter);
    if (letter.expiresAt <= ctx.now()) {
      letter.status = 'expired';
      if (forwarding) {
        forwarding.canonical.status = 'expired';
        forwarding.source.emit('collaboration.changed', { threadId: forwarding.thread.id });
      }
      continue;
    }
    // As the core's `#ready`: mail held for the owner stays received until delivered or refused.
    if (mailRoute(ctx, threadId, letter) === 'owner') continue;
    if (letter.origin === 'contact') {
      recordDelivery(ctx, threadId, letter);
      ctx.emit('collaboration.changed', { threadId });
      continue;
    }
    const sender = forwarding?.source ?? cores.get(letter.from.coreId);
    const source = forwarding?.thread ?? sender?.threads.get(letter.from.threadId);
    if (!sender || !source) continue;
    const sourceConfig = scope(sender, source.id);
    if (sourceConfig.mode === 'off') continue;
    const sameProject = sender === ctx && source.projectId === thread.projectId;
    if (!sameProject && !(config.remote && (sender === ctx ? sourceConfig.projects : sourceConfig.machine(ctx.identity.coreId)))) continue;
    if (forwarding ? !forwarding.allowed() : sender !== ctx && !(trusts(ctx, sender.identity.coreId) && trusts(sender, ctx.identity.coreId))) continue;
    if (thread.projectId !== null && ctx.projects.find(project => project.id === thread.projectId)?.archived) archiveProject(ctx, thread.projectId, false);
    recordDelivery(ctx, threadId, letter);
    if (forwarding) forwarding.canonical.status = 'delivered';
    sender.emit('collaboration.changed', { threadId: source.id });
    ctx.emit('collaboration.changed', { threadId });
  }
}

export function coordinationMethods(ctx: FakeContext, archive: FakeMethods['threads.archive']) {
  const canReopen = (threadId: string) => archiveReach(
    ctx.thread(threadId), scope(ctx, threadId), id => coordinationConfig(ctx, id), id => ctx.remoteParentThreads.has(id),
  );
  return {
    'collaboration.get': async (params) => {
      const { threadId } = params;
      ctx.thread(threadId);
      return coordinationView(ctx, threadId);
    },
    'collaboration.configure': async (params) => {
      const { threadId, config } = params;
      const thread = ctx.thread(threadId);
      if (thread.archived) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'coordination requires an unarchived thread' });
      if (!['off', 'brief', 'team'].includes(config.mode) || typeof config.resources !== 'string' || config.resources.length > 500 || typeof config.remote !== 'boolean' || typeof config.paused !== 'boolean') {
        throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'config: expected mode, resources, remote and paused' });
      }
      ctx.coordination.set(threadId, { ...config, resources: config.resources.trim() });
      deliverPending(ctx, threadId);
      ctx.emit('collaboration.changed', { threadId });
      return coordinationView(ctx, threadId);
    },
    'collaboration.archived': async ({ threadId }) => archivedContacts([...ctx.threads.values()].filter(canReopen(threadId)), ctx.projects),
    'collaboration.unarchive': async ({ threadId, target }) => {
      if (typeof target !== 'string' || !target.trim()) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'target: expected a local thread id from boite threads --archived' });
      const thread = ctx.threads.get(target);
      if (!thread || !canReopen(threadId)(thread)) throw rejected('target: expected a reachable local Done or archived thread from boite threads --archived');
      return { id: (await archive({ threadId: target, archived: false })).id };
    },
    'collaboration.directory': async (params) => {
      const { threadId } = params;
      const source = ctx.thread(threadId);
      const sourceConfig = scope(ctx, threadId);
      if (source.archived || sourceConfig.mode === 'off') return { agents: [], unavailable: [] };
      const agents = [...ctx.threads.values()]
        .filter(thread => thread.id !== threadId && !thread.archived && (thread.projectId === source.projectId || sourceConfig.projects && coordinationConfig(ctx, thread.id).remote))
        .map(thread => fakeAgentContact(ctx, thread, ctx.identity.coreId, ctx.identity.name))
        .filter(agent => agent.mode !== 'off')
        .sort((a, b) => (b.activeAt ?? 0) - (a.activeAt ?? 0));
      const unavailable: string[] = [];
      for (const peer of trusted(ctx)) {
        if (!sourceConfig.machine(peer.coreId)) continue;
        const target = cores.get(peer.coreId);
        if (!target || !trusts(target, ctx.identity.coreId)) { unavailable.push(peer.name); continue; }
        for (const thread of target.threads.values()) {
          const config = coordinationConfig(target, thread.id);
          if (thread.archived || config.mode === 'off' || !config.remote || !sourceConfig.project(peer.coreId, thread.projectId)) continue;
          agents.push(fakeAgentContact(target, thread, peer.coreId, peer.name));
        }
      }
      for (const row of reachable(ctx, threadId)) if (!agents.some(agent => agent.coreId === row.contact.coreId && agent.threadId === row.contact.threadId)) agents.push(row.contact);
      return { agents, unavailable };
    },
    'collaboration.send': async (sent) => {
      const params = { ...sent, to: ownAddress(ctx, sent.to) };
      const source = ctx.thread(params.threadId);
      const config = scope(ctx, source.id);
      if (source.archived || config.mode === 'off' || config.paused) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'coordination is off or paused for this thread' });
      }
      const existing = ctx.letters.get(source.id)?.find(letter => letter.id === params.requestId);
      if (existing) {
        if (existing.text !== params.text.trim() || existing.to.coreId !== params.to.coreId || existing.to.threadId !== params.to.threadId || existing.replyTo !== (params.replyTo ?? null)) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'requestId already used for different content' });
        return structuredClone(existing);
      }
      if (!params.text.trim() || params.text.length > 4000) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'text: expected 1 to 4000 characters' });
      let destination = params.to.coreId === ctx.identity.coreId ? ctx : cores.get(params.to.coreId);
      const box = destination ? mailboxes.get(destination)?.find(row => row.id === params.to.threadId && row.contactId === ctx.identity.coreId) : undefined;
      const route = routeTo(ctx, params.to.coreId);
      if (box) {
        if (groupStamp(box.source, box.gateway) !== box.stamp || !fakeContacts(box.gateway)?.contacts.some(contact => contact.coreId === ctx.identity.coreId && contact.addedAt === box.contactAt)) throw rejected('route: contact or group permission revoked');
        destination = box.source;
      }
      const target = destination ? destination.threads.get(box?.threadId ?? params.to.threadId) : undefined;
      if (!target || target.archived || coordinationConfig(destination!, target.id).mode === 'off') {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'recipient is unavailable for coordination' });
      }
      // As the core: the machine's reach is named, with the command that asks the owner to open it.
      const own = coordinationConfig(ctx, source.id).remote;
      if (destination === ctx && target.projectId !== source.projectId && !(config.projects && coordinationConfig(ctx, target.id).remote)) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: own && !config.projects ? reachRefusal(config.reach, 'machine') : 'both threads must allow coordination across projects' });
      }
      if (destination !== ctx && own && !config.project(params.to.coreId, target.projectId)) throw new RpcFailure({ code: RpcErrorCode.Refused, message: reachRefusal(config.reach, 'group') });
      if (destination !== ctx && (!config.machine(params.to.coreId) || !coordinationConfig(destination!, target.id).remote || (!box && !route && (!trusts(ctx, params.to.coreId) || !trusts(destination!, ctx.identity.coreId))))) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'remote core is not trusted' });
      }
      const sender = route && !box
        ? contactSender(ctx, route.gateway, source.id, route.contact.coreId)
        : fakeAgentContact(ctx, source, ctx.identity.coreId, ctx.identity.name);
      if (route || box) {
        checkContactTier(ctx, source);
        contactStates.get(box?.gateway ?? route!.gateway)?.check(source);
        contactStates.get(destination!)?.check(source);
        if (!box && !canWrite(destination!, route!.gateway, target, sender.threadId)) throw rejected('letter.to: not a thread of a project opened to you');
      }
      const at = Math.max(nextMailTime(ctx, source.id), nextMailTime(destination!, target.id));
      const letter: AgentLetter = {
        id: params.requestId,
        from: fakeAgentContact(ctx, source, ctx.identity.coreId, ctx.identity.name),
        to: params.to,
        toTitle: target?.title ?? ctx.peers.get(params.to.coreId)?.name ?? params.to.threadId,
        toProject: destination!.projects.find(project => project.id === target.projectId)?.name,
        toMachine: destination!.identity.name,
        text: params.text.trim(),
        replyTo: params.replyTo ?? null,
        createdAt: at,
        expiresAt: at + 15 * 60_000,
        status: 'received',
        error: null
      };
      if (route) letter.contact = { coreId: route.contact.coreId, name: route.contact.name };
      let incoming = letter;
      let allowed: (() => boolean) | undefined;
      if (box) {
        incoming = { ...letter, to: { coreId: box.source.identity.coreId, threadId: target.id }, contact: { coreId: ctx.identity.coreId, name: fakeContacts(box.gateway)!.contacts.find(contact => contact.coreId === ctx.identity.coreId)!.name } };
        allowed = () => groupStamp(box.source, box.gateway) === box.stamp && !!fakeContacts(box.gateway)?.contacts.some(contact => contact.coreId === ctx.identity.coreId && contact.addedAt === box.contactAt);
      } else if (route) {
        const { gateway, contact } = route;
        const stamp = gateway === ctx ? null : groupStamp(ctx, gateway);
        const name = fakeContacts(destination!)!.contacts.find(contact => contact.coreId === gateway.identity.coreId)!.name;
        incoming = { ...letter, from: sender, contact: { coreId: gateway.identity.coreId, name } };
        allowed = () => (gateway === ctx || groupStamp(ctx, gateway) === stamp) && !!fakeContacts(gateway)?.contacts.some(entry => entry.coreId === contact.coreId && entry.addedAt === contact.addedAt) && canWrite(destination!, gateway, target, sender.threadId);
      }
      if (allowed) deliveredFrom.set(incoming, { source: ctx, thread: source, canonical: letter, allowed });
      ctx.letters.set(source.id, [...(ctx.letters.get(source.id) ?? []), letter]);
      ctx.emit('collaboration.changed', { threadId: source.id });
      destination!.letters.set(target.id, [...(destination!.letters.get(target.id) ?? []), incoming]);
      destination!.emit('collaboration.changed', { threadId: target.id });
      if (letter.contact) ctx.emit('contacts.updated', {});
      if (incoming.contact) destination!.emit('contacts.updated', {});
      deliverPending(destination!, target.id);
      return structuredClone(letter);
    },
    'collaboration.search': async (params) => {
      const words = [...new Set(params.query.toLowerCase().split(/\s+/).filter(word => word.length >= 2))];
      if (words.length === 0) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'query: expected at least one word of two characters or more' });
      // As the core's `is_in`: `cafe-creme` is in "un café crème".
      const flat = (text: string) => (foldSearch(text).match(/[\p{L}\p{N}]+/gu) ?? []).join(' ');
      const has = (text: string, word: string) => text.toLowerCase().includes(word) || (flat(word).length > 1 && flat(text).includes(flat(word)));
      const matches: AgentMatch[] = [];
      for (const { contact, core } of reachable(ctx, params.threadId)) {
        const fields = { title: contact.title, project: contact.project ?? '', branch: contact.branch ?? '', agent: contact.agent ?? '', resources: contact.resources } as const;
        const route = routeTo(ctx, core.identity.coreId);
        const canRead = core === ctx || (route ? openedTo(core, route.gateway, core.thread(contact.threadId), true) : reads(core, ctx.identity.coreId));
        const chat = canRead ? chatOf(core.thread(contact.threadId)).filter(entry => entry.role !== 'system').map(entry => entry.text) : [];
        const matched = new Set<AgentMatch['matched'][number]>();
        const chatWords: string[] = [];
        const all = words.every(word => {
          const hits = (Object.keys(fields) as (keyof typeof fields)[]).filter(field => has(fields[field], word));
          for (const hit of hits) matched.add(hit);
          const inChat = chat.some(text => has(text, word));
          if (inChat) chatWords.push(word);
          return hits.length > 0 || inChat;
        });
        if (!all) continue;
        if (chatWords.length > 0) matched.add('chat');
        const excerpts = chat.filter(text => chatWords[0] !== undefined && has(text, chatWords[0])).slice(-3).map(text => text.slice(0, 200));
        matches.push({ ...contact, matched: [...matched], excerpts });
      }
      return { matches, unavailable: [] };
    },
    'collaboration.read': async (asked) => {
      const params = { ...asked, target: ownAddress(ctx, asked.target) };
      // As the core: a thread reads its own tool output, whatever its coordination settings, and no other thread's.
      if (params.tool !== undefined) {
        if (params.target.coreId !== ctx.identity.coreId || params.target.threadId !== params.threadId) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'tool: a thread reads only its own tool output; another thread shows its text and tool names' });
        const message = ctx.thread(params.threadId).messages.find(item => item.id === params.entry);
        const part = message?.parts.find(item => item.type === 'tool' && item.toolId === params.tool);
        if (!message || part?.type !== 'tool') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `tool: ${params.tool} is not a tool call of entry ${params.entry}` });
        const output = part.output ?? '', offset = params.offset ?? 0;
        if (!Number.isSafeInteger(offset) || offset < 0 || offset > output.length) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `offset: expected 0 to ${output.length}, the length of that tool call's output` });
        return { contact: fakeAgentContact(ctx, ctx.thread(params.threadId), ctx.identity.coreId, ctx.identity.name), entries: [{ id: message.id, role: message.role, at: message.createdAt, ...transcriptStretch(output, offset, TRANSCRIPT_ENTRY_PAGE), tools: [part.name], length: output.length, offset }], more: false };
      }
      const found = reachable(ctx, params.threadId).find(entry => entry.contact.coreId === params.target.coreId && entry.contact.threadId === params.target.threadId);
      if (!found) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `target: ${params.target.threadId} is not a contact this thread may reach; see boite threads` });
      const route = routeTo(ctx, found.core.identity.coreId);
      if (found.core !== ctx && !(route ? openedTo(found.core, route.gateway, found.core.thread(found.contact.threadId), true) : reads(found.core, ctx.identity.coreId))) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'agents on this machine are not allowed to read conversations; enable their access in Machines on the destination' });
      const chat = chatOf(found.core.thread(found.contact.threadId));
      // As the core: one entry's text from an offset, or a page whose long entries name where the rest starts.
      if (params.entry === undefined && params.offset !== undefined) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'offset: expected a nonnegative integer beside entry' });
      if (params.entry !== undefined) {
        const entry = chat.find(item => item.id === params.entry);
        if (!entry) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `entry: ${params.entry} is not an entry of this thread` });
        const offset = params.offset ?? 0;
        if (!Number.isSafeInteger(offset) || offset < 0 || offset > entry.text.length) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `offset: expected 0 to ${entry.text.length}, the length of entry ${entry.id}` });
        const page = transcriptStretch(entry.text, offset, TRANSCRIPT_ENTRY_PAGE);
        return { contact: found.contact, entries: [{ ...entry, ...page, tools: [], length: entry.text.length, offset }], more: false };
      }
      const limit = params.limit ?? TRANSCRIPT_READ_ENTRIES;
      const entries = chat.filter(entry => (params.before === undefined || entry.at < params.before) && (entry.text.length > 0 || entry.tools.length > 0))
        .map(entry => {
          const page = transcriptStretch(entry.text, 0, TRANSCRIPT_ENTRY_TEXT);
          return page.next === undefined ? entry : { ...entry, ...page, length: entry.text.length };
        });
      return fitTranscript({ contact: found.contact, entries: entries.slice(-limit), more: entries.length > limit });
    },
    'collaboration.wait': async (params) => {
      ctx.thread(params.threadId);
      // Fake letters arrive delivered at once: nothing is ever left to wait for.
      return { letters: [] };
    },
    'collaboration.identity': async () => {
      return structuredClone(ctx.identity);
    },
    'collaboration.peers': async () => {
      return structuredClone([...ctx.peers.values()]);
    },
    'collaboration.check': async (params) => {
      const { coreId } = params;
      const peer = trusted(ctx).find(peer => peer.coreId === coreId);
      const target = cores.get(coreId);
      if (!peer || !target || !trusts(target, ctx.identity.coreId) || !peer.viaClient && target.identity.url !== peer.url) {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'machine is unreachable or mutual trust is missing' });
      }
      return { ok: true };
    },
    'collaboration.trust': async (params) => {
      const { peer } = params;
      let url: URL;
      try { url = new URL(peer.url); } catch { throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'peer.url: expected an HTTPS or loopback URL' }); }
      const loopback = url.protocol === 'http:' && ['127.0.0.1', '[::1]'].includes(url.hostname);
      if (url.username || url.password || url.search || url.hash || url.pathname !== '/' || (url.protocol !== 'https:' && !loopback)) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'peer.url: expected HTTPS origin, or numeric loopback HTTP' });
      if (!peer.coreId || !peer.publicKey || peer.coreId === ctx.identity.coreId) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'peer: expected another core public identity' });
      for (const field of ['readThreads', 'viaClient'] as const) if (peer[field] !== undefined && typeof peer[field] !== 'boolean') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `peer.${field}: expected a boolean` });
      const previous = ctx.peers.get(peer.coreId);
      const saved = { ...peer, readThreads: peer.readThreads ?? previous?.readThreads ?? false, viaClient: peer.viaClient ?? previous?.viaClient ?? false };
      ctx.peers.set(peer.coreId, structuredClone(saved));
      migratePeer(ctx, peer.coreId);
      return structuredClone(saved);
    },
    'collaboration.untrust': async (params) => {
      const { coreId } = params;
      ctx.peers.delete(coreId);
      ctx.groupReads.delete(coreId);
      return { ok: true };
    },
    'collaboration.bridge.register': async (params) => {
      if (!trusts(ctx, params.coreId)) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'coreId: expected a machine trusted for coordination' });
      if (typeof params.enabled !== 'boolean') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'enabled: expected a boolean' });
      // Fake cores already exchange messages directly in memory; no socket route is needed.
      return { ok: true };
    },
    'collaboration.bridge.forward': async (params) => {
      if (typeof params.body !== 'string' || new TextEncoder().encode(params.body).byteLength > 262144) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'body: expected at most 262144 bytes' });
      // Fake public identities have no signing keys. Only the simulated in-memory transport can authenticate them.
      return { status: 403, body: trusts(ctx, params.coreId) ? 'invalid signed message' : 'unknown peer', signature: '' };
    },
    'collaboration.bridge.reply': async (_params) => {
      throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'requestId: expected a request sent to this owner connection' });
    },
  } satisfies Partial<FakeMethods>;
}
