import type { SDKMessage } from '@anthropic-ai/claude-agent-sdk';
import type { BackgroundTask } from '@boite/contracts';
import type { SessionContext } from '../types.ts';
import { backgroundKind } from './mapping.ts';

type Finisher = NonNullable<SessionContext['backgroundFinished']>;
type ListedTask = { task: BackgroundTask; run: string | undefined };

/**
 * What a Claude CLI runs in the background. `background_tasks_changed` is the
 * whole set, each time; `task_started` names the tool call behind a task.
 * Ambient tasks (watchers the CLI runs for itself) are not work anyone waits
 * on. A task's end is told to the context attached when it started.
 */
export class SessionTasks {
  /** As the CLI's last `background_tasks_changed` said. */
  #list: ListedTask[] = [];
  readonly #finishers = new Map<string, Finisher[]>();
  /** `task_started` by task id: the tool call that launched it and when. */
  readonly #launched = new Map<string, { toolId: string | null; startedAt: number }>();
  /** Background starts received before the CLI's next authoritative snapshot. */
  readonly #started = new Map<string, string>();
  readonly #finished = new Set<string>();
  readonly #runs = new Map<string, string>();
  /** Runs a newer one replaced, by task. Run IDs are opaque: only identity says which is current. */
  readonly #superseded = new Map<string, Set<string>>();

  /** The CLI runs something in the background. */
  get running(): boolean {
    return this.#started.size > 0 || this.#list.some(entry => this.#current(entry));
  }

  /** A system frame, with the context attached now: the new set when the CLI sent one, else null. */
  noted(message: Extract<SDKMessage, { type: 'system' }>, ctx: SessionContext): BackgroundTask[] | null {
    if (message.subtype === 'task_notification') {
      const current = this.#runs.get(message.task_id);
      if (message.run_id !== undefined && current !== undefined && message.run_id !== current) return null;
      if (this.#started.delete(message.task_id) || this.#list.some(entry => entry.task.id === message.task_id && this.#current(entry))) this.#finished.add(message.task_id);
      const owners = this.#finishers.get(message.task_id);
      const finish = owners?.shift();
      const state = message.status === 'completed' ? 'completed' : message.status === 'failed' ? 'error' : 'cancelled';
      finish?.(message.task_id, state);
      if (!owners?.length) this.#finishers.delete(message.task_id);
      return null;
    }
    if (message.subtype === 'task_started') {
      if (message.ambient === true || !this.#trackRun(message.task_id, message.run_id)) return null;
      if (ctx.backgroundFinished) {
        const owners = this.#finishers.get(message.task_id) ?? [];
        if (owners.at(-1) !== ctx.backgroundFinished) owners.push(ctx.backgroundFinished);
        this.#finishers.set(message.task_id, owners);
      }
      this.#launched.set(message.task_id, { toolId: message.tool_use_id ?? null, startedAt: Date.now() });
      if (message.is_backgrounded === true && !this.#finished.has(message.task_id)) this.#started.set(message.task_id, message.description || message.task_id);
      return null;
    }
    if (message.subtype !== 'background_tasks_changed') return null;
    const stale = new Set<string>();
    const next = message.tasks.flatMap((task): ListedTask[] => {
      if (task.ambient === true) return [];
      if (!this.#trackRun(task.task_id, task.run_id)) {
        stale.add(task.task_id);
        return this.#list.filter(previous => previous.task.id === task.task_id && this.#current(previous));
      }
      if (!this.#finishers.has(task.task_id) && ctx.backgroundFinished) this.#finishers.set(task.task_id, [ctx.backgroundFinished]);
      const known = this.#launched.get(task.task_id) ?? this.#list.find(entry => entry.task.id === task.task_id && this.#current(entry))?.task;
      return [{ run: this.#runs.get(task.task_id), task: {
        id: task.task_id,
        kind: backgroundKind(task.task_type),
        description: task.description,
        toolId: known?.toolId ?? null,
        startedAt: known?.startedAt ?? Date.now(),
      } }];
    });
    this.#list = next;
    for (const id of this.#started.keys()) if (!stale.has(id)) this.#started.delete(id);
    const visible = next.map(entry => entry.task);
    for (const id of this.#finished) if (!visible.some(task => task.id === id)) this.#finished.delete(id);
    for (const id of this.#launched.keys()) if (!stale.has(id) && !visible.some(task => task.id === id)) this.#launched.delete(id);
    return visible;
  }

  #current(entry: ListedTask): boolean {
    return entry.run === this.#runs.get(entry.task.id);
  }

  /** A resumed task keeps its task ID but starts a newer run. */
  #trackRun(id: string, run: string | undefined): boolean {
    if (run === undefined) return true;
    const previous = this.#runs.get(id);
    if (previous === run) return true;
    if (this.#superseded.get(id)?.has(run)) return false;
    this.#runs.set(id, run);
    if (previous !== undefined) {
      const superseded = this.#superseded.get(id) ?? new Set<string>();
      superseded.add(previous);
      this.#superseded.set(id, superseded);
      this.#launched.delete(id);
      this.#started.delete(id);
      this.#finished.delete(id);
      this.#finishers.delete(id);
    }
    return true;
  }

  /** What still needed work when the process went away. */
  lost(): string[] {
    const listed = this.#list.filter(entry => this.#current(entry) && !this.#finished.has(entry.task.id)).map(entry => entry.task);
    const labels = listed.map(task => task.description || task.id);
    for (const [id, label] of this.#started) if (!listed.some(task => task.id === id)) labels.push(label);
    return labels;
  }

  /** The CLI is gone and tracks nothing any more. True when it still listed tasks. */
  clear(): boolean {
    this.#finishers.clear();
    this.#launched.clear();
    this.#started.clear();
    this.#finished.clear();
    this.#runs.clear();
    this.#superseded.clear();
    const had = this.#list.length > 0;
    this.#list = [];
    return had;
  }
}
