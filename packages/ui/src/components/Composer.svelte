<script lang="ts">
  import { desktopShell } from '../lib/shell-platform';
  import { tick, untrack, type Snippet } from 'svelte';
  import { isDesignPinReference, COMPACTION_FAILED, supportsSideQuestions, type AgentSelection, type Attachment, type PreviewReference } from '@boite/contracts';
  import { restorePreviewMentions } from '../lib/preview-mentions';
  import { runCommand } from '../lib/commands.svelte';
  import { agentSlashItems, boiteSlashItems, skillSlashItems, slashCompletion, insertComposerReference, routeListKey, mentionQueryOf, slashQueryOf, redoableUndo, undoablePrompt, chipCommands, shownChips, ownSlashCommand } from '../lib/composer-menus';
  import { AgentsView, agentOfThread } from '../lib/agents.svelte';
  import { routeGone, saveDefaultRoute } from '../lib/agent-route';
  import { composerPlaceholder } from '../lib/composer-placeholder';
  import { allowFileDrop, readyToSend, receiveDroppedFiles, takeDroppedFiles, takeFiles, takeLongText, takePastedFiles } from '../lib/composer-attachments';
  import { rewindComposerEdit } from '../lib/composer-edit';
  import { editWhole } from '../lib/reading-window';
  import { addedOnly, fitHeight, growHeight, selfSizing, stableGutter } from '../lib/composer-size';
  import { pressLeaves, sendAfterKeys } from '../lib/send-after-keys';
  import { bringsPictures, ResumedImages } from '../lib/resumed-images.svelte';
  import { editComposerInput, imageRefusalOf, imageReferencesOnly, removeImageReferences, sameSend, sendShape, sendTarget, touchesImageReference, trackImageSend, type SendShape } from '../lib/composer-images';
  import { checkpoint, editKind, recordEdit, resetHistory, settled } from '../lib/composer-history';
  import { boxSelection, closeDraftUndo, copySelection, nativeInsertion, offerDraftUndo, pasteImages, travel, undoKey, type EditingHost } from '../lib/composer-editing';
  import { ComposerMentions } from '../lib/composer-mentions.svelte';
  import { mentionDropTarget } from '../lib/composer-mention.svelte';
  import { isLoading, unresolvedAssetId } from '../lib/draft-attachments';
  import { choiceDigit, focusInitial, focusWithin, reachField } from '../lib/focus';
  import { touchScreen } from '../lib/device';
  import { machineAway } from '../lib/machine-away';
  import { noteTyping, pickOption, repliesOf, replyTarget, sendAnswer } from '../lib/question-reply.svelte';
  import { emptyBox, returnPrompt, sendNowAction, sentPrompts, type ComposerState, type SentPrompt } from '../lib/composer-queue';
  import { rankItems, type PaletteItem } from '../lib/palette';
  import { answerComposerAsks } from '../lib/composer-ask.svelte';
  import { DRAFT_STASH_KEY } from '../lib/prefs';
  import { composerStash } from '../lib/composer-stash';
  import { claudeKeywords, promptSegments } from '../lib/message-display';
  import { fill, strings } from '../lib/strings';
  import { allowedOnItsCard, permissionKeyChoice } from '../lib/permission-choice';
  import type { Choice, Store } from '../lib/store.svelte';
  import { TakenPrompt } from '../lib/composer-taken.svelte';
  import { machineName, workspace } from '../lib/workspace.svelte';
  import Deferred from './Deferred.svelte';
  import { designEntry } from '../lib/design-entry';
  import { experimentOn } from '../lib/experiments.svelte';
  import ComposerAttachments from './ComposerAttachments.svelte';
  import PasteKeyDialog from './PasteKeyDialog.svelte';
  import AccountGoneNotice from './AccountGoneNotice.svelte';
  import ComposerBar from './ComposerBar.svelte';
  import ComposerIntent from './ComposerIntent.svelte';
  import ComposerFoot from './ComposerFoot.svelte';
  import ComposerStrip from './ComposerStrip.svelte';
  import ThreadOfflineNotice from './ThreadOfflineNotice.svelte';
  import ComposerDeck from './ComposerDeck.svelte';
  import ComposerField from './ComposerField.svelte';
  import { spokenBox } from '../lib/spoken-words';
  import MentionMenu from './MentionMenu.svelte';
  import IncidentMenu from './IncidentMenu.svelte';
  import { ComposerIncidents } from '../lib/composer-incidents.svelte';
  import { mentionQueryAt } from '../lib/incidents';
  import SlashMenu from './SlashMenu.svelte';
  import SideAnswer from './SideAnswer.svelte';
  import ComposerRuns from './ComposerRuns.svelte';
  import { permissionRedirect } from '../lib/permission-redirect.svelte';
  import { ComposerSide } from '../lib/composer-side.svelte';
  import { ComposerRun, canRun, shellCommandOf } from '../lib/composer-run.svelte';
  import { probeChoice } from '../lib/composer-probes.svelte';
  import { chipChoice, queuedChoice } from '../lib/composer-choice';
  import { coldAsks, coldBusy, coldSend } from '../lib/cold-resume';
  import { folderTrouble } from '../lib/folder-recovery.svelte';
  import { latest } from '../lib/latest.svelte';

  /**
   * A centred draft drops the bottom padding so its heading and input form one block.
   * `notice` is what stands in the box's slot, under the strip, while the core runs nothing here (`stopped`).
   */
  let { store, centered = false, notice }: { store: Store; centered?: boolean; notice?: Snippet } = $props();

  const MAX_LINES = 8, sizesItself = selfSizing(), gutterKept = stableGutter();
  const side = new ComposerSide();
  $effect(() => { void key; void store.client; return () => side.clear(); });
  const runs = new ComposerRun(); $effect(() => { void store.client; return () => runs.clear(); }); // Commands typed after `!`: they run on the machine, not through the agent.
  let key = $derived(store.openThread?.id ?? DRAFT_STASH_KEY);
  let mounted = true; $effect(() => () => { mounted = false; }); // Another machine's view replaces this box: its cold send stops (`coldSend`).
  $effect(() => { const left = key; if (left === DRAFT_STASH_KEY) void store.draft?.id; return () => closeDraftUndo(left); }); // A phone's Undo toast ends as the box moves to another draft, new conversations included.
  /** The thread this box sends to: none when it speaks to an agent, whatever thread is open behind it. */
  let thread = $derived(store.openThread);
  $effect(() => runs.settle(thread?.id, thread?.messages ?? [])); // A run is done once its message came, even after a long thread lets that message go.
  let composer = $derived(store.composerStates[key]);
  /** How tall the strip above the box stands: the band of tasks floats above it, not over it. */
  let text = $derived(composer?.text ?? '');
  let attachments = $derived<Attachment[]>(composer?.attachments ?? []);
  let previewReferences = $derived(composer?.previewReferences ?? []);
  let choice = $state<Choice | null>(null);
  let picking = $state(false);
  /** Send pressed while files were still being read: it goes once they are ready, unless the user types on. */
  let sendWhenLoaded = $state.raw<{ store: Store; key: string; state: ComposerState; shape: SendShape; nextDraft: boolean; to: string } | null>(null);
  let dictating = $state(false);
  let speechError = $state('');
  let box = $state<HTMLTextAreaElement | undefined>(undefined);
  let inputGutter = $state(0), measuredWidth = 0; // The box's scrollbar, which the paint layer leaves out unless both keep its room; the width the last fit was for.
  let inputScroll = $state(0);
  let barHeight = $state(0);
  let toolbar = $state<ReturnType<typeof ComposerBar> | undefined>(undefined);
  let shell = $state<HTMLDivElement | undefined>(undefined);
  let designPins = $derived(previewReferences.filter(isDesignPinReference));
  let inlineReferences = $derived(previewReferences.filter(ref => !isDesignPinReference(ref)));
  let pinStrip = $state<{ closePreview: () => boolean } | undefined>();
  let attachmentStrip = $state<ReturnType<typeof ComposerAttachments> | undefined>();
  let highlightedImage = $state<Attachment | null>(null);
  /** Where ArrowUp stands in this thread's sent prompts, or null outside recall. */
  let recall = $state<number | null>(null);
  let recallRead = $state<Promise<boolean> | null>(null);
  $effect(() => { if (recall === null) recallRead = null; });
  const taken = new TakenPrompt(() => ({ store, key, empty: !text && !attachments.length })); // A queued prompt ArrowUp took back: Escape returns it.
  /** The box has the keyboard: one of the two things that open the slash menu. */
  let focused = $state(false);
  /**
   * The last press came from keys, not a pointer. A touch screen focuses the card itself so no
   * keyboard opens, and the browser counted that script focus as a keyboard one: the accent ring
   * lit at every tap. It shows only after a key now.
   */
  let viaKeys = $state(false);
  /** Escape shuts the menu on text it keeps, until that text changes again. */
  let slashDismissed = $state(false);
  /** The row the keyboard is on in the slash menu. */
  let slashAt = $state(0);
  /** Where the caret stands in the text, kept for the mention menu. */
  let caret = $state(0);
  let pendingEdit: { start: number; end: number } | undefined;
  const mentions = new ComposerMentions();
  const incidents = new ComposerIncidents();

  const inShell = desktopShell();
  const CHIP_COMMANDS = chipCommands();

  /** The chips follow the open thread, or the remembered choice on a draft; a bot's show its settings. */
  $effect(() => {
    void store.providers;
    void store.accounts;
    choice = botProfile ? store.composerChoice({ ...botProfile.selection, speed: null }) : chipChoice(store, thread);
  });

  /** Desktop drafts take the keyboard; touch navigation leaves it closed. The "+" menu's worktree switch changes the draft too: the menu stays open and keeps its keys. */
  $effect(() => {
    void key;
    void store.draft;
    recall = null;
    if (!document.activeElement?.closest('[data-testid=composer-options-sheet]')) focusInitial(box, box?.closest<HTMLElement>('[data-testid=composer]'));
  });

  /** This thread's own sent prompts, most recent first: what ArrowUp walks. */
  let sent = $derived(sentPrompts(thread?.messages ?? []));

  let provider = $derived(choice ? store.providerOf(choice.providerId) : null);
  probeChoice(() => store, () => choice, () => thread !== null);
  // A thread whose machine dropped still takes prompts, kept on the device until it is back. An incognito draft is never kept: it waits.
  let offline = $derived(store.connection !== 'ready' && (thread !== null ? !store.draft : !!store.draft && !store.draft.incognito));
  let cut = $derived(offline && store.connectionShown !== 'ready');
  let away = $derived(cut && !!thread && (machineAway(store) || store.offlineCopyNotice));
  let copy = $derived(offline && store.offlineCopy || !!thread && store.fromCopy(thread.id)); // A saved copy shows, possibly stale, until the machine's page replaces it: nothing sends, not even queued.
  let connecting = $derived(cut && store.startupListPainted && (thread ? !away : copy && !store.offlineCopyNotice));
  let machineLabel = $derived.by(() => { const found = workspace.machines.find((machine) => machine.store === store); return found ? machineName(found) : strings.machines.local; });
  /**
   * A question waiting for a written answer makes the box its free field: Send
   * answers it with the card's picks, the text and the attachments
   * (`lib/question-reply.svelte.ts`). Editing a sent message takes precedence.
   */
  let reply = $derived(replyTarget(store));
  const resumed = new ResumedImages(() => store, () => thread, () => choice, () => Boolean(composer?.editing));
  /** Files still being read into this prompt, or a picture pi's own model may refuse while the core reads it (`ResumedImages`): Send waits. */
  let loadingFiles = $derived(attachments.some(isLoading) || (resumed.images === null && attachments.some(item => item.kind === 'image')));
  let imageRefusal = $derived(imageRefusalOf(store, choice, reply !== null, resumed.images));
  let imageWarning = $derived(imageRefusal !== null && attachments.some(item => item.kind === 'image') ? imageRefusal : null);
  /** The open thread's first page is still on its way: the field says so and Send waits (ChatView draws the shapes meanwhile). */
  let loadingThread = $derived(!!thread && store.loadingThreadId === thread.id && thread.messages.length === 0);
  // An answer counts the card's picks, needs no model and cannot wait in the outbox.
  let sendable = $derived(
    (text.trim().length > 0 || attachments.length > 0 || (reply ? !!repliesOf(store).picks[reply.id]?.length : previewReferences.length > 0)) &&
      recallRead === null &&
      imageWarning === null &&
      !attachments.some(unresolvedAssetId) &&
      (reply !== null || choice !== null) &&
      !copy && (store.connection === 'ready' || (offline && !reply)) &&
      !picking && !dictating && !loadingThread &&
      !(composer?.sending && (composer.editing || reply !== null || (!thread && !composer.starting)))
  );
  let canSend = $derived(sendable && !loadingFiles);
  $effect(() => {
    const waiting = sendWhenLoaded;
    if (waiting && !loadingFiles) untrack(() => { sendWhenLoaded = null; if (waiting.store === store && waiting.key === key && waiting.state === store.composerStates[key] && sameSend(waiting.shape, sendShape(text, attachments)) && waiting.to === sendTarget(choice, thread ? null : store.draft)) void submit(waiting.nextDraft); });
  });
  // Another conversation or machine on screen: the waiting send stays with the box it was pressed in, unsent.
  $effect(() => { void key; void store; untrack(() => { sendWhenLoaded = null; }); });

  /** A persistent agent's own thread: the box is addressed to it by name, and its model, effort and mode are its settings, which the chips show and change. */
  const botProfile = $derived(thread?.agentSessionId ? agentOfThread(AgentsView.of(store).snapshot, thread.id) : null);
  const bot = $derived(botProfile?.name ?? null);
  /** A chip's pick saved as the bot's setting, as its settings page saves it; the core lets only the owner do so. */
  const botRoute = $derived(botProfile && store.owner ? (patch: Partial<AgentSelection>) => saveDefaultRoute(AgentsView.of(store), botProfile, patch) : null);
  /** The bot's account is gone: its chips point at the banner's remedy (`agents/AgentProblem.svelte`). */
  const botGone = $derived(!!botProfile && routeGone(store, botProfile.selection));
  /** The account behind the box is gone, and no other takes the thread unasked: the box locks, its placeholder the remedy (the banner's or the model chip's). */
  let accountGone = $derived((botGone || (!!thread && store.accounts.length > 0 && store.accountOf(thread.accountId) === null)));

  /** The thread's oldest ask to run a tool, on its command row in the timeline; a message sent meanwhile declines it and redirects (`redirect`). */
  let permission = $derived(!thread ? null : store.pendingPermissions.find((request) => request.threadId === thread.id) ?? null);
  /** The question on screen at the top of the box, whose options 1 to 9 pick while the field is empty. */
  let docked = $derived(store.pendingQuestions.find((question) => question.id === repliesOf(store).docked && question.threadId === thread?.id));

  /**
   * The core runs nothing here: the thread's folder or worktree is gone, or
   * contact mail holds it. Its notice takes the box's place with the way out,
   * so the box is not drawn under it; it stays mounted, keeping what was
   * written for when the thread runs again.
   */
  let stopped = $derived(folderTrouble(thread, store.openProject) !== null || (!thread && store.openProject?.missing === true)
    || (!!thread?.contactHold && !thread.archived));
  /** The turn runs and the round button is Send (an answer, words typed, files to wait for): the turn's Stop goes to
   *  the foot's line, so a finger, which has no Escape, can still end it. */
  let stopsTurn = $derived(store.busy && thread?.status !== 'waiting' && thread?.activity?.loop?.status !== 'active' && (!!reply || sendWhenLoaded !== null || (sendable && !stopped && !accountGone)));

  // What Send does to the question at the top of the box (composerPlaceholder's `answer`) or to a waiting permission.
  let answer = $derived(reply ? (reply.options.length ? 'options' as const : 'text' as const) : docked && docked.threadId === thread?.id && !docked.async && store.busy ? 'after' as const : null);
  let placeholder = $derived(connecting ? strings.machines.adding : composerPlaceholder({ replying: !!thread && store.busy, answer, permission: !reply ? permission : null, bot, offline: cut, away, copy, accountGone, onThread: !!thread, machine: machineLabel, provider: provider?.name ?? null }));

  // -- the slash menu -----------------------------------------------------------
  // `/` on an empty box, then the word being typed: nothing else opens it, and a
  // space or a second line closes it, since the input of a command is not a query.

  let slashQuery = $derived(slashQueryOf(text));

  // -- the mention menu ---------------------------------------------------------
  // `@` at the start of a word, wherever the caret is: the word after it is the
  // query, and the core ranks the project's files on it. The pick writes the
  // path in as `@path`, plain text every agent reads, its own way.

  let mentionQuery = $derived(mentionQueryOf(text, caret, previewReferences));

  /** A mention wins over the slash menu on the odd `/@word`: it is the word under the caret. */
  let slashOpen = $derived(slashQuery !== null && mentionQuery === null && focused && !slashDismissed);

  /** Typing anything takes the box out of the dismissal Escape put it in. */
  $effect(() => {
    void text;
    slashDismissed = false;
    mentions.dismissed = false;
    incidents.dismissed = false;
  });

  let mentionOpen = $derived(mentionQuery !== null && focused && !mentions.dismissed);

  /** The project whose files are named: the open thread's, or the draft's. */
  let mentionProject = $derived(thread?.projectId ?? store.draft?.projectId ?? null);

  $effect(() => mentions.follow(mentionQuery, mentionProject, store.client));

  let incidentQuery = $derived(experimentOn('incidents') && thread && !reply ? mentionQueryAt(text, caret) : null);
  let incidentOpen = $derived(incidentQuery !== null && mentionQuery === null && focused && !incidents.dismissed);
  $effect(() => incidents.follow(incidentOpen, thread?.id ?? null, store.client));
  $effect(() => { void incidentQuery?.query; incidents.at = 0; });
  let incidentItems = $derived(incidentOpen && incidentQuery ? incidents.rows(incidentQuery.query, thread?.projectId ?? null) : []);

  let agentItems = $derived.by((): PaletteItem[] => agentSlashItems(thread?.commands ?? []));
  let skillItems = $derived(skillSlashItems(store.brainCommands, thread?.commands ?? [], Object.keys(CHIP_COMMANDS)));

  $effect(() => {
    if (slashOpen) void store.loadBrainCommands();
  });

  /** Boite's prompt controls follow the agent's own commands. */
  let boiteItems = $derived.by((): PaletteItem[] => boiteSlashItems(shownChips(CHIP_COMMANDS, store, choice), !!thread && !!provider && supportsSideQuestions(provider.protocol), name => store.keyLabel(`composer-${name}` as 'composer-model'), { undo: undoablePrompt(store) !== null, redo: redoableUndo(store) !== null, runs: canRun(store) }));

  /** Agent commands first, so a tie goes to the agent's own. */
  let slashItems = $derived(rankItems(slashQuery ?? '', [...agentItems, ...skillItems, ...boiteItems]));
  let commandToken = $derived.by(() => {
    const token = /^\/[^\s]+/.exec(text)?.[0];
    return token && [...agentItems, ...skillItems, ...boiteItems].some(item => item.label === token) ? token : '';
  });
  let keywords = $derived(claudeKeywords(provider?.protocol, choice?.model));
  let segments = $derived(promptSegments(text, commandToken || undefined, keywords));
  let painted = $derived(segments.some(segment => segment.kind !== 'plain'));
  let highlighted = $derived(painted || inlineReferences.length > 0 || attachments.some(item => item.kind === 'image'));

  function syncInput() {
    if (!box) return;
    measuredWidth = box.clientWidth; inputGutter = gutterKept ? 0 : box.offsetWidth - measuredWidth;
    inputScroll = box.scrollTop;
  }

  $effect(() => {
    const element = box;
    if (!element) return;
    let resizeFrame = 0;
    const observer = new ResizeObserver(() => {
      if (sizesItself || element.clientWidth === measuredWidth) syncInput(); // No height to write: the paint layer's gutter, this frame.
      else { cancelAnimationFrame(resizeFrame); resizeFrame = requestAnimationFrame(grow); }
    });
    observer.observe(element);
    return () => { observer.disconnect(); cancelAnimationFrame(resizeFrame); };
  });

  $effect(() => { void slashItems; slashAt = 0; });

  let grown = ''; // Last value measured.
  const keys = sendAfterKeys(); // A click on Send waits for the keys still landing, or goes at once when a press or an app shortcut may leave this box.
  $effect(() => { void key; void store.draft?.id; return () => keys.cancel(); }); // Another box, or none: a click still waiting for this one's keys never sends that one.
  let pointedAt = Number.NEGATIVE_INFINITY; // When the latest press of a pointer was made: the click on Send's own time.
  /** `added`, a literal true and not a frame's time: the edit only put text in, so a key the box still fits lays nothing out. */
  function grow(added?: unknown) {
    if (!box) return;
    if (!sizesItself) (added === true ? growHeight : fitHeight)(box, MAX_LINES);
    grown = box.value; syncInput(); // The height can toggle the scrollbar, and the paint layer's gutter follows it.
  }

  // A preview insertion writes the draft with no input event: measure once Svelte wrote it, unless oninput did.
  $effect(() => {
    void text;
    if (!box || sizesItself) return;
    let current = true;
    void tick().then(() => { if (current && box?.value !== grown) grow(); });
    return () => { current = false; };
  });

  $effect(() => {
    const insertion = composer?.mentionInsertion;
    if (!insertion) return;
    const currentKey = key;
    const selection = untrack(() => composer?.selection);
    void tick().then(() => {
      if (key === currentKey && box && selection) {
        box.setSelectionRange(selection.start, selection.end);
        caret = selection.end;
      }
    });
  });

  $effect(() => { if (box) return store.registerComposerInsertion(key, nativeInsertion(box)); });

  /** Typing is the user's own, so it takes the composer out of recall. A box that sizes itself is measured by the observer, but a scrollbar the key brought under the paint layer is read now. */
  function oninput(event: Event) {
    const input = event as InputEvent;
    const element = event.currentTarget as HTMLTextAreaElement;
    const before = pendingEdit && { ...pendingEdit };
    if (pendingEdit && pendingEdit.start === pendingEdit.end && input.inputType?.startsWith('delete')) {
      if (input.inputType.endsWith('Backward')) pendingEdit.start = element.selectionStart;
      else pendingEdit.end += Math.max(0, text.length - element.value.length);
    }
    // A host whose undo could not be cancelled already rewrote the box: the old path keeps its references.
    const nativeUndo = input.inputType === 'historyUndo' || input.inputType === 'historyRedo';
    const state = stateForInput(); noteTyping(store, key); closeDraftUndo(); keys.typed();
    const prior = { text: state.text, attachments: state.attachments.length };
    // Still writing: a send pressed while files were loading waits for the next Send.
    sendWhenLoaded = null;
    // The state still holds the text before this edit: that is the step undo returns to.
    const kind = nativeUndo ? null : touchesImageReference(state.text, state.attachments, pendingEdit) ? 'big' : editKind(input.inputType, pendingEdit);
    if (kind) recordEdit(state, kind, before, input.data ?? null);
    const whole = editComposerInput(store, key, element, nativeUndo, pendingEdit);
    settled(state);
    if (kind === 'big' && !state.text && !state.attachments.length) offerDraftUndo(editing(), prior, strings.composer.draftCleared);
    pendingEdit = undefined;
    recall = null;
    // Typing is proof the box has the keyboard, whatever the focus event did.
    focused = true;
    if (whole === null) track(); else caret = whole;
    if (!sizesItself) grow(grown === prior.text && addedOnly(prior.text, element.value)); else if (highlighted) syncInput();
  }

  /** Where the caret is now: read after every key (twice: input and keyup), click and input. An unmoved caret writes nothing. */
  function track() {
    caret = box?.selectionEnd ?? text.length;
    const state = box && stateForInput(), start = box?.selectionStart ?? 0, end = box?.selectionEnd ?? 0;
    if (state && (state.selection?.start !== start || state.selection?.end !== end)) state.selection = { start, end };
  }

  /** The "+" menu's file mention: an `@` at the caret, a space before it when a word ends there. */
  function startMention() {
    const value = stateForInput().text, at = Math.min(caret, value.length);
    const before = value.slice(0, at), lead = before === '' || /\s$/.test(before) ? '' : ' ';
    put(before + lead + '@' + value.slice(at), at + lead.length + 1);
    box?.focus();
  }

  /** The "+" menu's commands: the slash menu opens on an empty box only, the same way a typed `/` does. */
  function startCommand() {
    put('/');
    slashFromMenu = true;
    box?.focus();
  }

  /** The `/` alone in the box is the "+" menu's: Escape on its menu takes it out again, as the menu leaves no word. */
  let slashFromMenu = false;

  function dismissSlash() {
    if (slashFromMenu && text === '/') put('');
    else slashDismissed = true;
    slashFromMenu = false;
  }

  /** Writes a recalled or restored prompt in, caret at its end. One undo step, with whatever else the caller changes. */
  function put(value: string, at = value.length) {
    checkpoint(stateForInput());
    setText(value);
    const el = box;
    if (el) {
      el.value = value;
      el.selectionStart = el.selectionEnd = at;
    }
    caret = at;
    requestAnimationFrame(grow);
  }

  /** What the composer's own edits write to (`lib/composer-editing.ts`). */
  function editing(): EditingHost {
    return { store, key, box, state: stateForInput(), imageRefusal,
      moved: (at) => { caret = at; recall = null; if (!sizesItself) grow(); else syncInput(); }, shown: () => key };
  }

  /**
   * This input's state, created on first use. The entry is read back rather
   * than returned from the `??=`: that operator hands back the plain object it
   * wrote, and a write to it would land beside the store's own `$state` proxy
   * instead of inside it, so nothing would redraw.
   */
  function stateForInput() {
    store.composerStates[key] ??= { text: '', attachments: [], queued: [], sending: false, paused: false };
    return store.composerStates[key]!;
  }

  function setText(value: string) { store.editComposerText(key, value); }

  async function submit(nextDraft = false, asked = false) {
    keys.cancel(); // Sent now, by Enter or the waited click itself: a click still waiting would send what is typed next.
    if (stopped || imageWarning !== null || coldBusy(store, key)) return;
    if (attachments.some(unresolvedAssetId)) { store.error = strings.errors.draftAttachment; return; }
    if (loadingFiles) { if (sendable) sendWhenLoaded = { store, key, state: stateForInput(), shape: sendShape(text, attachments), nextDraft, to: sendTarget(choice, thread ? null : store.draft) }; return; }
    if (reply) {
      if (asked) return; // A question asked during the cold resume one: the message was not meant as its answer, so it stays in the box.
      const answeredKey = key;
      if (canSend && await sendAnswer(store, reply)) {
        const answered = store.composerStates[answeredKey];
        if (answered) resetHistory(answered);
        recall = null; requestAnimationFrame(grow);
      }
      return;
    }
    const ready = readyToSend(store, stateForInput(), stateForInput, () => [text, previewReferences, choice]); if (!(typeof ready === 'boolean' ? ready : await ready)) return; // Pictures being fitted go once they fit, in the same box (`lib/composer-attachments.ts`); an answer waits in `sendAnswer`.
    const typed = text, prompt = imageReferencesOnly(text, attachments) ? '' : text, images = attachments, references = previewReferences;
    if (!canSend || !choice) return;
    const inputStore = store, inputKey = key, sendChoice = choice;
    const state = stateForInput();
    if (side.submit(inputStore, inputKey, prompt)) { requestAnimationFrame(grow); return; }
    if (runs.submit(inputStore, inputKey, prompt)) { if (!state.text) resetHistory(state); recall = null; requestAnimationFrame(grow); return; }
    const own = ownSlashCommand(prompt, images.length, agentItems); if (own) { state.editing = null; put(''); runCommand(inputStore, own, inShell); return; }
    const editedThread = state.editing ? inputStore.openThread : null;
    const edited = state.editing ? await rewindComposerEdit(inputStore, inputKey, state, prompt, images, references) : null; if (edited === false) return;
    // The queue keeps this prompt behind earlier entries; sending resumes a paused queue.
    if (!editedThread && (inputStore.busy || state.queued.length > 0 || state.sending || offline)) {
      // Written while the machine is away, it joins the outbox: its own request id and the chips' model and effort.
      // Every queued prompt keeps the chips it was written with: a later change of the picker does not redirect it.
      // Chips that only show what the thread resolves to keep the thread's own selection, so the prompt can steer a turn left on the agent's default.
      const kept = queuedChoice(inputStore, inputStore.openThread?.id === inputKey ? inputStore.openThread : null, $state.snapshot(sendChoice));
      if (!inputStore.queuePrompt(inputKey, { text: prompt, attachments: images, afterBoundary: store.inputBoundaries[key]?.boundary, choice: kept, ...(references.length ? { previewReferences: references } : {}) },
        offline ? { choice: { ...kept } } : undefined)) return;
      // A prompt held behind a failed compaction goes only from its own retry button.
      if (state.queued[0]?.request?.failed !== undefined && state.queued[0].request.failed !== COMPACTION_FAILED) inputStore.retryQueued(inputKey, 0);
      if (!offline && inputStore === store && inputKey === key && permission) void redirect(inputStore, inputKey);
      // The reader's own prompt takes the end of the conversation, queued or not, wherever the history was scrolled to.
      if (inputStore === store && inputKey === key && latest.behind) latest.jump?.();
      state.editing = null;
      emptyBox(state);
      resetHistory(state);
      recall = null;
      requestAnimationFrame(grow);
      return;
    }
    // A long conversation whose prompt cache expired asks first (`lib/cold-resume.ts`), checked at once so a warm send empties the box before any await.
    const resumed = !asked && !editedThread && inputStore.openThread?.id === inputKey && !prompt.trimStart().startsWith('/') ? inputStore.openThread : null;
    const cold = resumed && coldAsks(inputStore, resumed, sendChoice) ? await coldSend(inputStore, resumed, {
      here: () => mounted && store === inputStore && key === inputKey && inputStore.openThread?.id === inputKey, unchanged: () => state.text === typed && state.attachments === images && !state.editing,
      queue: afterCompaction => inputStore.queuePrompt(inputKey, { text: prompt, attachments: images, afterCompaction, choice: queuedChoice(inputStore, inputStore.openThread, $state.snapshot(sendChoice)), ...(references.length ? { previewReferences: references } : {}) }) && (emptyBox(state), resetHistory(state), recall = null, true) }) : null;
    if (cold === 'send') return void submit(nextDraft, true); // After the question: the queue, the box and the connection are read again, as a fresh send.
    if (cold !== null) { requestAnimationFrame(grow); return; }
    state.sending = true;
    const finishImageSend = trackImageSend(state, typed, images);
    // The box empties and the prompt joins the timeline now; the core's answer only ticks its receipts. A `/goal` writes no message.
    const local = edited ? edited.local : inputStore.stageSend(inputKey, prompt, images, references);
    // Undo never brings back a prompt that left. A `/goal` or `/loop` leaves the box too: what is typed meanwhile is a new message.
    const command = !edited && !local;
    if (local || command) { emptyBox(state); resetHistory(state); recall = null; requestAnimationFrame(grow); }
    // A rewind's replacement belongs to the captured thread and machine, even after navigation.
    const accepted = await (editedThread
      ? inputStore.send(prompt, inputKey, images, references)
      : nextDraft
        ? inputStore.submitAndDraft(prompt, sendChoice, images, references)
        : inputStore.submit(prompt, sendChoice, images, references));
    finishImageSend(accepted);
    // A command clears only what it went out with. A refused or lost prompt leaves the timeline for the box, or the head of the queue.
    if (accepted && !local) {
      if (state.text === typed) state.text = '';
      if (state.attachments === images) state.attachments = [];
      if (state.text === '') resetHistory(state);
      state.paused = false;
    } else if (!accepted && (local || command)) { if (local) inputStore.unstageSend(local); returnPrompt(state, typed, images, references); }
    if (accepted) recall = null;
    requestAnimationFrame(grow);
    state.sending = false;
    delete state.starting;
  }

  // -- attachments -----------------------------------------------------------------
  // Three ways in, one path: the attach button, pasted files,
  // and files dropped on the box. `lib/attachments.ts` owns the caps.

  /** Each file shows at once as a loading tile, its `[Image N]` at the caret, and is read behind the box. */
  function take(files: File[]) {
    if (files.length === 0) return;
    track(); resumed.refresh(bringsPictures(files));
    filesInto()(files);
  }
  /** Takes files for the box as it is now, whatever is open when they come: a voice note goes where it began. */
  function filesInto(into = stateForInput(), refusal = imageRefusal): (files: File[]) => void {
    return files => void takeFiles(store, into, files, refusal, () => { if (sendWhenLoaded?.state === into) sendWhenLoaded = null; });
  }

  let pasteDialog: ReturnType<typeof PasteKeyDialog>;
  function onpaste(event: ClipboardEvent) {
    if (takePastedFiles(event, take)) return;
    if (box && pasteDialog.intercept(event, box)) { keys.cancel(); sendWhenLoaded = null; return; }
    if (takeLongText(event, take)) return;
    resumed.refresh(bringsPictures([], event.clipboardData));
    pasteImages(editing(), event);
  }

  $effect(() => receiveDroppedFiles(take)); // File drops belong to the composer, in the shell too (`lib/native-drop.ts`).

  function removeAttachment(at: number) {
    const state = stateForInput();
    checkpoint(state);
    // The keyboard's remove button goes with its chip, so focus returns to the box; a tap leaves it, which would open a phone's keyboard.
    const refocus = focusWithin(box?.closest('[data-testid="composer"]'));
    removeImageReferences(store, key, at);
    state.attachments = state.attachments.filter((_, index) => index !== at);
    if (!state.text.trim() && !state.attachments.length) offerDraftUndo(editing(), { text: '', attachments: 1 }, strings.composer.draftCleared);
    if (refocus) focusInitial(box, box?.closest<HTMLElement>('[data-testid=composer]'));
  }

  /** Ctrl+Enter sends in place in an existing thread; from a draft, it sends and opens the next draft on the same choice. */
  function submitAndDraft() {
    void submit(store.draft !== null);
  }

  /** Nothing in the box and nothing on its way into it: what a second Enter needs. */
  let boxEmpty = $derived(text.trim().length === 0 && attachments.length === 0 && previewReferences.length === 0 && !dictating);

  /** What Send now does to the queue: interrupt the running turn, resume a held one, or nothing. */
  let sendNow = $derived(sendNowAction(composer, thread, store));

  /** A message sent while a permission waits declines it and redirects the agent (`permissionRedirect`). */
  const redirect = permissionRedirect(() => ({ store, key, queued: composer?.queued.length ?? 0, sendNow, busy: store.busy }), () => sendQueuedNow());

  /**
   * Send now interrupts the active turn before submitting queued prompts. A queue held after a refusal is resumed too.
   */
  function sendQueuedNow() {
    if (!composer || sendNow === null) return;
    void store.sendQueuedNow(key);
  }

  /** ArrowUp: one prompt older, or nothing when the user typed the text themselves. */
  function older(): boolean {
    if (recall === null && (text.length > 0 || previewReferences.length > 0)) return false;
    if (recall === null && composer?.queued.length && !composer.sending && attachments.length === 0) {
      restoreQueued(composer.queued.length - 1);
      return true;
    }
    const next = recall === null ? 0 : recall + 1;
    const prompt = sent[next];
    if (prompt === undefined) return recall !== null;
    recall = next;
    recallPrompt(prompt);
    return true;
  }

  /** An idle thread recalls a fully hydrated edit; a running thread recalls words to queue, and a `!` command its line to run again. */
  function recallPrompt(prompt: SentPrompt) {
    const state = stateForInput();
    const edit = thread?.messages.find(message => message.id === prompt.id)?.role !== 'system' && !store.busy && state.queued.length === 0 && thread !== null && (!!thread.agentSessionId || thread.projectId !== null);
    if (edit) {
      const owner = store, inputKey = key, at = recall;
      const message = thread?.messages.find(message => message.id === prompt.id);
      if (!message) return;
      checkpoint(state);
      const loading = editWhole(owner, inputKey, message, () => store === owner && key === inputKey && recall === at && recallRead === loading);
      recallRead = loading;
      void loading.then(applied => {
        if (applied) { caret = state.text.length; requestAnimationFrame(grow); }
      }).finally(() => { if (recallRead === loading) recallRead = null; });
      return;
    }
    recallRead = null;
    restorePrompt(prompt.text, prompt.previewReferences);
    if (state.editing) state.attachments = [];
    state.editing = null;
  }

  /** Leaves edit mode: the box empties, nothing was rewound. */
  function cancelEdit() {
    const state = stateForInput();
    checkpoint(state);
    state.editing = null;
    state.attachments = [];
    state.previewReferences = [];
    recall = null; recallRead = null;
    put('');
    focusInitial(box, box?.closest<HTMLElement>('[data-testid=composer]'));
  }

  function restoreQueued(at: number) {
    const state = composer;
    if (!state || state.sending || text.length > 0 || attachments.length > 0 || previewReferences.length > 0) return;
    const entry = store.restoreQueued(key, at);
    if (!entry) return;
    checkpoint(state);
    state.attachments = entry.attachments;
    recall = null;
    restorePrompt(entry.text, entry.previewReferences ?? []);
    taken.take(at, entry);
    box?.focus({ preventScroll: true });
  }

  /** Escape on a queued prompt taken back: the box empties and the prompt waits where it was, as it was. */
  function returnToQueue() {
    if (taken.giveBack(() => { const state = stateForInput(); checkpoint(state); state.attachments = []; state.previewReferences = []; put(''); })) box?.focus({ preventScroll: true });
  }

  /** ArrowDown: one prompt newer, and past the newest the composer is empty again. */
  function newer(): boolean {
    if (recall === null) return false;
    const next = recall - 1;
    if (next < 0) {
      recall = null;
      const state = stateForInput();
      checkpoint(state);
      state.previewReferences = [];
      if (state.editing) { state.editing = null; state.attachments = []; }
      put('');
      return true;
    }
    const prompt = sent[next];
    if (prompt === undefined) return true;
    recall = next;
    recallPrompt(prompt);
    return true;
  }

  function restorePrompt(text: string, references: PreviewReference[]) {
    const restored = restorePreviewMentions(text, references);
    put(restored.text);
    stateForInput().previewReferences = restored.references;
  }

  /** The stash chord sets text aside for this thread; an empty composer takes it back. */
  const stash = composerStash({ store: () => store, key: () => key, text: () => text, references: () => previewReferences.length, forget: () => { recall = null; }, put,
    // The text set aside is plain text: the next prompt typed is not an edit of a sent one.
    empty: () => { const state = stateForInput(); checkpoint(state); if (state.editing) { state.editing = null; state.attachments = []; } put(''); } });

  answerComposerAsks(() => store, command => command === 'stash' ? stash() : submitAndDraft());

  /** Prompt commands complete the box; other commands execute and close the menu. */
  function pickSlash(item: PaletteItem) {
    const completion = slashCompletion(item);
    if (completion !== null) {
      put(completion);
      box?.focus({ preventScroll: true });
      return;
    }
    put('');
    const chip = CHIP_COMMANDS[item.id];
    if (chip) {
      void toolbar?.openChip(chip.testid);
      return;
    }
    runCommand(store, item.id, inShell);
  }
  function pickReference(sigil: '@' | '!', item: PaletteItem) {
    const written = insertComposerReference(text, caret, sigil, item.id);
    if (!written) return;
    put(written.text, written.caret);
    box?.focus({ preventScroll: true });
  }
  const pickMention = (item: PaletteItem) => pickReference('@', item);
  const pickIncident = (item: PaletteItem) => pickReference('!', item);
  function menuKey(event: KeyboardEvent): boolean {
    return routeListKey(event,
      { open: incidentOpen, items: incidentItems, at: incidents.at, move: i => incidents.at = i, dismiss: () => incidents.dismissed = true, pick: pickIncident },
      { open: mentionOpen, items: mentions.items, at: mentions.at, move: i => mentions.at = i, dismiss: () => mentions.dismissed = true, pick: pickMention },
      { open: slashOpen, items: slashItems, at: slashAt, move: i => slashAt = i, dismiss: dismissSlash, pick: pickSlash });
  }

  /**
   * A click on an image's name in the box opens its preview and, with a
   * keyboard, leaves the caret in the box: a click there was often meant for
   * the box itself, and the keys that follow write in it. A tap keeps the
   * phone's keyboard shut.
   */
  function openImage(attachment: Attachment) {
    attachmentStrip?.open(attachment);
    if (!box || touchScreen() || document.activeElement === box) return;
    box.focus();
    box.setSelectionRange(box.value.length, box.value.length);
    track();
  }

  function onkeydown(event: KeyboardEvent) {
    keys.pressed(event.timeStamp);
    if (event.isComposing) return;
    const meta = event.ctrlKey || event.metaKey;
    // Ahead of the modifier return below: the box's undo is the composer's, never the textarea's.
    const letter = event.key?.toLowerCase();
    if (meta && !event.altKey && (letter === 'z' || letter === 'y') && !store.isKey(event, 'send-and-draft') && !store.isKey(event, 'stash')) {
      event.preventDefault();
      undoKey(editing(), letter === 'z' && !event.shiftKey, event.repeat);
      return;
    }
    // The two composer chords come from the keyboard table, like the app's.
    if (store.isKey(event, 'send-and-draft')) {
      event.preventDefault();
      submitAndDraft();
      return;
    }
    if (store.isKey(event, 'stash')) {
      event.preventDefault();
      stash();
      return;
    }
    // An empty field lends its keys to the waiting permission (see permission-choice.ts): never while typing, answering a question or offline.
    // A mobile dialog restores focus here while the question still has its own answer field.
    const answering = reply || (repliesOf(store).compact && repliesOf(store).docked);
    const permissionChoice = boxEmpty && permission && !answering && !offline && !composer?.editing ? permissionKeyChoice(event, !!permission.folder) : null;
    // A root command is allowed on its card only: the field's Escape still denies it.
    if (permission && permissionChoice && (permissionChoice.decision === 'deny' || (!touchScreen() && !allowedOnItsCard(permission.toolName)))) {
      event.preventDefault();
      void (permissionChoice.always ? store.answer(permission.id, permissionChoice.decision, permissionChoice.always) : store.answer(permission.id, permissionChoice.decision));
      return;
    }
    if (meta || event.altKey) return;
    // The menu takes the arrows, Enter, Tab and Escape while it is open; every
    // other key, the recall and the send included, is untouched.
    if (!event.shiftKey && menuKey(event)) {
      event.preventDefault();
      return;
    }
    if (boxEmpty && docked && pickOption(store, docked, choiceDigit(event) ?? '')) { event.preventDefault(); return; }
    if (event.key === 'Enter' && !event.shiftKey && !touchScreen()) {
      event.preventDefault();
      // A held Enter sends once: its repeats would reach Send now on the queue it just filled.
      if (event.repeat) return;
      if (boxEmpty && sendNow && !reply) sendQueuedNow();
      // A question the box does not answer goes with its picks.
      else if (boxEmpty && docked && docked.id !== reply?.id && repliesOf(store).picks[docked.id]?.length) void sendAnswer(store, docked);
      else void submit();
    } else if (event.key === 'ArrowUp' && !event.shiftKey) {
      if (older()) event.preventDefault();
    } else if (event.key === 'ArrowDown' && !event.shiftKey) {
      if (newer()) event.preventDefault();
    } else if (event.key === 'Escape' && taken.here && !composer?.editing) {
      // Ahead of the stop: leaving a queued prompt's edit neither ends the turn nor drops the prompt.
      event.preventDefault();
      returnToQueue();
    } else if (event.key === 'Escape' && !answering && !away && (store.busy || thread?.activity?.goal?.status === 'active' || thread?.activity?.loop?.status === 'active')) {
      // Not while the box answers a question: a thread waiting on one opens
      // with the focus there, and an Escape pressed out of habit threw the
      // question away with the turn. Skip and the stop button still end it.
      event.preventDefault();
      void store.stop();
    } else if (event.key === 'Escape' && (composer?.editing || recallRead !== null)) {
      event.preventDefault();
      cancelEdit();
    }
  }
</script>

<svelte:window onkeydowncapture={(event) => { viaKeys = true; if (store.commandForKey(event)) keys.hurry(); }} onpointerdowncapture={(event) => { viaKeys = false; pointedAt = event.timeStamp; if (pressLeaves(event.target, shell)) keys.hurry(); }} />
<PasteKeyDialog bind:this={pasteDialog} {store} />
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="composer-wrap" class:centered class:stopped onkeydowncapture={(event) => {
  if (!event.isComposing && event.key === 'Escape' && !mentionOpen && !slashOpen && (attachmentStrip?.closePreview() || pinStrip?.closePreview())) {
    event.preventDefault(); event.stopPropagation();
  }
}}>
  <ComposerStrip />
  {#if away && (!stopped || copy)}<ThreadOfflineNotice {store} machine={machineLabel} {copy} />{/if}
  {#if accountGone && !botGone}<AccountGoneNotice onpick={() => void toolbar?.openChip('composer-picker')} />{/if}
  <ComposerFoot {store} {key} {thread} {composer} machine={machineLabel} {sendNow} alone={stopped} {stopsTurn} blocked={text.length > 0 || attachments.length > 0 || previewReferences.length > 0} onrestore={restoreQueued} onsendnow={sendQueuedNow} />
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="composer" style:--bar-height="{barHeight}px" class:dictating class:keys={viaKeys} class:loading={loadingThread} {@attach mentionDropTarget(store, () => (stopped || accountGone ? null : key))} data-testid="composer" data-region="composer" data-composer-thread={thread?.id} tabindex="-1" bind:this={shell} hidden={stopped} onmousedown={event => { if (!stopped && !accountGone) reachField(event, shell, box); }} ondragover={allowFileDrop} ondrop={event => takeDroppedFiles(event, take)} onkeydown={(event) => {
    if (event.target !== event.currentTarget || event.key !== 'Escape') return;
    // The touch focus target shares the box's Escape handling, including pending questions.
    onkeydown(event);
    event.stopPropagation();
  }}>
    <ComposerDeck {store} {thread} />
    <ComposerIntent editing={!!composer?.editing} queued={!!taken.here} oncancel={taken.here && !composer?.editing ? returnToQueue : cancelEdit} />
    <ComposerRuns command={shellCommandOf(text) !== null} owner={store.owner} runs={runs.waiting(thread?.id, thread?.messages ?? [])} onstop={run => runs.stop(store, run)} />

    {#if side.current && side.current.threadId === thread?.id}<SideAnswer {...side.current} {store} onclose={() => { side.clear(); focusInitial(box, box?.closest<HTMLElement>('[data-testid=composer]')); }} />{/if}
    {#if attachments.length > 0}{#key composer}<ComposerAttachments bind:this={attachmentStrip} {store} {attachments} highlighted={highlightedImage} warning={imageWarning} onremove={removeAttachment} onfocus={() => focusInitial(box, box?.closest<HTMLElement>('[data-testid=composer]'))} />{/key}{/if}
    {#if designPins.length > 0 && designEntry && experimentOn('design')}<Deferred part={designEntry.ComposerDesignPins} quiet>{#snippet children(ComposerDesignPins)}{#key composer}<ComposerDesignPins bind:this={pinStrip} pins={designPins} {store} threadId={key} compactTop={attachments.length > 0} onremove={(id) => { store.removePreviewReference(key, id); box?.focus(); }} onfocus={() => box?.focus()} />{/key}{/snippet}</Deferred>{/if}
    <ComposerField bind:box {store} {key} {text} {highlighted} {keywords} command={commandToken} references={inlineReferences} {attachments}
      gutter={inputGutter} scroll={inputScroll} {placeholder} disabled={stopped || accountGone} suggest={boxEmpty && !composer?.sending && !composer?.editing && recall === null && !reply && !permission && !cut ? thread : null}
      onreference={(reference) => { if (box && reference.mention) { box.focus({ preventScroll: true }); box.setSelectionRange(reference.mention.end, reference.mention.end); track(); } }}
      onopenimage={openImage} onhoverimage={(attachment) => highlightedImage = attachment} onsuggested={put}
      onbeforeinput={(event) => {
        if (event.inputType === 'historyUndo' || event.inputType === 'historyRedo') { event.preventDefault(); travel(editing(), event.inputType === 'historyUndo'); return; }
        pendingEdit = boxSelection(box);
      }}
      oncopy={(event) => copySelection(editing(), event, false)} oncut={(event) => copySelection(editing(), event, true)}
      {oninput} {onkeydown} {onpaste} ontrack={track} onscroll={syncInput}
      onfocus={() => { focused = true; track(); }} onblur={() => { track(); focused = false; }} />

    <SlashMenu open={slashOpen} items={slashItems} selected={slashAt} onpick={pickSlash} onhover={(index) => (slashAt = index)} />
    <MentionMenu open={mentionOpen} items={mentions.items} selected={mentions.at} more={mentions.more} query={mentionQuery} folder={mentionProject !== null} onpick={pickMention} onhover={(index) => (mentions.at = index)} />
    <IncidentMenu open={incidentOpen} items={incidentItems} selected={incidents.at} query={incidentQuery?.query ?? ''} read={incidents.read} onpick={pickIncident} onhover={(index) => (incidents.at = index)} />

    {#if speechError}<p class="speech-error" role="alert" data-testid="dictation-error">{speechError}</p>{/if}
    <!-- A bot's gone account said once, to a screen reader: the placeholder and its banner (AgentProblem) show it. -->
    {#if botGone}<span class="visually-hidden" role="status" data-testid="composer-bot-gone">{bot ? fill(strings.composer.botAccountGone, { name: bot }) : strings.accounts.removedHint}</span>{/if}

    <ComposerBar bind:this={toolbar} bind:barHeight {store} {key} {bot} {botGone} {botRoute} {provider} canSend={sendable && !stopped && !accountGone} typed={!reply || text.trim().length > 0 || attachments.length > 0} waiting={sendWhenLoaded !== null} answering={reply} declining={!reply && !offline ? permission : null}
      onmention={!reply && mentionProject !== null ? startMention : undefined} oncommand={!reply && text.trim() === '' ? startCommand : undefined} bind:choice bind:picking bind:dictating
      onsubmit={() => keys.send(() => void submit(), pointedAt)}
      onfiles={(files) => void take(files)} filesInto={() => filesInto()} hidden={stopped}
      onspeecherror={(error) => (speechError = error)} spoken={() => spokenBox(editing())} />
  </div>
  {#if stopped}{@render notice?.()}{/if}
</div>

<style>
  .composer-wrap {
    position: relative;
    flex: none;
    padding: 8px 20px 16px;
  }
  /* Match the draft heading's inset and let the column centre the pair. */
  .composer-wrap.centered { padding-block: 0; }
  /* The notice in the box's place keeps the bottom gap; only the strip stays here. */
  .composer-wrap.stopped { padding-bottom: 0; }
  .composer[hidden] { display: none; }
  /* The foot stands on the card's top edge (ComposerFoot): the card squares its top corners under it. */
  .composer-wrap:has(> :global(.foot .foot-row)) > .composer { border-top-left-radius: 0; border-top-right-radius: 0; }

  /* A raised neutral surface with a hairline and a faint top light. Focus brightens the hairline: app.css, beside its themes. */
  .composer {
    position: relative;
    display: flex;
    flex-direction: column;
    width: 100%;
    max-width: var(--content);
    margin: 0 auto;
    background: var(--color-composer-surface);
    border: 1px solid var(--color-composer-edge);
    border-radius: var(--radius-composer);
    /* The bar's chips read the composer's own width: the side panel narrows it on a wide window. */
    container: composer / inline-size;
    --composer-rest: var(--shadow-composer);
    /* Only the translucent themes see through it (app.css sets their surface). */
    --composer-blur: none;
    backdrop-filter: var(--composer-blur);
    -webkit-backdrop-filter: var(--composer-blur);
    box-shadow: var(--composer-rest);
    transition: border-color var(--motion-duration) var(--motion-curve), box-shadow var(--motion-duration) var(--motion-curve);
  }
  /* A card the script focused for a touch screen shows no ring: only a key lights it. */
  .composer:not(.keys):focus-visible { outline: none; }

  /* The gap between the card's blocks (ComposerDeck), and the row form of a question in it (ThreadDecision): height, icon box, type. */
  .composer-wrap { --deck-gap: 6px; --dock-row: 28px; --dock-icon: 16px; --dock-type: var(--text-meta); }
  .speech-error { margin: 0; padding: 0 14px 6px; font-size: var(--text-xs); color: var(--color-danger); overflow-wrap: anywhere; }
  @media (max-width: 720px), (max-height: 720px) {
    /* A phone, or a short window, keeps the conversation: the whole card stays under 45% of the screen, the deck giving
       way first, but never under its controls and one line of field (52px with the borders): zoomed to 400% they hung off screen. */
    .composer { --composer-cap: max(45dvh, var(--bar-height) + 52px); max-height: var(--composer-cap); }
    /* A question keeps its own cap, half the conversation (ThreadDecision), and the field and chips stay whole under it. */
    .composer:has(> :global(.deck > .thread-decision)) { max-height: none; }
    /* So does an image the user enlarged: under the cap it pushed the field and chips off the screen. */
    .composer:has(> :global(.image-preview)) { max-height: none; }
    .composer > :global(*) { flex: none; }
    .composer > :global(.deck) { flex: 0 1 auto; min-height: 0; }
    /* The controls can wrap. Keep a tile row and two lines above their actual height. */
    .composer:has(> :global(.attachments)) { --composer-cap: max(45dvh, var(--bar-height) + 140px); }
  }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
    .composer-wrap { --dock-row: 30px; }
    /* The microphone and send stand at the field's end (ComposerBar): its text, mirror and dictation error stop short of them. */
    .composer { --composer-tools: var(--touch-target); border-radius: var(--radius-xl); }
    .composer:has(:global(.bar .tools[data-count='2'])) { --composer-tools: calc(var(--touch-target) * 2); }
    .speech-error { padding: 0 calc(var(--composer-tools) + 8px) 8px 16px; }
    .composer-wrap, .composer-wrap.centered { padding: 8px 12px max(10px, env(safe-area-inset-bottom)); }
    .composer-wrap.stopped { padding-bottom: 0; }
    :global(html[data-keyboard='open']) .composer-wrap { padding-bottom: 8px; }
  }
  /* A 390 or 360 px phone gives the card's side margins to the chips' words. */
  @media (max-width: 400px) { .composer-wrap, .composer-wrap.centered { padding-inline: 8px; } }
</style>
