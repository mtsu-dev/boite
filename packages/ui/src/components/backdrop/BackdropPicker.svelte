<script lang="ts">
  import { markFeature } from '@boite/contracts';
  import { backdrop } from '../../lib/backdrop/choice.svelte';
  import { watchPalette } from '../../lib/backdrop/palette';
  import previews from '../../lib/backdrop/previews.png?url';
  import { BACKDROP_SCENES } from '../../lib/backdrop/scenes';
  import { strings } from '../../lib/strings';
  import SettingField from '../SettingField.svelte';

  markFeature('boite-feature:draft-backdrop');

  const modes = ['off', 'random'] as const;

  /** One strip per theme, painted with the device's colours. Opening Settings
   * never needs the twelve scene modules or their animation loops. */
  function swatches(grid: HTMLElement) {
    const strip = document.createElement('canvas');
    const ctx = strip.getContext('2d', { willReadFrequently: true });
    if (!ctx) return;
    const image = new Image();
    let unwatch: (() => void) | undefined;
    image.onload = () => {
      const tiles = grid.querySelectorAll('canvas');
      const width = image.width / tiles.length;
      const height = image.height / 2;
      strip.width = image.width;
      strip.height = height;
      unwatch = watchPalette(grid, ({ paper, ink, accent, dark }) => {
        ctx.drawImage(image, 0, dark ? 0 : -height);
        const bitmap = ctx.getImageData(0, 0, strip.width, height);
        const pixels = bitmap.data;
        for (let j = 0; j < pixels.length; j += 4) {
          const u = pixels[j]! / 255, v = pixels[j + 1]! / 255;
          for (let i = 0; i < 3; i++) pixels[j + i] = (1 - u - v) * paper[i]! + u * ink[i]! + v * accent[i]!;
        }
        tiles.forEach((canvas, index) => {
          canvas.width = width;
          canvas.height = height;
          canvas.getContext('2d')?.putImageData(bitmap, -index * width, 0);
        });
      });
    };
    image.src = previews;
    return {
      destroy() {
        image.onload = null;
        unwatch?.();
      }
    };
  }
</script>

<SettingField id="settings-backdrop" field={false} role="group" aria-label={strings.settings.backdrop}
  title={strings.settings.backdrop} help={strings.settings.backdropHint}>
  {#snippet control()}
    <div class="segmented">
      {#each modes as mode (mode)}
        <button type="button" class:on={backdrop.choice === mode} aria-pressed={backdrop.choice === mode}
          data-testid="backdrop-{mode}" onclick={() => backdrop.set(mode)}>
          <span class="ui-label">{mode === 'off' ? strings.settings.backdropOff : strings.settings.backdropRandom}</span>
        </button>
      {/each}
    </div>
  {/snippet}
  <div class="scenes" use:swatches>
    {#each BACKDROP_SCENES as id (id)}
      <button type="button" aria-pressed={backdrop.choice === id} data-testid="backdrop-{id}" onclick={() => backdrop.set(id)}>
        <canvas aria-hidden="true" width="128" height="87"></canvas>
        <span class="ui-label">{strings.settings.backdropScenes[id]}</span>
      </button>
    {/each}
  </div>
</SettingField>

<style>
  .scenes {
    display: grid;
    grid-template-columns: repeat(6, minmax(0, 1fr));
    gap: var(--space-3) var(--space-2);
    padding: var(--space-1);
  }
  .scenes button {
    display: flex;
    height: auto;
    min-width: 0;
    flex-direction: column;
    align-items: center;
    gap: var(--space-1);
    padding: 0;
    background: transparent;
    color: var(--color-subtle);
    border: 0;
    border-radius: var(--radius-md);
    font-size: var(--text-sm);
    cursor: pointer;
  }
  .scenes .ui-label {
    max-width: 100%;
    margin-block: 0;
    padding-block: var(--space-1);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  canvas {
    display: block;
    width: 100%;
    height: auto;
    border-radius: var(--radius-md);
    outline: 1px solid var(--color-border);
    outline-offset: -1px;
  }
  .scenes button:hover, .scenes button[aria-pressed=true] { color: var(--color-foreground); }
  button:hover canvas { outline-color: var(--color-subtle); }
  button[aria-pressed=true] canvas { outline: 2px solid var(--color-accent); outline-offset: 1px; }
  @media (max-width: 960px) {
    .segmented button { flex: 1 1 auto; }
    .scenes { grid-template-columns: repeat(3, minmax(0, 1fr)); }
  }
</style>
