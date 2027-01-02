import type { AgentProfile, Project, ThreadId, ThreadSummary } from '@boite/contracts';
import type { Machine } from './workspace.svelte';
import { projectName, threadTitle } from './format';
import { BOTS_SECTION, threadGroup, type PaletteItem } from './palette';
import { fill, strings } from './strings';
import { SearchText, type FieldName } from './palette-search';
import { botWork } from './thread-rows';
import { Glances, type Glance, type Run } from './store/glances.svelte';
import { feedOperation, feedQuestion } from './activity-feed';
import { agentDirectory } from './agent-directory.svelte';

/** What a row or a heading draws beside its words: the thread, its project, its machine. */
export interface Place {
  machine: Machine;
  project: Project | null;
  thread: ThreadSummary | null;
  /** A bot's thread: its picture leads the row. */
  bot?: Pick<AgentProfile, 'id' | 'name' | 'avatar'> | null;
  /** A subagent's parent thread title: the row says whose helper it is. */
  parent?: string | null;
}

/** A thread as the palette lists it, under the heading of its state (lib/palette.ts), a bot's under Bots. */
export interface ThreadItem extends PaletteItem { glance: Glance }

/** The texts of all the conversations of one project, model and state: the ones that weigh more than their own branch, then the rest. */
interface Shared { before: SearchText[]; after: SearchText[] }

/** The conversations of one run of rows, as the palette lists and finds them. A row that changes has its own run read again. */
class RunThreads {
  constructor(private readonly run: Run, private readonly search: ThreadSearch) {}

  readonly items: readonly ThreadItem[] = $derived.by(() => this.run.glances.flatMap((glance, index) => this.#item(glance, index) ?? []));
  /** What a query finds each by: read at the first letter, or a little before it (`ThreadSearch.prepare`). */
  readonly texts = $derived.by(() => {
    const shared = new Map<string, Shared>();
    return this.run.glances.map(glance => this.search.textsOf(glance, shared));
  });

  #item(glance: Glance, index: number): ThreadItem | null {
    const { search } = this, { store } = search.machine;
    const section = search.sectionOf(glance);
    if (section === null) return null;
    const texts = () => this.texts[index]!;
    return {
      get id() { return `thread:${store.threadKey(glance.id)}`; },
      get label() { return texts()[0]!.text; },
      get fields() { return texts(); },
      kind: 'thread', section, at: glance.at, glance, place: () => search.place(glance),
    };
  }
}

/** The conversations of one machine in the palette: the ones its lists hold, then those done and archived, read when it opens. */
export class ThreadSearch {
  constructor(readonly machine: Machine, private readonly from: { shelved(): readonly ThreadSummary[]; several(): boolean }) {}

  readonly #shelved = new Glances({
    threads: () => this.from.shelved().filter(thread => !this.machine.store.glances.of(thread.id)),
    hasRequest: () => false,
  });
  readonly #read = new WeakMap<Run, RunThreads>();
  readonly #runs = $derived.by(() => [...this.machine.store.glances.runs, ...this.#shelved.runs].map(run => {
    const read = this.#read.get(run) ?? new RunThreads(run, this);
    this.#read.set(run, read);
    return read;
  }));
  readonly items: readonly ThreadItem[] = $derived.by(() => this.#runs.flatMap(run => run.items));

  readonly #projects = $derived.by(() => new Map(this.machine.store.projects.map(project => [project.id, project])));
  readonly #shared = new Map<string, SearchText>();

  /** The steps that read what the first letter will ask of every thread, one for each run of rows. */
  prepare(): (() => void)[] {
    return this.#runs.map(run => () => { for (const texts of run.texts) for (const text of texts) void text.words; });
  }

  #of(threadId: ThreadId | null): Glance | undefined {
    return threadId === null ? undefined : this.machine.store.glances.of(threadId) ?? this.#shelved.of(threadId);
  }

  #project(glance: Glance): Project | null { return glance.projectId === null ? null : this.#projects.get(glance.projectId) ?? null; }

  #bot(glance: Glance): AgentProfile | null { return this.#project(glance) ? null : agentDirectory(this.machine.store).ownerOf(glance); }

  /** The heading a thread stands under; null for one the palette leaves out. */
  sectionOf(glance: Glance): string | null {
    if (glance.incognito) return null;
    // An agent's own helpers stay out once archived; what a bot handed out was a conversation, project or not.
    if (glance.archived && (glance.agentSessionId !== null || (glance.parentThreadId && !botWork(glance, this.#of(glance.parentThreadId))))) return null;
    if (!glance.archived && !this.#project(glance) && (glance.agentSessionId !== null || this.#bot(glance))) return BOTS_SECTION;
    return threadGroup(glance, this.machine.store.glances.of(glance.id)?.listed ?? null);
  }

  place(glance: Glance): Place {
    return { machine: this.machine, project: this.#project(glance), thread: glance.row, bot: this.#bot(glance), parent: this.#of(glance.parentThreadId)?.row.title ?? null };
  }

  placeOf(threadId: ThreadId): Place | null {
    const glance = this.#of(threadId);
    return glance && !glance.incognito ? this.place(glance) : null;
  }

  /** What names many threads (their project, their model) is one text for all of them, looked up once for a letter. */
  #share(field: FieldName, text: string): SearchText {
    const key = `${field}\n${text}`;
    let held = this.#shared.get(key);
    if (!held) this.#shared.set(key, held = new SearchText(field, text, true));
    return held;
  }

  #sharedBy({ row }: Glance, project: Project | null, bot: AgentProfile | null): Shared {
    const texts = (field: FieldName, ...values: (string | null | undefined)[]) => values.flatMap(text => text ? [this.#share(field, text)] : []);
    return {
      before: [...texts('project', project && projectName(project)), ...texts('model', this.machine.store.modelOf(row)?.name, row.model, row.providerId)],
      after: [...texts('machine', this.from.several() ? this.machine.label : null), ...texts('status', row.status, strings.palette.status[row.status]), ...texts('keywords', bot?.name)],
    };
  }

  /** Its label first. `known`: what the conversations read with it share already. */
  textsOf(glance: Glance, known: Map<string, Shared>): SearchText[] {
    const { row } = glance, project = this.#project(glance), bot = this.#bot(glance);
    const key = [glance.projectId, bot?.id, row.providerId, row.accountId, row.model, row.effort, row.status].join('\n');
    let shared = known.get(key);
    if (!shared) known.set(key, shared = this.#sharedBy(glance, project, bot));
    const texts = [new SearchText('title', bot && glance.agentSessionId !== null ? bot.name : threadTitle(row)), ...shared.before];
    const own = (field: FieldName, text: string | null | undefined) => { if (text) texts.push(new SearchText(field, text)); };
    own('branch', row.branch);
    own('pr', row.pullRequest && `#${row.pullRequest.number}`);
    own('parent', this.#of(glance.parentThreadId)?.row.title);
    texts.push(...shared.after);
    own('keywords', bot && row.title);
    return texts;
  }
}

/** What a Needs you row waits for, in the list's words, with its question or command when the machine holds it. */
export function askOf(place: Place | null): string | null {
  if (!place?.thread) return null;
  const owner = place.machine.store, id = place.thread.id;
  const firstLine = (text: string | null) => text?.split('\n').find(line => line.trim())?.trim() ?? null;
  if (owner.pendingQuestions.some(question => question.threadId === id)) {
    const what = firstLine(feedQuestion(owner, id));
    return what ? fill(strings.palette.asks.questionWhat, { what }) : strings.palette.asks.question;
  }
  if (owner.pendingPermissions.some(permission => permission.threadId === id)) {
    const what = firstLine(feedOperation(owner, id));
    return what ? fill(strings.palette.asks.permissionWhat, { what }) : strings.palette.asks.permission;
  }
  return null;
}
