import { MOVE_BRAIN_MAX, type AgentBrain, type AgentMergeInfo, type AgentMovePreview } from '@boite/contracts';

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
  connectors: number;
  /** Threads on its desk: followed, started or entrusted. */
  threads: number;
  grants: number;
  merge: AgentMergeInfo | null;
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
  const undoable = merge !== null && (merge.undo === null || merge.undo === 'busy' || merge.undo === 'team-full');
  const counted = source.problem === null;
  return {
    brain: counted
      ? { files: texts.length, bytes: texts.reduce((sum, text) => sum + encoder.encode(text).length, 0), notebooks: books.length, skills: 0, openItems: source.openItems, runs: 0, others: 0 }
      : { files: 0, bytes: 0, notebooks: 0, skills: 0, openItems: 0, runs: 0, others: 0 },
    plain: !counted || fakePlain(books.length, open),
    left: {
      triggers: source.triggers, mailboxes: source.mailboxes, connectors: source.connectors, decisions: 0, threads: source.threads, grants: source.grants,
      picture: false, merged: undoable ? merge.from.map(old => old.name) : [], messages: 0,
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
