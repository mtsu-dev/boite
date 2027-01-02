<script lang="ts" module>
  import type { MessagePart, Turn } from '@boite/contracts';
  import type { ActivityPart, CompactionPart } from '../lib/tool-groups';

  function turnById(turns: readonly Turn[] | undefined, id: string | null): Turn | undefined {
    if (!turns || !id) return undefined;
    for (let i = turns.length - 1; i >= 0; i--) {
      const t = turns[i]!;
      if (t.id === id) return t;
    }
    return undefined;
  }
  /** The steps that stand `apart`, for a run that holds one: any other draws nothing again when they change. */
  const apartIn = (run: { indices: number[] }, apart?: ReadonlySet<number>) => apart && run.indices.some(index => apart.has(index)) ? apart : undefined;
  /** What a run draws of its steps and its compactions, but for those that stand `apart`. */
  function runSlices(run: { indices: number[] }, parts: readonly MessagePart[], apart?: ReadonlySet<number>): { activity: ActivityPart[]; compactions: CompactionPart[] } {
    const activity: ActivityPart[] = [];
    const compactions: CompactionPart[] = [];
    for (let i = 0; i < run.indices.length; i++) {
      const part = parts[run.indices[i]!];
      if (!part || apart?.has(run.indices[i]!)) continue;
      if (part.type === 'tool' || part.type === 'thinking' || part.type === 'permission') activity.push(part);
      else if (part.type === 'compaction') compactions.push(part);
    }
    return { activity, compactions };
  }
</script>

<script lang="ts">
  import { Activity, Bot, FishingHook, Mail, MessageCircleQuestionMark, Scale, Settings2 } from '@lucide/svelte';
  import ProofOutput from './ProofOutput.svelte';
  import { showDecision } from '../lib/decision-tail.svelte';
  import { replyOf, repliesOf, sendAnswer, writeAnswer } from '../lib/question-reply.svelte';
  import type { Account, Message } from '@boite/contracts';
  import { keptText } from '../lib/kept-words';
  import { fill, strings } from '../lib/strings';
  import type { Snippet } from 'svelte';
  import type { Store } from '../lib/store.svelte';
  import { count, formatTokens, providerName } from '../lib/format';
  import { isNamedModel } from '../lib/model-order';
  import { modelLabel } from '../lib/model-label';
  import { planOf, writtenPlan as isWrittenPlan } from '../lib/plan';
  import Deferred from './Deferred.svelte';
  import { parts } from '../lib/deferred-parts';
  import { planPart } from '../lib/plan-part';
  import { openQuestionPage } from '../lib/question-page';
  import SettingRequestCard from './SettingRequestCardLoader.svelte';
  import AgentSettingCard from './AgentSettingCardLoader.svelte';
  import BotRequestCard from './BotRequestCard.svelte';
  import DecisionCard from './DecisionCard.svelte';
  import MailAccessCard from './MailAccessCard.svelte';
  import Prose from './Prose.svelte';
  import CommandProof from './CommandProof.svelte';
  import { readProof } from '../lib/message-display';
  import ChatFile from './ChatFile.svelte';
  import GoneFile from './GoneFile.svelte';
  import InlineView from './InlineView.svelte';
  import ToolGroup from './ToolGroup.svelte';
  import LiveWorkBlock from './LiveWork.svelte';
  import { LiveWork } from '../lib/live-work.svelte';
  import { ownRow } from '../lib/live-work';
  import { activityShown, compactionText, runKey } from '../lib/tool-groups';
  import { MessageRuns } from '../lib/memory-timeline';
  import { fallbackModel, lastStep, lastText, runningCall } from '../lib/part-fold.svelte';
  import { chatPrefs } from '../lib/chat-prefs.svelte';
  import { shownText as shownTextOf, sliceText, type TextSlice } from '../lib/timeline-rows';
  import { viewAt } from '../lib/inline-view';
  import { wholePart } from '../lib/drawn-parts';
  import { headingAt } from '../lib/markdown';
  import KeepaliveMarker from './KeepaliveMarker.svelte';
  import TurnErrorCard from './TurnErrorCard.svelte';
  import AgentNoticeLine from './AgentNoticeLine.svelte';
  import WindowCard from './WindowCardLoader.svelte';
  import { keepaliveRun } from '../lib/message-order';
  import { AgentsView, agentOfThread } from '../lib/agents.svelte';
  import { lateAnswer } from '../lib/agent-turns';
  import AgentAvatar from './agents/AgentAvatar.svelte';
  import ProviderLogo from './ProviderLogo.svelte';
  import { asksDocked, cardResume, cardedCall, failedCall, questionDocked } from '../lib/one-status';
  import { machineAway } from '../lib/machine-away';
  import { textRevision } from '../lib/text-revisions';
  import { messageChoices } from '../lib/unasked-choices';
  import { focusComposer } from '../lib/focus';
  import UnaskedChoices from './UnaskedChoices.svelte';
  import { composerShown } from '../lib/composer-reach';

  /**
   * An assistant or system message in the timeline: the model that wrote it,
   * then every part it carries, its calls and reasoning folded into activity runs.
   * `signedOut` is the thread's account when it is signed out, so an error can
   * carry the way back in. `from` and `to` name the parts to draw when the
   * timeline cut a long message in several rows (lib/timeline-rows.ts), and
   * `slice` the characters of part `from`'s text a row of a long answer draws,
   * with what the whole answer decided for it (`TextSlice`); `reveal` brings
   * up the row of this message that draws character `offset` of part `part`
   * and the element `anchor` in it, for a link to a heading of another slice.
   * `views` are the pages and files its turn published, for its answer to place.
   * `changes` is its turn's change count, drawn on the line of the run that
   * holds part `at`. `steps` is how those of a turn at work show: each run
   * between two sentences by its count, or every step on its line; `atWork`,
   * that what the turn is at stands under this message (`LiveWork`).
   */
  let {
    store,
    threadId,
    message,
    from = 0,
    to,
    slice,
    reveal,
    signedOut,
    showModel,
    latestInTurn = true,
    views,
    changes,
    steps,
    atWork = false
  }: {
    store: Store;
    threadId: string;
    message: Message;
    from?: number;
    to?: number;
    slice?: TextSlice;
    reveal?: (part: number, offset: number, anchor: string) => void;
    signedOut: Account | null;
    showModel: boolean;
    latestInTurn?: boolean;
    views?: readonly Message[];
    changes?: { at: number; line: Snippet<[inline: boolean]> };
    steps?: 'counted' | 'flat';
    atWork?: boolean;
  } = $props();

  const turn = $derived(turnById(store.openThread?.turns, message.turnId));
  const execution = $derived(turn?.execution);
  /**
   * The model that answered in the thread's place when its own refused the
   * message (a `model_fallback` notice of this turn): the signature names it,
   * not the model the turn asked for.
   */
  const answeredBy = $derived.by(() => {
    if (message.role !== 'assistant') return null;
    const list = store.openThread?.messages ?? [message];
    for (let i = list.length - 1; i >= 0; i--) {
      const said = list[i]!.turnId === message.turnId ? fallbackModel.of(list[i]!) : null;
      if (said) return said;
    }
    return null;
  });
  const nameModel = (id: string) => execution ? modelLabel(store, execution.providerId, execution.accountId, id) : id;
  /** The failed call the error card already says: its line drops its exit code (`cardedCall`). */
  const carded = $derived(cardedCall(turn, store.openThread?.messages ?? [], message));
  /** A question at the top of the composer is its one copy: the stream draws no line for it meanwhile (`lib/one-status.ts`). */
  const asking = $derived(asksDocked(store, threadId));
  /** The persistent agent whose own thread this is: its answers carry its name. */
  const agent = $derived(store.openThread?.id === threadId && store.openThread.agentSessionId ? agentOfThread(AgentsView.of(store).snapshot, threadId) : null);
  const agentName = $derived(agent?.name ?? null);
  /** Boite's ping of the prompt cache: one line in place of its message (`quietKeepalives`). */
  const ping = $derived(execution?.operation === 'keepalive' ? turn : undefined);
  const compacting = $derived(execution?.operation === 'compact' ||
    store.openThread?.progress?.turnId === message.turnId && store.openThread.progress.phase === 'compacting');
  const caretAt = $derived(message.state === 'streaming' ? lastText.of(message) : -1);
  /** Until the message ends, even a closed text part can still be followed by a call. */
  const lastStepAt = $derived(message.role === 'assistant' ? lastStep.of(message) : -1);
  /** An answer to what was asked before the user wrote again keeps its bubble, whatever the agent did next for them. */
  const late = $derived(message.role === 'assistant' && (lastStepAt >= 0 || message.state === 'streaming') ? lateAnswer(store.openThread?.messages ?? [], message) : null);
  /** Whether a page of the turn stands at a cut, on either side of it: the bubbles there do not join. */
  const placesPage = (paths: readonly string[] | undefined) => !!views?.length && !!paths?.some(path => viewAt(views, path));
  /** A slice's bubble continues the slice above and below it, unless a page stands at the cut (`TextSlice.pages`). */
  const joins = (slice: TextSlice) => ({ above: slice.start > 0 && !placesPage(slice.pages?.above), below: slice.end !== undefined && !placesPage(slice.pages?.below), line: slice.line });
  /** A `#heading` link to a heading another slice draws: that slice is brought up and the list goes to the heading. */
  const toHeading = (index: number, whole: string) => (id: string) => {
    const at = headingAt(whole, id);
    if (at >= 0) reveal?.(index, at, id);
  };
  /** An answer headed "Plan" is a plan written out rather than handed over: once said, it reads in the plan's outline. */
  const writtenPlan = (text: string) => message.role === 'assistant' && isWrittenPlan(text);
  /**
   * An error that ended the thread's last turn, at rest, can be answered in
   * place: the turn resumes in its own session (`cardResume`), its prompt is
   * not sent again.
   */
  const resumable = $derived(store.openThread?.id === threadId ? cardResume(store) : null);
  const end = $derived(to ?? message.parts.length);
  /**
   * A running turn whose machine is out of reach: what it said is its last known
   * state, an estimate in it as old as the turn's "Last update" line
   * (`TurnSummary`); its words read in the secondary tier, as history, and smaller once the machine stays away.
   */
  const stale = $derived(message.role === 'assistant' && turn?.status === 'running' && store.openThread?.id === threadId && machineAway(store));
  // A run over the same parts stays the same object, so a new part does not redraw the groups above it.
  const runList = new MessageRuns();
  const runs = $derived(ping ? [] : runList.build(message.parts, [], from, end, chatPrefs.groupChanges));
  const live = new LiveWork(() => message, () => atWork && steps === 'counted' && end === message.parts.length ? runs : null);
  const toolRunning = $derived(runningCall.of(message) ||
    latestInTurn && store.openThread?.messages.some(current => current.turnId === message.turnId && current.role === 'assistant' && runningCall.of(current)));
  const isBackground = (toolId: string) => store.openThread?.background?.some((task) => task.toolId === toolId) ?? false;
  /**
   * The choices the agent made unasked, from every settled part of the message:
   * one note under its body, drawn by the row that draws the message's end.
   */
  const choices = $derived(end === message.parts.length && !(slice && from === end - 1 && slice.end !== undefined) ? messageChoices(message) : []);
  const composes = composerShown();
  const takeOther = (other: string) => {
    store.appendComposerText(threadId, fill(strings.chat.choices.prompt, { other }));
    focusComposer({ typing: true });
  };
  // A proposed plan is read from its call's input: a page that cut it is completed at once.
  $effect(() => {
    for (let at = from; at < end; at += 1) {
      const part = message.parts[at];
      if (part?.type === 'tool' && part.inputDeferred && part.name === 'ExitPlanMode') void store.loadToolOutput(threadId, message.id, part.toolId).catch(() => {});
    }
  });
</script>

<!-- A plan's card is its own chunk: until it lands the plan reads as plain text in its place. -->
{#snippet plan(text: string)}
  <Deferred part={planPart}>
    {#snippet children(PlanCard)}<PlanCard {store} {threadId} plan={text} />{/snippet}
    {#snippet pending()}<Prose {text} {store} {threadId} />{/snippet}
  </Deferred>
{/snippet}

{#if showModel && message.role === 'assistant' && execution}
  {@const model = store.modelsOf(execution.providerId, execution.accountId).find((model) => model.id === execution.model)}
  {@const engine = answeredBy ? nameModel(answeredBy) : execution.model && isNamedModel(model ?? { id: execution.model, name: execution.model }) ? model?.name ?? execution.model : providerName(store, execution.providerId)}
  <!-- A persistent agent's answers are signed with its face, grey at rest (lib/avatar-lit.ts), and its name, at rest
       too, so a bot's words read as its own; the model it ran on is the tooltip. -->
  <div class="model-attribution" class:bot={agent} data-testid="message-model" title={agentName ? engine : undefined}>{#if agent}<span class="face" data-testid="message-bot"><AgentAvatar kind="profile" id={agent.id} name={agent.name} avatar={agent.avatar} size={18} /></span>{:else}<span class="face" data-testid="message-provider"><ProviderLogo providerId={execution.providerId} size={14} /></span>{/if}{agentName ?? engine}</div>
{/if}
{#if ping}
  {#if from === 0}<KeepaliveMarker turn={ping} count={keepaliveRun(store.openThread?.turns ?? [], ping.id)} />{/if}
{/if}
{#snippet compaction(part: CompactionPart)}
  <div class="compaction" data-testid="compaction-part" data-trigger={part.trigger}>
    <span class="rule"></span>
    <span class="label">{compactionText(part)}</span>
    <span class="rule"></span>
  </div>
{/snippet}
{#snippet divide(compactions: CompactionPart[])}
  {#each compactions as part, at (at)}<div class="part" data-kind="compaction">{@render compaction(part)}</div>{/each}
{/snippet}
{#snippet group(activity: ActivityPart[], shows?: 'counted' | 'flat' | 'now', besides = 0, compactions: CompactionPart[] = [], thinkingLive = false, hosted?: Snippet<[inline: boolean]>)}
  <ToolGroup parts={activity} {compactions} {thinkingLive} {isBackground} {store} {threadId} {carded} {shows} {besides} changes={hosted}
    loadOutput={toolId => store.loadToolOutput(threadId, message.id, toolId)}
    loadThinking={part => store.loadThinking(threadId, message.id, wholePart(message, message.parts.indexOf(part)))}
    acquireOutput={toolId => store.acquireToolOutput(threadId, message.id, toolId)}
    permissionRequest={requestId => store.permissionRequests[requestId] ?? null}
    answerPermission={(requestId, decision, always) => store.answer(requestId, decision, always)} />
{/snippet}
<div class="parts" class:stale data-stale={stale || undefined}>
  {#each runs as run (run.kind === 'memory' ? run.key : runKey(run))}
    {#if run.kind === 'memory'}
      <!-- Never built here (no events go in): a memory stop is machine news for the corner. -->
    {:else if run.kind === 'activity'}
      {@const apart = apartIn(run, live.now?.apart)}
      {@const { activity, compactions } = runSlices(run, message.parts, apart)}
      {@const shows = steps === 'counted' && ownRow(message.parts, run.indices, chatPrefs.groupChanges) ? undefined : steps}
      {@const lastAt = run.indices.at(-1) ?? -1}
      {@const tail = message.parts[lastAt]}
      {@const thinkingLive = message.state === 'streaming' && lastAt === message.parts.length - 1 && tail?.type === 'thinking' && tail.finishedAt == null && !live.now}
      {@const hosted = changes && run.indices.includes(changes.at) ? changes.line : undefined}
      <!-- Between two sentences of a turn at work, thoughts alone are not worth a line. -->
      {#if shows === 'counted' ? activity.some(part => part.type !== 'thinking') : activityShown(activity, thinkingLive)}
      <div class="part" data-kind={activity.every((part) => part.type === 'thinking') ? 'thinking' : 'tool'}>
        {@render group(activity, shows, 0, compactions, thinkingLive, hosted)}
      </div>
      <!-- Laid flat, a run has no line of its own to carry them. -->
      {#if shows === 'flat'}{@render divide(compactions)}{/if}
      {:else}
        {@render divide(compactions)}
        {#if hosted}<div class="part" data-kind="tool">{@render hosted(false)}</div>{/if}
      {/if}
    {:else if message.parts[run.index]}
    {@const index = run.index}
    {@const part = message.parts[run.index]!}
    {@const sliced = slice && index === from ? slice : undefined}
    {@const whole = part.type === 'text' ? shownTextOf(message, part) : ''}
    {@const shownText = sliced ? sliceText(whole, sliced) : whole}
    {@const open = !sliced || sliced.end === undefined}
    {@const answers = part.type === 'text' && part.text === late && index !== caretAt}
    {@const narrated = part.type === 'text' && index < lastStepAt && !answers}
    {@const plain = narrated || (part.type === 'text' && message.role === 'assistant' && message.state === 'streaming' && !answers)}
    {#if (part.type !== 'text' || shownText.trim().length > 0) && !(asking && part.type === 'question' && questionDocked(store, part))}
    <!-- A later step confirms narration without replacing the paragraphs already on screen. -->
    <div class="part" class:plain data-kind={part.type} data-testid={narrated ? 'narration' : undefined}>
      {#if part.type === 'text'}
        {@const proof = part.proof && !sliced ? readProof(shownText) : null}
        {#if part.proof && !sliced?.start}<ProofOutput {store} {threadId} source={part.proofSource} />{/if}
        {#if message.role === 'system'}
          <div class="system-event" data-testid="message-system" role="note" aria-label={strings.chat.system}>
            <Activity size={14} strokeWidth={1.75} aria-hidden="true" />
            <div class="system-copy"><Prose text={keptText(shownText)} {store} {threadId} /></div>
          </div>
        {:else if proof}
          <CommandProof {proof} {store} {threadId} {views} />
        {:else if !sliced && writtenPlan(shownText) && !(index === caretAt && part.complete !== true)}
          {@render plan(shownText)}
        {:else}
        <Prose text={shownText} revision={textRevision(part)} live={open && index === caretAt && part.complete !== true} bubble={plain ? 'plain' : message.role === 'assistant'}
          joined={sliced ? joins(sliced) : undefined} headed={!!sliced?.head} anchor={sliced && reveal ? toHeading(index, whole) : undefined}
          typing={open && !compacting && latestInTurn && !toolRunning && message.role === 'assistant' && store.connectionShown === 'ready' && store.openThread?.status === 'running' && index === message.parts.length - 1 && index === caretAt && part.complete !== true} {store} {threadId}
          views={message.role === 'assistant' ? views : undefined} />
        {/if}
        {#if part.omitted && open}<p class="omitted" data-testid="text-omitted">{fill(strings.chat.textOmitted, { count: count(part.omitted) })}</p>{/if}

      {:else if (part.type === 'file' || part.type === 'artifact') && part.gone}
        {#if part.type === 'file' || !part.windowCapture}<GoneFile name={part.name} mimeType={part.mimeType} />{/if}
      {:else if part.type === 'artifact' && part.view}
        <InlineView {part} {store} {threadId} messageId={message.id} partIndex={wholePart(message, index)} />
      {:else if part.type === 'file' || (part.type === 'artifact' && !part.windowCapture)}
        <ChatFile file={part} {store} {threadId} messageId={message.id} partIndex={wholePart(message, index)} />
      {:else if part.type === 'tool' && planOf(part.name, part.input) !== null}
        {@render plan(planOf(part.name, part.input) ?? '')}
      {:else if part.type === 'question' && part.async === true && (part.answer ?? null) === null && store.pendingQuestions.some((q) => q.id === part.questionId)}
        <!-- Waiting at the top of the composer: here only a line that brings it up. -->
        <button type="button" class="ghost docked-question" data-testid="question-docked" title={strings.chat.questionOpen} onclick={() => showDecision(part.questionId)}>
          {#if part.setting?.kind === 'bot'}<Bot size={15} strokeWidth={1.75} />{:else if part.setting}<Settings2 size={15} strokeWidth={1.75} />{:else if part.agentSetting}<Bot size={15} strokeWidth={1.75} />{:else if part.decision}<Scale size={15} strokeWidth={1.75} />{:else if part.mailAccess}<Mail size={15} strokeWidth={1.75} />{:else}<MessageCircleQuestionMark size={15} strokeWidth={1.75} />{/if}
          <span class="docked-text ui-label">{strings.chat.questionHeading}</span>
          <span class="waiting-mark" role="img" aria-label={strings.chat.questionDocked}></span>
        </button>
      {:else if part.type === 'question' && part.agentSetting}
        <AgentSettingCard
          {store}
          threadId={message.threadId}
          questionId={part.questionId}
          text={part.text}
          setting={part.agentSetting}
          answer={part.answer ?? null}
          pending={store.pendingQuestions.some((q) => q.id === part.questionId)}
          respond={(optionId) => store.answerQuestion(message.threadId, part.questionId, [optionId])}
        />
      {:else if part.type === 'question' && part.decision}
        <DecisionCard
          {store}
          threadId={message.threadId}
          questionId={part.questionId}
          text={part.text}
          decision={part.decision}
          answer={part.answer ?? null}
          withdrawn={part.withdrawn === true}
          pending={store.pendingQuestions.some((q) => q.id === part.questionId)}
          respond={(optionId) => store.answerQuestion(message.threadId, part.questionId, [optionId])}
        />
      {:else if part.type === 'question' && part.mailAccess}
        <MailAccessCard
          {store}
          ask={part.mailAccess}
          answer={part.answer ?? null}
          pending={store.pendingQuestions.some((q) => q.id === part.questionId)}
          respond={(optionId) => store.answerQuestion(message.threadId, part.questionId, [optionId])}
        />
      {:else if part.type === 'question' && part.setting?.kind === 'bot'}
        <BotRequestCard
          {store}
          threadId={message.threadId}
          questionId={part.questionId}
          setting={part.setting}
          answer={part.answer ?? null}
          pending={store.pendingQuestions.some((q) => q.id === part.questionId)}
          respond={(optionId) => store.answerQuestion(message.threadId, part.questionId, [optionId])}
        />
      {:else if part.type === 'question' && part.setting && part.setting.kind !== 'bot'}
        <SettingRequestCard
          {store}
          text={part.text}
          setting={part.setting}
          answer={part.answer ?? null}
          pending={store.pendingQuestions.some((q) => q.id === part.questionId)}
          respond={(optionId) => store.answerQuestion(message.threadId, part.questionId, [optionId])}
        />
      {:else if part.type === 'question'}
        {@const asked = store.pendingQuestions.find((q) => q.id === part.questionId)}
        {@const reply = replyOf(store, part.questionId)}
        <Deferred part={parts.QuestionCard}>{#snippet children(QuestionCard)}<QuestionCard
          text={part.text}
          options={part.options}
          allowText={part.allowText}
          multiple={part.multiple}
          async={part.async === true}
          answer={part.answer ?? null}
          withdrawn={part.withdrawn === true}
          pending={asked !== undefined}
          bind:picked={() => repliesOf(store).picks[part.questionId] ?? [], (ids) => (repliesOf(store).picks[part.questionId] = ids)}
          replying={reply.replying}
          drafted={reply.drafted}
          submit={() => asked !== undefined && sendAnswer(store, asked)}
          skip={() => store.skipQuestion(message.threadId, part.questionId)}
          onwrite={() => writeAnswer(store, part.questionId)}
          page={part.open?.url}
          onopen={() => openQuestionPage(store, message.threadId, part.questionId)}
        >{#snippet explains(text)}<Prose {text} {store} threadId={message.threadId} />{/snippet}</QuestionCard>{/snippet}</Deferred>
      {:else if part.type === 'secret_request'}
        <Deferred part={parts.SecretCard}>{#snippet children(SecretCard)}<SecretCard {store} threadId={message.threadId} {part} />{/snippet}</Deferred>
      {:else if part.type === 'council' || part.type === 'debate'}
        <!-- Drawn wherever the build holds the Council (every build today, lib/council-entry.ts). -->
        <Deferred part={parts.CouncilCard}>{#snippet children(CouncilCard)}<CouncilCard {store} threadId={message.threadId} {part} />{/snippet}</Deferred>
      {:else if part.type === 'compaction'}
        {@render compaction(part)}
      {:else if part.type === 'hook'}
        <!-- The user's own hook ended the turn: a line of the timeline, not an error. -->
        {@const label = part.outcome === 'blocked' ? strings.chat.hookBlocked : strings.chat.hookStopped}
        <p class="hook" data-testid="hook-part" data-outcome={part.outcome}>
          <FishingHook size={14} strokeWidth={1.75} />
          <span class="text">{part.message.trim() ? fill(strings.chat.hookSays, { label, message: part.message.trim() }) : label}</span>
          <span class="event">{part.event}</span>
        </p>
      {:else if part.type === 'notice'}
        <!-- The agent warned and went on: a notice of the timeline, not a failure of the turn. -->
        <AgentNoticeLine notice={part.notice} detail={part.detail} {nameModel} />
      {:else if part.type === 'window_capture'}
        <WindowCard {part} {store} threadId={message.threadId} messageId={message.id} />
      {:else if part.type === 'window_consent'}
        <WindowCard {store} threadId={message.threadId} agent={agentName ?? (execution ? providerName(store, execution.providerId) : strings.windows.consent.anAgent)} {part} />
      {:else if part.type === 'error'}
        {@const account = store.owner ? signedOut : null}
        <TurnErrorCard {store} message={keptText(part.message)} call={failedCall(message)} reconnect={account ? () => store.openConnect(account.providerId, account.id) : undefined}
          resume={!account && resumable?.turnId === message.turnId ? resumable : null} />
      {/if}
    </div>
    {/if}
    {/if}
  {/each}
  {#if live.now}<div class="part" data-kind="now"><LiveWorkBlock work={live} now={live.now} {store} {threadId} {message} {group} /></div>{/if}
  {#if choices.length}<div class="part" data-kind="choices"><UnaskedChoices {choices} onpick={composes() ? takeOther : undefined} /></div>{/if}
</div>

<style>
  /* On the same 4 px rest as the parts it names. */
  .model-attribution { display: flex; align-items: center; gap: 6px; color: var(--instrument-meta); font-size: var(--instrument-meta-size); margin-bottom: calc(var(--chat-block-gap) - var(--chat-part-gap)); padding-left: var(--activity-padding); opacity: 0; transition: opacity var(--dur-2); }
  /* Read on demand, as a message's time and buttons are. */
  :global(.message:hover) .model-attribution, :global(.message:focus-within) .model-attribution { opacity: 1; }
  .model-attribution.bot { gap: 8px; opacity: 1; color: var(--instrument-ink); }
  .face { display: inline-flex; flex: none; }
  @media (hover: none) { .model-attribution { opacity: 1; } }
  .part.plain { color: var(--color-muted-foreground); }
  .stale .part[data-kind='text'] { color: var(--color-muted-foreground); }
  .stale .part[data-kind='text'] :global(.prose) { animation: away-history 0s var(--dur-away) forwards; }
  @keyframes away-history { to { font-size: var(--text-sm); line-height: 1.5; } }
  .system-event { display: flex; align-items: flex-start; gap: 8px; color: var(--color-muted-foreground); }
  .system-event > :global(svg) { flex: none; margin-top: 3px; color: var(--color-subtle); }
  .system-copy { min-width: 0; }
  .system-copy :global(.prose) { font-size: var(--text-sm); line-height: 1.5; }

  /* A 4 px rest on the left so an answer does not kiss the column's edge. */
  /* Text, a tool run, its result and a decision are blocks of one answer: one
     gap between any two of them, so no pair reads as closer than another. */
  .parts {
    display: flex;
    flex-direction: column;
    gap: var(--chat-block-gap);
    padding-left: var(--activity-padding);
    max-width: 100%;
  }

  .part {
    min-width: 0;
  }

  /* What the turn is at goes on from the count of its steps: the gap of two steps, not of two blocks. */
  .part[data-kind='tool'] + .part[data-kind='now'] { margin-top: calc(var(--chat-part-gap) - var(--chat-block-gap)); }

  /* An answer is read at its own measure; cards keep the whole column. */
  .part[data-kind='text'] {
    max-width: var(--prose);
  }

  /* One that places pages gives each its column and keeps the measure on its text (Prose). */
  .part[data-kind='text']:has(> :global(.flow)) {
    max-width: none;
  }


  .omitted { margin-top: 4px; font-size: var(--text-sm); color: var(--color-muted-foreground); }

  /* A compaction is a divider between what the agent still holds and what it let go. */
  .compaction {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: var(--text-sm);
    color: var(--color-muted-foreground);
  }

  .compaction .rule {
    flex: 1;
    min-width: 12px;
    height: 1px;
    background: var(--color-border);
  }

  /* On a narrow column the line wraps between its rules rather than push the timeline sideways. */
  .compaction .label {
    flex: 0 1 auto;
    min-width: 0;
    text-align: center;
  }

  /* A question waiting in the dock: one line like a tool call, the live colour on its mark. */
  .docked-question { display: flex; align-items: center; gap: var(--activity-gap); width: 100%; min-height: var(--control); height: auto; padding: var(--activity-padding); border-radius: var(--radius-sm); font-size: var(--text-sm); color: var(--color-muted-foreground); justify-content: flex-start; text-align: left; }
  .docked-question:hover:not(:disabled) { background: var(--color-surface-2); color: var(--color-foreground); }
  .docked-question :global(svg) { flex: none; width: var(--activity-glyph); color: var(--color-live); }
  .docked-text { flex: 0 1 auto; min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; color: var(--color-foreground); }
  .waiting-mark { flex: none; width: 6px; height: 6px; border-radius: var(--radius-full); background: var(--color-live); }

  /* One muted line, the words wrapping under their own start, the event name last and quieter. */
  .hook {
    display: flex;
    align-items: baseline;
    flex-wrap: wrap;
    gap: 2px 8px;
    margin: 0;
    padding: 2px 0;
    font-size: var(--text-sm);
    line-height: 1.5;
    color: var(--color-muted-foreground);
  }

  .hook :global(svg) {
    flex: none;
    align-self: flex-start;
    margin-top: 3px;
  }

  .hook .text {
    flex: 1 1 16em;
    min-width: 0;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }

  .hook .event {
    flex: none;
    font-size: var(--text-sm);
    color: var(--color-muted-foreground);
  }
</style>
