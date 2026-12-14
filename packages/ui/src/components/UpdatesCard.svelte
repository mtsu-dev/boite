<script lang="ts">
  import { lockedBy } from '../lib/policy';
  import { ArrowRight, CircleArrowDown, ExternalLink, RefreshCw, RotateCw } from '@lucide/svelte';
  import { androidApp, appUpdater, showAppUpdateUi, type AppUpdater, type UpdateChannel } from '../lib/app-update.svelte';
  import { appUpdateInstall } from '../lib/app-update-install.svelte';
  import { updateEverything, type PartState } from '../lib/update-everything.svelte';
  import { listedName, machineName, workspace } from '../lib/workspace.svelte';
  import { bytes, time } from '../lib/format';
  import { fill, strings } from '../lib/strings';
  import ChannelChoice from './ChannelChoice.svelte';
  import InfoTip from './InfoTip.svelte';
  import PolicyLock from './PolicyLock.svelte';

  /**
   * Boite's updates in one card, nothing folded: the version this app runs
   * and the one found, the channel it follows, one button to look and one to
   * update. What the other machines have pending, Boite there and its agents,
   * is listed under it and goes with the same button.
   */

  const RELEASES = 'https://github.com/mtsu-dev/boite/releases';

  /** The desktop app's updater; `native` is false in a browser, which has none. */
  let { updater = appUpdater, native = showAppUpdateUi() }: { updater?: AppUpdater; native?: boolean } = $props();

  const uid = $props.id();
  let checking = $state(false);
  const app = $derived(native ? updater.snapshot : null);
  const supported = $derived(app?.supported === true);
  /** In a browser, Boite is the machine the page shows. */
  const current = $derived(supported ? app!.currentVersion : workspace.active.core?.version ?? '');
  const found = $derived(supported && app!.version && ['available', 'downloading', 'ready', 'waiting', 'installing', 'error'].includes(app!.phase) ? app!.version : null);
  /**
   * Where to get Boite by hand when the updater fails: the release it found,
   * else the channel's newest (Nightly builds are prereleases, which
   * `releases/latest` skips).
   */
  const manualDownload = $derived(found ? `${RELEASES}/tag/v${encodeURIComponent(found)}` : app?.channel === 'nightly' ? RELEASES : `${RELEASES}/latest`);
  const progress = $derived(app?.phase === 'downloading' && app.total ? Math.min(100, (app.received / app.total) * 100) : null);
  /** What the other machines would update, and this computer's agents. */
  const others = $derived(updateEverything.plan.flatMap((machine) => machine.parts
    .filter((part) => !(machine.local && part.id === 'app'))
    .map((part) => ({ id: machine.id, machine: workspace.machines.find((entry) => entry.id === machine.id), label: machine.label, part }))));
  // Failed parts can still be retried by Update all. Their details are in the machine rows.
  const visibleParts = $derived(others.filter(({ part }) => part.state !== 'failed'));
  const othersStartable = $derived(others.some(({ part }) => part.startable));
  /** A release downloaded and nothing else to start: the button restarts into it. */
  const restarts = $derived(app?.phase === 'ready' && !othersStartable);
  const busy = $derived(updateEverything.running || appUpdateInstall.preparing || ['downloading', 'installing'].includes(app?.phase ?? ''));
  const appStartable = $derived(supported && ['available', 'ready', 'error'].includes(app!.phase) && app!.version !== null);
  const canUpdate = $derived(!busy && (restarts ? !updateEverything.localBusy : appStartable || othersStartable));
  const connected = $derived(workspace.machines.some((machine) => machine.store.connection === 'ready'));
  /** With no updater of its own, the card speaks for the machine the page shows: out of reach, it says so rather than "Up to date". */
  const shown = $derived(workspace.machines.find((machine) => machine.store === workspace.active));
  const unreached = $derived(!supported && shown !== undefined && workspace.active.connection !== 'ready');
  /** The core this window's shell started: `autoInstallUpdates` is its setting. */
  const local = $derived(workspace.machines.find((machine) => machine.store.localCore)?.store);
  const autoShown = $derived(supported && local?.owner === true && local.settings !== null && local.settings !== undefined);
  /** The admin policy of this computer decides the app's updates: `off` checks nothing, any value holds the automatic install. */
  const appPolicy = $derived(lockedBy(local?.policy, 'updates.app') ? local?.policy?.values.updates?.app ?? null : null);
  /** The policy turns the app's updates off: a state the card states, not a failed check. */
  const policyOff = $derived(supported && appPolicy === 'off');
  const appError = $derived(!policyOff && (app?.phase === 'error' || (app?.phase === 'ready' && app?.error !== null)));

  async function toggleAuto(input: HTMLInputElement) {
    if (!local || !await local.saveSettings({ autoInstallUpdates: input.checked })) input.checked = local?.settings?.autoInstallUpdates === true;
  }

  /*
   * One state in words and buttons: "Up to date" never sits beside an Update
   * it cannot start, and another machine's pending update reads as
   * one available here, where its button is.
   */
  function status(): string {
    if (policyOff) return strings.appUpdate.policyOff;
    if (othersStartable && (!app || !app.supported || app.phase === 'current' || app.phase === 'idle')) return strings.harnessUpdates.availableShort;
    if (unreached) return fill(strings.machines.offlineLine, { machine: machineName(shown!) });
    if (!app) return strings.serverUpdate.current;
    if (!app.supported) return strings.appUpdate.unsupported;
    switch (app.phase) {
      case 'checking': return strings.appUpdate.checking;
      case 'available': return strings.harnessUpdates.availableShort;
      case 'downloading':
        return app.total === null
          ? fill(strings.appUpdate.downloaded, { received: bytes(app.received) })
          : fill(strings.appUpdate.downloading, { received: bytes(app.received), total: bytes(app.total) });
      case 'ready': return updater.errorShown ?? strings.updateAll.ready;
      // On Android nothing waits for agents: the system's own dialog confirms.
      case 'waiting': return androidApp() ? strings.appUpdate.androidInstalling : strings.appUpdate.waiting;
      case 'installing': return androidApp() ? strings.appUpdate.androidInstalling : strings.appUpdate.installing;
      case 'current': return strings.serverUpdate.current;
      case 'blocked': return fill(strings.appUpdate.blocked, { version: app.version ?? '' });
      case 'error': return updater.errorShown ?? strings.appUpdate.failed;
      default: return strings.appUpdate.idle;
    }
  }

  function partState(state: PartState, percent: number | null): string | null {
    switch (state) {
      case 'downloading': return strings.updateAll.downloading(percent);
      case 'ready': return strings.updateAll.restartsNext;
      case 'waiting': return strings.updateAll.waiting;
      case 'installing': return strings.updateAll.installing;
      case 'updating': return strings.updateAll.updating;
      default: return null;
    }
  }

  /** One button for everything that updates: this app, Boite on each machine and the agents there. */
  async function check() {
    if (checking) return;
    checking = true;
    try {
      if (supported && appPolicy !== 'off') updater.checkNow();
      await Promise.all(workspace.machines.filter((machine) => machine.store.connection === 'ready' && machine.store.owner).flatMap((machine) => [
        machine.store.loadHarnessUpdates(true),
        ...(machine.store.localCore ? [] : [machine.store.serverUpdater.load(true), machine.store.serverUpdater.loadDesktop()])
      ]));
    } finally {
      checking = false;
    }
  }

  function update() {
    if (restarts) void appUpdateInstall.request(updater);
    else void updateEverything.run();
  }

  /** Nightly comes here only once its dialog was confirmed: the consent the shell requires of every Nightly check. */
  function choose(channel: UpdateChannel, consent: boolean): Promise<void> {
    return updater.switchChannel(channel, consent);
  }
</script>

<section class="card updates" id="settings-updates" data-testid="app-updates-card" aria-label={strings.appUpdate.updates}>
  <div class="line">
    <p class="version" data-testid="updates-version">
      <span class="name">Boite</span>
      <span class="number">{current}</span>
      {#if found}<ArrowRight size={13} aria-hidden="true" /><span class="number target" data-testid="updates-found">{found}</span>{/if}
    </p>
    {#if supported}
      <!-- The policy that turns app updates off holds the channel too: the shell checks neither. -->
      <span class="channel-box">
        <ChannelChoice channel={app!.channel} disabled={app!.phase === 'waiting' || app!.phase === 'installing' || appPolicy === 'off'} onchoose={choose} />
        {#if appPolicy === 'off'}<PolicyLock store={local!} keys={['updates.app']} />{/if}
      </span>
    {/if}
  </div>
  <div class="line">
    <p class="status" class:offer={!appError && (app?.phase === 'available' || app?.phase === 'ready' || othersStartable)}
      class:error={appError} role="status" aria-live="polite" data-testid="app-update-status">
      <span>{status()}</span>
      {#if supported && !policyOff && updater.lastCheckedAt !== null && app!.phase !== 'checking'}<span class="subtle">{fill(strings.appUpdate.lastChecked, { time: time(updater.lastCheckedAt) })}</span>{/if}
      {#if appError && supported}<a class="changelog" href={manualDownload} target="_blank" rel="noopener noreferrer" data-testid="app-update-manual"><span class="ui-label">{strings.appUpdate.manualDownload}</span><ExternalLink size={12} /></a>
      {:else if found}<a class="changelog" href={`${RELEASES}/tag/v${encodeURIComponent(found)}`} target="_blank" rel="noopener noreferrer" data-testid="app-update-changelog"><span class="ui-label">{strings.appUpdate.changelog}</span><ExternalLink size={12} /></a>{/if}
    </p>
    <div class="actions">
      <button type="button" class="small" data-testid="updates-check-all" disabled={checking || app?.phase === 'checking' || (!connected && !supported)} aria-busy={checking || app?.phase === 'checking'} onclick={() => void check()}>
        <RefreshCw size={13} class={checking || app?.phase === 'checking' ? 'spinning' : undefined} /><span class="ui-label">{checking || app?.phase === 'checking' ? strings.appUpdate.checkingAction : strings.appUpdate.check}</span>
      </button>
      {#if app?.phase === 'waiting'}
        <button type="button" class="small" data-testid="app-update-cancel" disabled={updater.cancelling} aria-busy={updater.cancelling} onclick={() => void updater.cancelInstall()}>
          <span class="ui-label">{strings.common.cancel}</span>
        </button>
      {:else if canUpdate || busy}
        <button type="button" class="primary small" data-testid="updates-run-all" disabled={!canUpdate} aria-busy={busy} onclick={update}>
          {#if restarts}<RotateCw size={13} />{:else}<CircleArrowDown size={13} />{/if}
          <span class="ui-label">{busy ? strings.updateAll.busy : restarts ? strings.updateAll.restart : strings.appUpdate.readyAction}</span>
        </button>
      {/if}
    </div>
  </div>
  {#if app?.phase === 'downloading'}
    <div class="track" class:indeterminate={progress === null} role="progressbar" aria-label={strings.appUpdate.progress}
      aria-valuemin={progress === null ? undefined : 0} aria-valuemax={progress === null ? undefined : 100} aria-valuenow={progress === null ? undefined : Math.round(progress)}>
      <span style:width={progress === null ? '40%' : `${progress}%`}></span>
    </div>
  {/if}
  {#if autoShown}
    <label class="auto" for="{uid}-auto-install" data-testid="app-update-auto">
      <span class="words"><span class="ui-label-box"><span class="ui-label">{strings.appUpdate.autoInstall}</span><InfoTip topic={strings.appUpdate.autoInstall} text={strings.appUpdate.autoInstallHint} /><PolicyLock store={local!} keys={['updates.app']} /></span><span class="effect" id="{uid}-auto-install-effect">{strings.settings.effects.appAutoInstall}</span></span>
      <input id="{uid}-auto-install" aria-describedby="{uid}-auto-install-effect" type="checkbox" role="switch" data-testid="app-update-auto-switch"
        checked={local!.settings?.autoInstallUpdates === true} disabled={local!.connection !== 'ready' || appPolicy !== null}
        onchange={(event) => void toggleAuto(event.currentTarget)} />
    </label>
  {/if}
  {#if visibleParts.length > 0}
    <ul class="others" data-testid="updates-others">
      {#each visibleParts as { id, machine, label, part } (`${id}/${part.id}`)}
        {@const note = partState(part.state, part.percent)}
        <li data-testid="updates-other" data-part={part.id}>
          <span class="where">{machine ? listedName(machine) : label}</span>
          <span class="what">{part.name}</span>
          <span class="number">{part.from ?? ''}</span>
          <ArrowRight size={12} aria-hidden="true" />
          <span class="number target">{part.version}</span>
          {#if note}<span class="note">{note}</span>{/if}
          <!-- A server still downloading or waiting for its agents can be told not to. -->
          {#if part.id === 'boite' && machine?.store.owner && (part.state === 'downloading' || part.state === 'waiting')}
            <button type="button" class="ghost small cancel" data-testid="server-update-cancel" disabled={machine.store.connection !== 'ready' || machine.store.serverUpdater.busy}
              onclick={() => void machine.store.serverUpdater.cancel()}><span class="ui-label">{strings.common.cancel}</span></button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</section>

<style>
  .channel-box { display: inline-flex; align-items: center; }
  .updates { display: grid; gap: 10px; padding: 16px 20px; }
  .line { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 8px 16px; min-width: 0; }
  p { margin: 0; }
  .version { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; min-width: 0; color: var(--color-muted-foreground); }
  .name { color: var(--color-foreground); font-weight: 600; font-size: var(--text-md); }
  /* A version is a label here, not code: the UI face, with figures that line up. */
  .number { font-size: var(--text-sm); font-variant-numeric: tabular-nums; overflow-wrap: anywhere; }
  .target { color: var(--color-foreground); }
  .status { display: flex; flex-wrap: wrap; align-items: baseline; gap: 4px 10px; min-width: 0; color: var(--color-muted-foreground); font-size: var(--text-sm); overflow-wrap: anywhere; }
  .status.offer > span:first-child { color: var(--color-foreground); }
  .status.error { color: var(--color-danger); }
  .subtle { color: var(--color-subtle); font-size: var(--text-xs); }
  .changelog { display: inline-flex; align-items: center; gap: 5px; color: var(--color-muted-foreground); text-decoration: none; }
  .changelog:hover { color: var(--color-foreground); text-decoration: underline; }
  .actions { display: flex; flex: none; gap: 6px; }
  .track { height: 3px; overflow: hidden; border-radius: var(--radius-sm); background: var(--color-surface-3); }
  .track span { display: block; height: 100%; border-radius: inherit; background: var(--color-accent); transition: width var(--dur-2) var(--ease-out-quint); }
  .track.indeterminate span { opacity: 0.4; }
  .others { list-style: none; margin: 4px 0 0; padding: 10px 0 0; border-top: 1px solid var(--color-border); display: grid; gap: 6px; font-size: var(--text-sm); }
  .others li { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 8px; min-width: 0; color: var(--color-muted-foreground); }
  .others :global(svg) { flex: none; }
  .where { color: var(--color-foreground); font-weight: 500; }
  .note { color: var(--color-subtle); font-size: var(--text-xs); }
  .auto { display: flex; align-items: center; justify-content: space-between; gap: 12px; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .auto > .words { display: grid; gap: 2px; min-width: 0; }
  .auto .ui-label-box { display: inline-flex; align-items: center; }
  .effect { color: var(--color-muted-foreground); font-size: var(--text-sm); line-height: 1.4; }
  .auto input { flex: 0 0 40px; width: 40px; }
  .cancel { margin-left: auto; }
  .actions :global(.spinning) { animation: spin 1s linear infinite var(--loops); }
  :global(html[data-motion='reduced']) .actions :global(.spinning) { animation: none; }
  @media (prefers-reduced-motion: reduce) { .actions :global(.spinning) { animation: none; } }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .updates { padding: 14px 16px; }
    .actions { width: 100%; }
    .actions button { flex: 1; min-height: var(--touch-target); }
    .auto { min-height: var(--touch-target); }
  }
</style>
