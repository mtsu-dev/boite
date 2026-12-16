import { secureId } from '../secure-id';
import type { ProjectId, RpcEvents, ThreadId, WorkflowControlAction, WorkflowRun, WorkflowTemplate } from '@boite/contracts';
import type { Client } from '../client';
import type { StoreContext } from './context';

interface TemplateRead {
  client: Client;
  generation: number;
  navigation: number;
  threadId: ThreadId;
  projectId: ProjectId | null;
  /** A child's library belongs to its parent, whose project can differ from its checkout. */
  libraryProjectId: ProjectId | null | undefined;
  revision: number;
  values: WorkflowTemplate[] | null;
  promise: Promise<void> | null;
}

interface ReadScope {
  threadId: ThreadId;
  client: Client;
  generation: number;
  navigation: number;
}

interface WorkflowsRead extends ReadScope {
  /** A full list read is due; it wins over the run IDs below. */
  again: boolean;
  runs: Set<string>;
}

const sameScope = (a: ReadScope | null, b: ReadScope): boolean =>
  !!a && a.threadId === b.threadId && a.client === b.client && a.generation === b.generation && a.navigation === b.navigation;

/** The workflow runs of the open thread's tree and its project's saved plans. */
export class Workflows {
  /** The workflow runs rooted at the open thread, or at its parent for a step, newest first. */
  workflows = $state<WorkflowRun[]>([]);
  /** The thread `workflows` was read for, so a list never shows under another thread. */
  workflowsThreadId = $state<ThreadId | null>(null);
  workflowTemplates = $state<WorkflowTemplate[]>([]);
  workflowsError = $state<string | null>(null);
  workflowsEpoch = 0;
  /** A burst of `workflows.changed` becomes one read: set while one is in flight. */
  workflowsReading: WorkflowsRead | null = null;
  /** Who read the published list: a run event may then fetch only that run. */
  #listed: ReadScope | null = null;
  #templates: TemplateRead | null = null;

  constructor(private readonly ctx: StoreContext) {}

  reset(): void {
    this.disconnected();
    this.workflows = [];
    this.workflowsThreadId = null;
    this.workflowTemplates = [];
    this.workflowsError = null;
  }

  /** A reconnect must revalidate even when it reuses the same Client object. */
  disconnected(): void {
    this.workflowsEpoch++;
    this.workflowsReading = null;
    this.#listed = null;
    this.#templates = null;
  }

  #currentTemplates(entry: TemplateRead): boolean {
    const s = this.ctx.store;
    return this.#templates === entry && this.ctx.client === entry.client &&
      this.ctx.clientGeneration === entry.generation && s.navigationGeneration === entry.navigation &&
      s.connection === 'ready' && s.openThread?.id === entry.threadId && s.openThread.projectId === entry.projectId;
  }

  #invalidateTemplates(projectId?: ProjectId | null): boolean {
    const open = this.ctx.store.openThread;
    if (!open) return false;
    const entry = this.#templates;
    const current = entry && this.#currentTemplates(entry);
    const libraryProjectId = current ? entry.libraryProjectId : open.parentThreadId ? undefined : open.projectId;
    // An empty child's response cannot identify its parent library. Revalidate
    // template writes until a nonempty response does; run progress stays cached.
    if (projectId !== undefined && libraryProjectId !== undefined && libraryProjectId !== projectId) return false;
    if (current) {
      entry.revision++;
      entry.values = null;
    }
    return true;
  }

  /** One library per owning client/project visit; run progress never invalidates it. */
  #loadTemplates(threadId: ThreadId): Promise<void> {
    const s = this.ctx.store, client = this.ctx.client, thread = s.openThread;
    if (!client || !thread || thread.id !== threadId || s.connection !== 'ready') return Promise.resolve();
    let entry = this.#templates;
    if (!entry || !this.#currentTemplates(entry)) {
      this.workflowTemplates = [];
      entry = { client, generation: this.ctx.clientGeneration, navigation: s.navigationGeneration, threadId, projectId: thread.projectId,
        libraryProjectId: thread.parentThreadId ? undefined : thread.projectId, revision: 0, values: null, promise: null };
      this.#templates = entry;
    }
    if (entry.promise) return entry.promise;
    if (entry.values !== null) return Promise.resolve();
    const scope = entry;
    const promise = (async () => {
      do {
        const revision = scope.revision;
        const templates = await client.call('workflows.templates.list', { threadId });
        if (!this.#currentTemplates(scope)) return;
        // An invalidation during the read may name a write newer than its snapshot.
        if (revision !== scope.revision) continue;
        if (templates[0]) scope.libraryProjectId = templates[0].projectId;
        scope.values = templates;
        this.workflowTemplates = templates;
        return;
      } while (this.#currentTemplates(scope));
    })().then(() => {
      scope.promise = null;
      // An event may arrive between publishing the answer and settling its promise.
      if (this.#currentTemplates(scope) && scope.values === null) return this.#loadTemplates(threadId);
    }, error => {
      scope.promise = null;
      throw error;
    });
    scope.promise = promise;
    return promise;
  }

  changed({ threadId, runId, templatesProjectId }: RpcEvents['workflows.changed']): void {
    const s = this.ctx.store, open = s.openThread;
    if (templatesProjectId !== undefined) {
      if (this.#invalidateTemplates(templatesProjectId) && open) {
        const client = this.ctx.client, navigation = s.navigationGeneration, epoch = this.workflowsEpoch;
        void this.#loadTemplates(open.id).catch(error => {
          if (client === this.ctx.client && navigation === s.navigationGeneration && epoch === this.workflowsEpoch) this.workflowsError = this.ctx.reason(error);
        });
      }
      return;
    }
    if (!open || (threadId !== open.id && threadId !== open.parentThreadId)) return;
    // Older cores announce template writes with an empty run id on the root.
    if (runId === '') {
      this.#invalidateTemplates();
      void s.loadWorkflows(open.id);
    } else this.#refreshRun(open.id, runId);
  }

  /** A run already listed is fetched alone; anything else may change the list's membership. */
  #refreshRun(threadId: ThreadId, runId: string): void {
    const s = this.ctx.store, client = this.ctx.client;
    if (!client || s.connection !== 'ready') return;
    const scope = { threadId, client, generation: this.ctx.clientGeneration, navigation: s.navigationGeneration };
    const reading = this.workflowsReading;
    if (sameScope(reading, scope)) {
      if (!reading!.again) reading!.runs.add(runId);
      return;
    }
    if (!sameScope(this.#listed, scope) || !this.workflows.some(run => run.id === runId)) {
      void s.loadWorkflows(threadId);
      return;
    }
    void this.#read({ ...scope, again: false, runs: new Set([runId]) });
  }

  /**
   * The runs and the project's templates for this thread. Events arrive once
   * per saved step, so a read already in flight for the same thread is marked
   * to go again rather than joined by a second one.
   */
  async loadWorkflows(threadId = this.ctx.store.openThread?.id, { join = false }: { join?: boolean } = {}): Promise<void> {
    const s = this.ctx.store;
    const client = this.ctx.client;
    // A machine that dropped is not asked. The read is tracked on purpose: the
    // effects that call this only load, so they run again once the machine is back.
    if (!client || !threadId || s.openThread?.id !== threadId || s.connection !== 'ready') return;
    const scope = { threadId, client, generation: this.ctx.clientGeneration, navigation: s.navigationGeneration };
    const reading = this.workflowsReading;
    if (sameScope(reading, scope)) {
      // A view that mounts (`join`) takes the answer in flight: nothing changed since it was asked.
      if (!join) reading!.again = true;
      return;
    }
    return this.#read({ ...scope, again: true, runs: new Set() });
  }

  /** Full list reads and single-run fetches for one scope, until no event is left. */
  async #read(entry: WorkflowsRead): Promise<void> {
    const s = this.ctx.store, { threadId, client, generation, navigation } = entry;
    const epoch = ++this.workflowsEpoch;
    this.workflowsReading = entry;
    const current = () => this.ctx.client === client && this.ctx.clientGeneration === generation && s.navigationGeneration === navigation &&
      s.connection === 'ready' && s.openThread?.id === threadId && this.workflowsEpoch === epoch;
    try {
      while (current()) {
        if (!entry.again) {
          const ids = [...entry.runs];
          if (!ids.length) return;
          entry.runs.clear();
          if (sameScope(this.#listed, entry) && ids.every(id => this.workflows.some(run => run.id === id))) {
            const [runs] = await Promise.all([
              Promise.all(ids.map(runId => client.call('workflows.get', { threadId, runId }))).catch(() => null),
              this.#loadTemplates(threadId)
            ]);
            if (!current()) return;
            if (entry.again) continue;
            if (runs) {
              const byId = new Map(runs.map(run => [run.id, run]));
              this.workflows = this.workflows.map(run => byId.get(run.id) ?? run);
              continue;
            }
          }
          // A run outside the list, or one the core no longer finds, can change its membership.
          entry.again = true;
        }
        entry.again = false;
        entry.runs.clear();
        const [runs] = await Promise.all([
          client.call('workflows.list', { threadId }),
          this.#loadTemplates(threadId)
        ]);
        if (!current()) return;
        if (this.workflowsThreadId !== threadId) this.workflowsError = null;
        this.workflows = runs;
        this.workflowsThreadId = threadId;
        this.#listed = { threadId, client, generation, navigation };
      }
    } catch (error) {
      if (current()) this.workflowsError = this.ctx.reason(error);
    } finally {
      if (this.workflowsReading === entry) this.workflowsReading = null;
    }
  }

  /** The runs of `threadId`'s tree, empty while the list was read for another thread. */
  workflowsOf(threadId: ThreadId): WorkflowRun[] {
    return this.workflowsThreadId === threadId ? this.workflows : [];
  }

  isWorkflowStep(threadId: ThreadId): boolean {
    return this.workflows.some(run => run.nodes.some(node => node.instances.some(inst => inst.threadId === threadId)));
  }

  /** Pause, resume, stop, retry, continue past a checkpoint or skip a step, sent as the run's root: the core refuses a step thread. */
  async controlWorkflow(run: WorkflowRun, action: WorkflowControlAction, stepId?: string): Promise<boolean> {
    const client = this.ctx.client;
    if (!client) return false;
    this.workflowsError = null;
    try {
      const next = await client.call('workflows.control', { threadId: run.rootThreadId, runId: run.id, action, ...(stepId ? { stepId } : {}) });
      if (client === this.ctx.client) this.workflows = this.workflows.map(one => one.id === next.id ? next : one);
      return true;
    } catch (error) {
      if (client === this.ctx.client) this.workflowsError = this.ctx.reason(error);
      return false;
    }
  }

  /** Starts a saved plan on the open thread, or on its parent when a step is open. */
  async startWorkflowTemplate(template: WorkflowTemplate): Promise<WorkflowRun | null> {
    const s = this.ctx.store;
    const client = this.ctx.client;
    const thread = s.openThread;
    if (!client || !thread || !s.owner) return null;
    this.workflowsError = null;
    try {
      const run = await client.call('workflows.start', { threadId: thread.parentThreadId ?? thread.id, plan: template.plan, templateId: template.id, requestId: secureId() });
      if (client === this.ctx.client && s.openThread?.id === thread.id) await s.loadWorkflows(thread.id);
      return run;
    } catch (error) {
      if (client === this.ctx.client) this.workflowsError = this.ctx.reason(error);
      return null;
    }
  }

  async saveWorkflowTemplate(run: WorkflowRun, name: string): Promise<WorkflowTemplate | null> {
    const s = this.ctx.store;
    const client = this.ctx.client;
    if (!client || !s.owner || !name.trim()) return null;
    this.workflowsError = null;
    try {
      const template = await client.call('workflows.templates.save', { threadId: run.rootThreadId, name: name.trim(), plan: run.plan });
      if (client === this.ctx.client) {
        if (this.#invalidateTemplates(template.projectId) && s.openThread) await this.#loadTemplates(s.openThread.id);
      }
      return template;
    } catch (error) {
      if (client === this.ctx.client) this.workflowsError = this.ctx.reason(error);
      return null;
    }
  }

  async removeWorkflowTemplate(template: WorkflowTemplate): Promise<void> {
    const s = this.ctx.store;
    const client = this.ctx.client;
    const threadId = s.openThread?.id;
    if (!client || !threadId || !s.owner) return;
    this.workflowsError = null;
    try {
      await client.call('workflows.templates.remove', { threadId, templateId: template.id });
      if (client === this.ctx.client) {
        if (this.#invalidateTemplates(template.projectId) && s.openThread) await this.#loadTemplates(s.openThread.id);
      }
    } catch (error) {
      if (client === this.ctx.client) this.workflowsError = this.ctx.reason(error);
    }
  }
}
