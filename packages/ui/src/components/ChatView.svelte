<script lang="ts">
  import { appMark } from '../lib/app-update.svelte';
  import { councilSalon as lazyCouncilSalon } from '../lib/chat-views';
  import { getContext, untrack } from 'svelte';
  import { agentBrowserActivity } from '../lib/agent-browser-watch.svelte';
  import BackgroundBrowser from './BackgroundBrowser.svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { pinnedQuotas, PINNED_QUOTA_WIDTH } from '../lib/pinned-quotas.svelte';
  import Deferred from './Deferred.svelte';
  import { parts } from '../lib/deferred-parts';
  import { ChevronDown, FolderOpen, VenetianMask } from '@lucide/svelte';
  import { strings } from '../lib/strings';
  import Spinner from './Spinner.svelte';
  import { projectName } from '../lib/format';
  import type { Store } from '../lib/store.svelte';
  import { DRAFT_STASH_KEY } from '../lib/prefs';
  import { lastIndexById } from '../lib/thread-rows';
  import { slideFrom } from '../lib/motion';
  import Composer from './Composer.svelte';
  import FolderGoneNotice from './FolderGoneNotice.svelte';
  import ProjectChoice from './ProjectChoice.svelte';
  import MessageList from './MessageList.svelte';
  import ThreadLoading from './ThreadLoading.svelte';
  import ThreadRecovery from './ThreadRecovery.svelte';
  import ThreadRetry from './ThreadRetry.svelte';
  import ForkReturn from './ForkReturn.svelte';
  import ProjectTile from './ProjectTile.svelte';
  import { machineName, workspace } from '../lib/workspace.svelte';
  import DoneThreadNotice from './DoneThreadNotice.svelte';
  import ThreadOfflineNotice from './ThreadOfflineNotice.svelte';
  import ThreadMachineMoveNotice from './ThreadMachineMoveNotice.svelte';
  import FolderRecoveryCard from './FolderRecoveryCard.svelte';
  import { folderTrouble } from '../lib/folder-recovery.svelte';
  import ContactHoldNotice from './ContactHoldNotice.svelte';
  import { firstRunScreen, needsAnAI } from '../lib/first-run';
  import { restingTurn } from '../lib/resting-turn';
  import { backdropEntry } from '../lib/backdrop-entry.svelte';
  import { machineMoveLocks } from '@boite/contracts';
  import { provideComposerReach } from '../lib/composer-reach';
  import { provideDrawn } from '../lib/arrival';

  /**
   * `locked`: the conversation reads but takes nothing more, said in place of the composer (an archived agent's).
   * `covered`: the chat is mounted but out of sight, under a phone's list or its settings.
   */
  let { store, locked = null, covered = false }: { store: Store; locked?: string | null; covered?: boolean } = $props();

  let thread = $derived(store.openThread);
  /** A live thread without its folder: its card stands in the box's slot. */
  let trouble = $derived(folderTrouble(thread, store.openProject));
  const phone = new MediaQuery('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)');
  let dockAvailable = $derived(phone.current ? store.page === 'chat' && store.sidebarOpen : !store.sidebarCollapsed);
  let pinnedHere = $derived(pinnedQuotas.current.pinned
    && (!phone.current || !store.sidebarOpen)
    && !(pinnedQuotas.wantsDock(store) && dockAvailable));
  let discussion = $state<HTMLElement>();
  /** Ctrl+A with the caret in the conversation takes the conversation alone, not the sidebar and the composer's chips around it. */
  function selectConversation(event: KeyboardEvent): void {
    if (covered || !(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey || event.key.toLowerCase() !== 'a' || event.defaultPrevented) return;
    const target = event.target instanceof HTMLElement ? event.target : null;
    const selection = getSelection(), anchor = selection?.anchorNode;
    if (!discussion || !selection || !anchor || !discussion.contains(anchor) || target?.isContentEditable || target?.closest('input, textarea')) return;
    event.preventDefault();
    selection.selectAllChildren(discussion);
  }
  let quotaRoom = $state<HTMLElement>();
  $effect(() => {
    const box = discussion, column = quotaRoom, owner = store;
    if (!box || !column || !pinnedQuotas.current.pinned) return;
    const measure = () => pinnedQuotas.crowded.set(owner, (box.clientWidth - column.clientWidth) / 2 < PINNED_QUOTA_WIDTH + 24);
    let frame = 0;
    const observer = new ResizeObserver(() => { cancelAnimationFrame(frame); frame = requestAnimationFrame(measure); });
    observer.observe(box);
    observer.observe(column);
    untrack(measure);
    return () => { observer.disconnect(); cancelAnimationFrame(frame); pinnedQuotas.crowded.delete(owner); };
  });
  /**
   * The prompt on its way to the core, drawn after what the thread holds. A
   * draft shows it too, while its thread is still being created. One whose
   * turn the thread already holds has landed and is not drawn twice.
   */
  let sending = $derived.by(() => {
    const local = thread ? store.staged[thread.id] : store.composerStates[DRAFT_STASH_KEY]?.starting;
    if (!local || !thread) return local;
    for (let at = thread.messages.length - 1; at >= Math.max(0, thread.messages.length - 8); at--) {
      if (thread.messages[at]!.turnId === local.turnId) return undefined;
    }
    return local;
  });
  let quotaInDraft = $derived(!thread && !sending && !phone.current);
  /** An edit or a retry in flight: the message it replaces and what follows leave the screen before the core answers. */
  let kept = $derived.by(() => {
    const held = thread?.messages ?? [];
    const cut = thread ? store.rewinding[thread.id] : undefined;
    const at = cut === undefined ? -1 : lastIndexById(held, cut);
    return at < 0 ? held : held.slice(0, at);
  });
  let messages = $derived(sending ? [...kept, sending] : kept);
  /** The turn a finished thread ends on: its summary line is the thread's one footer, read at rest. */
  let resting = $derived(thread && !thread.archived && !locked && !sending && store.rewinding[thread.id] === undefined && thread.status !== 'running' && thread.status !== 'waiting' && store.loadingThreadId !== thread.id
    ? restingTurn(thread.turns) : null);
  // The timeline still needs agent messages after reload, even with settings hidden.
  let threadId = $derived(thread?.id);
  /** The composer is drawn (the markup below): a message that writes into it asks first (`lib/composer-reach.ts`). */
  const composes = $derived(!locked && !thread?.archived && !machineMoveLocks(thread?.machineMove));
  provideComposerReach(() => composes);
  let agentSession = $derived(!!thread?.agentSessionId);
  /** A council salon runs no agent and receives no coordination letters. */
  const councilChat = $derived(!!thread?.councilId);
  /** A salon opened as a thread of its own moves beside its conversation; one whose council cannot be read stays here. */
  let salonId = $derived(thread?.councilId);
  $effect(() => {
    const councilId = salonId;
    if (councilId) untrack(() => void import('../lib/council.svelte').then(council => council.openSalonBeside(store, councilId)));
  });
  const openingThread = $derived(store.loadingThreadId === threadId);
  $effect(() => {
    const id = threadId;
    if (id && !openingThread && !agentSession && !councilChat) untrack(() => void store.loadCoordination(id, false));
  });
  // Set once what the conversation holds has mounted, so only what comes to it later arrives.
  let drawnId: string | undefined;
  provideDrawn(() => drawnId !== undefined && drawnId === untrack(() => threadId));
  $effect(() => { drawnId = openingThread && messages.length === 0 ? undefined : threadId; });
  let project = $derived(store.openProject);
  /** The machine the draft's project is on: the heading ends with it, one machine or several. */
  let machine = $derived(workspace.machinesOr(store).find((entry) => entry.store === store) ?? null);

  /**
   * A draft's first prompt takes the composer from the middle of the column to
   * the bottom. Its place is read before the layout changes, then it slides
   * from there instead of jumping.
   */
  let chat = $state<HTMLElement>();
  // The empty screen's scene, fetched the first time its experiment is found on (lib/backdrop-entry.svelte.ts).
  $effect(() => { if (!thread && !sending) backdropEntry.need(); });
  let leftFrom: number | null = null;
  let leaving = $derived(!thread && !!sending);
  $effect.pre(() => {
    if (leaving) leftFrom = untrack(() => chat?.querySelector('[data-testid=composer]')?.getBoundingClientRect().top ?? null);
  });
  $effect(() => {
    const composer = leaving ? chat?.querySelector<HTMLElement>('[data-testid=composer]') : null;
    if (composer && leftFrom !== null) slideFrom(composer, leftFrom);
    leftFrom = null;
  });
  const browser = getContext<ReturnType<typeof agentBrowserActivity> | undefined>(agentBrowserActivity);
</script>

<svelte:window onkeydown={selectConversation} />

{#if !thread && !store.draft && !store.loadingThreadId && store.connectionShown !== 'ready' && store.projects.length === 0}
  <!-- Nothing read yet: the pane waits with the sidebar's list (Sidebar.svelte `loading`) rather than ask to pick from it. -->
  <div class="none loading" data-testid="no-thread-loading" role="status"><Spinner size={14} /><span class="ui-label">{strings.sidebar.loadingProjects}</span></div>
{:else if !thread && !store.draft && !store.loadingThreadId}
  <div class="none" data-testid="no-thread">
    <h1>{strings.thread.none}</h1>
    <p class="muted">{strings.thread.noneBody}</p>
  </div>
{:else if !thread && !sending && !store.loadingThreadId && needsAnAI(store)}
  <!-- Nothing to start a thread on yet: one action first, the folder and the composer after it. -->
  <Deferred part={firstRunScreen}>{#snippet children(FirstRun)}<FirstRun {store} />{/snippet}</Deferred>
{:else if thread?.councilId}
  <div class="salon-page"><Deferred part={lazyCouncilSalon}>{#snippet children(CouncilSalon)}{#key thread.id}<CouncilSalon {store} councilId={thread.councilId!} threadId={thread.id} />{/key}{/snippet}</Deferred></div>
{:else}
  <!-- The draft's roomier composer belongs to the middle of the column: once
     the prompt is on its way the composer is at the bottom, at its thread size,
     or it shrinks a second time when the thread opens. -->
  <section class="chat" class:drafting={!thread && !sending && !store.loadingThreadId} bind:this={chat} data-testid="chat">
    <!-- First in the column and on no layer of its own: the positioned pieces after it (the heading, the
         composer, the tail) paint over the scene, and their menus keep their own layers. -->
    {#if !thread && !sending && !store.loadingThreadId && backdropEntry.feature}{@const DraftBackdrop = backdropEntry.feature.DraftBackdrop}<DraftBackdrop area={chat} {covered} />{/if}
    {#if thread?.forkOrigin}{#key thread.id}<ForkReturn {store} {thread} />{/key}{/if}
    <div class="discussion" class:draft-body={!thread && !sending && !store.loadingThreadId} bind:this={discussion} data-testid={!thread && !sending && !store.loadingThreadId ? 'draft-empty' : undefined}>
    {#if pinnedQuotas.current.pinned}<div class="quota-room" bind:this={quotaRoom} aria-hidden="true"></div>{/if}
    {#if store.loadingThreadId !== null && (!thread || store.loadingThreadId !== thread.id || messages.length === 0)}
      {#if store.showThreadLoading}
        <ThreadLoading progress={store.loadingBytes?.threadId === store.loadingThreadId ? store.loadingBytes : null} />
      {/if}
    {:else if thread}
      <!-- One timeline per thread: the heights it measured and the ids that
           already played the rise belong to that thread alone, and kept across
           a switch they grew for every message the page had ever shown. -->
      {#key thread.id}
        <MessageList {store} threadId={thread.id} {messages} {resting} />
      {/key}
    {:else if sending}
      <MessageList {store} threadId={DRAFT_STASH_KEY} {messages} />
    {:else}
        <div class="mobile-welcome" data-backdrop-calm>
          <img src={appMark()} alt="" width="42" height="42" />
          <h1>{strings.mobile.draftTitle}</h1>
          <p>{strings.mobile.draftHint}</p>
          <span class="mobile-place">
            <span class="project-choice"><ProjectChoice {store} testid="mobile-draft-project" phone>{#if project}<ProjectTile {project} {store} />{:else}<FolderOpen size={15} />{/if}<span class="project-label">{project ? projectName(project) : strings.drafts.name}</span><ChevronDown size={14} /></ProjectChoice></span>
            {#if machine}<span class="on-machine"><span class="ui-label">{strings.thread.onMachine}</span><span class="machine" data-testid="mobile-draft-machine"><span class="ui-label">{machineName(machine)}</span></span></span>{/if}
          </span>
          {#if store.draft?.worktree}<small>{strings.thread.inWorktree}</small>{/if}
        </div>
        <div class="draft-heading" data-testid="draft-sentence" data-backdrop-calm>
          <h1 class="start">
            <span class="ui-label">{strings.thread.start}</span>
            <span class="ui-label">{strings.thread.inProject}</span>
            <!-- It opens upward, into the empty half of the column: under the
                 heading it would land on the composer. -->
            <span class="project-choice"><ProjectChoice {store} testid="draft-project">
              {#if project}<ProjectTile {project} {store} />{:else}<FolderOpen size={15} />{/if}
              <span class="project-label">{project ? projectName(project) : strings.drafts.name}</span>
              <ChevronDown size={14} strokeWidth={2} />
            </ProjectChoice></span>
            {#if machine}
              <!-- "on" and the machine wrap as one: the name never starts a line alone. -->
              <span class="on-machine">
                <span class="ui-label">{strings.thread.onMachine}</span>
                <!-- Plain words, not a picker's look: the machine follows the project, so nothing here changes it. -->
                <span class="machine" data-testid="draft-machine"><span class="ui-label">{machineName(machine)}</span></span>
              </span>
            {/if}
          </h1>
          <!-- The one thing the composer does not say: the folder the agent works in, whole, as a path. Without a
               project there is no folder to name, and the composer's placeholder already says what to type. -->
          {#if project}<p class="start-hint" data-testid="draft-hint">{store.draft?.worktree ? strings.thread.startInWorktree : strings.thread.startIn} <code class="path">{project.path}</code></p>{/if}
        </div>
    {/if}

    {#if pinnedHere && !quotaInDraft && (!pinnedQuotas.crowded.get(store) || (!thread && !sending))}<Deferred part={parts.PinnedQuota} quiet>{#snippet children(PinnedQuota)}<PinnedQuota {store} area={discussion} />{/snippet}</Deferred>{/if}
    </div>

    {#if pinnedHere && pinnedQuotas.crowded.get(store) && (thread || sending)}<Deferred part={parts.PinnedQuota} quiet>{#snippet children(PinnedQuota)}<PinnedQuota {store} inline area={discussion} />{/snippet}</Deferred>{/if}

    {#if thread && browser?.belongsTo(store, thread.id) && browser.background}
      <BackgroundBrowser onclick={browser.open} host={browser.host} agent={store.providerOf(thread.providerId)?.name ?? thread.providerId} />
    {/if}
    {#if thread && !machineMoveLocks(thread.machineMove)}<ThreadRecovery {store} /><ThreadRetry {store} />{/if}
    {#if thread?.contactToolsHeld && !thread.contactHold && !thread.archived && !locked}
      <ContactHoldNotice {store} threadId={thread.id} contacts={null} />
    {/if}
    <!-- What stops the core here stands in the box's own slot, under its strip; a done thread says it all in one notice. -->
    {#snippet stopNotice()}
      {#if !thread && store.openProject?.missing === true}<FolderGoneNotice {store} project={store.openProject} />{/if}
      {#if thread && trouble}<FolderRecoveryCard {store} {thread} {trouble} />{/if}
      {#if thread?.contactHold && !thread.archived}<ContactHoldNotice {store} threadId={thread.id} contacts={thread.contactHold.contacts} />{/if}
    {/snippet}
    {#if locked}<p class="locked" data-testid="chat-locked">{locked}</p>
    {:else if thread?.archived}
      {#if store.openProject?.missing === true && !thread.agentSessionId}<FolderGoneNotice {store} project={store.openProject} replaces={false} />{/if}
      <!-- No box to carry it: a saved copy says so over the done notice. -->
      {#if store.offlineCopyNotice}<ThreadOfflineNotice {store} copy />{/if}
      {#if thread.machineMove?.status === 'moved'}<ThreadMachineMoveNotice {store} {thread} move={thread.machineMove} />{/if}
      <DoneThreadNotice {store} threadId={thread.id} removal={thread.worktreeRemoved ?? null} />
    {:else}
      {#if thread?.machineMove}<ThreadMachineMoveNotice {store} {thread} move={thread.machineMove} />{/if}
      {#if composes}<Composer {store} centered={!thread && !sending} notice={stopNotice} />{/if}
    {/if}

    <!-- The draft's heading and composer are one block in the middle of the
         column: the body above and this tail below share the free space. -->
    {#if !thread && !sending}
      <div class="draft-tail">
        <!-- In the drafts the agent gets a fresh folder; someone with work of
             their own is one click from pointing it there instead. -->
        {#if store.draftInDrafts && store.draft?.incognito}
          <!-- What the header's switch means, said where the eyes are. -->
          <p class="incognito-note" data-testid="draft-incognito-note">
            <VenetianMask size={14} strokeWidth={1.75} />
            {strings.drafts.incognitoOn}
          </p>
        {:else if store.draftInDrafts && store.addsProjects}
          <button type="button" class="ghost small open-folder" data-testid="draft-open-folder" data-preload-view="project" onclick={() => (store.projectPickerOpen = true)}>
            <FolderOpen size={14} strokeWidth={1.75} />
            <span class="ui-label">{strings.drafts.openFolder}</span>
          </button>
        {/if}
      </div>
    {/if}
    <!-- Desktop drafts anchor against the whole chat so their centered heading stays clear. -->
    {#if pinnedHere && quotaInDraft}<Deferred part={parts.PinnedQuota} quiet>{#snippet children(PinnedQuota)}<PinnedQuota {store} area={chat} />{/snippet}</Deferred>{/if}
  </section>
{/if}

<style>
  .salon-page { display: flex; flex-direction: column; width: 100%; max-width: var(--content); height: 100%; min-height: 0; margin: 0 auto; }
  /* The quiet chip every picker wears (app.css .ui-chip, the model chip): a raised
     fill and a hairline, brighter on hover. A dashed outline was used nowhere else. */
  .project-choice { display: inline-flex; max-width: 100%; border: 1px solid var(--color-border); border-radius: var(--radius-md); background: var(--color-surface-2); transition: background var(--dur-2) var(--ease-out-quint), border-color var(--dur-2) var(--ease-out-quint); }
  .project-choice:hover, .project-choice:focus-within { border-color: var(--color-edge); background: var(--control-glaze) var(--color-control-hover); }
  .project-choice :global(.choice) { min-width: 0; max-width: 100%; }
  .project-choice :global(.trigger) { min-height: var(--row); height: auto; max-width: 100%; padding: 7px 12px; gap: 8px; }
  .project-label { display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; line-clamp: 2; overflow: hidden; min-width: 0; white-space: normal; overflow-wrap: anywhere; }
  .mobile-welcome { display: none; }
  /* The machine reads as part of the sentence: no outline, since nothing opens from it. */
  .on-machine { display: inline-flex; align-items: center; gap: 8px; min-width: 0; max-width: 100%; }
  .machine { display: inline-flex; align-items: center; gap: 8px; min-width: 0; max-width: 100%; }
  /* A long name gives way, never the word before it: shrunk to nothing, it was drawn over the name. */
  .on-machine > .ui-label { flex: none; }
  .machine .ui-label { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .locked {
    width: min(calc(100% - 40px), var(--content));
    margin: 0 auto 16px;
    padding: 12px 14px;
    border-radius: var(--radius-lg);
    background: var(--color-surface);
    color: var(--color-muted-foreground);
    font-size: var(--text-sm);
    text-align: center;
  }


  .none {
    margin: auto;
    padding: 40px;
    text-align: center;
    color: var(--color-muted-foreground);
    animation: rise var(--dur-3) var(--ease-out-quint) var(--motion-lead);
  }

  .none.loading { display: flex; align-items: center; gap: var(--space-2); }

  .none h1 {
    color: var(--color-foreground);
    margin-bottom: 4px;
  }

  .chat {
    position: relative;
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }

  .discussion { position: relative; display: flex; flex-direction: column; flex: 1; min-height: 0; }
  .quota-room { position: absolute; width: 100%; max-width: var(--content); height: 0; pointer-events: none; }

  .chat.drafting {
    --composer-input-height: 80px;
    --composer-input-top: 18px;
    --composer-input-inline: 20px;
    --composer-input-gap: 12px;
    --composer-bar-padding: 8px 16px 16px;
  }

  /* The heading, its place and the composer are one block on the column's
     optical centre: the free space splits 3 above to 4 below, so the block
     rides a little above the middle, about 3% of the column's height at
     1280 to 1920, and the lower half never reads as the empty one. */
  .draft-body {
    flex: 3 1 auto;
    min-height: auto;
    display: flex;
    flex-direction: row;
    align-items: flex-end;
    justify-content: center;
    padding: 24px 20px 20px;
    animation: rise var(--dur-3) var(--ease-out-quint) var(--motion-lead);
  }

  .draft-tail {
    position: relative;
    flex: 4 1 0;
    min-height: 0;
    display: flex;
    justify-content: center;
    align-items: flex-start;
  }

  /* Inline, so the mark stays with the first word when the line wraps on a phone. */
  .incognito-note {
    margin: 10px 20px 0;
    font-size: var(--text-sm);
    color: var(--color-muted-foreground);
    text-align: center;
  }

  .incognito-note :global(svg) { vertical-align: -2px; margin-right: 4px; }

  .open-folder {
    margin-top: 10px;
    gap: 6px;
    color: var(--color-muted-foreground);
  }

  .draft-heading {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
    width: 100%;
    max-width: var(--content);
    text-align: center;
  }

  .start {
    display: flex;
    align-items: center;
    justify-content: center;
    flex-wrap: wrap;
    gap: 8px;
    width: 100%;
    max-width: var(--content);
    font-size: calc(var(--text-lg) * 1.2);
    font-weight: 600;
    color: var(--color-foreground);
    text-align: center;
    line-height: 1.6;
  }

  .start-hint {
    max-width: 64ch;
    overflow-wrap: anywhere;
    margin: 0;
    color: var(--color-subtle);
    font-size: var(--text-sm);
    line-height: 1.5;
    text-align: center;
  }
  /* The folder in the path's own face, muted: read as where, not as words to act on. */
  .start-hint .path { padding: 0; background: none; color: var(--color-muted-foreground); font-family: var(--font-mono); font-size: var(--text-xs); }

  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .chat.drafting {
      --composer-input-height: 64px;
      --composer-input-top: 16px;
      --composer-input-inline: 16px;
      --composer-input-gap: 10px;
      --composer-bar-padding: 4px 12px 12px;
    }
    .project-choice :global(.trigger) { min-height: var(--touch-target); }
    .draft-heading { display: none; }
    .draft-tail { display: none; }
    .mobile-welcome { display: flex; flex-direction: column; align-items: center; max-width: 340px; text-align: center; gap: 14px; }
    .mobile-welcome img { border-radius: var(--radius-lg); }
    .mobile-welcome h1 { margin: 0; font-size: 24px; font-weight: 600; letter-spacing: -0.6px; line-height: 1.2; }
    .mobile-welcome p { margin: 0 0 6px; font-size: var(--text-sm); line-height: 1.6; color: var(--color-muted-foreground); }
    .mobile-welcome small { color: var(--color-muted-foreground); font-size: var(--text-xs); }
    .mobile-place { display: flex; flex-wrap: wrap; align-items: center; justify-content: center; gap: 8px; max-width: 100%; font-size: var(--text-md); font-weight: 600; }
    .mobile-place :is(.on-machine, .machine) { gap: 6px; }
    .draft-body {
      padding: 24px; align-items: center; min-height: 0; overflow-x: hidden; overflow-y: auto;
    }
    :global(html[data-keyboard='open']) .draft-body { align-items: flex-start; }
  }
</style>
