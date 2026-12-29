<script lang="ts">
  import { providerLogoOf } from '../lib/provider-logos';
  import { quotaLogo } from '../lib/quota-logos.svelte';

  /**
   * The provider's own mark in its own colours, or its initial in
   * `currentColor` when nothing is drawn for that id. The tile around it
   * carries the name. A gateway names and draws its own quota groups: `name`
   * is the word it uses, and `logo` the version of the image it gives, shown
   * as it comes. The mark or the initial stands in when it gives none.
   */
  let {
    providerId,
    name,
    logo: version,
    size = 18
  }: {
    providerId: string;
    name?: string;
    logo?: string;
    size?: number;
  } = $props();

  let given = $derived(quotaLogo(version));
  /** The one that did not decode: a broken picture is never shown. */
  let broken = $state<string | undefined>(undefined);
  let logo = $derived(providerLogoOf(providerId));
  let initial = $derived(((name ?? providerId).trim()[0] ?? '?').toUpperCase());
</script>

{#snippet image(url: string, theme?: 'dark' | 'light')}
  <img class="given {theme ?? ''}" src={url} width={size} height={size} alt="" aria-hidden="true" draggable="false" decoding="async"
    data-logo={providerId} onerror={() => (broken = version)} />
{/snippet}

{#if given && broken !== version}
  <!-- The stylesheet picks one of the two, as it does for a mark of our own. -->
  {@render image(given.dark, given.light ? 'dark' : undefined)}
  {#if given.light}{@render image(given.light, 'light')}{/if}
{:else if given === null}
  <span class="awaited" style="width: {size}px; height: {size}px" aria-hidden="true"></span>
{:else if logo}
  <svg
    class="logo"
    width={size}
    height={size}
    viewBox={logo.viewBox}
    aria-hidden="true"
    focusable="false"
    data-logo={providerId}
  >
    {#if logo.kind === 'image'}
      <image href={logo.href} width={logo.width} height={logo.height} />
    {:else}
      {#if logo.tile}
        <rect width={logo.tile.width} height={logo.tile.height} rx={logo.tile.rx} fill={logo.tile.fill} />
      {/if}
      {#each logo.paths as path, index (index)}
        {#if typeof path.fill === 'string'}
          <path d={path.d} fill={path.fill} fill-rule={path.evenOdd ? 'evenodd' : undefined} />
        {:else}
          <!-- The theme decides between the two, in CSS, so a switch repaints
               the mark without touching the component. -->
          <path
            class="themed"
            d={path.d}
            fill-rule={path.evenOdd ? 'evenodd' : undefined}
            style:--fill-dark={path.fill.dark}
            style:--fill-light={path.fill.light}
          />
        {/if}
      {/each}
    {/if}
  </svg>
{:else}
  <span
    class="initial"
    aria-hidden="true"
    data-initial={providerId}
    style="width: {size}px; height: {size}px; font-size: {Math.round(size * 0.72)}px"
  >
    <span class="ui-label">{initial}</span>
  </span>
{/if}

<style>
  .logo {
    display: block;
    flex: none;
  }

  .given {
    display: block;
    flex: none;
    object-fit: contain;
  }

  .given.light,
  :global(:root[data-theme='light']) .given.dark {
    display: none;
  }

  :global(:root[data-theme='light']) .given.light {
    display: block;
  }

  .awaited {
    display: block;
    flex: none;
  }

  .themed {
    fill: var(--fill-dark);
  }

  :global(:root[data-theme='light']) .themed {
    fill: var(--fill-light);
  }

  .initial {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    font-weight: 600;
    line-height: 1;
  }
</style>
