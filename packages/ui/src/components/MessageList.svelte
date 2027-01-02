<script lang="ts">
  import { findBar as lazyFindBar } from '../lib/chat-views';
  import { flushSync, onDestroy, onMount, tick, untrack, type Snippet } from 'svelte';
  import { MESSAGE_PAGE, type Message } from '@boite/contracts';
  import { clearMessageSearch } from '../lib/find';
  import { useMessageSearchJump } from '../lib/message-search-jump.svelte';
  import { strings } from '../lib/strings';
  import type { Store } from '../lib/store.svelte';
  import MessageTurnSummary from './MessageTurnSummary.svelte';
  import TurnFiles from './TurnFilesLoader.svelte';
  import { TurnChanges } from '../lib/turn-changes.svelte';
  import { whenWorkEnds, workingAnswer } from '../lib/live-work.svelte';
  import { TailHeight } from '../lib/tail-height.svelte';
  import TimelineFoot from './TimelineFoot.svelte';
  import MessageOutline from './MessageOutline.svelte';
  import AgentMessageGroup from './AgentMessageGroup.svelte';
  import TimelineCard from './TimelineCard.svelte';
  import WakeMarker, { wakeKind } from './WakeMarker.svelte';
  import TurnFoldRow from './TurnFoldRow.svelte';
  import DayDivider from './DayDivider.svelte';
  import { dayBreaks } from '../lib/day-breaks';
  import { chatPrefs } from '../lib/chat-prefs.svelte';
  import { AgentTimeline, foldsAsNow, keepOpen, memoryPassOf, revealPart, stepsShown, summaryMarks } from '../lib/agent-turns';
  import { wholePart } from '../lib/drawn-parts';
  import { groupTimeline } from '../lib/timeline-group';
  import { agentMailFor } from '../lib/agent-mail';
  import { timelineCards } from '../lib/timeline-cards';
  import { asksDocked, failureCarded } from '../lib/one-status';
  import UserMessage from './UserMessage.svelte';
  import Deferred from './Deferred.svelte';
  import { parts } from '../lib/deferred-parts';
  import { ListViewer } from '../lib/list-viewer.svelte';
  import AssistantMessage from './AssistantMessage.svelte';
  import FailedAttempts from './FailedAttempts.svelte';
  import ThreadMarker, { isMarker } from './ThreadMarker.svelte';
  import { userRunOf } from '../lib/user-run';
  import SwitchMarker from './SwitchMarker.svelte';
  import MessageActions from './MessageActions.svelte';
  import { workspace } from '../lib/workspace.svelte';
  import { hasTurnAnswer, isSteeringMessage, lastAnswerTurn, lastLined, newConversationOf, turnAnswer } from '../lib/message-display';
  import { copiedText } from '../lib/decisions-fence';
  import { HistoryPrepare, RowEstimates, SliceWarmth, isSlice, layOut, sliceBox } from '../lib/row-cost';
  import { focusComposer } from '../lib/focus';
  import { isSending } from '../lib/composer-queue';
  import { branching, retryTurn } from '../lib/composer-edit';
  import { TurnProgress } from '../lib/turn-progress.svelte';
  import { GAP, OVERSCAN, SlotTotals, WINDOW_FROM, atOrBefore, collectMeasuredEntries, gapChanged, holding, keepOnly, measurable, overscanAbove, overscanBelow, reaches, sameView, slotGap, windowStats, type WindowView } from '../lib/message-window';
  import { rowIndexOf, seam, type TimelineRow } from '../lib/timeline-rows';
  import { ReactiveTimelineRows } from '../lib/timeline-rows.svelte';
  import { promptAtRow } from '../lib/message-outline';
  import { readingRevision, type ReadingPosition } from '../lib/store/reading-pages.svelte';
  import { READING_CACHE_MESSAGES } from '../lib/reading-cache';
  import { GapRows, NO_GAPS, READ_AHEAD, RangeAsk, gapHeight, heldNear, keepsPlace, loadKeepingReader, wantedRange } from '../lib/history-gaps';
  import TimelineGap from './TimelineGap.svelte';
  import { latest, UnreadMessages } from '../lib/latest.svelte';
  import { glides } from '../lib/motion';
  import { answerBegun, beganAlone, DotsRoom, keepsRoom } from '../lib/prompt-room';
  import { BottomEdge, BottomGlide, PointerHold, keysUp, pointedTurn, timelineEndRoom, turnOf, typingKey, watchOutsideFocus, watchWheel, wheelsUp } from '../lib/timeline-follow';
  import { selectionClicks } from '../lib/selection-clicks';
  import { keptSelection } from '../lib/kept-selection';
  import { editWhole, fillBelow, fillShort, pullNewer, pullOlder } from '../lib/reading-window';
  import { EnteringRows, ReadingAnchor, type RowAnchor } from '../lib/reading-anchor';
  import { MediaQuery } from 'svelte/reactivity';
  import { MessageReveal } from '../lib/message-reveal.svelte';
  import { viewPart } from '../lib/inline-view';
  import { inlineTimeline } from '../lib/inline-timeline.svelte';
  import { firstAssistantByTurn, firstByTurn, publishedFile, quietKeepalives, readingOrder } from '../lib/message-order';

  /** A phone has no room left of the bubbles for the outline rail: it is not drawn there. */
  const narrow = new MediaQuery('(max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)');
  const reveal = new MessageReveal(() => messages, () => narrow.current, () => lastSummary, () => focused);

  /** `resting`: non-null when the thread is at rest (`lib/resting-turn.ts`); `lastLined` picks the drawn line it ends on. */
  let { store, threadId, messages, resting = null }: { store: Store; threadId: string; messages: Message[]; resting?: string | null } = $props();
  const viewer = new ListViewer();
  /** The find bar is its own chunk, fetched the first time it opens. A failed fetch tries again on the next open. */
  const FindBar = $derived(lazyFindBar.current);
  $effect(() => {
    if (store.findOpen && !FindBar) void lazyFindBar.load().catch(() => { store.findOpen = false; });
  });
  const mail = $derived(agentMailFor(store, threadId));
  /** The thread's account is signed out, and no other takes the next turn unasked: an error carries the way back in. */
  const signedOut = $derived.by(() => {
    const thread = store.openThread;
    if (!thread || thread.id !== threadId) return null;
    const account = store.accountOf(thread.accountId);
    return account?.status === 'unauthenticated' ? account : null;
  });
  /** Launches, workflow runs and contact requests, each a card where it happened, live or ended (`timelineCards`). */
  const cards = $derived(timelineCards(store, threadId, messages));
  /** A question at the top of the composer is the turn's status: the stream drops the running summary meanwhile, and its rows drop their own line for it. */
  const asking = $derived(asksDocked(store, threadId));
  /** The turns of the thread this list shows, open or delegated. */
  const shownTurns = $derived(store.openThread?.id === threadId ? store.openThread.turns : store.delegationThread?.id === threadId ? store.delegationThread.turns : []);
  const grouped = $derived.by(() => groupTimeline(messages, threadId, shownTurns, mail, cards));
  const savedReading = untrack(() => store.readingPositions?.get(threadId));
  const revision = $derived(readingRevision(store.openThread, threadId, messages));
  const order = $derived(revision && messages.length <= READING_CACHE_MESSAGES ? (savedReading?.revision === revision && savedReading.order) || readingOrder(messages) : undefined);
  const inline = inlineTimeline(() => grouped.timeline, () => shownTurns, () => grouped.timeline === messages ? order?.files : undefined);
  /** Boite's cache pings are one line, and a turn's steps wait behind the line under its answer (`lib/agent-turns.ts`). */
  const agentTimeline = new AgentTimeline();
  const shaped = $derived(agentTimeline.build(quietKeepalives(inline.placed, shownTurns), shownTurns, memoryPassOf(store, threadId), chatPrefs.groupChanges));
  const timeline = $derived(shaped.timeline);
  const days = $derived(dayBreaks(timeline)); // The messages that open a new day, a divider above each.
  const placement = $derived(store.openThread?.id === threadId ? store.messagePlacement?.(threadId, messages) ?? null : null);
  const localRows = new ReactiveTimelineRows(() => ({ timeline, breaks: placement?.gaps })), gapRows = new GapRows();
  const cut = $derived(store.timelineRows?.(threadId, timeline)?.rows ?? localRows);
  let indexedRevision: string | undefined, indexedOrder: ReadingPosition['order'], indexedRows: TimelineRow[] | undefined;
  let lastCut: ReactiveTimelineRows | undefined;
  const positional = $derived((placement?.first ?? null) !== null);
  const gapped = $derived.by(() => {
    const placed = gapRows.place(cut.build(), messages, placement?.gaps ?? NO_GAPS);
    indexedRevision = revision; indexedOrder = order; indexedRows = placed.rows;
    // A row that grew or was cut weighs something else until it is measured.
    slots.dirty = Math.min(slots.dirty, lastCut === cut ? placed.at(cut.changedFrom) : 0);
    lastCut = cut;
    return placed;
  });
  const rows = $derived(gapped.rows);
  const timelineOrder = $derived.by(() => { void rows; return gapped.gaps.length ? rows.map(row => row.id).join('\0') : cut.order; });

  const TAIL_GAP_MS = 100;
  let viewport = $state<HTMLDivElement | undefined>(undefined);
  let pinned = $state(savedReading?.pinned ?? true);
  let behind = $state(false);
  const unread = new UnreadMessages(() => timeline, () => behind, savedReading, () => messages);
  function markSeen() {
    // The preview's tail predates the unread reply. Only count arrivals from
    // the page that actually contains the opening divider.
    if (!unread.replyId || unread.first) unread.seenLast = timeline.at(-1)?.id ?? null;
  }
  // The strip above the composer draws the way back (`JumpLatest.svelte`).
  $effect(() => { latest.behind = behind; latest.unseen = cutBelow ? 0 : unread.count; });
  onMount(() => { latest.jump = jump; return () => { if (latest.jump === jump) { latest.jump = null; latest.behind = false; latest.unseen = 0; } }; });
  let shown = savedReading ? untrack(() => threadId) : '';

  /** Measured slot heights by message id. What is not in here is worth its estimate. */
  const heights = new Map<string, number>(savedReading?.heights);
  /** Bumped by every measurement that moved a height, so the window recomputes on real numbers. */
  let measured = $state(0);
  /** Ids that already played the rise, so a message re-entering the window stays still. */
  const risen = new Set<string>([...(savedReading?.heights.keys() ?? []), ...untrack(() => messages.map(message => message.id))]);
  /** One observer for the viewport's height and for every rendered message. */
  let boxes: ResizeObserver | undefined;

  const estimates = new RowEstimates((count) => gapHeight(count)), slots = new SlotTotals<TimelineRow>(heights, row => estimates.of(row));
  /** Where the reader is, and the rows on the page by id (lib/reading-anchor.ts). */
  const anchors = new ReadingAnchor(savedReading);
  const savedTop = untrack(() => anchors.restore(savedReading, slots, rows, timelineOrder, indexedRevision));
  let scrollTop = $state(savedTop);
  let column = $state<HTMLDivElement | undefined>(undefined);
  function rememberAnchor() {
    if (pinned) return;
    const id = lastView && rows[lastView.first]?.id;
    anchors.remember(viewport, column, id ? anchors.nodes.get(id) : undefined);
  }
  function rememberBeforePointer(event: Event) { viaPointer = true; if (narrow.current && focused !== null && event.target instanceof Element && event.target.closest('[data-testid="turn-summary"]')?.getAttribute('data-reveal') === `turn:${focused}`) reveal.revealed = `turn:${focused}`; focused = null; focusedNode = null; rememberAnchor(); }
  /** Typing in a field never leaves the thread: a chord, Enter, Escape or a key outside a field reads the anchor. */
  function rememberBeforeKey(event: KeyboardEvent) { viaPointer = false; const active = document.activeElement; if (viewport?.contains(active)) { focused = turnOf(active); focusedNode = focused ? active : null; } if (!typingKey(event)) rememberAnchor(); }
  function rememberBeforeClick() { if (anchors.pending) rememberAnchor(); }
  function restoreAnchor(anchor: RowAnchor | undefined = anchors.current) {
    if (!anchor || !viewport?.isConnected || pinned || navigationTarget) return;
    const delta = anchors.drift(viewport, anchor);
    if (delta === null) return;
    // A held row was read to the fraction: rounding to the nearest pixel leaves it at most half a pixel off.
    if (Math.abs(delta) > (anchors.held ? 0.5 : 1)) viewport.scrollTop += delta;
    // Read even when nothing is left to move: the browser's own anchoring moves the page and says so a frame later, and
    // the window, still at the old place, would draw an answer's rows one after the other up to its first.
    scrollTop = viewport.scrollTop;
    anchors.current = anchor;
  }
  function releaseAnchor() { anchors.restoring = false; anchors.held = false; }
  let restoredReading = false;
  onDestroy(() => {
    anchors.cancelPending();
    if (!viewport || !store.readingPositions) return;
    store.readingPositions.delete(threadId);
    const index = slots.save(READING_CACHE_MESSAGES);
    store.readingPositions.set(threadId, { top: scrollTop, pinned, seenLast: unread.seenLast, firstUnreadMessageId: pinned && !cutBelow ? undefined : unread.replyId, heights: new Map(heights), anchor: anchors.saved(timeline, messages), height: viewHeight, revision: indexedRevision, slots: index, rows: index && indexedRows ? new WeakRef(indexedRows) : undefined, order: indexedOrder });
    while (store.readingPositions.size > 32) store.readingPositions.delete(store.readingPositions.keys().next().value!);
  });
  let viewHeight = $state(savedReading?.height ?? 0);
  let navigationTarget = $state<string | null>(null), navigationAnchor: string | null = null; // the element of the target row to align, a heading a link of another slice names
  /** A message search's words in the target row: below the fold once the row's top is aligned, they come up to a third of the view. */
  let navigationWords = $state.raw<Range | null>(null);
  let failureTarget = $state<{ id: string } | null>(null);
  // End space belongs to the send in this visit, never to a saved reading position.
  let reservePrompt = $state<string | null>(null);
  /** The reserved prompt began without a gesture here, from the queue or another device: it leaves the room its answer begins in, and no more. */
  let began = false, ending = untrack(() => messages.at(-1)?.id);
  let handledFocus = untrack(() => store.promptFocus);
  /** Counts the moves of the reader: what waits for a page knows by it that they went on. */
  let moves = 0;
  function releaseNavigation(event?: KeyboardEvent) {
    moves += 1; clearMessageSearch(); releaseAnchor(); navigationTarget = null; navigationAnchor = null; navigationWords = null;
    endGlide(false);
    if (event && !typingKey(event) && keysUp(event, viewport)) { pinned = false; leftBottom = true; }
  }
  const activePrompt = $derived.by(() => {
    void measured;
    if (pinned) return drawnPrompts.at(-1)?.id ?? null;
    const total = totals(rows);
    return promptAtRow(drawnPrompts, slots.positions, atOrBefore(total, rows.length, scrollTop + 24));
  });
  const drawnPrompts = $derived(timeline.filter(message => message.role === 'user'));

  function jumpToMessage(id: string, part?: number, offset?: number, anchor?: string) {
    // What a fold leaves out opens before the list goes to it: its steps show, or the whole of a quiet wake.
    untrack(() => revealPart(shaped, messages.find(message => message.id === id), part));
    const box = viewport, index = rowIndexOf(rows, id, part, offset);
    if (!box || index < 0) return false;
    untrack(releaseNavigation);
    failureTarget = { id };
    navigationTarget = rows[index]!.id; navigationAnchor = anchor ?? null; navigationWords = null;
    pinned = false; behind = true;
    box.scrollTop = totals(rows)[index] ?? 0;
    scrollTop = box.scrollTop; return true;
  }
  useMessageSearchJump(() => ({ store, threadId, messages, ready: !!viewport }), jumpToMessage, () => navigationTarget, row => anchors.nodes.get(row), words => { navigationWords = words; });
  unread.reveal(() => pinned && !navigationTarget ? viewport : undefined, () => cutBelow, id => anchors.nodes.get(id), jumpToMessage);

  function readingPoint() {
    if (pinned) return jump;
    const target = navigationTarget, anchor = navigationAnchor;
    const { message, restore } = anchors.bookmark(viewport, id => totals(rows)[slots.indexOf(rows, id)]), held = keepsPlace(store, threadId, messages, message);
    const land = () => { if (viewport) { scrollTop = restore(viewport); void tick().then(() => restoreAnchor()); } };
    return (reading?: Promise<void>) => {
      if (target && jumpToMessage(target, undefined, undefined, anchor ?? undefined)) return;
      releaseNavigation(); land();
      const moved = moves;
      // Their message came back among rows never measured: it is kept in view while they take their height, unless they went on meanwhile.
      void held(reading).then(async readAgain => { if (!readAgain) return; await tick(); if (moves !== moved) return; land(); anchors.restoring = true; });
    };
  }
  // The refreshed page can replace the preview with a different prefix.
  // If the saved row is outside the old window, bring it back into the DOM
  // before the next measurement corrects its exact offset.
  $effect(() => {
    const list = rows;
    const box = viewport;
    const anchor = !navigationTarget && anchors.restoring ? anchors.current : undefined;
    const id = navigationTarget ?? anchor?.id;
    if (!box || !id || pinned || !restoredReading || anchors.nodes.get(id)?.isConnected) return;
    const index = slots.indexOf(list, id);
    if (index < 0) return;
    box.scrollTop = Math.max(0, (totals(list)[index] ?? 0) - (anchor?.offset ?? 0));
    scrollTop = box.scrollTop;
  });

  // Keep the target aligned as estimated heights become real measurements; wheel, touch, scrollbar and keyboard input return control to the reader.
  $effect(() => {
    const id = navigationTarget;
    const words = navigationWords;
    if (!id) return;
    void measured;
    void view;
    void rows;
    const frame = requestAnimationFrame(() => {
      const box = viewport;
      if (!box || navigationTarget !== id) return;
      const node = anchors.nodes.get(id);
      if (!node?.isConnected) return;
      node.style.animation = 'none';
      const top = box.getBoundingClientRect().top;
      let delta = ((navigationAnchor && node.querySelector(`[id="${CSS.escape(navigationAnchor)}"]`)) || node).getBoundingClientRect().top - top - 20;
      if (words?.startContainer.isConnected && typeof words.getBoundingClientRect === 'function') {
        const below = words.getBoundingClientRect().top - top - delta;
        if (below > box.clientHeight * 0.75) delta += below - box.clientHeight / 3;
      }
      if (Math.abs(delta) > 1) box.scrollTop += delta;
      scrollTop = box.scrollTop;
    });
    return () => cancelAnimationFrame(frame);
  });

  const windowed = $derived(rows.length > WINDOW_FROM);
  /** The window was opened around a reading position and stops short of the thread's last message. */
  const cutBelow = $derived((store.messagesAfter ?? null) !== null);
  function totals(list: TimelineRow[]): number[] { return slots.totals(list, timelineOrder); }
  // One inter-message gap leaves the previous row entirely above the header.
  const promptInset = GAP;
  // Measure from the prompt to the end of the actual column before following
  // it. Estimated slots would move the previous exchange back for a frame.
  let room = $state<HTMLDivElement>();
  function measureRoom(box: HTMLElement) {
    if (room && column && reservePrompt) {
      const row = anchors.nodes.get(reservePrompt);
      let content: number;
      if (row) {
        content = column.getBoundingClientRect().bottom - row.getBoundingClientRect().top;
      } else {
        // Scrolling into history unmounts the prompt. Keep its share of the
        // scroll range until the real rows can be measured again.
        const total = totals(rows);
        const start = total[slots.indexOf(rows, reservePrompt)];
        content = start === undefined ? box.clientHeight : (total[rows.length] ?? 0) - start - GAP;
      }
      const whole = box.clientHeight - promptInset - (timelineEndRoom(box) ?? 20);
      room.style.height = Math.max(0, (began && row ? Math.min(whole, answerBegun(row)) : whole) - content) + 'px';
    }
  }
  const dots = new DotsRoom();
  function follow(box: HTMLElement) {
    measureRoom(box);
    if (column && !narrow.current) dots.keep(column, !!reservePrompt && !!room?.offsetHeight);
    edge.follow(box);
  }

  // There is only one follower. A new local turn temporarily fills the space
  // under its prompt. Work, a follow-up or a settled turn gives it back. The
  // reader can leave the end even before the core acknowledges the local row.
  let sentFrom: string | undefined;
  function followSend(id: string) {
    releaseNavigation();
    leftBottom = false;
    behind = false;
    unread.replyId = undefined;
    reservePrompt = id;
    began = false;
    pinned = true;
  }

  $effect.pre(() => {
    if (!viewport) return;
    const last = messages.at(-1);
    if (last && isSending(last) && last.id !== sentFrom) {
      if (cutBelow) { untrack(() => void store.loadLatest()); return; }
      sentFrom = last.id;
      untrack(() => followSend(last.id));
    }
    const request = store.promptFocus;
    if (request && request !== handledFocus && request.threadId === threadId) {
      const message = messages.findLast(item => item.role === 'user' && item.turnId === request.turnId && item.id !== request.after);
      if (message) {
        handledFocus = request;
        // A steer belongs to the current turn. Neither it nor a late receipt
        // starts a second navigation after the reader has scrolled away.
        if (request.after === null && (!sentFrom || (message.id !== sentFrom && store.landedFrom(message.id) !== sentFrom))) {
          untrack(() => followSend(message.id));
        }
      }
    }

    if (last?.id !== ending) {
      if (last && ending && pinned && !reservePrompt && !store.landedFrom(last.id) && beganAlone(messages)) { reservePrompt = last.id; began = true; }
      ending = last?.id;
    }
    const id = reservePrompt;
    if (!id || (last?.id === id && isSending(last))) return;
    const at = messages.findLastIndex(item => item.role === 'user' && (item.id === id || (id === sentFrom && store.landedFrom(item.id) === id)));
    const prompt = messages[at];
    // message.started can replace the local prompt before turn.started.
    const turn = prompt && shownTurns.findLast(item => item.id === prompt.turnId);
    const running = !turn || turn.status === 'queued' || turn.status === 'running';
    reservePrompt = prompt && !asking && running && keepsRoom(messages, at, began) ? prompt.id : null;
  });

  /** The slice of messages that meets the viewport, the overscan added, and the two heights the spacers carry for the rest.
   * While pinned the window hangs off the end of the list, not `scrollTop`, so the bottom is right on the first frame. */
  let lastView: WindowView | undefined, warmed = $state(0); const warmth = new SliceWarmth();
  let selected = $state.raw(''); // The rows a selection ends in, their ids a line each.
  const keepSelected = (ends: Node[]) => { selected = [...anchors.nodes].filter(([, node]) => ends.some(end => node.contains(end))).map(([id]) => id).join('\n'); };
  const view = $derived.by(() => {
    void measured;
    windowStats.recomputes += 1;
    const list = rows;
    if (!windowed) {
      return lastView = sameView(lastView, { start: 0, end: list.length, first: 0, above: 0, below: 0 });
    }

    const count = list.length;
    const total = totals(list);
    const whole = total[count] ?? 0;
    // What grows is followed a frame before it is weighed: a place past the weighed end is that end, or no row is drawn.
    const foot = whole - viewHeight, top = pinned ? foot : Math.min(scrollTop, Math.max(0, foot));
    const first = atOrBefore(total, count, top), last = pinned ? count : reaches(total, count, first, top + viewHeight);

    // At the live end, paint fewer offscreen rows: two at most, and none once a screen is drawn above the view. Reading
    // history keeps four rows each side for wheel and touch navigation, or as many as make two screens. The slices of a
    // long answer at either edge join the window as idle time mounts them (`SliceWarmth`).
    void warmed;
    const above = overscanAbove(total, first, top, pinned ? viewHeight : 2 * viewHeight, pinned ? 2 : OVERSCAN);
    const { start, end } = holding(warmth.widen(list, above, overscanBelow(total, count, last, top + viewHeight, 2 * viewHeight, OVERSCAN)),
      selected ? selected.split('\n').map(id => slots.indexOf(list, id)).filter(at => at >= 0) : []);
    // The same object while the window covers the same rows: a scroll inside them redraws nothing.
    return lastView = sameView(lastView, { start, end, first, above: total[start] ?? 0, below: whole - (total[end] ?? 0) });
  });
  const rendered = $derived(rows.slice(view.start, view.end));
  const history = new HistoryPrepare(); $effect(() => { const { start, end } = view; history.schedule(rows, start, end); });
  onDestroy(() => history.cancel());
  $effect(() => { void view; untrack(() => warmth.wake(() => ({ rows, start: view.start, end: view.end }), () => { warmed += 1; flushSync(); }, id => layOut(anchors.nodes.get(id)))); }); onDestroy(() => warmth.stop()); // Off-screen answers render in a worker, edge slices mount and lay out in idle time (lib/row-cost.ts).
  const entering = new EnteringRows(heights, anchors.nodes);
  $effect.pre(() => { const drawn = rendered; untrack(() => { if (entering.before(pinned || navigationTarget ? [] : drawn)) rememberAnchor(); }); });
  $effect(() => { void rendered; untrack(() => { const boxes = entering.boxes(); if (boxes.length) { restoreAnchor(); onMeasured(boxes); } }); });
  /** A rendered message's real height replaces its estimate. The row the reader has on top stays where it is (`restoreAnchor`). */
  function onMeasured(entries: ResizeObserverEntry[]): { moved: boolean; restore: boolean; boxResized: boolean; anchor: RowAnchor | undefined } | null {
    const box = viewport;
    const { boxResized, nextViewHeight, gapFixes, deltas } = collectMeasuredEntries(entries, box, viewHeight, rows, slots, heights);
    const restoring = anchors.restoring || anchors.held;
    if (deltas.length === 0 && !boxResized && gapFixes.length === 0 && !restoring) return null;
    const needsAnchor = boxResized || restoring || deltas.some(d => d.at <= view.first + 2 || d.next < d.previous);
    if (needsAnchor && !pinned && !navigationTarget) rememberAnchor();
    const anchor = anchors.current;
    if (boxResized && box) viewHeight = nextViewHeight;
    for (const fix of gapFixes) fix.node.dataset['gap'] = fix.gap;
    if (deltas.length === 0) return { moved: false, restore: needsAnchor, boxResized, anchor };
    const lastId = rows.at(-1)?.id;
    for (const { id, at, next } of deltas) {
      heights.set(id, next);
      estimates.learn(rows[at], next);
      if (at < 0) continue;
      if (at < slots.dirty) slots.dirty = at;
      if (id === lastId) tail.note(next);
    }
    measured += 1;
    return { moved: true, restore: needsAnchor, boxResized, anchor };
  }

  /** The bottom message's height, at most ten times a second: what the pin follows. */
  const tail = new TailHeight(TAIL_GAP_MS, () => { const last = rows.at(-1); return last ? (heights.get(last.id) ?? slots.estimateOf(last)) : 0; });
  $effect(() => () => tail.stop());

  /**
   * Every rendered message reports its height here and says which id it is. The rise plays once per message: a second
   * element for the same id, minted when the window scrolled back over it, opens with the animation off.
   */
  function track(node: HTMLElement, { row, joined }: { row: TimelineRow; joined: string | null }): { update(next: { row: TimelineRow; joined: string | null }): void; destroy(): void } {
    const id = row.id;
    node.dataset['mid'] = id;
    // The gap its slot will be measured with, set with the row: the first measure then changes nothing on the page.
    node.dataset['gap'] = String(slotGap(joined, !row.first));
    if (!row.first) { node.dataset['rest'] = ''; node.dataset['message'] = row.message.id; }
    // A message rises as it arrives at the bottom being watched. One that a scroll up the history brings into the window
    // is already there: rising then animated every message a fast scroll crossed. The core's copy of a prompt sent from
    // here replaces the row already on screen: same height, and it does not rise a second time.
    const local = row.first ? store.landedFrom?.(id) : undefined;
    if (local !== undefined && risen.has(local)) {
      risen.add(id);
      const height = heights.get(local);
      if (height !== undefined && !heights.has(id)) heights.set(id, height);
    }
    // The rest of a cut message is the same message going on: it never rises on its own.
    if (risen.has(id) || !pinned || !row.first || isSending(row.message)) node.style.animation = 'none';
    risen.add(id);
    anchors.nodes.set(id, node);
    boxes?.observe(node);
    return {
      update: ({ row: next, joined }) => { if (gapChanged(node, joined, !next.first)) { boxes?.unobserve(node); boxes?.observe(node); } },
      destroy() {
        boxes?.unobserve(node);
        // A second element for the same row may already have taken its place.
        if (anchors.nodes.get(id) === node) anchors.nodes.delete(id);
      }
    };
  }

  $effect(() => {
    const box = viewport;
    if (!box) return;
    if (!restoredReading) {
      restoredReading = true;
      if (savedReading && !savedReading.pinned && !navigationTarget) {
        box.scrollTop = savedTop;
        if (!savedReading.seenLast) untrack(markSeen);
      }
    }
    viewHeight = box.clientHeight;
    scrollTop = box.scrollTop;
    if (typeof ResizeObserver === 'undefined') return;
    let frame = 0;
    const pending = new Map<Element, ResizeObserverEntry>();
    const observer = new ResizeObserver(entries => {
      for (const entry of entries) pending.set(entry.target, entry);
      // Pinned, the list follows what grows at its bottom in this same frame: the observer runs
      // after layout, so the new line is painted already in view (docs/internals/performance.md).
      if (following()) follow(box);
      else if (reservePrompt) measureRoom(box);
      if (frame) return;
      // Applying slot heights inside ResizeObserver can resize that same batch.
      frame = requestAnimationFrame(() => {
        frame = 0;
        const batch = measurable([...pending.values()], id => slots.indexOf(rows, id) >= 0);
        pending.clear();
        const result = onMeasured(batch);
        if (!result || (!result.moved && !result.boxResized && !result.restore)) return;
        if (pinned) { scrolledGap = 0; return; }
        // A row growing below moves no scroll position: the gap a later notch down is measured against grows with it.
        void tick().then(() => { if (result.restore) restoreAnchor(result.anchor); if (box.scrollTop === scrollTop) scrolledGap = box.scrollHeight - box.scrollTop - box.clientHeight; });
      });
    });
    boxes = observer;
    observer.observe(box);
    for (const node of anchors.nodes.values()) observer.observe(node);
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
      pending.clear();
      boxes = undefined;
    };
  });

  function atBottom(box: HTMLDivElement): boolean { return box.scrollHeight - box.scrollTop - box.clientHeight < 80; }
  let scrolledHeight = 0, scrolledGap = 0;
  function onscroll() {
    const box = viewport;
    if (!box) return;
    const height = box.scrollHeight;
    const top = box.scrollTop;
    const client = box.clientHeight;
    const resized = height !== scrolledHeight, shrank = height < scrolledHeight;
    scrolledHeight = height;
    // The browser keeping the text in place as a row above grows moves the list down, never nearer its bottom.
    const distance = height - top - client, closer = distance < scrolledGap - 1; scrolledGap = distance;
    // Pulled up by a finger or the scrollbar thumb, the list leaves the bottom as the wheel does.
    if (hold.held && top < scrollTop - 1) leftBottom = true;
    anchors.release(box);
    const relaid = edge.relaid(box), moved = edge.moved(box);
    // `scrollTop` lags the observer's follows; the edge alone counts this list's own corrections.
    const rose = moved < -1, descended = moved > 1 && top > scrollTop + 1;
    scrollTop = top;
    if (viewHeight !== client) viewHeight = client;
    if (navigationTarget) { pullNewer(store, box, LOAD_AT); return; }
    if (glide.active) {
      if (distance > 1) return;
      endGlide(false);
    }
    // A busy phone can deliver touchstart after its scroll; content growth alone cannot clamp it upward.
    if (rose && pinned && distance > 1 && !shrank && !relaid) leftBottom = true;
    // Scrolled down into the tolerance, the reader is back: a streaming answer keeps moving the very bottom. Moved down
    // as far from it, by a row growing above after a small notch up, the list took it back and bounced each notch.
    // A new reply keeps its divider until the reader actually reaches the end.
    const nearBottom = unread.first ? distance <= 1 : distance < 80;
    if (descended && closer && nearBottom) leftBottom = false;
    // A card shrinking can clamp scrollTop before new output grows the list again; so can its own box growing and shrinking back (`relaid`).
    const wasPinned = pinned;
    pinned = !cutBelow && !leftBottom && (nearBottom || (pinned && (resized || relaid) && !hold.held));
    if (anchors.restoring) pinned = false;
    if (!pinned) anchors.schedule(rememberAnchor);
    // Away from the bottom, the way back shows, whether or not anything new came in.
    behind = !pinned;
    if (pinned) {
      if (distance <= 1 && (!wasPinned || unread.positioned) && (descended || closer)) unread.replyId = undefined;
      markSeen();
    }
    loadAbove(box);
    pullNewer(store, box, LOAD_AT);
  }

  /** A wheel turned up leaves the bottom at once: waiting for the 80 px that unpin it let a
   *  streaming answer pull the first notches of a smooth wheel back down, frame after frame. */
  let leftBottom = false;
  function onwheel(event: WheelEvent) {
    releaseNavigation();
    if (unread.replyId && pinned && viewport && event.deltaY > 0 && viewport.scrollHeight - viewport.scrollTop - viewport.clientHeight <= 1) unread.replyId = undefined;
    // Away from the bottom already, a notch releases nothing: asking where it turns would read the list's box.
    if (!viewport || (leftBottom && !pinned) || !wheelsUp(event, viewport)) return;
    leftBottom = true;
    if (pinned) { pinned = false; behind = true; }
  }

  /** A finger, a text selection or the scrollbar thumb holds the list where it is; the glide is what
   *  "Jump to latest" starts, whose scroll events neither unpin the list nor bring the button back. */
  const hold = new PointerHold(), glide = new BottomGlide(), edge = new BottomEdge();
  function press(event: PointerEvent | TouchEvent) { releaseNavigation(); hold.press(event); }
  function inspectFailures(opening: boolean) {
    if (opening) { releaseNavigation(); pinned = false; leftBottom = true; rememberAnchor(); }
    else if (!cutBelow && viewport && viewport.scrollHeight <= viewport.clientHeight + 1) { pinned = true; leftBottom = false; behind = false; unread.replyId = undefined; markSeen(); }
  }
  /** The turns whose answer is under the pointer and holds the keyboard: the summary shows from any of its messages (`pointedTurn`). */
  let pointed = $state<string | null>(null);
  let focused = $state<string | null>(null), focusedNode: Element | null = null, viaPointer = false;
  $effect(() => { void rendered; if (focused === null) return; if (!focusedNode?.isConnected || !viewport?.contains(focusedNode)) { focused = null; focusedNode = null; return; } return watchOutsideFocus(viewport, () => { focused = null; focusedNode = null; }); });
  /** Whether the list keeps to the bottom right now: pinned, and nobody is moving it. */
  const following = () => pinned && !navigationTarget && !glide.active && !hold.held;

  // -- paging: `pullOlder` and `pullNewer` (lib/reading-window.ts). Everything above is the windowing. --

  /** How close to the top the viewport gets before the page above it is asked for. */
  const LOAD_AT = 400;

  /** The page above the window, its height put back into the scroll position (`pullOlder`), on a core that pages by cursor alone. */
  const loadAbove = (box: HTMLElement) => positional ? undefined : pullOlder(store, box, LOAD_AT, rows[0]?.id, head => totals(rows)[Math.max(0, head ? rows.findIndex(row => row.id === head) : rows.length)] ?? 0, () => { scrollTop = box.scrollTop; }, id => anchors.nodes.get(id));
  // On a core that places pages, the gap within a screen of the bottom, or `READ_AHEAD` screens of a reader above it, is read before it shows (lib/history-gaps.ts).
  const asked = new RangeAsk(); onDestroy(() => asked.stop());
  $effect(() => { if (store.connection !== 'ready') { asked.stop(); return; }
    void [measured, store.loadingRange, rows, viewHeight, pinned, scrollTop]; asked.soon(() => { if (!gapped.gaps.length || store.loadingRange || glide.active) return null; const total = totals(rows), reach = Math.max(LOAD_AT, viewHeight * (pinned ? 1 : READ_AHEAD)), top = pinned ? (total[rows.length] ?? 0) - viewHeight : scrollTop;
    return { top, range: wantedRange(total, gapped.gaps, top - reach, top + viewHeight + reach, MESSAGE_PAGE) }; }, ({ from, limit, below }) =>
      // A page landing above the reader can weigh more than its gap: the row at the top of the view stays where it was, drawn.
      loadKeepingReader(landing => store.loadRange(from, limit, landing, below), () => pinned ? undefined : viewport, kept => { const total = totals(rows), at = slots.indexOf(rows, kept.id); if (at >= 0) scrollTop = Math.max(0, (total[at] ?? 0) - kept.offset); anchors.hold({ ...kept, message: anchors.nodes.get(kept.id)?.dataset['message'] ?? kept.id }); }, tick, top => { scrollTop = top; })); });
  // A list too short to scroll asks for the pages beside it, again after each lands (`fillShort`).
  $effect(() => { void rows.length; void viewHeight; fillShort(viewport, store.openThread?.id === threadId, () => !!navigationTarget, LOAD_AT, box => { loadAbove(box); pullNewer(store, box, LOAD_AT); }); });
  // Follow cursor progress even without a scroll event. Loading ending alone must not retry a failed page.
  $effect(() => {
    if (store.connection === 'ready' && store.messagesAfter && store.openThread?.id === threadId) fillBelow(store, viewport, viewHeight, LOAD_AT);
  });

  function jump() {
    releaseNavigation();
    const box = viewport;
    if (!box) return;
    // A window short of the end reads the last page first, then lands at its bottom.
    if (cutBelow) { void store.loadLatest().then(() => { if (!cutBelow) jump(); }); return; }
    reservePrompt = null;
    behind = false;
    leftBottom = false;
    // Measure the destination after the temporary end space is gone.
    void tick().then(() => { if (box.isConnected) descend(box); });
  }

  /** To the bottom of `box`: at once when it is there or motion is reduced, on a glide otherwise. */
  function descend(box: HTMLDivElement) {
    behind = false;
    if (glides() && box.scrollHeight - box.clientHeight - box.scrollTop > 1) { glide.start(box, () => endGlide(true)); return; }
    pinned = true;
    unread.replyId = undefined; markSeen();
    follow(box);
    scrollTop = box.scrollTop;
  }

  /** The glide is over: arrived or out of time, the list pins again; taken over by the reader, it stays where it stopped. */
  function endGlide(arrived: boolean) {
    if (!glide.active) return;
    glide.stop();
    const box = viewport;
    if (!box) return;
    if (arrived) { follow(box); scrollTop = box.scrollTop; }
    pinned = arrived || atBottom(box);
    behind = !pinned;
    if (pinned) { unread.replyId = undefined; markSeen(); }
  }

  $effect(() => () => { glide.stop(); hold.release(); });
  // Whoever scrolled up and has a turn on screen as it ends keeps it as it was, and their text where it is.
  whenWorkEnds(() => shaped.work, turnId => { if (!pinned && anchors.shows(viewport, turnId)) keepOpen(shaped, turnId); });
  let lastArrival: string | undefined;
  /** Follow new messages and measured tail growth, never text deltas. */
  $effect(() => {
    void [timeline.length, rows.length, tail.value, room, reservePrompt];
    const box = viewport;
    if (!box) return;
    const opened = shown !== threadId;
    shown = threadId;
    const before = lastArrival;
    lastArrival = untrack(() => timeline.at(-1)?.id);
    if (navigationTarget && !pinned) {
      untrack(markSeen);
    } else if (opened || pinned) {
      if (opened || untrack(following)) {
        // Followed, the live end lets go of the messages far above it, and the heights measured for them; never those within reach of the view.
        if (untrack(following) && untrack(() => store.releaseOlder(threadId, () => heldNear(totals(rows), rows, messages, viewHeight * (READ_AHEAD + 1), inline.views))) > 0) void tick().then(() => keepOnly([heights, risen], rows, messages));
        scrolledHeight = box.scrollHeight; follow(box); scrollTop = box.scrollTop;
      }
      pinned = true; behind = false;
      // Keep the opening divider through layout changes, until the live end advances.
      if (!cutBelow && untrack(() => unread.seenLast && unread.seenLast !== timeline.at(-1)?.id)) unread.replyId = undefined;
      untrack(markSeen);
    } else if (!glide.active) {
      behind = true;
      if (reservePrompt) untrack(() => measureRoom(box));
      if (lastArrival !== before) untrack(() => unread.seeArrivalsIn(before, box, timelineEndRoom(box) ?? 20, id => anchors.nodes.get(id)));
    }
  });

  /** The last non-user row with a summary line, so a phone's buttons and the resting footer pick the same row without dropping them on an unanswered prompt. */
  const lastSummary = $derived(lastAnswerTurn(timeline, shaped.lineless, shownTurns) ?? (shownTurns.length === 0 ? timeline.findLast((message) => message.role === 'assistant')?.turnId ?? null : null));
  /** Only once the loaded window reaches the thread's end: newer history still unread is not its last word. */
  let restingShown = $derived(resting !== null && store.messagesAfter === null && !store.loadingNewer ? lastLined(timeline, shaped.lineless, shownTurns) : null);
  /** A line lands at the foot of a pinned list: the bottom takes it in, like a new message. */
  function followFoot(): void {
    const box = viewport;
    if (box && following()) void tick().then(() => { if (following()) follow(box); });
  }

  /** The window moving under a pinned viewport changes the spacers: take the bottom again. */
  $effect(() => {
    void view;
    if (!untrack(following)) return;
    const box = viewport;
    if (!box) return;
    follow(box);
  });

  // Finished and streaming messages are derived apart, so a delta never rescans the thread.
  const progress = new TurnProgress(() => messages);
  /** One model attribution per turn, independent of the rendered window and streamed parts. */
  const firstAssistantInTurn = $derived(shaped.folds.size ? firstAssistantByTurn(timeline) : order?.assistants ?? firstAssistantByTurn(messages));
  /** The last row of each turn: a later message of the same turn replaces an earlier one. A command the user ran is not the agent's: its line closes no turn. */
  const lastInTurn = $derived(new Map(timeline.filter(message => !newConversationOf(message) && !userRunOf(message)).map((message): [string, string] => [message.turnId, message.id])));
  const firstInTurn = $derived(order?.first ?? firstByTurn(messages));
  const turnsById = $derived(new Map((store.openThread?.turns ?? []).map((turn): [string, typeof turn] => [turn.id, turn])));
  const lastMessageByTurn = $derived(new Map(messages.map((message): [string, Message] => [message.turnId, message])));
  /** The answer that what the turn at work is at stands under (`LiveWork`). */
  const workingIn = $derived(workingAnswer(timeline, shaped.work));
  /** Each turn end's files and the tool line its count joins (`lib/turn-changes.svelte.ts`). */
  const turnChanges = new TurnChanges(() => store, () => threadId, () => messages,
    () => timeline.filter(message => !cards.has(message.id) && !grouped.groups.has(message.id) && !shaped.folds.has(message.id) && !isMarker(message)));

  const branch = $derived(branching(store, threadId));

  async function editMessage(message: Message): Promise<void> {
    if (await editWhole(store, threadId, message)) focusComposer({ typing: true });
  }

  /** The last turn again from its own prompt, on screen before the core rewinds (`retryTurn`). */
  async function retry(turnId: string): Promise<void> {
    const prompt = messages.find((message) => message.turnId === turnId && message.role === 'user');
    if (prompt) await retryTurn(store, threadId, prompt);
  }
</script>

<!-- Capture the settled layout before a navigation click removes this list. -->
<svelte:document onpointerdowncapture={rememberBeforePointer} onclickcapture={rememberBeforeClick} onkeydowncapture={rememberBeforeKey} />
<div class="timeline-wrap" data-region="conversation">
  {#if store.findOpen && FindBar}
    <FindBar {messages} {store} {threadId} {viewport} request={store.findRequest} jump={(id, part, offset) => jumpToMessage(id, part, offset)} found={() => { if (navigationTarget) releaseNavigation(); }}
      rowOf={(id, part, offset) => { const row = rows[rowIndexOf(rows, id, part, offset)]; return row?.failures ? { id: `failure:${id}` } : row ?? { id, folded: true }; }} reading={() => { const refold = foldsAsNow(), back = readingPoint(); return read => { refold(); back(read); }; }} onclose={() => (store.findOpen = false)} />
  {/if}
  {#if !narrow.current}<MessageOutline {messages} active={activePrompt} jump={id => void jumpToMessage(id)}
    hasOlder={store.messagesBefore !== null} loading={store.loadingOlder} loadOlder={() => { if (viewport) { releaseNavigation(); viewport.scrollTop = rows[0]?.gap ? Math.max(0, (totals(rows)[1] ?? 0) - viewport.clientHeight) : 0; pinned = false; loadAbove(viewport); } }} />{/if}
  <!-- Input releases restored and navigation anchors; programmatic corrections keep them. A tap on a phone shows a message's buttons. -->
  <!-- svelte-ignore a11y_no_static_element_interactions, a11y_click_events_have_key_events -->
  <div class="timeline" bind:this={viewport} use:watchWheel={onwheel} use:selectionClicks use:keptSelection={keepSelected} onclick={reveal.tap} {onscroll} ontouchstart={press} onpointerdown={press} onpointerover={(event) => { pointed = pointedTurn(event); }} onpointerleave={() => { pointed = null; }} onfocusin={(event) => { focused = viaPointer ? null : pointedTurn(event); focusedNode = !viaPointer && event.target instanceof Element ? event.target : null; }} onfocusout={(event) => { focused = viaPointer ? null : turnOf(event.relatedTarget); focusedNode = !viaPointer && event.relatedTarget instanceof Element && viewport?.contains(event.relatedTarget) ? event.relatedTarget : null; }} onkeydown={releaseNavigation} style:padding-top="{promptInset}px" style:--scroll-edge-top="{promptInset}px" style:overflow-anchor={pinned ? 'none' : undefined} class:below={!pinned} data-testid="timeline" data-media-gallery data-scroll-root>
    <div class="column" bind:this={column}>
      <!-- paging: the one line the top of the list shows while a page is in flight. -->
      {#if store.loadingOlder}<p class="loading-older" data-testid="loading-older">{strings.chat.loadingOlder}</p>{/if}
      {#if view.above > 0}<div class="spacer" data-testid="timeline-above" style="height: {view.above}px"></div>{/if}
      {#each rendered as row, index (row.id)}
        {#if row.gap}<TimelineGap {...row.gap} />{:else}
        {@const message = row.message}
        {@const group = grouped.groups.get(message.id)}
        {@const turn = turnsById.get(message.turnId)}
        {@const quietFold = shaped.folds.get(message.id)}
        {@const closes = row.last && !shaped.lineless.has(message.id) && turn !== undefined && turn.execution?.operation !== 'keepalive' && lastInTurn.get(turn.id) === message.id}
        {@const joined = seam(rows[view.start + index - 1], row)}
        {@const marks = turn ? summaryMarks(shaped, turn.id, () => store.panel.open('desk')) : null}
        {@const source = group || viewPart(message) || publishedFile(message) ? lastMessageByTurn.get(message.turnId) : message}
        <!-- A fold can leave out the turn's last message, and a fork from an earlier one would lose it. -->
        {@const end = marks?.steps ? lastMessageByTurn.get(message.turnId) : source}
        {@const works = turn !== undefined && shaped.work === turn.id && workingIn !== null}
        {@const steps = turn && stepsShown(shaped, turn.id)}
        <!-- While a line stands for the turn's steps, it carries what they changed too, even beside the call being made; that of a turn at work, or kept as it was, always does. -->
        {@const host = turn && !steps && (!marks?.steps || marks.steps.open) ? turnChanges.hostOf(turn.id) : null}
        <!-- The turn's change count, on the tool line of its last change (`inline`) or at its end. -->
        {#snippet changes(inline: boolean, between?: Snippet, after?: Snippet)}
          {@const files = turn ? turnChanges.filesOf(turn) : null}
          {#if files}<TurnFiles {store} {...files} {inline} {between} {after} acquireDiff={source => store.acquireToolOutput(threadId, source.messageId, source.toolId, false)} />{:else}{@render between?.()}{@render after?.()}{/if}
        {/snippet}
        <article
          use:track={{ row, joined }}
          class="message {message.role}"
          class:rest={!row.first} {...reveal.attrs(message)}
          data-seam={joined} style:content-visibility={isSlice(row) ? 'auto' : undefined} style:overflow-clip-margin={isSlice(row) ? 'var(--chat-block-gap)' : undefined} style:contain-intrinsic-size={sliceBox(row, heights.get(row.id) ?? slots.estimateOf(row), slotGap(joined, !row.first))}
          style:margin-top={joined && 'calc(var(--chat-block-gap) - var(--chat-message-gap))'}
          data-testid={row.first ? 'message' : 'message-rest'}
          data-role={group ? 'agent-mail' : message.role} data-turn={message.turnId} data-steered={isSteeringMessage(message, firstInTurn.get(message.turnId), (store.messagesBefore !== null && message.id === messages[0]?.id) || Boolean(placement?.gaps.has(message.id)), closes, turn) ? '' : undefined}
        >
          {#if row.first && days.has(message.id)}<DayDivider at={days.get(message.id)!} />{/if}
          {#if row.first && message.id === unread.first}
            <div class="unread-divider" data-testid="unread-divider" role="separator" aria-label={strings.chat.unreadDivider}>{strings.chat.unreadDivider}</div>
          {/if}
          {#if row.first && turn?.switched && message.role !== 'assistant' && firstInTurn.get(message.turnId) === message.id}<SwitchMarker names={store} shown={turn.switched} />{/if}
          {#if row.failures}
            <FailedAttempts {store} {threadId} messages={row.failures} turns={shownTurns} {signedOut} canFork={!narrow.current && branch.forks && !store.openThread?.incognito} reveal={failureTarget} oninspect={inspectFailures} />
          {:else if quietFold}
            <TurnFoldRow fold={quietFold} at={message.createdAt} compactions={shaped.compactions.get(quietFold.turnId)} />
          {:else if cards.has(message.id)}
            <TimelineCard {store} card={cards.get(message.id)!} {mail} />
          {:else if group}
            <AgentMessageGroup {store} {group} />
          {:else if isMarker(message)}<ThreadMarker {store} {threadId} {message} />
          {:else if message.role !== 'assistant' && firstInTurn.get(message.turnId) === message.id && wakeKind(turn) && (message.role === 'system' || turn?.execution?.operation === 'routine' || turn?.execution?.operation === 'event')}
            <WakeMarker {store} {message} kind={wakeKind(turn)!} />
          {:else if message.role === 'user'}
            <UserMessage {store} {message} {turn} accepted={!!turn} responded={progress.responded(message.turnId)} edit={branch.edits && !isSending(message) ? () => void editMessage(message) : undefined} />
          {:else}
            <AssistantMessage {store} {threadId} {message} from={row.from} to={row.to} slice={row.text} reveal={(part, offset, anchor) => jumpToMessage(message.id, wholePart(message, part), offset, anchor)} {signedOut} showModel={row.first && firstAssistantInTurn.get(message.turnId) === message.id}
              latestInTurn={lastInTurn.get(message.turnId) === message.id} views={inline.views.get(message.turnId)}
              {steps} atWork={works && workingIn === message.id}
              changes={host?.messageId === message.id ? { at: host.index, line: changes } : undefined} />
          {/if}
          {#if turn && marks && closes}
            {@const merged = !host && (!!marks.steps || works && !asking)}
            {#snippet onLine(between?: Snippet, after?: Snippet)}{@render changes(true, between, after)}{/snippet}
            {#if !host && !merged}{@render changes(false)}{/if}
            {@const carded = failureCarded(turn, messages)}<!-- A failure's card holds its cause and its one Retry: the line keeps copy, fork and the background stop; a question at the composer's top is a running turn's status. -->
            {#if !(asking && turn.status === 'running' && !marks.steps)}
            <MessageTurnSummary {store} {threadId} {turn} {carded} turns={shownTurns} message={source ?? message} messages={timeline} pointed={pointed === turn.id || focused === turn.id} tucked={!(reveal.showsTurn(turn.id) || reveal.shows(message) || (store.openThread?.turns.at(-1)?.id === turn.id && (turn.status === 'stopped' || (turn.status === 'error' && !carded))))} resting={restingShown === turn.id}
              {...marks} {works} changes={merged ? onLine : undefined}>
              {#snippet actions()}
                <MessageActions {store}
                  text={hasTurnAnswer(timeline, turn.id, copiedText) ? () => turnAnswer(timeline, turn.id, copiedText) : ''}
                  retry={branch.edits && !carded && store.openThread?.turns.at(-1)?.id === turn.id && messages.some(current => current.turnId === turn.id && current.role === 'user') ? () => void retry(turn.id) : undefined}
                  fork={!narrow.current && branch.forks && !store.openThread?.incognito && end && end.state !== 'streaming' ? (worktree) => void store.fork(end.id, { worktree }) : undefined}
                  plugin={store === workspace.primary && source ? { threadId, messageId: source.id, role: 'assistant' } : undefined}
                />
              {/snippet}
            </MessageTurnSummary>
            {/if}
          {/if}
        </article>
        {/if}
      {/each}
      {#if view.below > 0}<div class="spacer" data-testid="timeline-below" style="height: {view.below}px"></div>{/if}
      {#if store.loadingNewer}<p class="loading-older" data-testid="loading-newer">{strings.chat.loadingNewer}</p>{/if}
      <TimelineFoot {store} {threadId} pending={!cutBelow && !isSending(timeline.at(-1) ?? { id: '' })} onlanded={followFoot} />
    </div>
    {#if reservePrompt}<div bind:this={room} class="spacer" data-testid="prompt-room" aria-hidden="true"></div>{/if}
  </div>

</div>
{#if viewer.viewing}{@const view = viewer.viewing}<Deferred part={parts.ImageViewer} floating>{#snippet children(ImageViewer)}<ImageViewer items={view.items} index={view.index} onclose={() => viewer.close()} />{/snippet}</Deferred>{/if}

<style>
  /* Chrome on demand: under a pointer, the fold chevrons of the tool rows and
     the transcript blocks and the turn's "i" show on the row's hover or
     keyboard focus; the rows stay buttons and the "i" stays in the tab
     order, so nothing is out of reach. A finger always sees them. The chevron
     of a turn's steps stays: it alone says that they are there. */
  @media (hover: hover) {
    .timeline :global(:is(.fold-caret:not(.steps > *), .summary .info-tip:not(.worded))) { opacity: 0; transition: opacity var(--dur-2) var(--ease-out-quint); }
    .timeline :global(:is(button, summary):is(:hover, :focus-visible) .fold-caret),
    .timeline :global(.summary:is(:hover, :has(:focus-visible)) .info-tip),
    .timeline :global(.info-tip[aria-expanded='true']) { opacity: 1; }
  }

  .timeline-wrap {
    position: relative;
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .timeline {
    flex: 1;
    min-height: 0;
    /* A column for the prompt's room under it; a short thread starts at the
       top, so a decision docking below moves none of its lines. */
    display: flex;
    flex-direction: column;
    overflow-x: hidden;
    overflow-y: auto;
    scrollbar-gutter: stable both-edges;
    /* Balance the outline rail on both sides. The dock below is in the flow,
       so the timeline ends where it starts and nothing runs under it; a line
       cut by that end fades over the shared edge (app.css `--scroll-edge`,
       `.below`). That fade takes its own room in the flow (`::after` below),
       so at the end the last table or code row sits clear of it and of the
       composer card. */
    --scroll-edge-bottom: 20px;
    padding: 20px var(--outline-room) var(--scroll-edge-bottom);
    overscroll-behavior: contain;
  }
  @media (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) { .timeline { padding-inline: 16px; } }

  /* The bottom edge fades on the list's own state, the one that brings "Latest"
     back: whatever lies below, the last line over the dock fades instead of
     being cut. A state, not a scroll timeline, so a still frame shows it too;
     two attributes outrank app.css's shared `.scroll-edges` rule. */
  .timeline[data-scroll-root][data-testid]::after {
    /* In the flow, not pulled over the last row: scrolled to the end, the fade
       lies on empty room under it instead of on a table's last line. */
    margin-top: 0;
    animation: none;
    opacity: 0;
    transition: opacity var(--motion-duration) var(--motion-curve);
  }
  .timeline.below[data-scroll-root][data-testid]::after { opacity: 1; }
  /* Under the header the shared edge is a line tall, not a sliver: a line scrolled under it fades out whole, never cut through its letters. */
  @supports (animation-timeline: scroll()) {
    .timeline[data-scroll-root][data-testid]::before { --top-edge: calc(var(--scroll-edge) * 3); height: var(--top-edge); margin-bottom: calc(-1 * var(--top-edge));
      animation-range: var(--scroll-edge-top, 0px) calc(var(--scroll-edge-top, 0px) + var(--top-edge)); }
  }
  /* Where the fade exists it is the end's room, the shared edge, plus this padding. */
  @supports (animation-timeline: scroll()) { .timeline { --scroll-edge-bottom: var(--space-2); } }

  .column {
    flex: none;
    display: flex;
    flex-direction: column;
    gap: var(--chat-message-gap);
    width: 100%;
    max-width: var(--content);
    margin: 0 auto;
    /* One reading column: bubbles, prose and cards take the dock's width. */
    --prose: var(--content);
  }

  /* What a long thread's unrendered messages weigh, above and below the window. */
  .spacer { flex: 0 0 auto; }

  /* paging: one muted line at the top while the page above is being read. */
  .loading-older { flex: 0 0 auto; text-align: center; color: var(--color-muted-foreground); font-size: var(--text-sm); }

  .message { display: flex; flex-direction: column; animation: rise var(--dur-3) var(--ease-out-quint) var(--motion-lead); }
  .unread-divider { display: flex; align-self: stretch; align-items: center; gap: var(--space-2); margin-bottom: var(--chat-block-gap); color: color-mix(in oklab, var(--color-accent) 52%, var(--color-foreground)); font-size: var(--text-xs); font-weight: 600; }
  .unread-divider::before, .unread-divider::after { content: ''; flex: 1; height: 1px; background: var(--color-accent); }
  /* The hover-only agent name already reserves the gap below the line. */
  @media (hover: hover) { .unread-divider:has(+ :global(.model-attribution:not(.bot))) { margin: var(--space-2) 0 0; } }
  .message.user { align-items: flex-end; }
  /* The rest of a cut message: the gap its first paragraph takes inside a message, and no rise of its own. */
  .message.rest { margin-top: calc(var(--chat-block-gap) - var(--chat-message-gap)); animation: none; }
</style>
