/** External correspondence retains its execution authority with the history that consumed it. */
import { contactToolRefusal, threadActive } from '@boite/contracts';
import {createHash} from 'node:crypto';
import {realpathSync} from 'node:fs';
import type {AgentLetter, HeldContactLetter} from '@boite/contracts';
import type {Core} from '../core.ts';
import {invalidParams, refused} from '../errors.ts';
import {withLoad} from '../threads/records.ts';
import type {AccessBinding} from './access-scopes.ts';
import {incomingContact} from './human-letters.ts';

/**
 * `peers` are every contact whose mail the history read; `holders` only those
 * whose mail came outside a shared project and holds it. Scopes saved before
 * `holders` existed hold through all their peers. `trusted` are the digests of
 * the letters still waiting when the owner trusted the history or delivered
 * them one by one; those letters, exactly as they were, no longer hold it.
 */
interface LetterScope {bindings: AccessBinding[]; legacy: boolean; peers: string[]; holders?: string[]; trustedAt?: number; trusted?: string[]; toolsHeld?: boolean}
type HistoryHold = { contactHold: { contacts: string[] } | null; contactToolsHeld: boolean };
const checkedHistory = new WeakMap<Core, Set<string>>();

/** The sender chooses a letter's id, so an approval covers its content too. */
function approval(letter: AgentLetter): string {
  return createHash('sha256').update(JSON.stringify([letter.id, letter.from.coreId, letter.from.threadId, letter.contact?.coreId ?? null, letter.origin ?? null, letter.text, letter.replyTo, letter.createdAt, letter.expiresAt])).digest('hex');
}

function storedScope(core: Core, threadId: string): LetterScope | null {
  const saved = core.journal.getSetting(`shared-file-letters:${threadId}`) as LetterScope | null;
  if (saved) return saved;
  let checked = checkedHistory.get(core);
  if (!checked) {checked = new Set(); checkedHistory.set(core, checked);}
  if (checked.has(threadId)) return null;
  checked.add(threadId);
  // Older cores delivered mail without a captured boundary. Never infer a new
  // grant for that history or silently resume its unrestricted native session.
  const rows = core.journal.db.query("SELECT DISTINCT json_extract(data,'$.contact.coreId') AS peer FROM coordination_letters WHERE thread_id=? AND direction='in' AND status IN ('delivered','uncertain') AND json_type(data,'$.contact.coreId')='text'").all(threadId) as {peer: string}[];
  if (!rows.length) return null;
  const scope: LetterScope = {bindings: [], legacy: true, peers: rows.map(r => r.peer), holders: rows.map(r => r.peer)};
  core.journal.setSetting(`shared-file-letters:${threadId}`, scope);
  core.sharedAccess.execution.reconcile();
  return scope;
}

/** The thread and the conversations whose history it continues, nearest first. */
function history(core: Core, threadId: string): string[] {
  const ids: string[] = [];
  let thread = core.journal.getThread(threadId);
  while (thread && !ids.includes(thread.id)) {
    ids.push(thread.id);
    // A remote job starts a fresh session with the remote task and its own
    // captured host grant/checkout. Its host parent supplies the account/profile,
    // never conversation history. Descendants still inherit this job's letters.
    if (core.sharedCompute.journal.worker(thread.id)) break;
    thread = thread.parentThreadId ? core.journal.getThread(thread.parentThreadId) : null;
  }
  return ids;
}

/**
 * Contact instructions do not confer authority to operate the owner's tools.
 * A thread holds them when it is the Contacts mochi, was started for a
 * contact, consumed contact mail the owner has not trusted since, or received
 * contact mail since its last turn. A relation alone holds nothing: the mail
 * it carries holds the history that reads it, and the owner's trust lifts that.
 */
export function assertContactTool(core: Core, threadId: string, method: string): void {
  const hold = contactToolHold(core, threadId);
  if (!hold) return;
  core.logs.warn(`${method} refused: ${hold.reason}`, {source: 'contacts', event: 'contacts.tool-refused', threadId, data: {method, holder: hold.threadId, reason: hold.kind, ...(hold.letterId ? {letterId: hold.letterId} : {})}});
  throw refused(contactToolRefusal(method), {threadId});
}

type ToolHold = {threadId: string; kind: 'contacts-mochi' | 'started-for-contact' | 'history' | 'recent-letter'; reason: string; letterId?: string};

/** Why this thread's history may not use the owner's tools, or null. */
function contactToolHold(core: Core, threadId: string): ToolHold | null {
  const bot = core.workforce.builtinThread('contacts');
  // A letter held for review can reach the agent well after its receipt. A notice of an ask this core ended itself
  // names no contact and holds none of a contact's words (`answers.ts`), so it holds no tool.
  const recent = core.journal.db.query(`WITH last_turn AS (
      SELECT coalesce(max(finished_at),0) AS at FROM turns WHERE thread_id=?1
    ) SELECT id FROM coordination_letters, last_turn
    WHERE thread_id=?1 AND direction='in' AND status IN ('received','delivered','uncertain')
      AND json_type(data,'$.contact')='object'
      AND (status <> 'received' OR json_extract(data,'$.expiresAt') > ?2)
      AND (created_at >= last_turn.at OR EXISTS (SELECT 1 FROM events
        WHERE thread_id=?1 AND ts >= last_turn.at AND type='coordination.status'
          AND json_extract(payload,'$.id')=coordination_letters.id
          AND json_extract(payload,'$.status') IN ('delivered','uncertain'))) LIMIT 1`);
  for (const id of history(core, threadId)) {
    const at = id === threadId ? 'this thread' : `its parent ${id}`;
    if (id === bot) return {threadId: id, kind: 'contacts-mochi', reason: `${at} is the Contacts mochi`};
    if (core.threads.spawns.startedForContact(id)) return {threadId: id, kind: 'started-for-contact', reason: `${at} was started for a contact`};
    if (contactToolsHeld(core, id)) return {threadId: id, kind: 'history', reason: `${at} read contact mail the owner has not trusted since`};
    const letter = recent.get(id, Date.now()) as {id: string} | null;
    if (letter) return {threadId: id, kind: 'recent-letter', reason: `${at} received contact letter ${letter.id} since its last turn`, letterId: letter.id};
  }
  return null;
}

/** Read old scopes and upgrade when a letter is newly admitted or the owner trusts the history. */
function contactToolsHeld(core: Core, threadId: string, scope = storedScope(core, threadId)): boolean {
  if (!scope) return false;
  if (scope.toolsHeld !== undefined) return scope.toolsHeld;
  if (scope.trustedAt === undefined) return scope.peers.length > 0;
  return core.journal.db.query(`SELECT 1 FROM coordination_letters
    WHERE thread_id=?1 AND direction='in' AND status IN ('delivered','uncertain')
      AND json_type(data,'$.contact')='object'
      AND (created_at > ?2 OR EXISTS (SELECT 1 FROM events
        WHERE thread_id=?1 AND ts > ?2 AND type='coordination.status'
          AND json_extract(payload,'$.id')=coordination_letters.id
          AND json_extract(payload,'$.status') IN ('delivered','uncertain'))) LIMIT 1`).get(threadId, scope.trustedAt) !== null;
}

/** Unexpired contact mail outside a shared project still in this thread's inbox, oldest first. */
function waitingMail(core: Core, threadId: string): AgentLetter[] {
  return (core.journal.db.query("SELECT data FROM coordination_letters WHERE thread_id=? AND direction='in' AND status='received' AND json_type(data,'$.sharedProjectId') IS NULL ORDER BY created_at").all(threadId) as {data: string}[])
    .map(row => JSON.parse(row.data) as AgentLetter).filter(letter => letter.contact && letter.expiresAt > Date.now());
}

/**
 * How this thread takes contact mail sent outside a shared project, which has
 * no boundary Boite can enforce. It is `cleared` once its contact is trusted,
 * the owner delivered that very letter, or the Contacts bot put the two
 * threads in touch, and `held` for the owner otherwise, unless the thread runs
 * tool-free, which reads it and holds its history instead. A relation's mail
 * was approved when the bot made it (by the owner too, for a contact not
 * trusted), so it sets no legacy hold. A letter the antivirus flagged is held
 * until the bot or the owner decides it, inside a shared project too.
 */
export function contactMailGate(core: Core, threadId: string): {cleared: (letter: AgentLetter) => boolean; held: (letter: AgentLetter) => boolean} {
  const thread = core.journal.getThread(threadId);
  const toolFree = thread !== null && core.providers.get(thread.providerId)?.protocol === 'echo' && thread.permissionMode === 'default';
  const approved = storedScope(core, threadId)?.trusted ?? [];
  const flagged = (letter: AgentLetter) => core.contacts.flags.holds(letter.id);
  // A routed contact answer names its request as its sender (`answers.ts`, `mailboxes.ts`): the relation that request made.
  const related = (letter: AgentLetter) => letter.origin === 'contact'
    ? core.contacts.relations.forRequest(letter.contact!.coreId, letter.from.threadId)?.local.threadId === threadId
    : core.contacts.reach.byRelation(threadId, letter.contact!.coreId, letter.from.threadId);
  const cleared = (letter: AgentLetter) => Boolean(letter.contact) && !letter.sharedProjectId && !flagged(letter)
    && (core.contacts.find(letter.contact!.coreId)?.trusted === true || approved.includes(approval(letter)) || related(letter));
  return {cleared, held: letter => Boolean(letter.contact) && (flagged(letter) || !letter.sharedProjectId && !toolFree && !cleared(letter))};
}

/** The contact mail every thread here holds for the owner, oldest first, at most 50; what the Contacts bot decides is its own. */
export function heldMail(core: Core): HeldContactLetter[] {
  const rows = core.journal.db.query("SELECT data FROM coordination_letters WHERE status='received' AND direction='in' AND json_type(data,'$.contact')='object' ORDER BY created_at").all() as {data: string}[];
  const held: HeldContactLetter[] = [], gates = new Map<string, ReturnType<typeof contactMailGate>>();
  for (const row of rows) {
    const letter = JSON.parse(row.data) as AgentLetter, threadId = letter.to.threadId;
    const thread = core.journal.getThread(threadId);
    if (letter.expiresAt <= Date.now() || !thread || thread.archived) continue;
    const gate = gates.get(threadId) ?? contactMailGate(core, threadId);
    gates.set(threadId, gate);
    if (!gate.held(letter) || !core.contacts.flags.forOwner(letter.id)) continue;
    const coreId = letter.contact!.coreId;
    held.push({id: letter.id, coreId, contact: core.contacts.find(coreId)?.name ?? letter.contact!.name, from: letter.from.title, threadId, thread: thread.title, text: letter.text, createdAt: letter.createdAt, expiresAt: letter.expiresAt});
    if (held.length === 50) break;
  }
  return held;
}

/**
 * The owner delivers one held letter (`heldMail`) to its thread, approving it
 * exactly as it is, or refuses it: its sender reads that it was refused.
 */
export function decideMail(core: Core, id: unknown, accept: unknown): {ok: true} {
  if (typeof id !== 'string' || id.length > 100) throw invalidParams('id: expected a letter id', {field: 'id'});
  if (typeof accept !== 'boolean') throw invalidParams('accept: expected a boolean', {field: 'accept'});
  const row = core.journal.db.query("SELECT data FROM coordination_letters WHERE id=? AND direction='in' AND status='received'").get(id) as {data: string} | null;
  const letter = row ? JSON.parse(row.data) as AgentLetter : null;
  if (!letter || letter.expiresAt <= Date.now() || !contactMailGate(core, letter.to.threadId).held(letter)) throw invalidParams('id: expected a contact letter waiting for the owner', {field: 'id'});
  core.contacts.flags.closeLetter(letter.id, accept);
  if (!accept) {
    core.coordination.refuseHeld(letter, 'Refused by the owner');
    return {ok: true};
  }
  const threadId = letter.to.threadId;
  const scope = storedScope(core, threadId) ?? {bindings: [], legacy: false, peers: []};
  // An approval lasts until its letter reached the agent: waiting, or queued for a provider turn that admits it again.
  const unread = core.journal.db.query("SELECT data FROM coordination_letters WHERE thread_id=? AND direction='in' AND status IN ('received','uncertain')").all(threadId) as {data: string}[];
  const live = new Set(unread.map(row => approval(JSON.parse(row.data) as AgentLetter)));
  core.journal.setSetting(`shared-file-letters:${threadId}`, {...scope, trusted: [...(scope.trusted ?? []).filter(digest => live.has(digest)), approval(letter)]});
  core.contacts.changed();
  core.coordination.resumeTrusted(threadId);
  return {ok: true};
}

/** A contact the owner now trusts: the threads holding its mail take it. */
export function releaseMail(core: Core, coreId: string): void {
  const rows = core.journal.db.query("SELECT DISTINCT thread_id FROM coordination_letters WHERE direction='in' AND status='received' AND json_extract(data,'$.contact.coreId')=?").all(coreId) as {thread_id: string}[];
  for (const row of rows) core.coordination.resumeTrusted(row.thread_id);
}

export function letterScope(core: Core, threadId: string): LetterScope {
  const bindings: AccessBinding[] = [], peers = new Set<string>(), holders = new Set<string>();
  let legacy = false;
  for (const id of history(core, threadId)) {
    const scope = storedScope(core, id);
    if (!scope) continue;
    legacy ||= scope.legacy;
    for (const peer of scope.peers) peers.add(peer);
    if (scope.legacy) for (const peer of scope.holders ?? scope.peers) holders.add(peer);
    for (const binding of scope.bindings) if (!bindings.some(b => b.job.sharedProjectId === binding.job.sharedProjectId && b.job.grantRevision === binding.job.grantRevision && b.checkoutPath === binding.checkoutPath)) bindings.push({...binding, threadId});
  }
  return {bindings, legacy, peers: [...peers], holders: [...holders]};
}

/**
 * The contacts whose unassociated mail holds this thread, by name, or null.
 * Such mail has no captured file authority, so every turn and tool is refused
 * until the owner trusts that history.
 */
export function contactHistoryHold(core: Core, threadId: string): HistoryHold {
  const holders = new Set<string>();
  let legacy = false, toolsHeld = false;
  for (const id of history(core, threadId)) {
    const scope = storedScope(core, id);
    if (!scope) continue;
    toolsHeld ||= contactToolsHeld(core, id, scope);
    if (scope.legacy) {
      legacy = true;
      for (const peer of scope.holders ?? scope.peers) holders.add(peer);
    }
  }
  const known = legacy ? core.contacts.peers() : [];
  return {
    contactHold: legacy ? { contacts: [...holders].map(coreId => known.find(peer => peer.coreId === coreId)?.name ?? coreId.slice(0, 8)) } : null,
    contactToolsHeld: toolsHeld,
  };
}

/**
 * The owner accepts the unassociated contact mail this thread's history
 * consumed. Associated mail keeps its captured bindings; a later unassociated
 * letter holds the thread again.
 */
export function trustLetters(core: Core, threadId: string): void {
  core.threads.require(threadId);
  const ids = history(core, threadId);
  const resumed: string[] = [];
  for (const id of ids) {
    const scope = storedScope(core, id);
    if (!scope) continue;
    if (!scope.legacy) {
      if (contactToolsHeld(core, id, scope)) core.journal.setSetting(`shared-file-letters:${id}`, { ...scope, toolsHeld: false });
      continue;
    }
    // A refused wake left the holders' letters waiting: the owner trusted them
    // too, not a letter that arrives later.
    const holders = scope.holders ?? scope.peers;
    const waiting = waitingMail(core, id);
    const trusted = waiting.map(approval).filter((digest, index) => scope.trusted?.includes(digest) || holders.includes(waiting[index]!.contact!.coreId));
    core.journal.setSetting(`shared-file-letters:${id}`, {...scope, legacy: false, holders: [], trustedAt: Date.now(), trusted, toolsHeld: false});
    // The hold may have refused a wake whose letters expired since: its pause ends all the same.
    resumed.push(id);
  }
  core.sharedAccess.execution.reconcile();
  announceHold(core, ids);
  for (const id of resumed) core.coordination.resumeTrusted(id);
}

/**
 * Every client's row and open view take the hold as it now stands, on these
 * threads and every descendant whose history walks through them. A remote
 * job's history stops at the job, so the walk does not enter one.
 */
function announceHold(core: Core, changed: string[]): void {
  const seen = new Set<string>();
  const queue = [...changed];
  for (let id = queue.shift(); id !== undefined; id = queue.shift()) {
    if (seen.has(id)) continue;
    seen.add(id);
    const thread = core.journal.getThread(id);
    if (thread) core.bus.emit('thread.updated', {...withLoad(core, thread), ...contactHistoryHold(core, id)});
    const children = core.journal.db.query('SELECT id FROM threads WHERE parent_thread_id=?').all(id) as {id: string}[];
    for (const child of children) if (!core.sharedCompute.journal.worker(child.id)) queue.push(child.id);
  }
}

/**
 * Called before wake, steer and hook delivery. Unsupported native sessions never see the letter.
 * `starting`: the thread is queued for the wake that carries these letters, which no provider runs yet,
 * so that wake is judged as the idle thread that queued it was; a refusal there would only queue it again.
 */
export function protectLetters(core: Core, threadId: string, letters: AgentLetter[], starting = false): void {
  // Core-formatted request answers still contain the contact's untrusted reason.
  const contactMail = letters.filter(l => l.contact);
  if (!contactMail.length) return;
  // A letter the owner trusted or delivered, or one from a trusted contact, carries no new authority.
  const gate = contactMailGate(core, threadId);
  const external = contactMail.filter(l => !gate.cleared(l));
  if (!external.length) {
    // Without a scope, a restart would read this delivered mail as an older core's history and hold the thread.
    const scope = storedScope(core, threadId) ?? {bindings: [], legacy: false, peers: [...new Set(contactMail.map(l => l.contact!.coreId))]};
    if (scope.toolsHeld !== true) {
      core.journal.setSetting(`shared-file-letters:${threadId}`, {...scope, toolsHeld: true} satisfies LetterScope);
      announceHold(core, [threadId]);
    }
    return;
  }
  if (external.some(gate.held)) throw refused('shared file policy: contact mail outside a shared project waits for the owner');
  const thread = core.threads.require(threadId);
  const protocol = core.providers.require(thread.providerId).protocol;
  if (!core.sharedAccess.execution.support(protocol, thread.providerId, thread.permissionMode).supported || protocol === 'echo' && thread.permissionMode !== 'default') throw refused('shared file policy: contact letter execution requires a protected provider route');
  const captured = core.sharedAccess.bound(threadId);
  const associations = captured ? [captured, ...(captured.additional ?? [])].map(b => b.job.sharedProjectId) : [];
  const busy = threadActive(thread.status) && !(starting && thread.status === 'queued');
  if (protocol !== 'echo' && busy
    && external.some(l => !l.sharedProjectId || !associations.includes(l.sharedProjectId))) {
    throw refused('shared file policy: new contact authority waits until the native turn is idle');
  }
  if (protocol !== 'echo' && !captured) {
    // An ordinary running session has unrestricted tools. Hold the letter until
    // that turn ends; it must never be steered into the old process.
    if (busy) throw refused('shared file policy: contact letter waits for protected native preparation after the local turn');
    core.threads.releaseAgent(threadId);
  }
  const before = JSON.stringify(contactHistoryHold(core, threadId));
  const scope = storedScope(core, threadId) ?? {bindings: [], legacy: false, peers: []};
  scope.holders ??= scope.legacy ? [...scope.peers] : [];
  for (const letter of external) {
    if (!scope.peers.includes(letter.contact!.coreId)) scope.peers.push(letter.contact!.coreId);
    if (!letter.sharedProjectId) {
      scope.legacy = true;
      if (!scope.holders.includes(letter.contact!.coreId)) scope.holders.push(letter.contact!.coreId);
      continue;
    }
    // This validates the current association and canonical sender, even on a resumed inbox.
    const peer = core.contacts.peers().find(p => p.coreId === letter.from.coreId);
    if (!peer) throw refused('letter.from: expected the current contact route');
    incomingContact(core, letter, peer);
    const shared = core.sharedProjects.require(letter.sharedProjectId), {local, index} = core.sharedProjects.endpoints(shared);
    core.sharedProjects.assertActive(shared);
    if (!scope.bindings.some(b => b.job.sharedProjectId === shared.id)) scope.bindings.push({
      job: {id: null, sharedProjectId: shared.id, grantRevision: shared.access[index].revision, source: letter.from.sharedThread!},
      checkoutPath: realpathSync(thread.cwd), threadId,
      actor: letter.origin === 'contact-human' ? {kind: 'human', project: letter.from.sharedThread!.project} : {kind: 'agent', project: letter.from.sharedThread!.project, threadId: letter.from.sharedThread!.threadId, address: letter.from.sharedThread!.address, agent: 'shared agent'},
    });
    // Source identities never come from a thread-id alias.
    if (thread.projectId !== local.projectId) throw refused('letter.to: expected the captured project');
  }
  core.journal.setSetting(`shared-file-letters:${threadId}`, {...scope, toolsHeld: true});
  core.sharedAccess.execution.reconcile();
  if (JSON.stringify(contactHistoryHold(core, threadId)) !== before) announceHold(core, [threadId]);
  core.sharedAccess.assertTurn(threadId);
}
