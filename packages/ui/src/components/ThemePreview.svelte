<script lang="ts">
  import { paletteTokens, type Palette } from '../lib/color-math';
  import { fill, strings } from '../lib/strings';

  /**
   * One small thread in a palette's own colours: the sidebar with the open
   * thread selected and one that needs the user, a message and its answer,
   * the composer. The palette's tokens are set on the box alone, so what it
   * shows is never saved and the app around it keeps its colours.
   */
  let { palette, name, trying = false, current, onuse, oncancel }: {
    palette: Palette;
    name: string;
    /** A palette pointed at, not the one in use. */
    trying?: boolean;
    /** The name of the palette in use, for the way back. */
    current?: string;
    onuse?: () => void;
    oncancel?: () => void;
  } = $props();

  const words = $derived(strings.settings.colors.preview);
  const style = $derived(Object.entries(paletteTokens(palette)).map(([key, value]) => `${key}: ${value}`).join('; '));
</script>

<div class="theme-preview" data-testid="theme-preview" data-trying={trying || undefined}>
  <div class="scene" role="img" aria-label="{words.label}: {name}" {style} data-testid="theme-preview-scene">
    <div class="side">
      <span class="row selected" data-testid="theme-preview-selected"><span class="ui-label">{words.thread}</span></span>
      <span class="row"><span class="ui-label">{words.other}</span><span class="alert" data-testid="theme-preview-alert"><i></i>{words.alert}</span></span>
    </div>
    <div class="thread">
      <p class="bubble" data-testid="theme-preview-message">{words.message}</p>
      <p class="reply">{words.reply}</p>
      <span class="composer"><i></i><span class="send"></span></span>
    </div>
  </div>
  <div class="caption" aria-live="polite">
    <span class="ui-label" data-testid="theme-preview-caption">{fill(trying ? words.trying : words.current, { name })}</span>
    {#if trying && onuse}
      <span class="buttons">
        {#if oncancel && current}<button type="button" class="small ghost" data-testid="theme-preview-cancel" onclick={oncancel}><span class="ui-label">{fill(words.cancel, { name: current })}</span></button>{/if}
        <button type="button" class="small" data-testid="theme-preview-use" onclick={onuse}><span class="ui-label">{fill(words.use, { name })}</span></button>
      </span>
    {/if}
  </div>
</div>

<style>
  .theme-preview { display: grid; gap: var(--space-2); margin-top: var(--space-3); }
  .scene { display: flex; overflow: hidden; min-height: 128px; border-radius: var(--radius-md); background: var(--color-background); color: var(--color-foreground); box-shadow: inset 0 0 0 1px var(--color-frame-edge); font-size: var(--text-xs); line-height: 1.4; transition: background var(--motion-duration) var(--motion-curve); }
  .side { display: flex; flex-direction: column; gap: 2px; flex: 0 0 38%; min-width: 0; padding: var(--space-2); background: var(--color-frame); border-right: 1px solid var(--color-frame-edge); }
  .row { display: flex; align-items: center; gap: 6px; min-width: 0; padding: 4px 6px; border-radius: var(--radius-sm); color: var(--color-muted-foreground); }
  .row .ui-label { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .row.selected { background: var(--color-selection); color: var(--color-foreground); }
  /* The thread that needs the user: the accent's mark and word, as the sidebar shows it. */
  .alert { display: inline-flex; flex: none; align-items: center; gap: 4px; margin-left: auto; padding: 0 6px; border-radius: var(--radius-full); background: color-mix(in oklab, var(--color-accent) 20%, transparent); color: var(--color-foreground); white-space: nowrap; }
  .alert i { width: 6px; height: 6px; border-radius: 50%; background: var(--color-accent); }
  .thread { display: flex; flex-direction: column; gap: 6px; flex: 1; min-width: 0; padding: var(--space-2) var(--space-3); }
  .bubble, .reply { margin: 0; }
  .bubble { align-self: flex-end; max-width: 85%; padding: 4px 8px; border-radius: var(--radius-md); background: var(--color-surface-2); border: 1px solid var(--color-border); }
  .reply { color: var(--color-foreground); }
  .composer { display: flex; align-items: center; justify-content: space-between; gap: 4px; height: 22px; margin-top: auto; padding: 0 3px 0 8px; border-radius: var(--radius-full); background: var(--color-surface); box-shadow: inset 0 0 0 1px var(--color-border); }
  .composer i { width: 40%; height: 2px; border-radius: var(--radius-full); background: var(--color-subtle); }
  .send { width: 16px; height: 16px; border-radius: 50%; background: var(--color-accent); }
  .caption { display: flex; align-items: center; justify-content: space-between; flex-wrap: wrap; gap: var(--space-2); min-height: var(--control-sm); color: var(--color-muted-foreground); font-size: var(--text-sm); }
  [data-trying] .caption { color: var(--color-foreground); }
  .buttons { display: inline-flex; flex-wrap: wrap; gap: var(--space-1); }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .buttons button { min-height: var(--touch-target); }
  }
</style>
