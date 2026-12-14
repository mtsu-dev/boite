<script lang="ts">
  import { ChevronDown } from '@lucide/svelte';
  import { AGENT_MORNING_PROMPT, AGENT_MORNING_TIME, AGENT_NOTIFY, agentMorningRoutine, agentMorningTime, type AgentNotify, type AgentProfile, type AgentSchedule } from '@boite/contracts';
  import { watchPaceText } from '../../lib/agent-setting-requests';
  import type { AgentsView } from '../../lib/agents.svelte';
  import { errorText } from '../../lib/errors';
  import { strings } from '../../lib/strings';
  import Menu from '../Menu.svelte';

  /**
   * When a mochi writes to the user, in its settings: what it tells them
   * between their messages (`notify`), how often its routines with a check
   * look for news (`watchMinutes`) and its morning brief, the routine Boite
   * marks `builtin: 'morning'`. Each control saves at once, beside the
   * identity form's autosave: its events stop here so that form does not save too.
   */
  let { view, agent }: { view: AgentsView; agent: AgentProfile } = $props();
  const labels = $derived(strings.agents.writes);
  const owner = $derived(view.store.owner);
  const notify = $derived<AgentNotify>(agent.notify ?? AGENT_NOTIFY[0]);
  const watch = $derived(agent.watchMinutes ?? null);
  const routine = $derived(agentMorningRoutine(view.snapshot?.routines ?? [], agent.id));
  const morning = $derived(agentMorningTime(routine));
  const time = $derived(routine?.schedule.kind === 'daily' ? routine.schedule.time : AGENT_MORNING_TIME);
  /** The paces offered, and one a card set that the list lacks. */
  const paces = $derived([...new Set([15, 30, 60, 120, 360, 1440, ...(watch === null ? [] : [watch])])].sort((a, b) => a - b));
  let busy = $state(false);

  const zone = () => Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC';
  const stop = (event: Event) => event.stopPropagation();

  async function run(save: () => Promise<unknown>) {
    busy = true;
    view.error = '';
    try { await save(); } catch (error) { view.error = errorText(error); } finally { busy = false; }
  }
  /** The newest record with this change: a field this row does not show keeps what it holds. */
  function saveProfile(change: Pick<AgentProfile, 'notify'> | Pick<AgentProfile, 'watchMinutes'>) {
    return run(() => view.save('agents.profile.save', () => {
      const latest = view.snapshot?.profiles.find(p => p.id === agent.id) ?? agent;
      const { id, revision, createdAt: _created, updatedAt: _updated, builtin: _builtin, ...value } = latest;
      return { id, expectedRevision: revision, value: { ...value, ...change } };
    }));
  }
  /** On at `at`, made if missing; off keeps the routine, paused, with its time. */
  function saveMorning(on: boolean, at: string) {
    return run(() => view.save('agents.routine.save', () => {
      const current = agentMorningRoutine(view.snapshot?.routines ?? [], agent.id);
      if (!current) {
        return { value: { agentId: agent.id, name: labels.morningName, prompt: AGENT_MORNING_PROMPT, schedule: { kind: 'daily' as const, time: at, timezone: zone() }, enabled: true, check: null, nextAt: null, lastTurnId: null, lastScheduledAt: null, lastOutcome: null, builtin: 'morning' as const } };
      }
      const schedule: AgentSchedule = current.schedule.kind === 'daily' ? { ...current.schedule, time: at } : { kind: 'daily', time: at, timezone: zone() };
      return { id: current.id, expectedRevision: current.revision, value: { ...current, schedule, enabled: on } };
    }));
  }
  async function toggleMorning(input: HTMLInputElement) {
    await saveMorning(input.checked, time);
    // A refused save puts the switch back where the record stands.
    input.checked = morning !== null;
  }
  async function moveMorning(input: HTMLInputElement) {
    if (!input.value || input.value === time) return;
    await saveMorning(true, input.value);
    input.value = time;
  }
</script>

<fieldset class="agent-field agent-writes" oninput={stop} onchange={stop} data-testid="agent-writes">
  <legend>{labels.title}</legend>
  <p class="hint">{labels.hint}</p>
  <div class="agent-writes-row">
    <span class="text">{labels.notify}<small class="hint">{labels.notifyHint}</small></span>
    <Menu placement="bottom" align="end" label={labels.notify} disabled={busy || !owner} testid="agent-notify"
      items={AGENT_NOTIFY.map(id => ({ id, label: labels.notifyModes[id], checked: notify === id, radio: true }))}
      onpick={id => { if (id !== notify) void saveProfile({ notify: id as AgentNotify }); }}>
      <span class="ui-label">{labels.notifyModes[notify]}</span><ChevronDown size={13} />
    </Menu>
  </div>
  <div class="agent-writes-row">
    <span class="text">{labels.watch}<small class="hint">{labels.watchHint}</small></span>
    <Menu placement="bottom" align="end" label={labels.watch} disabled={busy || !owner} testid="agent-watch"
      items={[{ id: 'own', label: labels.watchOwn, checked: watch === null, radio: true }, ...paces.map(minutes => ({ id: String(minutes), label: watchPaceText(minutes), checked: watch === minutes, radio: true }))]}
      onpick={id => { const next = id === 'own' ? null : Number(id); if (next !== watch) void saveProfile({ watchMinutes: next }); }}>
      <span class="ui-label">{watchPaceText(watch)}</span><ChevronDown size={13} />
    </Menu>
  </div>
  <div class="agent-writes-row">
    <span class="text">{labels.morning}<small class="hint">{labels.morningHint}</small></span>
    <span class="agent-writes-morning">
      <input type="time" required aria-label={labels.at} value={time} disabled={busy || !owner || morning === null} onchange={event => void moveMorning(event.currentTarget)} data-testid="agent-morning-time" />
      <input type="checkbox" role="switch" aria-label={labels.morning} checked={morning !== null} disabled={busy || !owner} onchange={event => void toggleMorning(event.currentTarget)} data-testid="agent-morning" />
    </span>
  </div>
</fieldset>

<style>
  .agent-writes { min-width: 0; margin: 0; padding: 0; border: 0; }
  .agent-writes > .hint { margin: 0 0 2px; font-size: var(--text-xs); }
  .agent-writes-row { display: flex; align-items: center; justify-content: space-between; gap: 16px; padding: 10px 0; }
  .agent-writes-row + .agent-writes-row { border-top: 1px solid var(--color-border); }
  .text { display: flex; flex: 1; flex-direction: column; gap: 2px; min-width: 0; }
  .text .hint { font-weight: 400; }
  .agent-writes-morning { display: flex; flex: none; align-items: center; gap: 12px; }
  .agent-writes .agent-writes-morning input[type='time'] { width: auto; }
  /* A phone: the control goes under its name and line rather than squeezing them to a word per line. */
  @media (max-width: 640px) {
    .agent-writes-row { flex-wrap: wrap; gap: 8px; }
    .text { flex-basis: 100%; }
  }
</style>
