<script lang="ts">
  import SettingsSection from './SettingsSection.svelte';
  import { BOITE_INSTRUCTION_BLOCKS, BOITE_INSTRUCTION_GROUPS, BOITE_INSTRUCTION_MAX, type BoiteInstructionBlock, type BoiteInstructionGroup, type BoiteInstructions } from '@boite/contracts';
  import { ChevronRight, Lock } from '@lucide/svelte';
  import { confirm } from '../lib/confirm.svelte';
  import { errorText } from '../lib/errors';
  import { count } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import { tick } from 'svelte';
  import type { Store } from '../lib/store.svelte';

  /**
   * The text Boite adds to agents, block by block (`boite-instructions.ts` in
   * contracts): each with its default, the owner's edit in a textarea, a
   * per-block Reset and a Reset all behind the app's confirm.
   */
  let { store }: { store: Store } = $props();
  const t = strings.boiteInstructions;
  let edits = $derived<BoiteInstructions>(store.settings?.boiteInstructions ?? {});
  let editedCount = $derived(Object.keys(edits).length);
  /** The block being edited and its draft; one at a time. */
  let open = $state<string | null>(null);
  let draft = $state('');
  let busy = $state(false);
  let error = $state('');
  const label = (id: string) => (t.blocks as Record<string, string>)[id] ?? id;
  const when = (id: string) => (t.when as Record<string, string | undefined>)[id];
  const variantLabel = (id: string, variant: string) => (t.variants as Record<string, string | undefined>)[`${id}.${variant}`] ?? variant;
  const byGroup = (group: BoiteInstructionGroup): readonly BoiteInstructionBlock[] => BOITE_INSTRUCTION_BLOCKS.filter(block => block.group === group);
  const edited = (id: string) => Object.hasOwn(edits, id);
  const current = (block: BoiteInstructionBlock) => edited(block.id) ? edits[block.id]! : block.text;
  /** A read-only template cut into its text and the `{value}` labels the core fills per conversation. */
  const parts = (text: string) => text.split(/(\{[^}]+\})/).filter(Boolean).map(part => part.startsWith('{') && part.endsWith('}') ? { value: true, text: part.slice(1, -1) } : { value: false, text: part });

  /** One block saved, or reset with null, on the core's current edits; reset all is the whole map. */
  async function save(change: { id: string; text: string | null } | 'all'): Promise<boolean> {
    busy = true;
    error = '';
    try {
      return change === 'all' ? await store.saveSettings({ boiteInstructions: {} }) : await store.saveBoiteInstruction(change.id, change.text);
    } catch (cause) {
      error = errorText(cause);
      return false;
    } finally { busy = false; }
  }

  function start(block: BoiteInstructionBlock) {
    open = block.id;
    draft = current(block);
    error = '';
    // Edit lands in the text with the caret after it, ready to type.
    void tick().then(() => {
      const field = document.querySelector<HTMLTextAreaElement>(`[data-block="${block.id}"] textarea`);
      field?.focus();
      field?.setSelectionRange(field.value.length, field.value.length);
    });
  }

  async function keep(block: BoiteInstructionBlock) {
    // The default typed back is no edit: the block follows Boite's text again.
    if (await save({ id: block.id, text: draft === block.text ? null : draft })) open = null;
  }

  /** An edit is the owner's own text: like Reset all, losing it asks first. */
  async function reset(id: string) {
    const ok = await confirm.ask({ title: fill(t.resetTitle, { block: label(id) }), body: t.resetBody, confirmLabel: t.reset, cancelLabel: strings.common.cancel, danger: true });
    if (ok && await save({ id, text: null }) && open === id) open = null;
  }

  async function resetAll() {
    const ok = await confirm.ask({
      title: t.resetAllTitle,
      body: editedCount === 1 ? t.resetAllBodyOne : fill(t.resetAllBody, { count: count(editedCount) }),
      confirmLabel: t.resetAll,
      cancelLabel: strings.common.cancel,
      danger: true,
    });
    if (ok && await save('all')) open = null;
  }
</script>

{#snippet template(text: string)}{#each parts(text) as part, index (index)}{#if part.value}<span class="value" data-testid="boite-instruction-value">{part.text}</span>{:else}{part.text}{/if}{/each}{/snippet}

<SettingsSection title={t.heading} id="settings-boite-instructions" testid="boite-instructions">
  {#snippet actions()}
    <button type="button" class="ghost small" disabled={busy || editedCount === 0 || !store.settings} onclick={() => void resetAll()} data-testid="boite-instructions-reset-all"><span class="ui-label">{t.resetAll}</span></button>
  {/snippet}
  <p class="hint">{t.hint}</p>
  {#if error}<p class="error" role="alert" data-testid="boite-instructions-error">{error}</p>{/if}
  {#each BOITE_INSTRUCTION_GROUPS as group (group)}
    {@const blocks = byGroup(group)}
    {@const changed = blocks.filter(block => edited(block.id)).length}
    <details class="group" data-testid="boite-instructions-group-{group}" open={group === 'every' || changed > 0}>
      <summary><span class="ui-label">{t.groups[group]}</span>{#if changed}<span class="mark ui-label">{t.edited} · {count(changed)}</span>{/if}<ChevronRight size={14} class="fold-caret" /></summary>
      {#each blocks as block (block.id)}
        <div class="block" class:edited={edited(block.id)} data-testid="boite-instruction" data-block={block.id}>
          <div class="block-top">
            <span class="name ui-label">{label(block.id)}</span>
            {#if !block.editable}<span class="mark muted ui-label"><Lock size={12} />{t.readOnly}</span>
            {:else if edited(block.id)}<span class="mark ui-label" data-testid="boite-instruction-edited">{t.edited}</span>{/if}
            <span class="spacer"></span>
            {#if block.editable && open !== block.id}
              <button type="button" class="ghost small" disabled={busy || !store.settings} onclick={() => start(block)} data-testid="boite-instruction-edit"><span class="ui-label">{t.edit}</span></button>
            {/if}
            {#if edited(block.id)}
              <button type="button" class="ghost small" disabled={busy} onclick={() => void reset(block.id)} data-testid="boite-instruction-reset"><span class="ui-label">{t.reset}</span></button>
            {/if}
          </div>
          {#if when(block.id)}<p class="when">{when(block.id)}</p>{/if}
          {#if open === block.id}
            <textarea bind:value={draft} rows="4" maxlength={BOITE_INSTRUCTION_MAX} spellcheck="false" aria-label={label(block.id)} disabled={busy} data-testid="boite-instruction-text"></textarea>
            <div class="form-actions">
              <span class="length">{fill(t.length, { count: count(draft.length), max: count(BOITE_INSTRUCTION_MAX) })}</span>
              <button type="button" class="ghost small" disabled={busy} onclick={() => { open = null; }}><span class="ui-label">{strings.common.cancel}</span></button>
              <button type="button" class="primary small" disabled={busy} onclick={() => void keep(block)} data-testid="boite-instruction-save"><span class="ui-label">{strings.common.save}</span></button>
            </div>
          {:else if current(block) === ''}
            <p class="when" data-testid="boite-instruction-left-out">{t.leftOut}</p>
          {:else if !block.editable}
            <pre class="text" data-testid="boite-instruction-current">{@render template(block.text)}</pre>
            {#each block.variants ?? [] as variant (variant.id)}
              <div class="variant" data-testid="boite-instruction-variant" data-variant={variant.id}>
                <p class="when">{variantLabel(block.id, variant.id)}</p>
                <pre class="text">{@render template(variant.text)}</pre>
              </div>
            {/each}
          {:else}
            <pre class="text" data-testid="boite-instruction-current">{current(block)}</pre>
          {/if}
          {#if !block.editable}<p class="when">{t.readOnlyHint}</p>{/if}
        </div>
      {/each}
    </details>
  {/each}
</SettingsSection>

<style>
  .hint, .when, .length { color: var(--color-muted-foreground); font-size: var(--text-sm); line-height: 1.5; margin: 0; }
  .hint { padding-top: var(--space-3); }
  .group { border-top: 1px solid var(--color-border); margin-top: var(--space-3); padding-top: var(--space-2); }
  .group > summary { display: flex; align-items: center; gap: var(--space-2); cursor: pointer; list-style: none; font-weight: 600; font-size: var(--text-sm); padding: var(--space-2) 0; }
  .group > summary::-webkit-details-marker { display: none; }
  .group > summary :global(.fold-caret) { margin-left: auto; }
  .block { display: grid; gap: var(--space-2); padding: var(--space-3); margin-bottom: var(--space-2); border: 1px solid var(--color-border); border-radius: var(--radius-md); background: var(--color-surface-2); min-width: 0; }
  .block.edited { box-shadow: inset 3px 0 0 var(--color-accent); }
  .block-top { display: flex; align-items: center; gap: var(--space-2); flex-wrap: wrap; min-height: 28px; }
  .name { font-size: var(--text-sm); font-weight: 600; }
  .spacer { flex: 1; }
  .mark { display: inline-flex; align-items: center; gap: 4px; font-size: var(--text-xs); padding: 1px 8px; border-radius: var(--radius-full); background: var(--color-accent-soft); color: var(--color-accent-ink); font-weight: 500; }
  .mark.muted { color: var(--color-muted-foreground); }
  .text { margin: 0; white-space: pre-wrap; overflow-wrap: anywhere; font-family: var(--font-mono); font-size: var(--text-xs); line-height: 1.5; color: var(--color-foreground); max-height: 220px; overflow-x: hidden; overflow-y: auto; }
  .value { font-family: var(--font-sans); font-style: italic; padding: 0 4px; border-radius: var(--radius-sm); background: var(--color-accent-soft); color: var(--color-accent-ink); }
  .variant { display: grid; gap: var(--space-1); padding-left: var(--space-3); border-left: 2px solid var(--color-border); }
  textarea { width: 100%; min-height: 120px; resize: vertical; font-family: var(--font-mono); font-size: var(--text-xs); }
  .form-actions { display: flex; align-items: center; justify-content: flex-end; gap: var(--space-2); flex-wrap: wrap; }
  .length { margin-right: auto; }
</style>
