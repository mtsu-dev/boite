import { mergeWorkingChildren, rowAsks, threadSnoozed, threadState, workingChildren, type ProjectId, type ThreadId, type ThreadState, type ThreadSummary, type Timestamp, type WorkingChildren } from '@boite/contracts';
import { projectThread } from '../thread-rows';
import { lastActivity } from '../thread-order';

/**
 * What the lists, the counts and the search read of a conversation, as plain values. `row` is the live one, for what
 * draws it. Whatever moves while an agent works (its load, its progress, `updatedAt`) is left to the row: no list
 * reads it, so a tick asks nothing of them.
 */
export interface Glance {
  readonly row: ThreadSummary;
  readonly id: ThreadId;
  readonly projectId: ProjectId | null;
  readonly parentThreadId: ThreadId | null;
  readonly parentIsBot: boolean;
  readonly agentSessionId: string | null;
  readonly archived: boolean;
  readonly doneAt: Timestamp | null;
  readonly incognito: boolean;
  /** A council's salon, which has no turn of its own to answer. */
  readonly council: boolean;
  readonly snoozedUntil: Timestamp | null;
  readonly pinned: boolean;
  readonly unread: boolean;
  /** When the user last spoke in it. */
  readonly at: Timestamp;
  /** Its own state, before its helpers and the requests held for it. */
  readonly state: ThreadState | null;
  /** The state every list says of it: its own, its helpers' and the requests held for it. Null at rest. */
  readonly listed: ThreadState | null;
  /** Helpers another machine runs for it. */
  readonly remote: boolean;
}

export function glanceAt(row: ThreadSummary): Glance {
  const state = threadState(row);
  return {
    row, id: row.id, projectId: row.projectId, parentThreadId: row.parentThreadId ?? null, parentIsBot: row.parentIsBot === true,
    agentSessionId: row.agentSessionId ?? null, archived: row.archived, doneAt: row.doneAt ?? null, incognito: row.incognito === true, council: !!row.councilId,
    snoozedUntil: threadSnoozed(row) ? row.snoozedUntil! : null, pinned: row.pinned, unread: row.unread, at: lastActivity(row),
    state, listed: state, remote: row.remoteSubagents != null,
  };
}

const KEYS = Object.keys(glanceAt({} as ThreadSummary)) as (keyof Glance)[];

/** Rows read together: a change in one reads its run again, not the whole list. */
const RUN = 64;

export class Run {
  #held: Glance[] = [];
  readonly glances: Glance[] = $derived.by(() => {
    let moved = this.#held.length === 0;
    const next = this.rows.map((row, index) => {
      const glance = glanceAt(row), held = this.#held[index];
      if (held && KEYS.every(key => held[key] === glance[key])) return held;
      moved = true;
      return glance;
    });
    return moved ? this.#held = next : this.#held;
  });
  constructor(readonly rows: readonly ThreadSummary[]) {}
}

/** The live project conversations, and apart those put off until later, soonest back first: they leave the lists until the core brings them back. */
export function glancesByProject(glances: readonly Glance[]): { groups: Map<ProjectId, Glance[]>; snoozed: Map<ProjectId, Glance[]> } {
  const groups = new Map<ProjectId, Glance[]>();
  const snoozed = new Map<ProjectId, Glance[]>();
  const bots = new Map(glances.filter(glance => glance.agentSessionId !== null).map(glance => [glance.id, glance]));
  for (const glance of glances) {
    // An incognito conversation stays off the lists: it lives on its own screen only.
    if (glance.archived || glance.incognito || !projectThread(glance, bots.get(glance.parentThreadId ?? ''))) continue;
    const into = glance.snoozedUntil === null ? groups : snoozed;
    const group = into.get(glance.projectId!);
    if (group) group.push(glance);
    else into.set(glance.projectId!, [glance]);
  }
  for (const group of snoozed.values()) group.sort((a, b) => a.snoozedUntil! - b.snoozedUntil!);
  return { groups, snoozed };
}

type ByProject = ReturnType<typeof glancesByProject>;

/** One project's rows, the same array while none of them moved: a card is not sorted again for another's conversation. */
class ProjectRows {
  #held: Record<keyof ByProject, readonly Glance[]> = { groups: [], snoozed: [] };
  readonly groups = $derived.by(() => this.#read('groups'));
  readonly snoozed = $derived.by(() => this.#read('snoozed'));
  constructor(private readonly id: ProjectId, private readonly all: () => ByProject) {}

  #read(kind: keyof ByProject): readonly Glance[] {
    const held = this.#held[kind], next = this.all()[kind].get(this.id) ?? [];
    return next.length === held.length && next.every((glance, at) => glance === held[at]) ? held : this.#held[kind] = next;
  }
}

interface Source {
  threads(): readonly ThreadSummary[];
  hasRequest(kind: 'question' | 'permission', threadId: ThreadId): boolean;
}

/**
 * The thread list of one machine, read once for everyone. The rows are deep `$state` objects, one signal per field: every
 * list, count and search that went over them again paid for each read, 7,000 rows long.
 */
export class Glances {
  constructor(private readonly source: Source) {}

  #held: Run[] = [];
  readonly runs: readonly Run[] = $derived.by(() => this.#cut([...this.source.threads()]));
  readonly #own: readonly Glance[] = $derived(this.runs.flatMap(run => run.glances));
  readonly working = $derived(workingChildren(this.#own.filter(glance => glance.state !== null).map(glance => glance.row)));
  #listed = new WeakMap<Glance, Glance>();
  /** Every conversation with the state the lists say of it, the same object while neither moves. */
  readonly all: readonly Glance[] = $derived.by(() => {
    const { working, source } = this;
    return this.#own.map(own => {
      const { id, row } = own;
      if (!own.remote && !working.has(id) && !source.hasRequest('question', id) && !source.hasRequest('permission', id)) return own;
      const listed = threadState(row, rowAsks({ subagents: () => this.subagents(id, row.remoteSubagents), hasRequest: source.hasRequest }, id));
      if (listed === own.listed) return own;
      let glance = this.#listed.get(own);
      if (glance?.listed !== listed) this.#listed.set(own, glance = { ...own, listed });
      return glance;
    });
  });
  readonly #byId = $derived(new Map(this.all.map(glance => [glance.id, glance])));
  readonly #byProject = $derived(glancesByProject(this.all));
  #heldProjects = new Map<ProjectId, ProjectRows>();
  /** The projects that hold a conversation: the same map while they stay the same ones. */
  readonly #projects = $derived.by(() => {
    const { groups, snoozed } = this.#byProject, ids = new Set([...groups.keys(), ...snoozed.keys()]), held = this.#heldProjects;
    if (ids.size === held.size && [...ids].every(id => held.has(id))) return held;
    return this.#heldProjects = new Map([...ids].map(id => [id, held.get(id) ?? new ProjectRows(id, () => this.#byProject)]));
  });
  readonly unread = $derived(this.all.filter(glance => glance.unread).length);
  readonly #children = $derived.by(() => {
    const children = new Map<ThreadId, Glance[]>();
    for (const glance of this.all) {
      if (glance.parentThreadId === null || glance.archived) continue;
      const held = children.get(glance.parentThreadId);
      if (held) held.push(glance);
      else children.set(glance.parentThreadId, [glance]);
    }
    return children;
  });

  of(threadId: ThreadId): Glance | undefined { return this.#byId.get(threadId); }

  /** A project's listed conversations. */
  listedIn(projectId: ProjectId): readonly Glance[] { return this.#projects.get(projectId)?.groups ?? []; }
  /** Those put off until later, soonest back first. */
  snoozedIn(projectId: ProjectId): readonly Glance[] { return this.#projects.get(projectId)?.snoozed ?? []; }

  /** The conversations it handed work to, archived ones left out. */
  childrenOf(threadId: ThreadId): readonly Glance[] { return this.#children.get(threadId) ?? []; }

  subagents(threadId: ThreadId, remote: WorkingChildren | null | undefined): WorkingChildren | null {
    return mergeWorkingChildren(this.working.get(threadId) ?? null, remote ?? null);
  }

  /** The conversations a count or Activity can speak of: those that are not at rest, and the ones their helpers report to. */
  readonly awake: readonly Glance[] = $derived.by(() => {
    const parents = new Set(this.all.filter(glance => glance.listed !== null).map(glance => glance.parentThreadId));
    return this.all.filter(glance => glance.listed !== null || parents.has(glance.id));
  });
  readonly #awakeByProject = $derived(glancesByProject(this.awake).groups);
  /** Those of one project, as its card lists them. */
  awakeIn(projectId: ProjectId): readonly Glance[] { return this.#awakeByProject.get(projectId) ?? []; }

  /** The runs already read stay as they are where the list still holds the same rows. */
  #cut(rows: readonly ThreadSummary[]): Run[] {
    const held = new Map(this.#held.filter(run => run.rows.length > RUN / 2).map(run => [run.rows[0]!, run]));
    const runs: Run[] = [];
    let loose: ThreadSummary[] = [];
    const close = () => {
      for (let from = 0; from < loose.length; from += RUN) runs.push(new Run(loose.slice(from, from + RUN)));
      loose = [];
    };
    for (let at = 0; at < rows.length;) {
      const run = held.get(rows[at]!);
      if (run?.rows.every((row, index) => rows[at + index] === row)) {
        close();
        runs.push(run);
        at += run.rows.length;
      } else loose.push(rows[at++]!);
    }
    close();
    return this.#held = runs;
  }
}
