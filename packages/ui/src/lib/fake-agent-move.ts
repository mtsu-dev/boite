import { MOVE_BRAIN_MAX, WORK_FOLDER_COUNT_MAX, moveThreadTitles, type AgentBrain, type AgentMergeInfo, type AgentMovePreview, type AgentRecord, type AgentRoutine, type WorkFolderCount } from '@boite/contracts';
import { DATA_DIR } from './fake-client/shared';

/** What the fake seeds in a mochi's work folder: files only, no folder or link. */
export interface FakeWorkFolder { files: number; bytes: number }

/** One look's bound on the entries it reads, shared by every work folder of that look (the core's `countBudget`). */
export interface FakeCountBudget { left: number }
export const fakeCountBudget = (): FakeCountBudget => ({ left: WORK_FOLDER_COUNT_MAX });

/**
 * A work folder counted as the core's `countWorkFolder` counts it: null when it
 * holds nothing; past what the budget has left, the files it read and their
 * share of the size, with `more`. The fake's folders hold files of one size.
 */
export function fakeWorkFolderCount(folder: FakeWorkFolder | undefined, budget: FakeCountBudget): WorkFolderCount | null {
  if (folder === undefined || folder.files === 0) return null;
  const files = Math.min(folder.files, budget.left);
  budget.left -= files;
  if (files === 0) return { files: 0, bytes: 0, more: true };
  return files === folder.files ? { files, bytes: folder.bytes, more: false } : { files, bytes: Math.floor(folder.bytes * files / folder.files), more: true };
}

const byCreation = (a: AgentRecord, b: AgentRecord) => a.createdAt - b.createdAt || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);

/**
 * The fake core's work folders, by mochi: where its thread runs (the thread's
 * cwd in `fake-client/threads.ts`) and what each holds, which a test seeds.
 * They stay where they are when a mochi moves or merges.
 */
export class FakeWorkFolders {
  readonly #held = new Map<string, FakeWorkFolder>();

  seed(agentId: string, folder: FakeWorkFolder): void { this.#held.set(agentId, { ...folder }); }

  /** Its path, and what it holds within what the look has left to read. */
  read(agentId: string, budget: FakeCountBudget): { path: string; work: WorkFolderCount | null } {
    return { path: `${DATA_DIR}/agent-workspaces/${agentId}/agent-${agentId}`, work: fakeWorkFolderCount(this.#held.get(agentId), budget) };
  }

  /** What the move window reads: the folder, null when it holds nothing, and its routines that run a command, disabled ones too, in the order they were made. */
  left(agentId: string, routines: Iterable<AgentRoutine>): Pick<FakeMoveSource, 'workFolder' | 'checks'> {
    const { path, work } = this.read(agentId, fakeCountBudget());
    return {
      workFolder: work === null ? null : { path, ...work },
      checks: [...routines].filter(routine => routine.agentId === agentId && routine.check?.trim()).sort(byCreation).map(routine => routine.name),
    };
  }
}

/** What the fake `agents.move.preview` reads of one mochi (`fake-agents.ts`). */
export interface FakeMoveSource {
  brain: AgentBrain;
  /** Its notebooks' texts. */
  books: string[];
  /** Its open list file, undefined when it has none. */
  open: string | undefined;
  /** The archive of its closed items. */
  archived: readonly string[];
  openItems: number;
  triggers: number;
  mailboxes: number;
  remote: number;
  connectors: number;
  /** Threads on its desk: followed, started or entrusted. */
  desk: ReadonlyMap<string, string>;
  grants: number;
  merge: AgentMergeInfo | null;
  /** Its work folder, which stays here, and what it holds; null when it holds nothing. */
  workFolder: (WorkFolderCount & { path: string }) | null;
  /** The names of its routines that run a command, in the order they were made. */
  checks: string[];
  /** Why it cannot move now (archived), as the core's preview says it; its brain is then not counted. */
  problem: string | null;
}

/**
 * The core's `agents.move.preview`, which writes nothing: its brain counted
 * by kind (`AGENTS.md`, `MEMORY.md`, the archive of closed items, its
 * notebooks and its open list) and what stays here. The fake keeps no
 * skill, run checkpoint, other file, decision book or conversation excerpt,
 * and no file past a cap or with a name a system refuses: those count zero,
 * and `problem` says only that an archived mochi does not move.
 */
export function fakeMovePreview(source: FakeMoveSource): AgentMovePreview {
  const encoder = new TextEncoder();
  const { brain, books, open, archived, merge } = source;
  const texts = [brain.instructions, brain.memory, ...(archived.length ? [archived.join('\n')] : []), ...books, ...(open === undefined ? [] : [open])];
  // A merge whose undo waits only for the mochi to be free may still be undone here: the move ends that.
  const undoable = merge !== null && (merge.undo === null || merge.undo === 'busy');
  const counted = source.problem === null;
  return {
    brain: counted
      ? { files: texts.length, bytes: texts.reduce((sum, text) => sum + encoder.encode(text).length, 0), notebooks: books.length, skills: 0, openItems: source.openItems, runs: 0, others: 0 }
      : { files: 0, bytes: 0, notebooks: 0, skills: 0, openItems: 0, runs: 0, others: 0 },
    threadTitles: moveThreadTitles(source.desk.values()),
    plain: !counted || fakePlain(books.length, open),
    left: {
      triggers: source.triggers, mailboxes: source.mailboxes, remote: source.remote, connectors: source.connectors, decisions: 0, threads: source.desk.size, grants: source.grants,
      picture: false, merged: undoable ? merge.from.map(old => old.name) : [], messages: 0,
      ...(source.workFolder === null ? {} : { workFolder: { ...source.workFolder } }), checks: [...source.checks],
    },
    problem: source.problem,
  };
}

/** Whether a fake brain holds only memory and rules, which a target without `features.botMoveBrain` takes whole (the core's `plainBrain`). */
export function fakePlain(notebooks: number, open: string | undefined): boolean {
  return notebooks === 0 && open === undefined;
}

/**
 * Why a target without `features.botMoveBrain` (`machine`) refuses this mochi's
 * brain, as the core does before anything moves (`agents/move.ts`), or null: a
 * brain with more than memory and rules, or those past `MOVE_BRAIN_MAX` bytes in
 * UTF-8, counted file by file in the order the core reads them. The fake keeps
 * no memory archive.
 */
export function fakeOlderTargetRefusal(name: string, brain: AgentBrain, notebooks: number, open: string | undefined, machine: string): string | null {
  if (!fakePlain(notebooks, open)) {
    return `agents.move: update Boite on ${machine} to move ${name} there: its brain holds more than its memory and rules (notebooks, skills, its open list or other files), which that version would leave behind; the mochi stays here`;
  }
  const encoder = new TextEncoder();
  let weight = 0;
  for (const [file, text] of [['AGENTS.md', brain.instructions], ['MEMORY.md', brain.memory]] as const) {
    weight += encoder.encode(text).length;
    if (weight > MOVE_BRAIN_MAX) return `agents.move: brain.${file}: ${name}'s brain files come to more than the ${MOVE_BRAIN_MAX} bytes ${machine} takes; update Boite there, or shorten ${brain.path}/${file} first`;
  }
  return null;
}
