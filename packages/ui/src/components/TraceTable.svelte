<script lang="ts">
  import { ChevronRight } from '@lucide/svelte';
  import type { FleetRun, ProcessRecord, TraceCapability } from '@boite/contracts';
  import { bytes, millis } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import { secondClock } from '../lib/clock.svelte';
  import { processRuns } from '../lib/trace-runs';
  let { records, builds = [], capability }: { records: ProcessRecord[]; builds?: FleetRun[]; capability: TraceCapability | null } = $props();
  /** Running first, then the newest; the same command ended the same way folds into one row (lib/trace-runs.ts). */
  let runs = $derived(processRuns(records));
  function name(exe: string) { return exe.split(/[\\/]/).pop() ?? exe; }
  /** `waits` and `runs` are the two that go on; `ok`, `exit <n>` and `error` ended. */
  const ended = (run: FleetRun) => run.state !== 'waits' && run.state !== 'runs';
  const buildState = (run: FleetRun) => run.state === 'waits' ? strings.trace.build.waits : run.state === 'runs' ? strings.trace.live : run.state === 'ok' ? strings.trace.finished
    : run.state.startsWith('exit ') ? `${strings.trace.exit} ${run.state.slice(5)}` : strings.trace.build.failed;
  const buildTime = (run: FleetRun) => run.secs !== null ? run.secs * 1000 : secondClock.now - (run.began ?? run.asked) * 1000;
  /** An older core sends no reason: its mode says enough. */
  const reason = (capability: TraceCapability) => capability.reason ?? (capability.mode === 'events' ? 'jobs' : 'children');
</script>

<div class="trace">
  {#if capability}
    <details class="disclosure capability" data-testid="trace-note">
      <summary>{capability.mode === 'events' ? strings.trace.exact : strings.trace.limited}</summary>
      <p>{strings.trace.reason[reason(capability)]}</p>
    </details>
  {/if}
  {#if records.length === 0 && builds.length === 0}
    <p class="empty" data-testid="trace-empty">{strings.trace.empty}</p>
  {:else}
    <div class="processes" data-testid="trace-table">
      {#each builds as run (run.run)}
        <details class="process" class:live={!ended(run)} data-testid="trace-build" data-run={run.run} data-state={run.state}>
          <summary>
            <div class="headline">
              <ChevronRight size={14} class="fold-caret" />
              <span class="exe ui-label" title={run.cmd}>{run.cmd}</span>
              <span class="status ui-label" class:failed={ended(run) && run.state !== 'ok'}>{buildState(run)}</span>
            </div>
            <div class="metrics">
              {#if run.box}<span>{strings.trace.build.machine} <b>{run.box}</b></span>{/if}
              <span>{strings.trace.duration} <b>{millis(Math.max(0, buildTime(run)))}</b></span>
              {#if run.cpu !== null}<span>{strings.trace.cpuTime} <b>{millis(run.cpu * 1000)}</b></span>{/if}
            </div>
            {#if run.state === 'waits' && run.note}<p class="line" title={run.note}>{run.note}</p>{/if}
          </summary>
          <div class="details"><p class="command mono">{run.cmd}</p>{#if run.note}<p class="path">{run.note}</p>{/if}</div>
        </details>
      {/each}
      {#each runs as { record, count } (`${record.pid}-${record.startedAt}`)}
        <details class="process" class:live={record.exitedAt === null} data-testid="trace-row" data-pid={record.pid} data-runs={count}>
          <summary>
            <div class="headline">
              <ChevronRight size={14} class="fold-caret" />
              <span class="exe ui-label" data-exe={record.exe} title={`${record.exe}\npid ${record.pid}`}>{name(record.exe)}</span>
              {#if count > 1}<span class="runs ui-label" title={fill(strings.trace.runsTitle, { count: String(count) })} data-testid="trace-runs">{fill(strings.trace.runs, { count: String(count) })}</span>{/if}
              <span class="status ui-label" class:failed={record.exitedAt !== null && record.exitCode !== null && record.exitCode !== 0}>
                {record.exitedAt === null ? strings.trace.live : record.exitCode === 0 ? strings.trace.finished : record.exitCode === null ? strings.common.unknown : `${strings.trace.exit} ${record.exitCode}`}
              </span>
            </div>
            <div class="metrics">
              <span>{strings.trace.duration} <b>{millis((record.exitedAt ?? secondClock.now) - record.startedAt)}</b></span>
              <!-- A peak the system could not tell from the core's own is left out rather than shown wrong. -->
              {#if record.peakMemoryBytes !== null}<span data-testid="trace-memory">{strings.trace.memory} <b>{bytes(record.peakMemoryBytes)}</b></span>{/if}
            </div>
            {#if record.commandLine}<p class="line mono" title={record.commandLine}>{record.commandLine}</p>{/if}
          </summary>
          <div class="details">
            <dl>
              <div><dt>{strings.trace.pid}</dt><dd>{record.pid}</dd></div>
              <div><dt>{strings.trace.parent}</dt><dd>{record.parentPid ?? strings.common.unknown}</dd></div>
              <div><dt>{strings.trace.cpuTime}</dt><dd>{millis(record.cpuMs)}</dd></div>
              <div><dt>{strings.trace.io}</dt><dd data-testid="trace-io">{bytes(record.ioBytes)}</dd></div>
            </dl>
            <p class="command mono">{record.commandLine ?? record.exe}</p>
            <!-- A program started by its bare name has no path to add: the line would repeat the name. -->
            {#if record.commandLine && name(record.exe) !== record.exe}<p class="path mono">{record.exe}</p>{/if}
          </div>
        </details>
      {/each}
    </div>
  {/if}
</div>

<style>
  .trace { padding: 8px 12px 16px; }
  .capability { margin-bottom: 12px; }
  .capability p { margin-top: 6px; padding-left: 20px; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .process { border-bottom: 1px solid var(--color-border); }
  .process > summary { list-style: none; cursor: pointer; padding: 12px 0; }
  .process > summary::-webkit-details-marker { display: none; }
  .headline { display: flex; align-items: center; gap: 7px; }
  .exe { flex: 1; min-width: 0; overflow-wrap: anywhere; font-weight: 500; font-size: var(--text-sm); }
  .runs { flex: none; color: var(--color-muted-foreground); font-size: var(--text-xs); font-variant-numeric: tabular-nums; }
  .status { flex: none; color: var(--color-muted-foreground); font-size: var(--text-xs); }
  /* A running process is work under way, not a warning. */
  .live .status { color: var(--color-foreground); }
  .status.failed { color: var(--color-danger); }
  .metrics { display: flex; flex-wrap: wrap; gap: 6px 16px; padding: 6px 0 0 21px; color: var(--color-muted-foreground); font-size: var(--text-xs); }
  .metrics b { margin-left: 4px; font-weight: 400; color: var(--color-foreground); font-variant-numeric: tabular-nums; }
  /* The command, on one line under the name: rows of one program tell apart at a glance. */
  .line { margin: 4px 0 0 21px; overflow: hidden; color: var(--color-muted-foreground); font-size: var(--text-xs); text-overflow: ellipsis; white-space: nowrap; }
  .process[open] .line { display: none; }
  .details { padding: 0 0 12px 21px; }
  dl { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; margin: 0 0 10px; font-size: var(--text-xs); }
  dt { color: var(--color-muted-foreground); }
  dd { margin: 2px 0 0; font-variant-numeric: tabular-nums; }
  .command { padding: 8px; border-radius: var(--radius-sm); background: var(--color-background); font-size: var(--text-sm); white-space: pre-wrap; overflow-wrap: anywhere; }
  .path { margin-top: 6px; font-size: var(--text-xs); color: var(--color-muted-foreground); overflow-wrap: anywhere; }
</style>
