<script lang="ts">
  // The foot's first row while a permission waits on its command row out of
  // view (`lib/decision-tail.svelte.ts`): what waits, by its title, and the
  // card's own choices at its end (`DecisionActions`, the transcript's verbs:
  // Deny, Always allow, Allow once), so it is decided here in one press. A command's own words stand under the
  // title on one mono line, as on its row, so Allow once says what it runs.
  // The title scrolls back to the full row. A question needs no row: it
  // stands at the top of the composer.
  import { decisionTail, showDecision } from '../lib/decision-tail.svelte';
  import { decisionTitle } from '../lib/decision-title';
  import { describeTool } from '../lib/tool-summary';
  import { focusComposer, focusWithin } from '../lib/focus';
  import { fill, strings } from '../lib/strings';
  import { wordFit } from '../lib/word-fit';
  import DecisionActions from './DecisionActions.svelte';
  import { allowedOnItsCard, folderButtonHint, folderButtonWords, type PermissionAlways } from '../lib/permission-choice';

  let { permission, count, answer }: {
    /** The oldest waiting permission, named by its title (`lib/decision-title.ts`). */
    permission: { id: string; toolName: string; input: unknown; folder?: string };
    /** How many permissions this thread waits on, counted as Send counts what it declines: the lead says one or the number. */
    count: number;
    /** Sends the decision for `permission`, `always` with allow as the card's Always allow (`'folder'`: Always in its folder); false, or a promise of false, gives the buttons back. */
    answer: (decision: 'allow' | 'deny', always?: PermissionAlways) => unknown;
  } = $props();
  let title = $derived(decisionTitle(permission.toolName, permission.input));
  /** The command under the title, as the row's block shows it (`PermissionCard`): only a command's, a page's or a search's words. */
  let command = $derived.by(() => {
    const described = describeTool(permission.toolName, permission.input);
    const words = described.change === null && ['command', 'fetch', 'search', 'web'].includes(described.family) ? described.subject.replace(/\s+/g, ' ').trim() : '';
    return words && words !== title ? words : '';
  });

  let lead = $derived(count === 1 ? strings.composer.footDecision : fill(strings.composer.footDecisions, { count: String(count) }));

  /** The permission whose answer is on its way: both buttons stay down until it lands, a newer one gets them back. */
  let sending = $state<string | null>(null);
  let row = $state<HTMLElement>();
  let folderWords = $derived(permission.folder ? folderButtonWords(permission.folder) : null);
  /** A root command is allowed on its card only: the pill denies it or shows the card. */
  let cardOnly = $derived(allowedOnItsCard(permission.toolName));
  async function choose(choice: 'allow' | 'deny', always: PermissionAlways = false): Promise<void> {
    if (sending === permission.id) return;
    const id = permission.id;
    // A button going down drops the focus it held.
    if (focusWithin(row)) focusComposer();
    sending = id;
    // A refused or failed answer gives the buttons back, so the pill can try again.
    try {
      if ((await (always ? answer(choice, always) : answer(choice))) === false && sending === id) sending = null;
    } catch {
      if (sending === id) sending = null;
    }
  }
</script>

{#if decisionTail.away && count > 0}
  <div bind:this={row} class="foot-row decision" data-testid="decision-pill" role="group" aria-label={`${lead} ${title}`}>
    <button type="button" class="ghost show" data-testid="decision-pill-show" title={strings.composer.footShowHint} onclick={() => showDecision()}>
      <span class="dot" aria-hidden="true"></span>
      <span class="words">
        <span class="line">
          <span class="lead ui-label">{lead}</span>
          <span class="title" data-testid="decision-pill-title" title={title} use:wordFit={title}></span>
        </span>
        {#if command}<span class="mono command" data-testid="decision-pill-command" title={command} use:wordFit={command}></span>{/if}
      </span>
    </button>
    <DecisionActions>
      <button type="button" class="secondary small" data-testid="decision-pill-deny" title={strings.chat.denyKey} disabled={sending === permission.id} onclick={() => void choose('deny')}>
        <span class="ui-label">{strings.chat.deny}</span>
      </button>
      {#if !cardOnly}
      {#if permission.folder && folderWords}
        <!-- As on the card: the same tool anywhere in that folder, its name cut short, the full path in the title. -->
        <button type="button" class="secondary small always folder" data-testid="decision-pill-always-folder" title={folderButtonHint(permission.toolName, permission.folder)} aria-label={`${folderWords[0]}${permission.folder}${folderWords[2]}`} disabled={sending === permission.id} onclick={() => void choose('allow', 'folder')}>
          <span class="ui-label folder-words">{folderWords[0]}{folderWords[1]}{folderWords[2]}</span>
        </button>
      {/if}
      <!-- As on the card: the same call again runs unasked in this conversation until its mode changes. -->
      <button type="button" class="secondary small always" data-testid="decision-pill-always" title={strings.chat.alwaysAllowShortcut} disabled={sending === permission.id} onclick={() => void choose('allow', true)}>
        <span class="ui-label">{strings.chat.alwaysAllow}</span>
      </button>
      <button type="button" class="primary small" data-testid="decision-pill-allow" title={strings.chat.allowOnceKey} disabled={sending === permission.id} onclick={() => void choose('allow')}>
        <span class="ui-label">{strings.chat.allowOnce}</span>
      </button>
      {/if}
    </DecisionActions>
  </div>
{/if}

<style>
  /* A row as tall as its pair needs; on a short line the pair drops under the title (DecisionActions wraps).
     Scoped under the foot's own row rule (`ComposerFoot`), which fixes one height. */
  :global(.foot .foot-row).decision { height: auto; min-height: var(--foot-row); flex-wrap: wrap; row-gap: 0; padding-block: 3px; color: var(--color-muted-foreground); }
  /* The title is the way back to the full row: the row's words, no frame, the pointer's lift. */
  .show { display: flex; align-items: center; gap: 8px; flex: 1 1 12rem; min-width: 0; height: auto; min-height: calc(var(--foot-row) - 6px); margin-left: -8px; padding: 0 8px; justify-content: flex-start; border-radius: var(--radius-sm); color: inherit; font: inherit; font-weight: 400; }
  /* Amber says "needs you", as on the command row. */
  .dot { flex: none; width: 6px; height: 6px; margin: 0 5px; border-radius: var(--radius-full); background: var(--color-live); }
  .words { display: flex; flex-direction: column; flex: 1 1 0; min-width: 0; }
  /* The title keeps a readable width: squeezed by the lead (a longer French one) and the three buttons, it takes the line under the lead. */
  .line { display: flex; flex-wrap: wrap; align-items: baseline; column-gap: 8px; min-width: 0; }
  .lead { flex: none; white-space: nowrap; }
  /* The command as its row's block writes it, mono in the meta size, one line cut between words with the whole in its title. */
  .command { overflow: hidden; white-space: nowrap; text-overflow: ellipsis; color: var(--color-muted-foreground); font-size: var(--text-meta); line-height: 18px; text-align: left; }
  /* Two lines at most, cut between words (lib/word-fit.ts), never a stump of a word beside the lead. */
  .title { flex: 1 1 9em; min-width: 0; white-space: normal; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; overflow-wrap: anywhere; color: var(--color-foreground); font-weight: 550; text-align: left; }
  .decision > :global(.decision-actions) { flex: 0 0 auto; margin-left: auto; }
  /* A long folder name is cut short at its end; the button never outgrows the row. */
  .decision :global(.decision-actions > button.folder) { flex: 0 1 auto; min-width: 0; max-width: 14rem; }
  .folder-words { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  /* A phone: 44 px targets, and the title on its own line above them when the row is short. */
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    /* The foot's 2 px end suits a ghost Stop; a filled button keeps the frame's gap off its edge. */
    :global(.foot .foot-row).decision { padding-block: 4px; padding-right: 8px; row-gap: 4px; }
    .show { flex-basis: 14rem; min-height: 36px; margin-left: -6px; padding: 0 6px; }
    /* Drawn at 40 px in a 44 px target, as the composer's chips (ComposerBar), so a low tap stays on the button. */
    /* The choices take the row's width and wrap inside it when the three do not fit (French), never past its edge. */
    .decision > :global(.decision-actions) { flex: 1 1 100%; }
    .decision :global(.decision-actions > button) { flex: 1 1 auto; position: relative; height: 40px; padding-inline: 16px; }
    .decision :global(.decision-actions > button)::after { content: ''; position: absolute; inset: -2px 0; }
  }
</style>
