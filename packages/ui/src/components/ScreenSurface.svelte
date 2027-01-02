<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, CornerDownLeft, Delete, MonitorPlay, MousePointerClick, Send, Space } from '@lucide/svelte';
  import { RpcErrorCode, SCREEN_TEXT_MAX, type AgentScreen } from '@boite/contracts';
  import { canDecode, playDeviceStream, type StreamPicture } from '../lib/device-stream';
  import { errorText } from '../lib/errors';
  import { keptText } from '../lib/kept-words';
  import { hasKeyboard, liveInput, type LiveInput } from '../lib/live-input';
  import { connectionRound } from '../lib/panel-watch';
  import { screenPoint } from '../lib/remote-browser-view';
  import { RpcFailure } from '../lib/rpc-error';
  import { screenHand, type ScreenHand } from '../lib/screen-hand';
  import { screenKey } from '../lib/screen-keys';
  import { SnapshotFeed } from '../lib/snapshot-feed';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';

  /**
   * The program this conversation's agent runs on a screen of its own, a game most often, live
   * (docs/internals/screens.md). The person watches; once they take control, their mouse and keyboard go to it until
   * they give it back. A play is short and the next one is another screen, so the panel goes from one to the next by
   * itself and keeps the last picture, faded, in between.
   */
  let { store, threadId }: { store: Store; threadId: string } = $props();
  let screens = $state.raw<AgentScreen[]>([]), picked = $state<string | null>(null);
  /** What the canvas shows, which stays once its screen is gone, and the connection it came by. */
  let shown = $state.raw<{ screenId: string; title: string; picture: StreamPicture; round: string } | null>(null);
  let failed = $state(''), tries = $state(0), error = $state(''), pageHidden = $state(document.hidden);
  /** A browser that decodes no film gets JPEGs made from it. */
  let pictures = $state(!canDecode());
  /** The screen the person controls, and what the core calls their turn. */
  let mine = $state.raw<{ screenId: string; hand: string } | null>(null), taking = $state(false);
  /** The last turn of this page, which the core may still name for a while after it ended. */
  let had = $state('');
  /** Whether the keys go to the screen, or to the app since a click elsewhere. */
  let typing = $state(false);
  let canvas = $state<HTMLCanvasElement>(), viewer = $state<HTMLElement>(), surface = $state<HTMLButtonElement>(), text = $state('');
  let hand: ScreenHand | null = null, release: (() => void) | null = null, keyboard: LiveInput | null = null, alive = true;
  /** The one that is the mouse: others may hold the keys of a phone meanwhile. */
  let finger: number | null = null;
  /** What the real keyboard holds. The keys drawn here come up with their own finger. */
  const typed = new Set<string>();
  const desk = hasKeyboard();

  const screen = $derived(screens.find((one) => one.id === picked) ?? screens.at(-1) ?? null);
  const screenId = $derived(screen?.id ?? null);
  const round = $derived(connectionRound(store));
  const live = $derived(!!screen && shown?.screenId === screen.id && shown.round === round && !failed);
  const inHand = $derived(!!mine && mine.screenId === screenId);
  const theirs = $derived(!inHand && !taking && !!screen?.hand && screen.hand !== had);

  /** The person only watches from now on. */
  function drop(): void {
    hand?.stop();
    hand = release = finger = null;
    typed.clear();
    mine = null;
    keyboard?.arm(false);
  }
  /** These are the conversation's screens now. */
  function heard(next: AgentScreen[]): void {
    const known = new Set(screens.map((one) => one.id)), added = next.findLast((one) => !known.has(one.id));
    screens = next;
    if (mine && next.find((one) => one.id === mine?.screenId)?.hand !== mine.hand) drop();
    // The next play comes to the front, but never from under the person's hand.
    if (added && !mine) picked = added.id;
    if (!failed) return;
    // BoiteOS may be back: the picture is asked for now. Of a screen that left without a picture, nobody saw the end.
    tries++;
    if (!next.some((one) => one.id === shown?.screenId)) shown = null;
  }
  $effect(() => {
    const client = store.client;
    if (!client || round === null) return;
    let isOver = false;
    const feed = new SnapshotFeed<AgentScreen[]>(heard);
    const off = client.on('screens.changed', (event) => { if (event.threadId === threadId) feed.push(event.screens); });
    untrack(() => void feed.read(() => client.call('screens.list', { threadId }), (result) => heard(result.screens)).catch((cause) => {
      // A core from before this panel has no screen to show.
      if (!isOver && !(cause instanceof RpcFailure && cause.code === RpcErrorCode.MethodNotFound)) error = errorText(cause);
    }));
    // A connection that is gone took the hand with it.
    return () => { isOver = true; feed.dispose(); off(); untrack(give); };
  });

  // The picture plays while somebody can see it: the core films nothing for a hidden page.
  $effect(() => {
    const client = store.client, id = screenId, asJpeg = pictures, by = round;
    void tries;
    if (!client || !id || pageHidden || by === null) return;
    let streamError = '';
    const player = playDeviceStream({
      ask: (after) => client.call('screens.stream', { threadId, screenId: id, ...(asJpeg ? { pictures: true } : {}), ...(after ? { after } : {}) }),
      canvas: () => canvas,
      live(picture) { failed = ''; shown = { screenId: id, title: screens.find((one) => one.id === id)?.title ?? '', picture, round: by }; },
      fallback(reason) {
        if (reason.why === 'decoder') pictures = true;
        else if (reason.why === 'failed') failed = reason.reason;
      },
      error(message) { error = streamError = message; },
      // Only the error the picture reported clears with it.
      ok() { if (streamError && error === streamError) error = ''; streamError = ''; },
    });
    return () => player.stop();
  });
  $effect(() => { void screenId; untrack(() => { failed = ''; error = ''; }); });

  async function take(): Promise<void> {
    const client = store.client, target = screen;
    if (!client || !target || !live || taking) return;
    taking = true;
    error = '';
    try {
      const { hand: id } = await client.call('screens.take', { threadId, screenId: target.id });
      const on = { threadId, screenId: target.id, hand: id };
      had = id;
      const back = () => { void client.call('screens.release', on).catch(() => {}); };
      if (!alive || store.client !== client || screenId !== target.id) { back(); return; }
      release = back;
      screens = screens.map((one) => (one.id === target.id ? { ...one, hand: id } : one));
      mine = { screenId: target.id, hand: id };
      hand = screenHand((inputs) => client.call('screens.input', { ...on, inputs }), (cause) => {
        if (mine?.hand !== id) return;
        // Somebody else took it, or the play ended under a key.
        if (cause instanceof RpcFailure && cause.code === RpcErrorCode.Refused) { drop(); return; }
        // A key that came up may still be down over there: it goes up with the hand.
        give();
        error = errorText(cause);
      });
      await tick();
      surface?.focus({ preventScroll: true });
      keyboard?.arm();
    } catch (cause) {
      error = errorText(cause);
    } finally { taking = false; }
  }
  function give(): void {
    const back = release;
    drop();
    back?.();
  }

  function pointer(event: PointerEvent): void {
    if (!hand || !canvas || !shown || (finger === null ? event.type !== 'pointerdown' && event.buttons : event.pointerId !== finger)) return;
    if (event.type === 'pointerup' || event.type === 'pointercancel') finger = null;
    const at = screenPoint(canvas.getBoundingClientRect(), shown.picture, event, hand.pressed);
    if (!at) return;
    if (event.type === 'pointerdown') {
      finger = event.pointerId;
      surface?.setPointerCapture?.(event.pointerId);
      // Its mousedown moves no focus, and a field that kept it would keep the keys too.
      surface?.focus({ preventScroll: true });
    }
    hand.point(at, event.type === 'pointercancel' ? 0 : event.buttons);
  }
  /** A notch is 100 pixels or 3 lines of the browser's wheel. */
  function wheel(event: WheelEvent): void {
    if (!hand || !canvas || !shown) return;
    event.preventDefault();
    const at = screenPoint(canvas.getBoundingClientRect(), shown.picture, event, false);
    const notch = event.deltaMode === 1 ? 1 / 3 : event.deltaMode === 2 ? 3 : 1 / 100;
    if (at) hand.scroll(at, event.deltaX * notch, event.deltaY * notch);
  }
  $effect(() => {
    const node = viewer;
    if (!node) return;
    node.addEventListener('wheel', wheel, { passive: false });
    return () => node.removeEventListener('wheel', wheel);
  });
  function untype(): void {
    for (const name of typed) hand?.key(name, false);
    typed.clear();
  }
  function sendText(enter: boolean): void {
    if (text) hand?.text(text);
    text = '';
    if (enter) { hand?.key('Return', true); hand?.key('Return', false); }
  }
  function textKey(event: KeyboardEvent): void {
    if (event.isComposing) return;
    if (event.key === 'Enter') { event.preventDefault(); sendText(true); }
    else if (event.key === 'Backspace' && text === '') { event.preventDefault(); hand?.key('BackSpace', true); hand?.key('BackSpace', false); }
  }

  onMount(() => {
    keyboard = liveInput(() => (mine ? viewer : null), {
      key(event) {
        const name = hand && screenKey(event.code);
        if (!hand || !name) return false;
        if (!event.repeat) { hand.key(name, true); typed.add(name); }
        return true;
      },
      up(event) {
        const name = hand && screenKey(event.code);
        if (!hand || !name) return false;
        // A Mac never says which keys came up while Command was down.
        if (name.startsWith('Super')) untype();
        hand.key(name, false);
        typed.delete(name);
        return true;
      },
      paste() {},
      armed(on) { typing = on; if (!on) untype(); },
      left: give,
    });
    // The keys that come up in another window are never heard here.
    const blur = () => hand?.lift();
    const visibility = () => { pageHidden = document.hidden; if (document.hidden) blur(); };
    window.addEventListener('blur', blur);
    document.addEventListener('visibilitychange', visibility);
    return () => {
      alive = false;
      give();
      keyboard?.destroy();
      window.removeEventListener('blur', blur);
      document.removeEventListener('visibilitychange', visibility);
    };
  });
</script>

{#snippet held(name: string, label: string, Glyph?: typeof Space)}
  <!-- Down for as long as the finger is: a game holds its keys. A screen reader only clicks, with no count. -->
  <button type="button" class="ui-chip" aria-label={label} title={label} data-testid="screen-key-{name}"
    onpointerdown={(event) => { event.currentTarget.setPointerCapture?.(event.pointerId); hand?.key(name, true); }}
    onpointerup={() => hand?.key(name, false)} onpointercancel={() => hand?.key(name, false)} oncontextmenu={(event) => event.preventDefault()}
    onclick={(event) => { if (event.detail === 0) { hand?.key(name, true); hand?.key(name, false); } }}>{#if Glyph}<Glyph size={16} />{:else}<span class="ui-label">{label}</span>{/if}</button>
{/snippet}

<section class="agent-screen" data-testid="screen-surface" aria-label={strings.rightPanel.screen}>
  {#if screens.length > 1}
    <div class="tabs" role="tablist">
      {#each screens as one (one.id)}
        <button type="button" role="tab" class="ui-chip" aria-selected={one.id === screenId} title={one.title} data-testid="screen-tab" onclick={() => { if (one.id !== screenId) { give(); picked = one.id; } }}><span class="ui-label">{one.title}</span></button>
      {/each}
    </div>
  {/if}
  {#if screen}
    <div class="bar">
      <p class="state" class:in-hand={inHand} role="status" data-testid="screen-state"><span class="dot"></span><span class="name">{inHand ? strings.screenPanel.yours : theirs ? strings.screenPanel.theirs : strings.screenPanel.watching}</span></p>
      {#if inHand}
        <button type="button" data-testid="screen-give" onclick={give}><span class="ui-label">{strings.screenPanel.give}</span></button>
      {:else}
        <button type="button" class="primary" disabled={!live || taking} data-testid="screen-take" onclick={() => void take()}><MousePointerClick size={16} /><span class="ui-label">{strings.screenPanel.take}</span></button>
      {/if}
    </div>
  {/if}
  {#if error}<p class="error" role="status" data-testid="screen-error">{error}</p>{/if}

  <div class="viewer" class:page-keys={inHand} class:away={desk && !typing} data-wheel-zoom={inHand ? '' : undefined} bind:this={viewer}>
    <!-- Disabled while the person only watches: neither a click nor a key does anything there. -->
    <button bind:this={surface} type="button" class="screen" class:stale={!live} hidden={!shown} disabled={!inHand}
      aria-label={fill(strings.screenPanel.image, { title: shown?.title ?? '' })} data-testid="screen-view"
      onpointerdown={pointer} onpointermove={pointer} onpointerup={pointer} onpointercancel={pointer}
      onmousedown={(event) => event.preventDefault()} oncontextmenu={(event) => event.preventDefault()}>
      <canvas bind:this={canvas} data-testid="screen-canvas"></canvas>
    </button>
    {#if !live}
      <div class="note" data-testid="screen-note">
        <p>
          {#if !shown && !screen}<MonitorPlay size={22} strokeWidth={1.75} />{/if}
          {#if screen && failed}{fill(strings.screenPanel.failed, { reason: keptText(failed).replace(/\.$/, '') })}
          {:else if screen}{round === null ? strings.remoteBrowser.reconnecting : strings.screenPanel.starting}
          {:else if shown}{fill(strings.screenPanel.ended, { title: shown.title })}
          {:else}{strings.screenPanel.empty}{/if}
        </p>
      </div>
    {/if}
  </div>

  {#if inHand}
    <footer>
      {#if desk}
        <!-- Both keep their room, so that the picture stays under the click that takes the keys back. -->
        <small class="hints">
          <span data-testid="screen-hint">{typing ? strings.screenPanel.desk : strings.screenPanel.away}</span>
          <span class="other" aria-hidden="true">{typing ? strings.screenPanel.away : strings.screenPanel.desk}</span>
        </small>
      {:else}
        <div class="keys">
          <div>
            {@render held('Escape', strings.screenPanel.escape)}
            {@render held('space', strings.screenPanel.space, Space)}
            {@render held('Return', strings.devicePanel.enter, CornerDownLeft)}
            {@render held('BackSpace', strings.devicePanel.backspace, Delete)}
          </div>
          <div>
            {@render held('Left', strings.screenPanel.left, ArrowLeft)}
            {@render held('Up', strings.screenPanel.up, ArrowUp)}
            {@render held('Down', strings.screenPanel.down, ArrowDown)}
            {@render held('Right', strings.screenPanel.right, ArrowRight)}
          </div>
        </div>
        <form onsubmit={(event) => { event.preventDefault(); sendText(false); }}>
          <input bind:value={text} data-testid="screen-text" maxlength={SCREEN_TEXT_MAX} enterkeyhint="send" autocomplete="off" autocapitalize="off" autocorrect="off" spellcheck="false" aria-label={strings.devicePanel.text} placeholder={strings.devicePanel.text} onkeydown={textKey} />
          <button type="submit" class="ui-chip" disabled={!text} aria-label={strings.devicePanel.send}><Send size={16} /></button>
        </form>
        <small>{strings.screenPanel.touch}</small>
      {/if}
    </footer>
  {/if}
</section>

<style>
  .agent-screen { flex: 1; min-height: 0; height: 100%; display: flex; flex-direction: column; }
  .tabs { display: flex; gap: 6px; padding: 8px 16px 0; overflow-x: auto; }
  .tabs .ui-chip { max-width: 180px; flex: none; }
  .tabs .ui-label { overflow: hidden; text-overflow: ellipsis; }
  .tabs [aria-selected=true] { color: var(--color-foreground); border-color: var(--color-muted-foreground); }
  .bar { display: flex; align-items: center; justify-content: space-between; gap: 8px; padding: 8px 16px; min-height: calc(var(--control) + 16px); }
  .bar button { flex: none; min-height: var(--control); display: inline-flex; align-items: center; gap: 6px; }
  .state { margin: 0; min-width: 0; display: flex; align-items: center; gap: 8px; font-size: var(--text-sm); color: var(--color-muted-foreground); }
  .state.in-hand { color: var(--color-foreground); font-weight: 600; }
  .name { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .dot { width: 8px; height: 8px; flex: none; border-radius: var(--radius-full); background: var(--color-success); }
  .in-hand .dot { background: var(--color-accent); }
  .error { margin: 0; padding: 0 16px 8px; max-height: 90px; overflow-x: hidden; overflow-y: auto; }
  .viewer { position: relative; flex: 1; min-height: 80px; display: flex; overflow: hidden; background: var(--color-background); }
  /* Whose hand it is shows around the picture itself; the line is full while the keys go there too. */
  .viewer.page-keys { outline: var(--focus-ring); outline-offset: -2px; }
  .viewer.page-keys.away { outline-style: dashed; }
  .screen { position: relative; flex: 1; height: auto; min-width: 0; padding: 0; border: 0; border-radius: 0; background: transparent; transition: opacity var(--dur-2); -webkit-touch-callout: none; -webkit-user-select: none; user-select: none; -webkit-tap-highlight-color: transparent; }
  .screen:disabled { opacity: 1; cursor: default; }
  .page-keys .screen { touch-action: none; outline: none; }
  .screen.stale, .screen.stale:disabled { opacity: .3; }
  .screen[hidden] { display: none; }
  canvas { position: absolute; inset: 8px; width: calc(100% - 16px); height: calc(100% - 16px); object-fit: contain; pointer-events: none; }
  .note { position: absolute; inset: 0; display: flex; align-items: center; justify-content: center; padding: 24px; text-align: center; pointer-events: none; }
  .note p { margin: 0; max-width: 340px; display: grid; justify-items: center; gap: 10px; color: var(--color-foreground); overflow-wrap: anywhere; max-height: 100%; overflow: hidden; }
  footer { padding: 10px 16px max(12px, env(safe-area-inset-bottom)); display: grid; gap: 8px; }
  /* One line of eight where there is room, else the arrows have a line of their own. */
  .keys { display: flex; flex-wrap: wrap; gap: 6px; }
  .keys > div { flex: 1 1 220px; display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: 6px; }
  .keys .ui-chip { min-height: var(--control); min-width: 0; padding-inline: 4px; justify-content: center; touch-action: none; -webkit-user-select: none; user-select: none; }
  form { display: flex; gap: 8px; } input { min-width: 0; flex: 1; font-size: 16px; min-height: var(--control); }
  small { color: var(--color-muted-foreground); font-size: var(--text-sm); }
  .hints { display: grid; } .hints span { grid-area: 1 / 1; } .other { visibility: hidden; }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .tabs, .bar, footer { padding-inline: 12px; } }
  @media (pointer: coarse) { .bar button, .keys .ui-chip, form .ui-chip, .tabs .ui-chip, input { min-height: var(--touch-target); } form .ui-chip { min-width: var(--touch-target); } }
</style>
