<script lang="ts">
  import { desktopShell, linuxShell } from '../lib/shell-platform';
  import { errorText } from '../lib/errors';
  import { lockedBy } from '../lib/policy';
  import { onMount, tick, untrack } from 'svelte';
  import { AppWindow, Bell, Check, Languages, MessageCircle, Minimize2, Palette, SquareTerminal, VolumeX, X } from '@lucide/svelte';
  import type { SpeechStatus } from '@boite/contracts';
  import OnboardingScene from './OnboardingScene.svelte';
  import OnboardingFound from './OnboardingFound.svelte';
  import BoiteMark from './BoiteMark.svelte';
  import { Closing } from '../lib/closing.svelte';
  import { focusedElement, restoreFocus } from '../lib/focus';
  import { mobileOverlay } from '../lib/mobile-history';
  import { fill, LOCALES, localeSetting, pickLocaleSetting, strings, type LocaleSetting } from '../lib/i18n.svelte';
  import { phoneTour, steps, type OnboardingStep } from '../lib/onboarding';
  import { closeTour, tourDrawn, tourRequested } from '../lib/onboarding.svelte';
  import { readTheme, setTheme, type Theme } from '../lib/theme';
  import { work, type Profile } from '../lib/work-prefs.svelte';
  import type { Store } from '../lib/store.svelte';
  import { toggled } from '../lib/autosave.svelte';
  import { whip } from '../lib/whip.svelte';
  import { watchMoreBelow } from '../lib/scroll-cue';

  let { store }: { store: Store } = $props();
  const inShell = desktopShell();
  /** The Linux app's webview grants no microphone: the dictation part says so instead of offering a download. */
  const noDictation = linuxShell();
  /** Focus guard and Mute agents act only on a Windows machine: elsewhere they say so and stay put. */
  const offWindows = $derived(!!store.core && store.core.os !== 'windows');
  /** Read once, as the tour opens: a window resized halfway keeps the screens it started with. */
  const phone = phoneTour();
  const screens = steps(phone);
  let index = $state(0);
  const step = $derived<OnboardingStep>(screens[index] ?? 'welcome');
  const last = $derived(index === screens.length - 1);
  let panel = $state<HTMLElement>();
  let example = $state<'agents' | 'voice' | 'panel'>('agents');
  let locale = $state<LocaleSetting>(localeSetting());
  let theme = $state<Theme>(readTheme());
  const themes = $derived([{ id: 'system', label: strings.settings.themeSystem }, { id: 'dark', label: strings.settings.themeDark }, { id: 'light', label: strings.settings.themeLight }] as const);
  /** One demo in three parts that play in a row: segments under the scene, not answers to pick from. */
  const examples = $derived([{ id: 'agents', label: strings.onboarding.demo.conversation }, { id: 'voice', label: strings.onboarding.demo.voice }, { id: 'panel', label: strings.onboarding.demo.panel }] as const);
  function exampleLead(id: typeof example): string { return id === 'voice' ? strings.onboarding.voice.body : id === 'panel' ? strings.onboarding.panel.body : strings.onboarding.agents.body; }
  /** The next part, the first after the last. A dictation download in progress holds the demo on its part. */
  function nextExample() { const at = examples.findIndex(item => item.id === example); example = examples[(at + 1) % examples.length]!.id; }
  const profiles = $derived([
    { id: 'everyday', label: strings.onboarding.profile.everyday, hint: strings.onboarding.profile.everydayHint },
    { id: 'developer', label: strings.onboarding.profile.developer, hint: strings.onboarding.profile.developerHint }
  ] as const);
  /** Picking writes the preset at once: skipping the rest of the tour keeps the answer. */
  function pickProfile(profile: Profile) { store.applyProfile(profile); }
  const overlay = new Closing();
  overlay.show();
  $effect(() => { if (!overlay.shown) closeTour(); });
  onMount(tourDrawn);
  /** What had the keyboard when the tour opened; the composer when that was nothing. */
  const previous = focusedElement();
  onMount(() => {
    // A whip out drops as the card arrives: its canvas is drawn over everything, the tour included.
    whip.held = false;
    // The tour sits beside the workspace, never in front of it: a first launch leaves the keyboard where it was, so
    // the message box takes typing at once. Asked for from the palette or Settings, it takes the keyboard.
    // Next has it, so Return moves on at once.
    if (tourRequested()) panel?.querySelector<HTMLElement>('[data-testid=onboarding-next]')?.focus({ preventScroll: true });
  });
  /** Keep notices clear until the exit ends without checking :root:has() on every list change. */
  function dockTour(panel: HTMLElement) {
    const root = panel.ownerDocument.documentElement;
    root.setAttribute('data-tour-docked', '');
    return () => root.removeAttribute('data-tour-docked');
  }
  function finish() {
    const inside = !!panel?.contains(document.activeElement);
    overlay.hide();
    // Closed from its own buttons or keys: the keyboard goes back where it was. Closed otherwise, it stays put.
    if (inside) restoreFocus(previous);
  }
  $effect(() => { if (overlay.open) return mobileOverlay(finish); });
  /**
   * Content below the fold of a short window: the footer's edge fades over it (`lib/scroll-cue.ts`).
   */
  let more = $state(false);
  function scrollCue(screen: HTMLElement) {
    return watchMoreBelow(screen, below => { more = below; });
  }
  /** The second click of a double click is the same intent: one screen, never a skipped one. */
  function turn(event: MouseEvent, next: number) {
    if (event.detail > 1) return;
    if (next === screens.length) finish(); else go(next);
  }
  function go(next: number) {
    index = Math.min(screens.length - 1, Math.max(0, next));
    void tick().then(() => {
      panel?.querySelector('.screen')?.scrollTo?.(0, 0);
      panel?.querySelector<HTMLElement>('h1')?.focus({ preventScroll: true });
    });
  }
  /** Escape closes the tour from inside it; elsewhere the key stays the app's, as every other key does. */
  function onkeydown(event: KeyboardEvent) {
    if (!overlay.open || event.key !== 'Escape' || !panel?.contains(event.target as Node | null)) return;
    event.preventDefault(); event.stopPropagation(); finish();
  }
  let tray = $state(false), trayReady = $state(false), trayBusy = $state(false);
  let error = $state('');
  async function readTray() {
    if (!inShell) return;
    try { const { invoke } = await import('@tauri-apps/api/core'); tray = await invoke<boolean>('close_behavior', {}); trayReady = true; }
    catch (cause) { error = String(cause); }
  }
  async function setTray(enabled: boolean) {
    trayBusy = true; error = '';
    try { const { invoke } = await import('@tauri-apps/api/core'); tray = await invoke<boolean>('close_behavior', { enabled }); }
    catch (cause) { error = String(cause); }
    finally { trayBusy = false; }
  }
  let speech = $state<SpeechStatus | null>(null), speechBusy = $state(false), speechError = $state(''), speechPollError = $state('');
  /** Focus inside the dictation row: moving on would remove the control under the keyboard. */
  let voiceFocus = $state(false);
  const holdExample = $derived(example === 'voice' && (!!speech?.installing || speechBusy || voiceFocus));
  $effect(() => {
    const client = store.client;
    if (step !== 'agents' || example !== 'voice' || !client || !store.owner || noDictation) return;
    let active = true;
    speech = null;
    speechPollError = '';
    let timer: ReturnType<typeof setTimeout>;
    const read = async () => {
      try { const value = await client.call('speech.status', {}); if (active) { speech = value; speechPollError = ''; } }
      catch (cause) { if (active) speechPollError = errorText(cause); }
      if (active) timer = setTimeout(() => void read(), 1500);
    };
    void read();
    return () => { active = false; clearTimeout(timer); };
  });
  async function setupVoice(cancel = false) {
    const client = store.client;
    if (!client || !store.owner) return;
    speechBusy = true; speechError = '';
    try {
      if (!cancel) {
        const config = await client.call('speech.config', {});
        if (store.client !== client || !store.owner) return;
        await client.call('speech.configure', { ...config, engine: 'local' });
      }
      if (store.client !== client || !store.owner) return;
      const value = await client.call(cancel ? 'speech.installCancel' : 'speech.install', {});
      if (store.client === client) speech = value;
    } catch (cause) { if (store.client === client) speechError = errorText(cause); }
    finally { speechBusy = false; }
  }
  $effect(() => { if (step === 'quiet') untrack(() => void readTray()); });
</script>

<svelte:window onkeydowncapture={onkeydown} />
<!--
  A card docked beside the workspace, never a dialog over it: the app makes room for it on a computer (App.svelte,
  `.body.touring`), and a phone shows it above the conversation with the message box free under it. Its X closes it
  in one click, from any screen.
-->
{#if overlay.shown}
  <section class="panel" class:shell={inShell} class:closing={overlay.closing} data-testid="onboarding" data-region="tour" {@attach dockTour} aria-labelledby="onboarding-title" tabindex="-1" bind:this={panel} use:overlay.attach onanimationend={overlay.end}>
    <header><BoiteMark size={18} /><span class="ui-label">{strings.onboarding.label}</span><button class="ghost icon" data-testid="onboarding-skip" aria-label={strings.onboarding.skip} title={strings.onboarding.skip} onclick={finish}><X size={16} /></button></header>
    {#key step}
      <div class="screen" data-testid="onboarding-step" data-step={step} {@attach scrollCue}>
        <h1 id="onboarding-title" tabindex="-1">{phone && step === 'reach' ? strings.onboarding.reach.onPhoneTitle : strings.onboarding[step].title}</h1>
        {#if step === 'welcome'}
          <p class="lead">{strings.onboarding.welcome.body}</p>
          <!-- The one way to everything else, on a computer whose owner can change the keys. -->
          {#if !phone && store.owner && store.keyLabel('palette')}<p class="lead" data-testid="onboarding-palette">{fill(strings.onboarding.welcome.palette, { keys: store.keyLabel('palette') ?? '' })}</p>{/if}
          <OnboardingScene scene="welcome" />
          <div class="preferences">
            <div class="preference"><Languages size={17} /><span class="ui-label">{strings.settings.language}</span><div class="segmented" role="group" aria-label={strings.settings.language}>
              <button class:on={locale === 'system'} aria-pressed={locale === 'system'} data-testid="onboarding-locale-system" onclick={() => { locale = 'system'; void pickLocaleSetting(locale); }}><span class="ui-label">{strings.settings.languageSystem}</span></button>
              {#each LOCALES as id (id)}<button class:on={locale === id} aria-pressed={locale === id} data-testid="onboarding-locale-{id}" onclick={() => { locale = id; void pickLocaleSetting(id); }}><span class="ui-label">{strings.settings.languageNames[id]}</span></button>{/each}
            </div></div>
            <div class="preference"><Palette size={17} /><span class="ui-label">{strings.settings.theme}</span><div class="segmented" role="group" aria-label={strings.settings.theme}>
              {#each themes as option (option.id)}<button class:on={theme === option.id} aria-pressed={theme === option.id} data-testid="onboarding-theme-{option.id}" onclick={() => { theme = option.id; setTheme(theme); }}><span class="ui-label">{option.label}</span></button>{/each}
            </div></div>
          </div>
        {:else if step === 'profile'}
          <div class="profiles" role="group" aria-labelledby="onboarding-title">
            {#each profiles as item (item.id)}
              <button class:on={work.current.profile === item.id} aria-pressed={work.current.profile === item.id} data-testid="onboarding-profile-{item.id}" onclick={() => pickProfile(item.id)}>
                {#if item.id === 'everyday'}<MessageCircle size={20} />{:else}<SquareTerminal size={20} />{/if}
                <span class="answer"><strong>{item.label}</strong><span>{item.hint}</span></span>
                {#if work.current.profile === item.id}<Check size={13} class="selected-mark" />{/if}
              </button>
            {/each}
          </div>
          <p class="detail">{strings.onboarding.profile.later}</p>
        {:else if step === 'agents'}
          <!-- Every part's sentence sits in one cell, the others unseen, so the longest sets the height and the scene under it never moves. -->
          <p class="lead chapter-lead">{#each examples as item (item.id)}<span class:current={item.id === example} aria-hidden={item.id !== example} data-testid={item.id === example ? 'onboarding-example-lead' : undefined}>{exampleLead(item.id)}</span>{/each}</p>
          {#snippet voiceSetup()}
            <div class="voice-setup" onfocusin={() => { voiceFocus = true; }} onfocusout={event => { voiceFocus = event.currentTarget.contains(event.relatedTarget as Node | null); }}>
              {#if noDictation}<p data-testid="onboarding-voice-linux">{strings.speech.linux}</p>
              {:else if speech?.ready}<p data-testid="onboarding-voice-ready">{strings.onboarding.demo.readyVoice}</p>
              {:else if speech?.installing}
                <label>{strings.onboarding.demo.installingVoice}<progress max={speech.totalBytes || 1} value={speech.downloadedBytes}></progress></label>
                <button disabled={speechBusy} onclick={() => void setupVoice(true)}><span class="ui-label">{strings.onboarding.demo.cancelVoice}</span></button>
              {:else if speech?.canInstallRuntime}
                <span class="ui-label">{strings.onboarding.demo.downloadVoice}</span><button data-testid="onboarding-voice-install" disabled={speechBusy || (lockedBy(store.policy, 'dictation') !== null && store.policy?.values.dictation === 'off')} onclick={() => void setupVoice()}><span class="ui-label">{strings.onboarding.demo.installVoice}</span></button>
              {:else}<p>{speech ? strings.onboarding.changeLater : strings.onboarding.voice.reading}</p>{/if}
              {#if speechError || speechPollError || speech?.error}<p role="alert">{speechError || speechPollError || speech?.error}</p>{/if}
            </div>
          {/snippet}
          <OnboardingScene scene={example} chapters={examples} onend={holdExample ? undefined : nextExample} onpick={id => { if (id === 'agents' || id === 'voice' || id === 'panel') { example = id; voiceFocus = false; } }} extra={example === 'voice' && store.owner ? voiceSetup : undefined} />
          <!-- Real state, kept apart from the scenes above, which never show any. -->
          <OnboardingFound {store} />
        {:else if step === 'usage'}
          <p class="lead">{strings.onboarding.usage.body}</p>
          <OnboardingScene scene="usage" />
        {:else if step === 'reach'}
          <p class="lead">{phone ? strings.onboarding.reach.onPhoneBody : strings.onboarding.demo.reachHint}</p>
          <OnboardingScene scene="reach" />
          <p class="detail">{phone ? strings.onboarding.reach.onPhoneSettings : strings.onboarding.reach.machinesBody}</p>
        {:else if step === 'quiet'}
          <p class="lead">{strings.onboarding.demo.quietBody}</p>
          <div class="quiet-scene"><OnboardingScene scene="quiet" /></div>
          <div class="rows">
            <label class="row"><Bell size={18} /><span class="ui-label">{strings.settings.notifications}</span><input type="checkbox" role="switch" data-testid="onboarding-notifications" checked={store.notifications} onchange={event => void store.setNotifications(event.currentTarget.checked)} /></label>
            {#if inShell}<label class="row"><Minimize2 size={18} /><span class="ui-label">{strings.settings.closeToTray}</span><input type="checkbox" role="switch" data-testid="onboarding-tray" checked={tray} disabled={!trayReady || trayBusy} onchange={event => void setTray(event.currentTarget.checked)} /></label>{/if}
            {#if store.owner}
              <label class="row"><AppWindow size={18} /><span><span class="ui-label">{strings.settings.focusGuard}</span>{#if offWindows}<span class="why">{strings.protection.windowsOnly}</span>{/if}</span><input type="checkbox" role="switch" data-testid="onboarding-focus-guard" checked={store.settings?.focusGuard ?? true} disabled={offWindows} onchange={event => void toggled(event.currentTarget, focusGuard => store.saveSettings({ focusGuard }))} /></label>
              <label class="row"><VolumeX size={18} /><span><span class="ui-label">{strings.settings.muteAgents}</span>{#if offWindows}<span class="why">{strings.protection.windowsOnly}</span>{/if}</span><input type="checkbox" role="switch" data-testid="onboarding-mute" checked={store.settings?.muteAgents ?? true} disabled={offWindows} onchange={event => void toggled(event.currentTarget, muteAgents => store.saveSettings({ muteAgents }))} /></label>
            {/if}
          </div>
          {#if error}<p role="alert">{error}</p>{/if}
        {/if}
      </div>
    {/key}
    <footer class:more data-testid="onboarding-footer">
      <div class="dots" role="group" aria-label={strings.onboarding.label}>
        {#each screens as id, position (id)}<button class="dot" class:on={position === index} aria-current={position === index ? 'step' : undefined} aria-label={fill(strings.onboarding.progress, { index: String(position + 1), title: phone && id === 'reach' ? strings.onboarding.reach.onPhoneTitle : strings.onboarding[id].title })} data-testid="onboarding-dot-{id}" onclick={() => go(position)}></button>{/each}
      </div>
      <button class="ghost" disabled={index === 0} data-testid="onboarding-back" onclick={event => turn(event, index - 1)}><span class="ui-label">{strings.onboarding.back}</span></button>
      <button class="primary" data-testid="onboarding-next" onclick={event => turn(event, index + 1)}><span class="ui-label">{last ? strings.onboarding.done : strings.onboarding.next}</span></button>
    </footer>
  </section>
{/if}

<style>
  /*
   * No backdrop blur here: the tour animates for as long as it is open, and a
   * blur under a moving card is redrawn on every frame. Measured in software
   * compositing on 2026-09-30: 9 to 13 fps with it, 50 to 60 without.
   *
   * A computer docks the card in the room the app keeps at its right edge
   * (`--tour-width`, App.svelte's `.body.touring`), from under the title bar to
   * the frame's foot, so Next stays in one place from one screen to the next
   * and the conversation and its message box stay whole beside it.
   */
  .panel { position: fixed; z-index: 30; top: var(--titlebar); right: var(--frame-gap); bottom: var(--frame-gap); width: var(--tour-width); display: flex; flex-direction: column; background: var(--overlay-surface); border: 1px solid var(--overlay-edge); border-radius: var(--radius-overlay); box-shadow: var(--shadow-overlay); animation: dock var(--dur-3) var(--ease-out-quint) var(--motion-lead); }
  .panel:focus, h1:focus { outline: none; }
  .panel.closing { animation: dock-out var(--dur-2) var(--ease-out-quint) var(--motion-lead); pointer-events: none; }
  @keyframes dock { from { opacity: 0; transform: translateX(12px); } }
  @keyframes dock-out { to { opacity: 0; transform: translateX(12px); } }
  header { display: flex; align-items: center; gap: 8px; padding: 8px 12px 8px 16px; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  header button { margin-left: auto; }
  .screen { flex: 1; overflow-x: hidden; overflow-y: auto; min-height: 0; padding: 8px 20px 16px; }
  h1 { font-size: var(--text-lg); line-height: 1.35; margin: 0 0 6px; }
  p { margin: 0; }
  .lead, .detail { color: var(--color-muted-foreground); font-size: var(--text-base); line-height: 1.6; }
  .detail { margin-top: 6px; }
  .preferences { display: grid; gap: 12px; }
  .preference { display: flex; flex-wrap: wrap; align-items: center; gap: 10px; }
  .preference > span { margin-right: auto; }
  /* The shared track (app.css), as wide as its row. */
  .segmented { display: flex; }
  .chapter-lead { display: grid; }
  .chapter-lead > span { grid-area: 1 / 1; visibility: hidden; }
  .chapter-lead > span.current { visibility: visible; animation: lead var(--dur-3) var(--ease-out-quint) var(--motion-lead); }
  @keyframes lead { from { opacity: 0; transform: translateY(3px); } }
  .profiles { display: grid; gap: 8px; margin: 12px 0; }
  .profiles button { position: relative; display: flex; align-items: flex-start; gap: 14px; height: auto; padding: 16px 36px 16px 16px; white-space: normal; text-align: left; border: 1px solid var(--color-edge); border-radius: var(--radius-lg); background: var(--color-surface-2); color: var(--color-muted-foreground); cursor: pointer; }
  .profiles button :global(svg) { flex: none; margin-top: 2px; }
  .profiles button:hover { color: var(--color-foreground); background: var(--color-hover); border-color: var(--color-muted-foreground); }
  .profiles button.on { border-color: var(--color-muted-foreground); background: var(--color-active); color: var(--color-foreground); }
  .profiles :global(.selected-mark) { position: absolute; top: 10px; right: 10px; color: var(--color-foreground); }
  .answer { display: grid; gap: 4px; }
  .answer strong { font-size: var(--text-base); font-weight: 600; line-height: 1.4; color: var(--color-foreground); }
  .answer span { font-size: var(--text-sm); line-height: 1.5; }
  .voice-setup { display: flex; flex-wrap: wrap; align-items: center; gap: var(--space-2); min-height: 3em; font-size: var(--text-sm); color: var(--color-muted-foreground); }
  .voice-setup progress { display: block; width: 100%; margin-top: 6px; accent-color: var(--color-accent); }
  .quiet-scene { margin: auto; }
  .rows { display: grid; }
  .row { display: flex; align-items: center; gap: 12px; padding: 8px 0; border-bottom: 1px solid var(--color-border); }
  .row > span { flex: 1; font-size: var(--text-base); }
  .row :global(svg) { flex: none; color: var(--color-muted-foreground); }
  .why { display: block; font-size: var(--text-sm); color: var(--color-muted-foreground); }
  input[type=checkbox] { appearance: none; position: relative; flex: 0 0 36px; width: 36px; height: 22px; margin: 0; border: 1px solid var(--color-edge); border-radius: 999px; background: var(--color-surface-3); cursor: pointer; }
  input::after { content: ''; position: absolute; width: 14px; height: 14px; top: 3px; left: 3px; border-radius: 50%; background: var(--color-muted-foreground); transition: transform var(--dur-2) var(--ease-out-quint); }
  input:checked { background: var(--color-foreground); } input:checked::after { background: var(--color-background); transform: translateX(14px); }
  [role=alert] { color: var(--color-danger); overflow-wrap: anywhere; }
  footer { position: relative; display: flex; align-items: center; gap: 8px; padding: 10px 16px; border-top: 1px solid var(--color-border); }
  /* More below: the screen's last line fades under the footer's edge. Static, so it costs no frame while a scene plays. */
  footer.more::before { content: ''; position: absolute; left: 0; right: 0; bottom: 100%; height: var(--space-6); background: linear-gradient(transparent, var(--overlay-surface)); pointer-events: none; }
  .dots { display: flex; margin-right: auto; }
  .dot { position: relative; width: 22px; height: 32px; padding: 0; border: 0; background: transparent; }
  .dot::after { content: ''; position: absolute; width: 6px; height: 6px; left: 8px; top: 13px; border-radius: 999px; background: var(--color-edge); }
  .dot.on::after { background: var(--color-foreground); width: 14px; left: 4px; }
  /*
   * A phone, or a window as narrow as one: no room beside the conversation, so
   * the card hangs from the top over the thread's head, no taller than about
   * half the screen, and the message box at the foot stays free to type in.
   */
  /* The workspace keeps the card's room at its right edge (App.svelte's `.body.touring`), so the message box reflows beside it. */
  @media (min-width: 961px), (min-width: 721px) and (min-height: 501px), (min-width: 721px) and (pointer: fine) { :global(.app > .body.touring) { padding-right: calc(var(--tour-width) + 2 * var(--frame-gap)); } }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .panel { top: calc(8px + env(safe-area-inset-top, 0px)); left: 8px; right: 8px; bottom: auto; width: auto; max-height: min(560px, 58dvh); animation-name: drop; }
    .panel.shell { top: calc(var(--titlebar) + 8px); }
    .panel.closing { animation-name: drop-out; }
    @keyframes drop { from { opacity: 0; transform: translateY(-12px); } }
    @keyframes drop-out { to { opacity: 0; transform: translateY(-12px); } }
    .screen { flex: 1 1 auto; padding: 8px 16px 14px; } .segmented { flex-basis: 100%; } .segmented button { flex: 1; }
    footer { padding: 6px 12px; gap: 4px; } .dot { width: 20px; height: var(--touch-target); } .dot::after { left: 7px; top: 19px; } .dot.on::after { left: 3px; }
  }
  @media (prefers-reduced-motion: reduce) {
    .panel { animation: none; }
    /* Keep animationend so closing also persists the completed tour. */
    .panel.closing { animation: dock-out 1ms; }
  }
</style>
