<script lang="ts">
  // A conversation that started without part of the user's setup says so
  // wherever it is named: the chat header and the Subagents list. The label is
  // the preset; its tip lists what it left out, in full or in part, its tools
  // and its rules. In the header the chip, mark and words, opens it on hover, focus or a tap;
  // a list row is itself a button, so there it stays the row's tooltip and the
  // thread's header has the rest.
  import { Feather, Scale, SlidersHorizontal } from '@lucide/svelte';
  import { contextDropped, type ThreadContextMode } from '@boite/contracts';
  import { fill, strings } from '../lib/strings';
  import InfoTip from './InfoTip.svelte';

  let { mode, compact = false, requested = false, testid = 'context-mode' }: { mode: ThreadContextMode; compact?: boolean; requested?: boolean; testid?: string } = $props();

  const Icon = $derived(mode.label === 'light' ? Feather : mode.label === 'neutral' ? Scale : SlidersHorizontal);
  const label = $derived(requested ? fill(strings.workflow.contextRequested, { label: strings.contextMode[mode.label] }) : strings.contextMode[mode.label]);
  // Parts the agent left out only in part, such as Codex's global AGENTS.md that has no switch.
  const partlyDropped = $derived((mode.partly ?? []).filter(part => part !== 'tools'));
  const detail = $derived([
    fill(strings.contextMode.heading, { label }),
    ...(contextDropped(mode).length ? [fill(strings.contextMode.without, { parts: contextDropped(mode).map(part => strings.contextMode[part]).join(', ') })] : []),
    ...(partlyDropped.length ? [fill(strings.contextMode.partly, { parts: partlyDropped.map(part => strings.contextMode[part]).join(', ') })] : []),
    ...(mode.tools ? [fill(strings.contextMode.tools, { tools: mode.tools.join(', ') })] : mode.partly?.includes('tools') ? [strings.contextMode.optionalTools] : []),
    ...(mode.rules ? [fill(strings.contextMode.withRules, { rules: mode.rules.length > 280 ? `${mode.rules.slice(0, 277)}...` : mode.rules })] : []),
  ].join('\n'));
</script>

<span class="ui-chip context-mode" class:compact data-testid={testid} data-mode={mode.label} title={compact ? detail : undefined} aria-label={compact ? detail : undefined}>
  {#if compact}<Icon size={11} strokeWidth={1.75} />{@render words()}{:else}<InfoTip icon={Icon} topic={label} text={detail} lines testid="{testid}-detail">{@render words()}</InfoTip>{/if}
</span>

{#snippet words()}<span class="label ui-label">{label}{#if mode.rules}<span class="rules">{` + ${strings.contextMode.rules}`}</span>{/if}</span>{/snippet}

<style>
  .context-mode {
    gap: 4px;
    flex: none;
    border-color: var(--color-edge);
    background: var(--color-accent-soft);
    color: var(--color-muted-foreground);
    font-size: var(--text-xs);
    font-weight: 600;
    white-space: nowrap;
  }
  /* In a list row it sits beside the reasoning level and takes its size. */
  .context-mode.compact { height: auto; padding: 2px 6px 2px 5px; gap: 3px; }
  .rules { font-weight: 500; color: var(--color-subtle); }
  .context-mode :global(svg) { flex: none; }
</style>
