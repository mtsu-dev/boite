import type { HookInput, SDKMessage, SessionCronSummary } from '@anthropic-ai/claude-agent-sdk';

type Change = { kind: 'create'; schedule: string; prompt: string } | { kind: 'delete' };

/**
 * The jobs a Claude CLI keeps inside its own process (CronCreate, `/loop`,
 * ScheduleWakeup), which die with it. The Stop hook's `session_crons` (CLI
 * 2.1.325) lists them all at the end of every run, before its result, so the
 * warm rule that result applies already knows. Confirmed tool results update
 * the last snapshot so a crash before Stop still reports those jobs.
 */
export class SessionCrons {
  readonly #jobs = new Map<string, SessionCronSummary>();
  readonly #calls = new Map<string, Change>();
  #changing = false;

  /** The CLI has a job to wake itself for, or may have: ending it would lose that job. */
  get held(): boolean {
    return this.#changing || this.#jobs.size > 0;
  }

  get jobs(): readonly SessionCronSummary[] {
    return [...this.#jobs.values()];
  }

  /** A Stop hook's payload. True when it reported a job. */
  stopped(input: HookInput): boolean {
    if (input.hook_event_name !== 'Stop') return false;
    this.#changing = false;
    this.#calls.clear();
    this.#jobs.clear();
    for (const job of Array.isArray(input.session_crons) ? input.session_crons : []) this.#jobs.set(job.id, job);
    return this.#jobs.size > 0;
  }

  /** Use confirmed tool results before the authoritative Stop snapshot arrives. */
  noted(message: SDKMessage): void {
    if (message.type === 'assistant' && Array.isArray(message.message.content)) {
      for (const block of message.message.content) {
        if (block.type !== 'tool_use' || (block.name !== 'CronCreate' && block.name !== 'CronDelete')) continue;
        this.#changing = true;
        if (block.name === 'CronDelete') {
          this.#calls.set(block.id, { kind: 'delete' });
        } else {
          const input = block.input as { cron?: unknown; prompt?: unknown } | null;
          if (typeof input?.cron === 'string' && typeof input.prompt === 'string') {
            this.#calls.set(block.id, { kind: 'create', schedule: input.cron, prompt: input.prompt });
          }
        }
      }
    } else if (message.type === 'user' && Array.isArray(message.message.content)) {
      const output = message.tool_use_result as { id?: unknown; durable?: unknown; recurring?: unknown } | null | undefined;
      for (const block of message.message.content) {
        if (block.type !== 'tool_result') continue;
        const change = this.#calls.get(block.tool_use_id);
        this.#calls.delete(block.tool_use_id);
        if (!change || block.is_error || typeof output?.id !== 'string') continue;
        if (change.kind === 'delete') this.#jobs.delete(output.id);
        else if (output.durable === false && typeof output.recurring === 'boolean') {
          this.#jobs.set(output.id, { id: output.id, recurring: output.recurring, schedule: change.schedule, prompt: change.prompt });
        }
      }
    }
  }
}
