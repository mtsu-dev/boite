<script lang="ts">
  import { errorText } from '../lib/errors';
  import { untrack } from 'svelte';
  import { AppWindow, ChevronDown, Cookie, EyeOff, Globe, KeyRound, LoaderCircle, Plus, TriangleAlert, X } from '@lucide/svelte';
  import { BROWSER_TABS_PER_THREAD, BROWSER_USER_HOLD_MS, browserProfilesOf, DEFAULT_BROWSER_PROFILE, PRIVATE_BROWSER_PROFILE, REMOTE_WATCH_EVERY_MS, type AgentBrowserStatus, type AgentBrowserTab } from '@boite/contracts';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import { keptText } from '../lib/kept-words';
  import { liveViews, machineName } from '../lib/live-view.svelte';
  import { localDefault } from '../lib/machine-names';
  import { normalizeUrl } from '../lib/browser-bridge';
  import { lockedBy, policySearch } from '../lib/policy';
  import PolicyLock from './PolicyLock.svelte';
  import RemoteBrowser from './RemoteBrowser.svelte';
  import AgentNativeView from './AgentNativeView.svelte';
  import { agentHost } from '../lib/agent-browser-host.svelte';
  import { browserPicks } from '../lib/agent-browser-watch.svelte';
  import Menu from './Menu.svelte';

  /**
   * The browser this conversation's agent drives on the machine that runs it
   * (docs/internals/panel.md). Every client watches it the same way, desktop or phone,
   * through the Store that owns the conversation. Nothing streams until the
   * user shows it: before that a card names the machine and the active tab.
   */
  let { store, threadId }: { store: Store; threadId: string } = $props();
  const uid = $props.id();

  let status = $state.raw<AgentBrowserStatus | null>(null);
  let failure = $state('');
  /** The tab picked in the strip, opened by a question's Open or driven by hand; absent or closed, the agent's active one. */
  let picked = $state<string | null>(null);
  /** When the user last clicked in the page: until `BROWSER_USER_HOLD_MS` later, an agent's show leaves the view on it. */
  let drivenAt = -Infinity;

  const key = $derived(store.threadKey(threadId));
  // On the machine that runs the browser nothing leaves it: no cover to lift.
  const here = $derived(store.localCore);
  const shown = $derived(here || liveViews.shown('agent-browser', key));
  // Named in a sentence: this computer's own name reads in lower case there ("on this computer").
  const machine = $derived.by(() => { const name = machineName(store); return localDefault(name) ? strings.group.thisComputer : name; });
  const tabs = $derived(status?.tabs ?? []);
  const live = $derived(!!status?.live && tabs.length > 0);
  const watched = $derived(tabs.find((tab) => tab.tabId === picked) ?? tabs.find((tab) => tab.active) ?? tabs[0] ?? null);
  // A tab this app hosts shows its own page here, never asking for frames.
  const native = $derived(here && agentHost.active && !!watched?.view);
  const nativeTab = $derived(native ? watched?.tabId ?? null : null);
  const profiles = $derived(browserProfilesOf(store.settings).profiles);
  let switching = $state(false);
  function profileName(id: string, fallback = id) {
    if (id === DEFAULT_BROWSER_PROFILE) return strings.browserProfiles.default;
    if (id === PRIVATE_BROWSER_PROFILE) return strings.browserProfiles.private;
    return profiles.find(profile => profile.id === id)?.name ?? fallback;
  }
  const profileMenu = $derived([DEFAULT_BROWSER_PROFILE, ...profiles.map(profile => profile.id), PRIVATE_BROWSER_PROFILE]
    .map(id => ({ id, label: profileName(id), active: id === watched?.profile })));
  const cookieLabel = $derived(watched ? fill(strings.agentBrowser.cookies, { name: profileName(watched.profile, watched.profileName) }) : '');

  async function switchProfile(profile: string) {
    const client = store.client, tab = watched;
    if (!client || !tab || tab.profile === profile || switching) return;
    switching = true; failure = '';
    try { await client.call('browser.command', { threadId, tabId: tab.tabId, action: { kind: 'profile-switch', profile } }); }
    catch (cause) { failure = errorText(cause); }
    finally { switching = false; }
  }

  // The core keeps a tab awake while a viewer watches it (docs/internals/browser.md):
  // shown natively, the page tells it so while the window is visible. A new
  // tab's draft covers the page, which may then sleep.
  $effect(() => {
    const client = store.client, tabId = drafted ? null : nativeTab, id = threadId;
    if (!client || !tabId || store.connection !== 'ready') return;
    const tell = () => { if (document.visibilityState === 'visible') void client.call('browser.remoteWatch', { threadId: id, tabId }).catch(() => {}); };
    tell();
    const timer = setInterval(tell, REMOTE_WATCH_EVERY_MS);
    document.addEventListener('visibilitychange', tell);
    return () => { clearInterval(timer); document.removeEventListener('visibilitychange', tell); };
  });

  function host(url: string): string {
    try { return new URL(url).host || url; } catch { return url; }
  }
  const name = (tab: AgentBrowserTab) => tab.title.trim() || host(tab.url) || strings.agentBrowser.untitled;

  /**
   * The owner opens and closes tabs as in any browser: a new tab is a draft
   * with an address field until a page is entered, then the agent's own tab.
   * A paired phone watches and drives pages but never opens or closes them.
   */
  let drafting = $state(false), opening = $state(false), address = $state(''), field = $state<HTMLInputElement>();
  const canManage = $derived(store.owner);
  const drafted = $derived(drafting || (canManage && tabs.length === 0));
  $effect(() => { if (drafting && field) field.focus(); });
  // A strip too narrow for its tabs scrolls; the tab on show, or the draft, stays in view.
  let strip = $state<HTMLElement>();
  $effect(() => {
    void [watched?.tabId, drafted, tabs.length];
    strip?.querySelector('.tab.selected')?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
  });
  /** A full strip says so in the app's language rather than opening a draft the core refuses. */
  function newTab() {
    if (tabs.length >= BROWSER_TABS_PER_THREAD) { failure = fill(strings.agentBrowser.tabLimit, { count: String(BROWSER_TABS_PER_THREAD) }); return; }
    // A draft already open takes the keyboard again: + never vanishes from the strip.
    if (drafted) { drafting = true; field?.focus(); return; }
    drafting = true; address = ''; failure = '';
  }
  async function openTab(event: SubmitEvent) {
    event.preventDefault();
    if (opening) return;
    const url = normalizeUrl(address, policySearch(store.policy)), client = store.client;
    if (!url) { failure = strings.remoteBrowser.badAddress; return; }
    if (!client) return;
    opening = true; failure = '';
    // A tab picked while the page opens wins over the new one.
    const before = picked;
    try {
      const reply = await client.call('browser.command', { threadId, action: { kind: 'open', url, manual: true } });
      // The address stays for the draft that comes back if the page goes at once, its browser stopped.
      drafting = false; failure = '';
      if (reply.tabId && picked === before) picked = reply.tabId;
      // The user opened it himself: no cover over his own page.
      liveViews.show('agent-browser', key);
    } catch (cause) { failure = errorText(cause); }
    finally { opening = false; }
  }
  async function closeTab(tab: AgentBrowserTab) {
    const client = store.client;
    if (!client) return;
    try { await client.call('browser.command', { threadId, tabId: tab.tabId, action: { kind: 'close', manual: true } }); }
    catch (cause) {
      // A tab that closed meanwhile, its browser gone with it, is what the user wanted: the strip reads the tabs again.
      const next = await client.call('browser.remoteStatus', { threadId }).catch(() => null);
      if (next && !next.tabs.some((one) => one.tabId === tab.tabId)) { status = next; return; }
      failure = errorText(cause);
    }
  }
  function pick(tab: AgentBrowserTab) { picked = tab.tabId; drafting = false; failure = ''; }

  // A page waiting on a passkey: the browser draws no dialog, so the panel says what it waits for and can refuse it.
  const passkey = $derived(drafted ? null : watched?.passkey ?? null);
  let now = $state(Date.now()), refusing = $state(false);
  $effect(() => {
    if (!passkey) return;
    now = Date.now();
    const timer = setInterval(() => { now = Date.now(); }, 1000);
    return () => clearInterval(timer);
  });
  // `until` is the core's time: this device's clock may run apart from it.
  const passkeyLeft = $derived(passkey ? Math.max(0, Math.ceil((passkey.until - now - store.clockOffset) / 1000)) : 0);
  async function refusePasskey() {
    const client = store.client, request = passkey;
    if (!client || !request || refusing) return;
    refusing = true; failure = '';
    // A request answered meanwhile is gone either way: the next status drops the sheet.
    try { await client.call('browser.remotePasskeyCancel', { threadId, requestId: request.id }); }
    catch (cause) { if (watched?.passkey?.id === request.id) failure = errorText(cause); }
    finally { refusing = false; }
  }
  // A question's Open names the tab it showed: the view stays there while the agent works in another.
  $effect(() => {
    const asked = browserPicks[key];
    if (!asked) return;
    untrack(() => { picked = asked; drafting = false; failure = ''; delete browserPicks[key]; });
  });
  /**
   * A press, key, text or scroll in the page makes its tab the user's, renewed
   * by each one: the agent acting in another tab no longer swaps the view, and
   * with it the keyboard, from under them.
   */
  function hold() { if (watched) { picked = watched.tabId; drivenAt = performance.now(); } }
  function drive(event: PointerEvent) {
    if (drafted || !(event.target instanceof Element) || !event.target.closest('[data-agent-browser-view]')) return;
    hold();
  }
  /** The strip is one stop for Tab: the arrows, Home and End move along it and show the tab they land on. */
  function tabKeys(event: KeyboardEvent) {
    const from = tabs.findIndex((tab) => tab.tabId === watched?.tabId), last = tabs.length - 1;
    const to = { ArrowRight: from + 1, ArrowLeft: from - 1, Home: 0, End: last }[event.key];
    if (to === undefined || (event.target as HTMLElement).getAttribute('role') !== 'tab' || last < 0) return;
    event.preventDefault();
    const next = to > last ? 0 : to < 0 ? last : to;
    pick(tabs[next]!);
    strip?.querySelectorAll<HTMLElement>('[data-testid=agent-browser-tab]')[next]?.focus();
  }
  /** A wheel without a sideways part scrolls a strip too narrow for its tabs. */
  function stripWheel(event: WheelEvent) { if (strip && !event.deltaX) strip.scrollLeft += event.deltaY; }

  // Follows the agent's tabs on the client that owns the conversation, again after a reconnect.
  $effect(() => {
    const client = store.client;
    const ready = store.connection === 'ready';
    const id = threadId;
    if (!client || !ready) return;
    return untrack(() => {
      let stopped = false, received = false, retry: ReturnType<typeof setTimeout> | undefined;
      const off = client.on('browser.remoteChanged', (event) => {
        if (stopped || event.threadId !== id) return;
        received = true;
        // An agent's show brings its tab forward, unless the user is busy in the page on screen.
        if (event.show && event.live && performance.now() - drivenAt >= BROWSER_USER_HOLD_MS) { picked = null; drafting = false; }
        status = { available: status?.available ?? true, ...(status?.reason ? { reason: status.reason } : {}), live: event.live, tabs: event.tabs };
        failure = '';
      });
      // The subscription to a conversation just opened may still be on its way.
      const ask = (attempt: number) => {
        void client.call('browser.remoteStatus', { threadId: id }).then((next) => {
          if (!stopped && !received) { status = next; failure = ''; }
        }, (cause) => {
          if (stopped) return;
          if (attempt < 4) retry = setTimeout(() => ask(attempt + 1), 1000);
          else failure = errorText(cause);
        });
      };
      ask(0);
      return () => { stopped = true; clearTimeout(retry); off(); };
    });
  });
</script>

{#snippet passkeySheet()}
  {#if passkey}
    {@const site = host(passkey.origin)}
    <div class="passkey" role="region" aria-labelledby="{uid}-passkey-title" aria-describedby="{uid}-passkey-hint" data-testid="agent-browser-passkey" data-kind={passkey.kind}>
      <KeyRound size={20} strokeWidth={1.75} />
      <div class="passkey-text">
        <p class="heading" id="{uid}-passkey-title" role="alert">{fill(passkey.kind === 'get' ? strings.agentBrowser.passkeySignIn : strings.agentBrowser.passkeyCreate, { site })}</p>
        {#if passkey.user}<p class="muted">{fill(strings.agentBrowser.passkeyFor, { name: passkey.user.displayName || passkey.user.name })}</p>{/if}
        <p class="muted" id="{uid}-passkey-hint">{passkey.kind === 'get' ? strings.agentBrowser.passkeySignInHint : strings.agentBrowser.passkeyCreateHint}</p>
        <p class="muted" data-testid="agent-browser-passkey-left">{fill(strings.agentBrowser.passkeyLeft, { seconds: String(passkeyLeft) })}</p>
      </div>
      <button type="button" class="small" data-testid="agent-browser-passkey-cancel" disabled={refusing} onclick={refusePasskey}><span class="ui-label">{strings.common.cancel}</span></button>
    </div>
  {/if}
{/snippet}

<section class="agent-browser" data-testid="agent-browser-surface" aria-label={strings.rightPanel.browser} onpointerdowncapture={drive}>
  {#if lockedBy(store.policy, 'agentBrowser')}
    <div class="empty" data-testid="agent-browser-policy">
      <AppWindow size={20} strokeWidth={1.75} />
      <p class="heading">{fill(strings.policy.browserOff, { machine })}<PolicyLock {store} keys={['agentBrowser']} /></p>
    </div>
  {:else if status && !status.available}
    <div class="empty" data-testid="agent-browser-unavailable">
      <AppWindow size={20} strokeWidth={1.75} />
      <p class="heading">{fill(strings.agentBrowser.unavailable, { machine })}</p>
      {#if status.reason}<p class="muted" data-testid="agent-browser-reason">{keptText(status.reason)}</p>{/if}
    </div>
  {:else if (!live || !watched) && !drafted}
    <div class="empty" data-testid="agent-browser-none">
      <AppWindow size={20} strokeWidth={1.75} />
      <p class="heading">{strings.agentBrowser.none}</p>
      <p class="muted">{failure || strings.agentBrowser.noneHint}</p>
    </div>
  {:else}
    <div class="strip">
      <div class="tabs" role="tablist" tabindex="-1" aria-label={strings.agentBrowser.tabs} bind:this={strip} onkeydown={tabKeys} onwheel={stripWheel}>
        {#each tabs as tab (tab.tabId)}
          {@const label = name(tab)}
          {@const closing = fill(strings.agentBrowser.closeTab, { name: label })}
          {@const selected = !drafting && tab.tabId === watched?.tabId}
          <div class="tab" class:selected title={tab.url}>
            <button type="button" role="tab" class="pick" aria-selected={selected} tabindex={tab.tabId === watched?.tabId ? 0 : -1} data-testid="agent-browser-tab" onclick={() => pick(tab)}>
              {#if tab.passkey}<span class="waits" title={strings.agentBrowser.passkeyWaits}><KeyRound size={13} strokeWidth={1.75} /></span>{:else}<Globe size={13} strokeWidth={1.75} />{/if}<span class="label">{label}</span>
            </button>
            {#if canManage}
              <button type="button" class="close" data-testid="agent-browser-close" title={closing} aria-label={closing} onclick={() => void closeTab(tab)}><X size={12} strokeWidth={2} /></button>
            {/if}
          </div>
        {/each}
        {#if drafted}
          <div class="tab selected" data-testid="agent-browser-draft">
            <span class="pick" role="tab" aria-selected="true"><Globe size={13} strokeWidth={1.75} /><span class="label">{strings.agentBrowser.newTab}</span></span>
            {#if tabs.length > 0}<button type="button" class="close" data-testid="agent-browser-draft-close" aria-label={fill(strings.agentBrowser.closeTab, { name: strings.agentBrowser.newTab })} onclick={() => { drafting = false; failure = ''; }}><X size={12} strokeWidth={2} /></button>{/if}
          </div>
        {/if}
      </div>
      {#if canManage}
        <button type="button" class="ghost small icon" data-testid="agent-browser-new" title={strings.agentBrowser.newTab} aria-label={strings.agentBrowser.newTab} onclick={newTab}><Plus size={15} strokeWidth={1.75} /></button>
      {/if}
      <span class="spacer"></span>
      {#if watched && !drafted}
        <div class="cookies" data-testid="agent-browser-cookies" data-profile={watched.profile}>
          {#if canManage}
            <Menu items={profileMenu} onpick={switchProfile} disabled={switching} label={cookieLabel} heading={strings.agentBrowser.changeCookies} placement="bottom" align="end" testid="agent-browser-cookie-menu">
              <Cookie size={14} strokeWidth={1.75} /><span>{profileName(watched.profile, watched.profileName)}</span><ChevronDown size={12} />
            </Menu>
          {:else}
            <span class="cookie-label" title={cookieLabel}><Cookie size={14} strokeWidth={1.75} /><span>{profileName(watched.profile, watched.profileName)}</span></span>
          {/if}
        </div>
      {/if}
      {#if shown && !here && !drafted}
        <button type="button" class="ghost small icon" title={strings.agentBrowser.hideHint} aria-label={strings.agentBrowser.hide} data-testid="agent-browser-hide" onclick={() => { liveViews.hide('agent-browser', key); picked = null; }}><EyeOff size={15} strokeWidth={1.75} /></button>
      {/if}
    </div>
    {#if failure && !drafted}<p class="failure banner" role="alert">{failure}</p>{/if}
    {#if drafted}
      <form class="start" data-testid="agent-browser-start" onsubmit={openTab}>
        <Globe size={22} strokeWidth={1.5} />
        <p class="muted">{fill(strings.agentBrowser.newTabHint, { machine })}</p>
        <div class="omnibox">
          <input bind:this={field} bind:value={address} oninput={() => { failure = ''; }} data-testid="agent-browser-start-address" type="text" inputmode="url" enterkeyhint="go" autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" maxlength="4096" aria-label={strings.remoteBrowser.address} placeholder={strings.remoteBrowser.addressPlaceholder} />
          <button type="submit" class="primary small" disabled={!address.trim() || opening}><span class="ui-label">{strings.common.open}</span></button>
        </div>
        <!-- A browser that starts takes a second or two: the draft says the page is on its way. -->
        {#if opening}<p class="opening" role="status"><LoaderCircle size={13} class="spin" />{strings.agentBrowser.pageLoading}</p>
        {:else if failure}<p class="failure" role="alert">{failure}</p>{/if}
      </form>
    {:else if watched}
      <div class="stage">
      {#if !shown}
      <div class="cover" data-testid="agent-browser-cover">
        <div class="card">
          <AppWindow size={20} strokeWidth={1.75} />
          <p class="heading" data-testid="agent-browser-cover-text">{fill(strings.agentBrowser.cover, { machine })}</p>
          <p class="tab-name"><span class="title">{name(watched)}</span><span class="muted">{host(watched.url)}</span></p>
          <p class="muted">{strings.agentBrowser.coverHint}</p>
          <button type="button" class="primary" data-testid="agent-browser-show" onclick={() => liveViews.show('agent-browser', key)}><span class="ui-label">{strings.agentBrowser.show}</span></button>
        </div>
      </div>
      {:else}
      {#key `${watched.tabId}:${watched.profile}`}
        <!-- This app hosts the tab: its own webview shows here, nothing is streamed. -->
        <!-- The page's state goes under the toolbar: a line that comes and goes never moves the address field. -->
        {#snippet health()}
          {@const health = watched?.health}
          {#if passkey}<div class="passkey-anchor">{@render passkeySheet()}</div>{/if}
          {#if health && (health.loading || health.httpError || health.failedScripts)}
            <div class="page-health" role="status">
              {#if health.loading}<span><LoaderCircle size={13} />{strings.agentBrowser.pageLoading}</span>{/if}
              {#if health.httpError}<span class="failure"><TriangleAlert size={13} />{fill(strings.agentBrowser.pageError, { status: String(health.httpError) })}</span>{/if}
              {#if health.failedScripts}<span class="failure"><TriangleAlert size={13} />{fill(strings.agentBrowser.scriptsFailed, { count: String(health.failedScripts) })}</span>{/if}
            </div>
          {/if}
        {/snippet}
        <div class="view" data-agent-browser-view>
        {#if native && watched.view}<AgentNativeView view={watched.view} url={watched.url} search={policySearch(store.policy)} below={health} />
        {:else}<RemoteBrowser {store} {threadId} tabId={watched.tabId} below={health} ondrive={hold} />{/if}
        </div>
      {/key}
      {/if}
      {#if !shown}{@render passkeySheet()}{/if}
      </div>
    {/if}
  {/if}
</section>

<style>
  .agent-browser { flex: 1; min-height: 0; height: 100%; display: flex; flex-direction: column; }
  .empty, .cover, .start { flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 8px; padding: 24px; text-align: center; color: var(--color-muted-foreground); }
  .cover { background: var(--color-background); }
  .view, .stage { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .stage { position: relative; }
  /* Where the browser's own dialog would be: over the top of the page, which stays in sight below it. */
  .passkey { position: absolute; z-index: 5; top: 12px; left: 50%; transform: translateX(-50%); width: min(420px, calc(100% - 24px)); display: flex; align-items: flex-start; gap: 12px; padding: 16px; border: 1px solid var(--overlay-edge); border-radius: var(--radius-overlay); background: var(--overlay-surface); color: var(--color-foreground); box-shadow: var(--shadow-overlay); }
  /* Under the toolbar, over the page: the address and its buttons stay in reach. */
  .passkey-anchor { position: relative; z-index: 5; height: 0; }
  .passkey-anchor .passkey { top: 8px; }
  .passkey > :global(svg) { flex: none; margin-top: 2px; }
  .passkey-text { flex: 1; min-width: 0; display: grid; gap: 4px; }
  .passkey button { flex: none; }
  .waits { display: inline-flex; color: var(--color-caution); }
  .card { display: flex; flex-direction: column; align-items: center; gap: 8px; max-width: 340px; width: 100%; padding: 20px; border-radius: var(--radius-lg); background: var(--color-surface-2); color: var(--color-foreground); }
  .card button { min-width: 112px; justify-content: center; margin-top: 4px; }
  p { margin: 0; overflow-wrap: anywhere; }
  .heading { font-weight: 600; color: var(--color-foreground); }
  .muted { color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .tab-name { display: grid; gap: 2px; min-width: 0; max-width: 100%; }
  .tab-name .title { font-size: var(--text-sm); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }

  /* A browser's tab strip: the selected tab joins the toolbar under it. */
  .strip { display: flex; align-items: flex-end; gap: 2px; height: 36px; padding: 0 6px; flex: none; background: var(--color-background); }
  .strip > .ghost { align-self: center; flex: none; }
  /* The pill keeps its size and shortens its name; the tabs give way and scroll. */
  .cookies { align-self: center; flex: none; max-width: 42%; min-width: 0; }
  .cookies > :global(.menu) { max-width: 100%; min-width: 0; }
  .cookies :global(.trigger), .cookie-label { display: flex; align-items: center; min-width: 0; max-width: 100%; gap: 4px; padding-inline: 7px; border-radius: var(--radius-full); font-size: var(--text-xs); }
  .cookies :global(svg) { flex: none; }
  .cookies span span, .cookies :global(.trigger > span) { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  /* Only the tabs scroll: new tab and hide stay in reach however many are open. */
  .tabs { flex: 0 1 auto; display: flex; align-items: flex-end; gap: 2px; min-width: 0; height: 100%; overflow-x: auto; scrollbar-width: none; }
  .tabs::-webkit-scrollbar { display: none; }
  .spacer { flex: 1; min-width: 0; }
  .tab { position: relative; display: flex; align-items: center; flex: 0 1 200px; min-width: 96px; height: 30px; border-radius: var(--radius-md) var(--radius-md) 0 0; color: var(--color-muted-foreground); transition: background var(--dur-2) var(--ease-out-quint), color var(--dur-2) var(--ease-out-quint); }
  .tab:hover:not(.selected) { background: color-mix(in srgb, var(--color-surface) 60%, transparent); color: var(--color-foreground); }
  .tab.selected { background: var(--color-surface); color: var(--color-foreground); }
  .tab:not(.selected) + .tab:not(.selected)::before { content: ''; position: absolute; left: -1px; top: 8px; bottom: 8px; width: 1px; background: var(--color-border); }
  .pick { flex: 1; min-width: 0; height: 100%; display: flex; align-items: center; gap: 6px; padding: 0 4px 0 10px; border: 0; border-radius: inherit; background: transparent; box-shadow: none; color: inherit; font-size: var(--text-xs); font-weight: 500; justify-content: flex-start; }
  .pick:hover:not(:disabled) { background: transparent; }
  .label { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .close { flex: none; width: 20px; height: 20px; min-width: 0; min-height: 0; margin-right: 6px; padding: 0; display: grid; place-items: center; border: 0; border-radius: var(--radius-full); background: transparent; box-shadow: none; color: var(--color-muted-foreground); opacity: 0; }
  .tab:hover .close, .tab.selected .close, .close:focus-visible { opacity: 1; }
  .close:hover:not(:disabled) { background: var(--color-surface-3); color: var(--color-foreground); }

  .start { background: var(--color-surface); gap: 12px; border-top: 0; }
  .start .muted { max-width: 360px; }
  .start .omnibox { display: flex; align-items: center; gap: 6px; width: min(440px, 100%); padding: 4px 4px 4px 14px; border: 1px solid var(--color-border); border-radius: var(--radius-full); background: var(--color-surface-2); }
  .start .omnibox:focus-within { border-color: var(--color-muted-foreground); }
  .start input { flex: 1; min-width: 0; height: var(--control-sm); padding: 0; border: 0; background: transparent; box-shadow: none; font-size: var(--text-sm); outline: none; }
  .failure { color: var(--color-danger); font-size: var(--text-sm); }
  .opening { display: inline-flex; align-items: center; gap: 5px; color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .opening :global(.spin) { animation: spin 1s steps(60) infinite var(--loops); }
  @media (prefers-reduced-motion: reduce) { .opening :global(.spin) { animation: none; } }
  .failure.banner { margin: 0; padding: 6px 12px; background: var(--color-surface); border-bottom: 1px solid var(--color-border); }
  .page-health { display: flex; flex-wrap: wrap; gap: 4px 12px; padding: 4px 10px; font-size: var(--text-sm); color: var(--color-muted-foreground); background: var(--color-surface); border-bottom: 1px solid var(--color-border); }
  .page-health span { display: inline-flex; align-items: center; gap: 5px; }
  @media (hover: none), (pointer: coarse) { .close { opacity: 1; } }
  @media (max-width: 720px), (pointer: coarse) {
    .strip { height: auto; min-height: var(--touch-target); }
    .tab { height: var(--touch-target); }
    .close { width: var(--touch-target); height: var(--touch-target); margin-right: 0; }
    .start input { font-size: var(--text-md); }
    .passkey { flex-wrap: wrap; }
    .passkey button { min-height: var(--touch-target); margin-left: 32px; }
  }
</style>
