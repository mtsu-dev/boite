import type { HookInput, SDKMessage, SessionCronSummary } from '@anthropic-ai/claude-agent-sdk';

type Change = { kind: 'create'; schedule: string; prompt: string; durable: boolean } | { kind: 'delete' } | { kind: 'wake'; prompt: string; delaySeconds: number | null } | { kind: 'unwake' };

/** A ScheduleWakeup this process confirmed: when it fires and with what. */
interface Wake { at: number; prompt: string }

/** The CLI rounds a wake up to the minute: its one-shot job and the call's time agree within this much. */
const SAME_WAKE_MS = 90_000;
const DAY_MS = 86_400_000;
/** The runtime clamps `delaySeconds` to this range (CLI 2.1.318). */
const DELAY_SECONDS = { min: 60, max: 3_600 };

/**
 * The jobs a Claude CLI keeps inside its own process (CronCreate, `/loop`,
 * ScheduleWakeup), which die with it. The Stop hook's `session_crons` (CLI
 * 2.1.325) lists them all at the end of every run, before its result, so the
 * warm rule that result applies already knows. Confirmed tool results update
 * the last snapshot so a crash before Stop still reports those jobs.
 *
 * One instance lives as long as one CLI process. ScheduleWakeup returns no job
 * ID (`ScheduleWakeupOutput`, SDK 0.3.328), so the one-shot job each of this
 * process's confirmed calls left is found by its prompt and minute: Boite keeps
 * those wakes itself (`threads/scheduled-wakes.ts`), and `lost` leaves them out.
 * A wake an earlier process scheduled cannot claim a job of this one.
 */
export class SessionCrons {
  readonly #jobs = new Map<string, SessionCronSummary>();
  readonly #calls = new Map<string, Change>();
  #wakes: Wake[] = [];
  #changing = false;

  /** The CLI has a job to wake itself for, or may have: ending it would lose that job. */
  get held(): boolean {
    return this.#changing || this.#jobs.size > 0;
  }

  /** The jobs that die with this process and that Boite does not keep itself: every one but this process's own wakes. */
  get lost(): readonly SessionCronSummary[] {
    const jobs = [...this.#jobs.values()];
    const wakes = claimed(jobs, this.#wakes);
    return jobs.filter((_, index) => !wakes.has(index));
  }

  /** A Stop hook's payload. True when it reported a job. */
  stopped(input: HookInput): boolean {
    if (input.hook_event_name !== 'Stop') return false;
    this.#changing = false;
    this.#calls.clear();
    this.#jobs.clear();
    for (const job of Array.isArray(input.session_crons) ? input.session_crons : []) this.#jobs.set(job.id, job);
    // A wake whose job is no longer listed fired or was cancelled: it can claim nothing later.
    const jobs = [...this.#jobs.values()];
    this.#wakes = this.#wakes.filter(wake => claimed(jobs, [wake]).size > 0);
    return this.#jobs.size > 0;
  }

  /** Use confirmed tool results before the authoritative Stop snapshot arrives. */
  noted(message: SDKMessage): void {
    if (message.type === 'assistant' && Array.isArray(message.message.content)) {
      for (const block of message.message.content) {
        if (block.type !== 'tool_use') continue;
        if (block.name === 'ScheduleWakeup') {
          const input = block.input as { delaySeconds?: unknown; prompt?: unknown; stop?: unknown } | null;
          if (input?.stop === true) this.#calls.set(block.id, { kind: 'unwake' });
          else if (typeof input?.prompt === 'string' && input.prompt.length > 0) {
            this.#calls.set(block.id, { kind: 'wake', prompt: input.prompt, delaySeconds: typeof input.delaySeconds === 'number' && Number.isFinite(input.delaySeconds) ? input.delaySeconds : null });
          }
          continue;
        }
        if (block.name !== 'CronCreate' && block.name !== 'CronDelete') continue;
        this.#changing = true;
        if (block.name === 'CronDelete') {
          this.#calls.set(block.id, { kind: 'delete' });
        } else {
          const input = block.input as { cron?: unknown; prompt?: unknown; durable?: unknown } | null;
          if (typeof input?.cron === 'string' && typeof input.prompt === 'string') {
            // CronCreate's input defaults to a session-only job (SDK 0.3.328).
            this.#calls.set(block.id, { kind: 'create', schedule: input.cron, prompt: input.prompt, durable: input.durable === true });
          }
        }
      }
    } else if (message.type === 'user' && Array.isArray(message.message.content)) {
      const output = message.tool_use_result as { id?: unknown; durable?: unknown; recurring?: unknown; scheduledFor?: unknown } | null | undefined;
      for (const block of message.message.content) {
        if (block.type !== 'tool_result') continue;
        const change = this.#calls.get(block.tool_use_id);
        this.#calls.delete(block.tool_use_id);
        if (!change || block.is_error) continue;
        if (change.kind === 'unwake') { this.#wakes = []; continue; }
        if (change.kind === 'wake') {
          const at = typeof output?.scheduledFor === 'number' ? output.scheduledFor : dueAt(resultText(block.content), change.delaySeconds);
          if (at !== null) this.#wakes.push({ at, prompt: change.prompt });
          continue;
        }
        if (typeof output?.id !== 'string') continue;
        if (change.kind === 'delete') this.#jobs.delete(output.id);
        // Its output may leave `durable` out (SDK 0.3.328); a boolean there is what the CLI did.
        else if (!(typeof output.durable === 'boolean' ? output.durable : change.durable) && typeof output.recurring === 'boolean') {
          this.#jobs.set(output.id, { id: output.id, recurring: output.recurring, schedule: change.schedule, prompt: change.prompt });
        }
      }
    }
  }
}

function resultText(content: unknown): string {
  if (typeof content === 'string') return content;
  if (!Array.isArray(content)) return '';
  return content.map(block => (block as { type?: unknown; text?: unknown }).type === 'text' ? String((block as { text: unknown }).text) : '').join('\n');
}

/** The CLI's own words ("Next wakeup scheduled for 13:55:00 (in 65s)", CLI 2.1.318), else the requested delay as the runtime clamps it. */
function dueAt(text: string, delaySeconds: number | null): number | null {
  const said = /\(in (\d+)s\)/.exec(text);
  if (said) return Date.now() + Number(said[1]) * 1000;
  if (delaySeconds === null) return null;
  return Date.now() + Math.min(DELAY_SECONDS.max, Math.max(DELAY_SECONDS.min, delaySeconds)) * 1000;
}

/**
 * The indexes of `jobs` the wakes claim: each wake its closest one-shot job
 * with its prompt, on its minute in the CLI's local time, and none twice.
 */
function claimed(jobs: readonly SessionCronSummary[], wakes: readonly Wake[]): Set<number> {
  const taken = new Set<number>();
  for (const wake of wakes) {
    const at = new Date(wake.at);
    const wakeMinute = (at.getHours() * 60 + at.getMinutes()) * 60_000 + at.getSeconds() * 1000 + at.getMilliseconds();
    let best = -1;
    let bestGap = Infinity;
    jobs.forEach((job, index) => {
      const time = /^(\d{1,2}) (\d{1,2}) (\*|\d{1,2}) (\*|\d{1,2}) \*$/.exec(job.schedule);
      if (taken.has(index) || job.recurring || time === null || !samePrompt(job.prompt, wake.prompt)) return;
      // A job that names its date fires on no other day.
      if (time[3] !== '*' && time[4] !== '*' && !onDay(wake.at, Number(time[3]), Number(time[4]))) return;
      const minute = (Number(time[2]) * 60 + Number(time[1])) * 60_000;
      const gap = Math.min(Math.abs(minute - wakeMinute), DAY_MS - Math.abs(minute - wakeMinute));
      if (gap <= SAME_WAKE_MS && gap < bestGap) [best, bestGap] = [index, gap];
    });
    if (best >= 0) taken.add(best);
  }
  return taken;
}

/** Whether the job's day of month and month are the wake's, or those of the minute it rounds up to. */
function onDay(at: number, day: number, month: number): boolean {
  return [at, at + SAME_WAKE_MS].some(time => new Date(time).getDate() === day && new Date(time).getMonth() + 1 === month);
}

/** The Stop hook caps a prompt at 1000 characters and appends a count of the omitted characters. */
function samePrompt(job: string, wake: string): boolean {
  if (job === wake) return true;
  const clipped = /\u2026 \[\+(\d+) chars\]$/.exec(job);
  return clipped !== null && clipped.index + Number(clipped[1]) === wake.length && wake.startsWith(job.slice(0, clipped.index));
}
