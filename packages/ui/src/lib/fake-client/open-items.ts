/**
 * A mochi's open list and its nightly tidy's notes, as the core answers them
 * (`agents/open-items.ts`, `agents/tidy.ts`): the same line format, caps and
 * refusals, shared through `changeOpenItems`. The fake keeps OPEN.md and the
 * archive's lines in memory; it runs no tidy, so its notes stay empty.
 */
import { AGENT_OPEN_DUE_REFUSAL, changeOpenItems, parseOpenItems, type AgentOpenChange, type AgentOpenState, type RpcParams, type RpcResult } from '@boite/contracts';

const ID_LETTERS = 'abcdefghjkmnpqrstuvwxyz23456789';
const today = (): string => new Date().toISOString().slice(0, 10);
type OpenMethod = 'agents.open.list' | 'agents.open.add' | 'agents.open.update' | 'agents.open.close' | 'agents.tidy.notes' | 'agents.tidy.run' | 'agents.tidy.undo';

export class FakeOpenItems {
  readonly #files = new Map<string, string>();
  readonly #archives = new Map<string, string[]>();
  readonly #folder: (agentId: string) => string;
  readonly #refuse: (message: string) => never;
  readonly #ownerOf: (threadId: string) => string | null;
  /** Whether the mochi's settings let it tidy: `autoMemory` and `nightlyTidy` both on. */
  readonly #tidies: (agentId: string) => boolean;
  constructor(folder: (agentId: string) => string, refuse: (message: string) => never, ownerOf: (threadId: string) => string | null, tidies: (agentId: string) => boolean) {
    this.#folder = folder;
    this.#refuse = refuse;
    this.#ownerOf = ownerOf;
    this.#tidies = tidies;
  }

  /** FakeAgents' handlers for these methods, each for the mochi the call names. The fake runs no tidy: no note, nothing to undo. */
  readonly handlers: { [M in OpenMethod]: (params: RpcParams<M>) => RpcResult<M> } = {
    'agents.open.list': p => this.list(this.#mochiOf(p), p.waiting === true),
    'agents.open.add': p => this.add(this.#mochiOf(p), p),
    'agents.open.update': p => this.update(this.#mochiOf(p), p),
    'agents.open.close': p => this.close(this.#mochiOf(p), p),
    'agents.tidy.notes': p => ({ enabled: this.#tidies(this.#mochiOf(p)), running: false, notes: [] }),
    'agents.tidy.run': () => this.#refuse('the in-memory client runs no nightly tidy'),
    'agents.tidy.undo': () => this.#refuse('no tidy to undo: boite mochi tidy lists them'),
  };

  /** The mochi a call names: the owner's agentId, or the one whose thread calls, which acts for itself only (`namedMochi`). */
  #mochiOf(p: { threadId?: string; agentId?: string }): string {
    if (p.threadId === undefined) return p.agentId ?? this.#refuse('agentId: expected an agent, or the thread of one');
    const owner = this.#ownerOf(p.threadId) ?? this.#refuse(`threadId: this conversation, ${p.threadId}, is not a mochi's: only a mochi does this, or the user in Boite`);
    if (p.agentId !== undefined && p.agentId !== owner) this.#refuse('agentId: an agent acts for itself only');
    return owner;
  }

  #path(agentId: string): string { return `${this.#folder(agentId)}/OPEN.md`; }

  /** The archive's lines, which `boite mochi recall` searches as older notes. */
  archived(agentId: string): readonly string[] { return this.#archives.get(agentId) ?? []; }

  /** Its open list as the file holds it, or undefined while it has none: what a move counts and carries. */
  file(agentId: string): string | undefined { return this.#files.get(agentId); }

  /** A moved mochi's open list and archive, written whole on the machine it reaches. */
  adopt(agentId: string, file: string | undefined, archived: readonly string[]): void {
    if (file !== undefined) this.#files.set(agentId, file);
    if (archived.length) this.#archives.set(agentId, [...archived]);
  }

  #change(agentId: string, change: AgentOpenChange) {
    const changed = changeOpenItems(this.#files.get(agentId) ?? '', change, today(), this.#path(agentId));
    if ('refused' in changed) this.#refuse(changed.refused);
    this.#files.set(agentId, changed.file);
    if (changed.archived) this.#archives.set(agentId, [...this.archived(agentId), changed.archived]);
    return changed;
  }

  #newId(agentId: string): string {
    const used = new Set([...parseOpenItems(this.#files.get(agentId) ?? '').map(item => item.id), ...this.archived(agentId).flatMap(line => /\[([a-z0-9]{3,12})\]/.exec(line)?.[1] ?? [])]);
    for (;;) {
      const id = Array.from({ length: 4 }, () => ID_LETTERS[Math.floor(Math.random() * ID_LETTERS.length)]).join('');
      if (!used.has(id)) return id;
    }
  }

  #state(waits: unknown): AgentOpenState | null {
    if (waits === undefined || waits === null) return null;
    if (waits === 'user') return 'waits user';
    if (waits === 'other') return 'waits other';
    return this.#refuse('waits: expected user or other');
  }

  /** A due day as the core takes it: a string it checks is a calendar day, or `null` clearing it on an update. */
  #due(due: unknown, clears: boolean): string | null {
    if (due === null && clears) return null;
    return typeof due === 'string' ? due.trim() : this.#refuse(AGENT_OPEN_DUE_REFUSAL);
  }

  list(agentId: string, waiting = false): RpcResult<'agents.open.list'> {
    const file = this.#files.get(agentId);
    const items = parseOpenItems(file ?? '');
    const forUser = items.filter(item => item.state === 'waits user');
    return { path: this.#path(agentId), exists: file !== undefined, items: waiting ? forUser : items, count: items.length, waiting: forUser.length };
  }

  add(agentId: string, params: RpcParams<'agents.open.add'>): RpcResult<'agents.open.add'> {
    const changed = this.#change(agentId, {
      kind: 'add', id: this.#newId(agentId), state: this.#state(params.waits) ?? 'doing', text: params.text,
      ...(params.due === undefined ? {} : { due: this.#due(params.due, false)! }),
      ...(params.blockedBy === undefined ? {} : { blockedBy: params.blockedBy }), ...(params.see === undefined ? {} : { see: params.see }),
    });
    return { item: changed.item, path: this.#path(agentId), count: parseOpenItems(changed.file).length };
  }

  update(agentId: string, params: RpcParams<'agents.open.update'>): RpcResult<'agents.open.update'> {
    if (params.text === undefined && params.waits === undefined && params.due === undefined && params.blockedBy === undefined && params.see === undefined) this.#refuse('agents.open.update: give the new text, waits, due, blockedBy or see');
    const changed = this.#change(agentId, {
      kind: 'update', id: params.id,
      ...(params.text === undefined ? {} : { text: params.text }),
      ...(params.waits === undefined ? {} : { state: this.#state(params.waits) ?? 'doing' }),
      ...(params.due === undefined ? {} : { due: this.#due(params.due, true) }),
      ...(params.blockedBy === undefined ? {} : { blockedBy: params.blockedBy }),
      ...(params.see === undefined ? {} : { see: params.see }),
    });
    return { item: changed.item, path: this.#path(agentId) };
  }

  close(agentId: string, params: RpcParams<'agents.open.close'>): RpcResult<'agents.open.close'> {
    const changed = this.#change(agentId, { kind: 'close', id: params.id, ...(params.reason?.trim() ? { reason: params.reason } : {}) });
    return { item: changed.item, archive: `${this.#folder(agentId)}/memories-archive.md`, count: parseOpenItems(changed.file).length };
  }

  forget(agentId: string): void { this.#files.delete(agentId); this.#archives.delete(agentId); }
}
