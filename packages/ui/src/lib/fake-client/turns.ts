/** The turn engine: start, stream and stop a turn, the way the echo driver answers. */
import { contextTokens, effectiveCompaction, previewPrompt, RpcErrorCode, threadActive, turnIsNews, type AgentLetter, type Attachment, type Message, type MessagePart, type PreviewReference, type Thread, type ThreadId, type Turn, type TurnInFlightData, type TurnSwitch, type Usage, selectionDiffers, statedSelection } from '@boite/contracts';
import { decodedBytes } from '../attachments';
import { RpcFailure } from '../client';
import { DIFF_NEW, DIFF_OLD, DIFF_PATH, DOC_TEXT, DOC_TITLE, IMAGE_BASE64, ASYNC_QUESTION_OPTIONS, ASYNC_QUESTION_TEXT, SETTING_MARKERS, SPAWN_MARKER, AGENT_SETTING_MARKER, AGENT_SETTING_REASON, AGENT_MODEL_MARKER, AGENT_MODEL_REASON } from './conversation';
import { requestAgentSetting } from './agent-settings';
import { FAKE_CONTEXT_FLOOR, FAKE_CONTEXT_PER_TURN, FAKE_CONTEXT_WINDOW } from './providers';
import { addUsage, chunkText, ECHO_COMMANDS, emptyUsage, SHOUT, toSummary } from './shared';
import { pauseActivity } from './activity';
import { askPermission, askQuestion, askAsync, requestSetting } from './requests';
import { backgroundShell, streamToolInput, runTool, documentTool, spawnProcess, toolBurst } from './turn-tools';
import { delegationConfig, pumpDelegation } from './delegation';
import { applyWaitingMove } from './thread-move';
import { applyFakeMachineMove, assertFakeMachineWritable, cancelFakeMachineMoveForInput } from './thread-machine-move';
import { applyWaitingDone } from './agent-done';
import { applyWaitingNewSession } from './new-session';
import { sweepMergedPrFixtures } from './merged-pr-archive';
import { autoTitle } from './titles';
import { resumedAccountSession } from './account-sessions';
import type { FakeContext } from './context';
import { fakeJobWakesPrompted } from './job-wakes';

export async function stopTurn(ctx: FakeContext, threadId: ThreadId): Promise<boolean> {
  pauseActivity(ctx, ctx.thread(threadId));
  const running = ctx.inFlight.get(threadId);
  let stopped = running !== undefined;
  const thread = ctx.thread(threadId);
  const held = thread.turns.find(turn => turn.status === 'queued' && turn.queueHold);
  if (held) {
    Object.assign(held, { status: 'stopped', queueHold: null, finishedAt: ctx.now() });
    thread.status = 'idle';
    ctx.scheduler.queued = ctx.scheduler.queued.filter(entry => entry.turnId !== held.id);
    ctx.emit('scheduler.updated', structuredClone(ctx.scheduler));
    ctx.emit('turn.finished', structuredClone(held));
    ctx.touch(thread);
    applyFakeMachineMove(ctx, thread);
    stopped = true;
  }
  if (running) running.cancelled = true;
  for (const [requestId, pending] of [...ctx.pendingPermissions]) {
    if (pending.request.threadId !== threadId) continue;
    stopped = true;
    ctx.pendingPermissions.delete(requestId);
    // As the core: a stop is no answer of the user's, the card reads Not answered.
    pending.resolve('deny', true);
  }
  for (const [questionId, pending] of [...ctx.pendingQuestions]) {
    if (pending.request.threadId !== threadId || pending.request.async === true) continue;
    stopped = true;
    ctx.pendingQuestions.delete(questionId);
    pending.resolve(null);
  }
  await running?.done;
  return stopped;
}

export function startTurn(ctx: FakeContext, threadId: ThreadId, prompt: string, attachments: Attachment[] = [], operation?: FakeOperation, activityKind?: 'goal' | 'loop', queuedTurn?: Turn, previewReferences: PreviewReference[] = [], automatic = false, label?: string, choice?: Pick<Thread, 'model' | 'effort' | 'speed'>): Turn {
  // The real transport serializes Svelte proxies before they reach the core.
  previewReferences = JSON.parse(JSON.stringify(previewReferences)) as PreviewReference[];
  const thread = ctx.thread(threadId);
  assertFakeMachineWritable(thread);
  const refusal = refuseTurn(ctx, thread, queuedTurn);
  if (refusal) throw refusal;
  if (!automatic && !operation) { cancelFakeMachineMoveForInput(ctx, thread); fakeJobWakesPrompted(ctx, threadId); }
  // The agent names what it takes on its first turn, the way the echo driver
  // does: the list is the agent's, so it only exists once one has run.
  if (thread.commands.length === 0) {
    thread.commands = structuredClone(ECHO_COMMANDS);
    ctx.emitToThread(threadId, 'thread.commands', {
      threadId,
      commands: structuredClone(thread.commands)
    });
  }

  const at = ctx.now();
  // As the core: the first message after a move carries the note, unless it is a compact or a slash command.
  const moved = operation === 'compact' || prompt.trimStart().startsWith('/') ? undefined : thread.moveNote ?? undefined;
  if (moved) thread.moveNote = null;
  const execution = { ...turnExecution(thread, operation, automatic), ...choice, ...(choice ? { frozenSelection: true as const } : {}) };
  const turn: Turn = queuedTurn ?? {
    id: `turn-${++ctx.seq}`, threadId, status: 'running', queuedAt: at,
    startedAt: at, finishedAt: null, usage: null, error: null, execution
  };
  // As the core: the turn says what changed since the transcript last stated a selection (`Turn.switched`).
  const switched = turnSwitch(ctx, thread, queuedTurn?.execution ?? execution, turn.id);
  if (queuedTurn) Object.assign(turn, { status: 'running', startedAt: at, execution: queuedTurn.execution ?? execution, queueHold: null });
  else thread.turns.push(turn);
  if (switched) turn.switched = switched;

  const user: Message = {
    id: `m-${++ctx.seq}`,
    threadId,
    turnId: turn.id,
    // A compaction the fake core opened by itself is Boite's message, as the core's is.
    role: automatic || operation === 'compact' || operation === 'pull-request' || operation === 'resume' || operation === 'background' ? 'system' : 'user',
    // The images ride after the text, the order the core journals them in.
    parts: [
      userPart(thread, prompt, previewReferences, automatic, activityKind, moved, label, operation),
      ...attachments.map(attachmentPart)
    ],
    state: 'complete',
    createdAt: at
  };
  if (!activityKind && !operation && thread.activity) resumeFromUserPrompt(ctx, thread, prompt);
  if (!queuedTurn || !thread.messages.some(message => message.turnId === turn.id && message.role === 'user')) {
    thread.messages.push(user);
    ctx.emitToThread(threadId, 'message.started', structuredClone(user));
    ctx.emitToThread(threadId, 'message.completed', { threadId, messageId: user.id, state: 'complete' });
  }

  thread.status = 'running';
  // As the core's lifecycle: new work takes back the Done its agent asked for while it was unread.
  thread.agentDoneAt = null;
  if (thread.recovery) {
    thread.recovery = null;
    thread.retry = null;
  }
  thread.progress = { turnId: turn.id, phase: 'starting', detail: null, at };
  thread.sessionId = thread.sessionId ?? `sess-${turn.id}`;
  ctx.touch(thread);
  ctx.emit('turn.started', structuredClone(turn));
  if (!operation) autoTitle(ctx, thread);
  pushScheduler(ctx, turn, 'running');

  const record = { cancelled: false, done: Promise.resolve() };
  record.done = stream(ctx, thread, turn, prompt, record, attachments, (moved?.note ?? '') + previewPrompt(prompt, previewReferences));
  ctx.inFlight.set(threadId, record);

  return structuredClone(turn);
}

function refuseTurn(ctx: FakeContext, thread: Thread, queuedTurn?: Turn): RpcFailure | null {
  const threadId = thread.id;
  if (thread.archived) {
    return new RpcFailure({ code: RpcErrorCode.Refused, message: 'cannot start a turn on an archived thread', data: { threadId } });
  }
  if (thread.parentThreadId && ctx.thread(thread.parentThreadId).archived) {
    return new RpcFailure({ code: RpcErrorCode.Refused, message: 'cannot start a turn while its parent is archived; restore the parent first', data: { threadId } });
  }
  if ((!queuedTurn && threadActive(thread.status)) || (queuedTurn && (thread.status !== 'queued' || queuedTurn.status !== 'queued')) || ctx.inFlight.has(threadId)) {
    const data: TurnInFlightData = { threadId, reason: 'turn-in-flight', thread: structuredClone(toSummary(thread)) };
    return new RpcFailure({ code: RpcErrorCode.Refused, message: 'this thread already has an in-flight turn', data });
  }
  return null;
}

/**
 * The operations the fake core opens by itself: a compaction, a delegated
 * child's turn, a persistent agent's wakes and a BoiteOS job's end, labelled in its conversation.
 */
type FakeOperation = 'compact' | 'delegation' | 'routine' | 'event' | 'pull-request' | 'resume' | 'background';

/**
 * The core's `threads/switch-notice.ts`: the difference from the last turn
 * that started, with the fixture's whole messages the target session missed.
 */
function turnSwitch(ctx: FakeContext, thread: Thread, execution: NonNullable<Turn['execution']>, turnId: string): TurnSwitch | undefined {
  if (execution.operation === 'keepalive') return undefined;
  let before: Turn | undefined;
  for (const turn of thread.turns) {
    if (turn.id === turnId || turn.startedAt === null || !turn.execution || turn.execution.operation === 'keepalive') continue;
    if (!before || turn.startedAt >= before.startedAt!) before = turn;
  }
  if (!before?.execution) return undefined;
  const from = statedSelection(before.execution), to = statedSelection(execution);
  if (!selectionDiffers(from, to)) return undefined;
  const label = (id: string): string => ctx.accounts.find(account => account.id === id)?.label ?? '';
  const resumed = resumedAccountSession(thread, to.accountId, execution.sessionId);
  const after = resumed ? thread.turns.findIndex(turn => turn.id === resumed.after) : -1;
  const missed = new Set(thread.turns.slice(after + 1).map(turn => turn.id));
  const history = thread.messages.filter(message => message.turnId !== turnId && missed.has(message.turnId));
  const chars = history.reduce((sum, message) => sum + message.parts.reduce((size, part) => size + (part.type === 'text' ? part.text.length : 0), 0), 0);
  return {
    from: { ...from, account: label(from.accountId) }, to: { ...to, account: label(to.accountId) },
    ...(from.accountId !== to.accountId ? { handover: { session: resumed ? 'resumed' : 'fresh', full: history.length, cut: 0, omitted: 0, chars } } : {}),
  };
}

function turnExecution(thread: Thread, operation: FakeOperation | undefined, automatic: boolean): NonNullable<Turn['execution']> {
  return {
    providerId: thread.providerId, accountId: thread.accountId, model: thread.model,
    effort: thread.effort, speed: thread.speed ?? null, permissionMode: thread.permissionMode, sessionId: thread.sessionId,
    sessionGeneration: thread.sessionGeneration ?? 0, selectionVersion: thread.selectionVersion ?? 0,
    ...(operation ? { operation } : {}),
    ...(automatic ? { automatic: true as const } : {}),
  };
}

function userPart(thread: Thread, prompt: string, previewReferences: PreviewReference[], automatic: boolean, activityKind: 'goal' | 'loop' | undefined, moved: Thread['moveNote'] | undefined, label?: string, operation?: FakeOperation): MessagePart {
  const part: Extract<MessagePart, { type: 'text' }> = {
    type: 'text',
    text: activityKind ? activityPrompt(thread, activityKind, prompt) : previewPrompt(prompt, previewReferences),
  };
  if (automatic) part.displayText = 'Automatic compaction';
  else if (operation === 'compact') part.displayText = 'Compact context';
  if (label) part.displayText = label;
  if (previewReferences.length) {
    part.displayText = prompt;
    part.previewReferences = structuredClone(previewReferences);
  }
  if (activityKind) part.activity = { kind: activityKind, iteration: (thread.activity?.[activityKind]?.iterations ?? 0) + 1 };
  if (moved) part.moved = structuredClone(moved);
  return part;
}

/** The core's `activity.ts`: a loop's turn keeps its cadence, as `activity-prompt.ts` `loopCommand` writes it. */
function activityPrompt(thread: Thread, kind: 'goal' | 'loop', prompt: string): string {
  const loop = kind === 'loop' ? thread.activity?.loop : null;
  const ms = loop?.intervalMs ?? 0;
  const cadence = !loop ? null : ms > 0 ? ms % 3_600_000 === 0 ? `${ms / 3_600_000}h` : ms % 60_000 === 0 ? `${ms / 60_000}m` : `${ms / 1000}s`
    : loop.maxIterations ? `${loop.maxIterations}x` : null;
  const command = kind === 'goal' && thread.activity?.goal?.review ? 'goal-reviewed' : kind;
  return cadence ? `/${command} ${cadence} ${prompt}` : `/${command} ${prompt}`;
}

function attachmentPart(attachment: Attachment): MessagePart {
  return attachment.kind === 'file'
    ? { type: 'file', mimeType: attachment.mimeType, data: attachment.data, name: attachment.name }
    : { type: 'image', mimeType: attachment.mimeType, data: attachment.data, alt: attachment.name };
}

function resumeFromUserPrompt(ctx: FakeContext, thread: Thread, prompt: string): void {
  const activity = thread.activity!;
  if (activity.tasks.length && activity.tasks.every(task => task.status === 'completed')) activity.tasksDismissed = true;
  if (activity.goal?.status === 'complete') activity.goal.dismissed = true;
  // The user's answer resumes a blocked goal once this turn ends; a native command is no answer.
  const goal = activity.goal;
  if (goal?.status === 'paused' && goal.blocked && !/^\s*\/[\w:-]+(?:\s|$)/.test(prompt)) { goal.status = 'active'; goal.error = null; delete goal.blocked; }
  ctx.publishActivity(thread);
}

async function stream(
  ctx: FakeContext,
  thread: Thread,
  turn: Turn,
  prompt: string,
  record: StreamRecord,
  attachments: Attachment[] = [],
  modelPrompt: string = prompt
): Promise<void> {
  const compactAfter = Math.max(1, Math.floor((contextTokens(thread.context) ?? FAKE_CONTEXT_FLOOR) / 4));
  const message: Message = {
    id: `m-${++ctx.seq}`,
    threadId: thread.id,
    turnId: turn.id,
    role: 'assistant',
    parts: [{ type: 'thinking', text: '', startedAt: ctx.now(), finishedAt: null }],
    state: 'streaming',
    createdAt: ctx.now()
  };
  thread.messages.push(message);
  ctx.emitToThread(thread.id, 'message.started', structuredClone(message));

  // The reasoning first, in two deltas, the way a provider streams a thinking block.
  const reasoning = `thinking about: ${modelPrompt}`;
  for (const piece of chunkText(reasoning, 2, ctx.chunkSize)) {
    if (record.cancelled || piece.length === 0) break;
    await ctx.pause();
    const part = message.parts[0];
    if (part && part.type === 'thinking') part.text += piece;
    ctx.emitToThread(thread.id, 'message.delta', {
      threadId: thread.id,
      messageId: message.id,
      partIndex: 0,
      text: piece
    });
  }

  finishThinking(ctx, thread, message);
  const textIndex = message.parts.length;
  message.parts.push({ type: 'text', text: '' });
  ctx.emitToThread(thread.id, 'message.part', {
    threadId: thread.id,
    messageId: message.id,
    partIndex: textIndex,
    part: { type: 'text', text: '' }
  });

  const reply = echoReply(prompt, modelPrompt, attachments);

  for (const piece of chunkText(reply, 5, ctx.chunkSize)) {
    if (record.cancelled) break;
    await ctx.pause();
    const part = message.parts[textIndex];
    if (part && part.type === 'text') part.text += piece;
    ctx.emitToThread(thread.id, 'message.delta', {
      threadId: thread.id,
      messageId: message.id,
      partIndex: textIndex,
      text: piece
    });
  }

  for (const marker of TURN_MARKERS) {
    if (record.cancelled || !marker.matches(prompt)) continue;
    const pending = marker.run(ctx, thread, turn, message, record, prompt);
    // Cards are synchronous; only tools and blocking requests yield between markers.
    if (pending) await pending;
  }
  const spawn = SPAWN_MARKER.exec(prompt);
  if (!record.cancelled && spawn && spawn[1]) {
    await spawnProcess(ctx, thread, spawn[1]);
  }
  await sleepFor(prompt, record);

  appendSteering(ctx, thread, message, record);

  finishTurn(ctx, thread, turn, message, prompt, modelPrompt, compactAfter, record);
}

type StreamRecord = { cancelled: boolean; steered?: { prompt: string; attachments: Attachment[] }[] };

/**
 * `[sleep:<ms>]`, as in the echo driver: the turn stays running that long, each directive adding its time, and Stop
 * ends the wait at once. A test holds a turn under way with it, then ends it when it chooses.
 */
async function sleepFor(prompt: string, record: StreamRecord): Promise<void> {
  const total = [...prompt.matchAll(/\[sleep:(\d+)\]/g)].reduce((sum, match) => sum + Number(match[1]), 0);
  const end = Date.now() + total;
  while (!record.cancelled && Date.now() < end) await new Promise(resolve => setTimeout(resolve, Math.min(50, end - Date.now())));
}
type TurnMarker = {
  matches: (prompt: string) => boolean;
  run: (ctx: FakeContext, thread: Thread, turn: Turn, message: Message, record: StreamRecord, prompt: string) => Promise<void> | void;
};
const PERMISSION_FILE = /\[permission-file:([^\]|]+)\]/;

// Marker order matches the echo driver, including settings before tools.
const TURN_MARKERS: TurnMarker[] = [
  { matches: prompt => prompt.includes('[permission]'), run: (ctx, thread, turn, message) => askPermission(ctx, thread, turn, message) },
  // As the echo agent's: a read of that file, whose card offers its folder.
  { matches: prompt => PERMISSION_FILE.test(prompt), run: (ctx, thread, turn, message, _record, prompt) => askPermission(ctx, thread, turn, message, PERMISSION_FILE.exec(prompt)?.[1]) },
  { matches: prompt => /\bquestion\b/.test(prompt), run: (ctx, thread, turn, message) => askQuestion(ctx, thread, turn, message) },
  { matches: prompt => prompt.includes('[ask]'), run: (ctx, thread, turn, message) => { askAsync(ctx, thread, turn, message, ASYNC_QUESTION_TEXT, ASYNC_QUESTION_OPTIONS, false); } },
  ...SETTING_MARKERS.map(([marker, params]): TurnMarker => ({
    matches: prompt => prompt.includes(marker),
    run: (ctx, thread, turn) => {
      try { requestSetting(ctx, thread, turn, { threadId: thread.id, ...params }); } catch { /* already set, or already asked */ }
    },
  })),
  { matches: prompt => prompt.includes(AGENT_SETTING_MARKER), run: (ctx, thread, turn) => {
    const agent = ctx.agents.liveProfiles()[0];
    const held = agent?.projectIds ?? [];
    const project = ctx.projects.find(p => p.id === thread.projectId && p.kind !== 'drafts' && !held.includes(p.id))
      ?? ctx.projects.find(p => p.kind !== 'drafts' && !held.includes(p.id));
    if (agent && project) {
      try {
        requestAgentSetting(ctx, thread, turn, { threadId: thread.id, agent: agent.id, key: 'projects', value: { add: [project.id] }, reason: AGENT_SETTING_REASON.replace('{name}', agent.name) });
      } catch { /* already entrusted, or already asked */ }
    }
  } },
  { matches: prompt => prompt.includes(AGENT_MODEL_MARKER), run: (ctx, thread, turn) => {
    const agent = ctx.agents.liveProfiles()[0];
    if (!agent) return;
    try {
      requestAgentSetting(ctx, thread, turn, { threadId: thread.id, agent: agent.id, key: 'model', value: 'opencode/default', reason: AGENT_MODEL_REASON });
    } catch { /* already on it, or already asked */ }
  } },
  // The fake's own: the four notices an agent sends beside a turn that goes on.
  { matches: prompt => prompt.includes('[notices]'), run: (ctx, thread, _turn, message) => integrityNotices(ctx, thread, message) },
  // The thread's model refused and another answered (Claude's refusal fallback), as the driver maps it.
  { matches: prompt => prompt.includes('[fallback]'), run: (ctx, thread, turn, message) => refusalFallback(ctx, thread, turn, message) },
  { matches: prompt => prompt.includes('[background]'), run: (ctx, thread, _turn, message) => backgroundShell(ctx, thread, message) },
  { matches: prompt => prompt.includes('[monitor]'), run: (ctx, thread, _turn, message) => backgroundShell(ctx, thread, message, 'monitor') },
  { matches: prompt => prompt.includes('[tool-stream]'), run: (ctx, thread, _turn, message) => streamToolInput(ctx, thread, message) },
  { matches: prompt => prompt.includes('[tool]'), run: (ctx, thread, _turn, message) => runTool(ctx, thread, message) },
  { matches: prompt => prompt.includes('[tools]'), run: (ctx, thread, _turn, message, record) => toolBurst(ctx, thread, message, record) },
  { matches: prompt => prompt.includes('[diff]'), run: (ctx, thread, _turn, message) => {
    // The edit lands in the working tree, so the file it names opens.
    ctx.files.set(DIFF_PATH, DIFF_NEW);
    return documentTool(ctx, thread, message, 'Edit', { file_path: DIFF_PATH }, 'edited 1 file', [
      { kind: 'diff', path: DIFF_PATH, oldText: DIFF_OLD, newText: DIFF_NEW }
    ]);
  } },
  { matches: prompt => prompt.includes('[doc]'), run: (ctx, thread, _turn, message) => documentTool(ctx, thread, message, 'Read', { file_path: DOC_TITLE }, `read ${DOC_TITLE}`, [
    { kind: 'markdown', title: DOC_TITLE, text: DOC_TEXT }
  ]) },
  { matches: prompt => prompt.includes('[image]'), run: (ctx, thread, _turn, message) => documentTool(ctx, thread, message, 'Screenshot', { region: 'window' }, 'captured the window', [
    { kind: 'image', mimeType: 'image/png', data: IMAGE_BASE64, alt: 'one pixel' }
  ]) },
];

/** The agent's notices, shaped as the Claude driver maps them (`drivers/claude/notices.ts`): three during the turn. */
const NOTICES: MessagePart[] = [
  { type: 'notice', notice: { kind: 'attachments_missing', missing: 1, sent: 3 }, detail: 'file_attachments_missing: message 0b7e44d1; file_9c2 (too_large)' },
  { type: 'notice', notice: { kind: 'instructions_large', chars: 52_400, limit: 40_000, files: 3 }, detail: 'instruction_size_warning: 52400 chars in 3 files, limit 40000; largest 41200' },
  { type: 'notice', notice: { kind: 'mirror_failed' }, detail: 'mirror_error: append timed out; project boite, session 5f1c2a90' },
];

/** The one the CLI writes as it exits, after the turn ended: a finished message of that turn, as the core writes it. */
const EXIT_NOTICE: MessagePart = { type: 'notice', notice: { kind: 'writes_lost', cause: 'disk_full', transcript: true }, detail: 'session_writes_lost: ENOSPC; lost transcript; sessions 5f1c2a90' };

function exitNotice(ctx: FakeContext, thread: Thread, turn: Turn): void {
  const message: Message = { id: `m-${++ctx.seq}`, threadId: thread.id, turnId: turn.id, role: 'system', parts: [structuredClone(EXIT_NOTICE)], state: 'complete', createdAt: ctx.now() };
  thread.messages.push(message);
  ctx.emitToThread(thread.id, 'message.started', structuredClone(message));
  ctx.emitToThread(thread.id, 'message.completed', { threadId: thread.id, messageId: message.id, state: 'complete' });
}

function integrityNotices(ctx: FakeContext, thread: Thread, message: Message): void {
  for (const notice of NOTICES) {
    const partIndex = message.parts.length;
    const part = structuredClone(notice);
    message.parts.push(part);
    ctx.emitToThread(thread.id, 'message.part', { threadId: thread.id, messageId: message.id, partIndex, part: structuredClone(part) });
  }
}

function refusalFallback(ctx: FakeContext, thread: Thread, turn: Turn, message: Message): void {
  const from = turn.execution?.model ?? thread.model ?? 'claude-fable-5-2';
  const part: MessagePart = { type: 'notice', notice: { kind: 'model_fallback', from, to: 'claude-opus-4-8' }, detail: `model_refusal_fallback: ${from} to claude-opus-4-8; category cyber` };
  const partIndex = message.parts.length;
  message.parts.push(part);
  ctx.emitToThread(thread.id, 'message.part', { threadId: thread.id, messageId: message.id, partIndex, part: structuredClone(part) });
}

function finishThinking(ctx: FakeContext, thread: Thread, message: Message): void {
  const thought = message.parts[0];
  if (thought?.type === 'thinking') {
    thought.finishedAt = ctx.now();
    ctx.emitToThread(thread.id, 'message.part', { threadId: thread.id, messageId: message.id, partIndex: 0, part: structuredClone(thought) });
  }
}

function echoReply(prompt: string, modelPrompt: string, attachments: Attachment[]): string {
  // `/shout <text>` comes back in capitals, the one command the fake acts on.
  const shouted = prompt.startsWith(`/${SHOUT} `) ? prompt.slice(SHOUT.length + 2) : null;
  const echoed = shouted === null ? modelPrompt : modelPrompt.slice(SHOUT.length + 2).toUpperCase();

  // An image is named back the way the echo driver names it, format and
  // weight first, then the prompt itself is echoed.
  return attachments
      .map(
        (attachment) =>
          `[${attachment.kind} ${attachment.mimeType}, ${decodedBytes(attachment.data)} bytes${attachment.name === null ? '' : `, ${attachment.name}`
          }] `
      )
      .join('') + echoed;
}

function appendSteering(ctx: FakeContext, thread: Thread, message: Message, record: StreamRecord): void {
  for (const input of record.steered ?? []) {
    if (record.cancelled) break;
    const partIndex = message.parts.length;
    const text = input.attachments.map(attachment => `[${attachment.kind} ${attachment.mimeType}] `).join('') + input.prompt;
    const part: MessagePart = { type: 'text', text };
    message.parts.push(part);
    ctx.emitToThread(thread.id, 'message.part', { threadId: thread.id, messageId: message.id, partIndex, part });
  }
}

function finishTurn(ctx: FakeContext, thread: Thread, turn: Turn, message: Message, prompt: string, modelPrompt: string, compactAfter: number, record: StreamRecord): void {
  // `[compact-unmeasured]`, as in the echo driver: a compaction whose agent names no size until its next request.
  const compacted = !record.cancelled && (prompt === '[compact]' || prompt === '[compact-unmeasured]');
  const measured = prompt !== '[compact-unmeasured]';
  if (compacted) {
    const part: MessagePart = { type: 'compaction', trigger: turn.execution?.automatic ? 'auto' : 'manual', preTokens: contextTokens(thread.context), postTokens: measured ? compactAfter : null };
    const partIndex = message.parts.length;
    message.parts.push(part);
    ctx.emitToThread(thread.id, 'message.part', { threadId: thread.id, messageId: message.id, partIndex, part });
  }
  message.state = 'complete';
  ctx.emitToThread(thread.id, 'message.completed', {
    threadId: thread.id,
    messageId: message.id,
    state: 'complete'
  });

  const usage: Usage = {
    inputTokens: Math.max(1, Math.ceil(modelPrompt.length / 4)),
    outputTokens: Math.max(1, Math.ceil(modelPrompt.length / 4)),
    cacheReadTokens: 0,
    cacheWriteTokens: 0,
    costUsdEquivalent: Math.round(modelPrompt.length * 0.02) / 1000,
    buckets: 1
  };
  turn.status = record.cancelled ? 'stopped' : 'done';
  turn.finishedAt = ctx.now();
  if (turn.status === 'done' && turn.execution?.operation !== 'compact' && turn.execution?.operation !== 'keepalive') {
    for (const task of thread.backgroundHistory ?? []) {
      if (task.state === 'running' && task.providerId === thread.providerId
        && task.sessionGeneration === (thread.sessionGeneration ?? 0)) task.checkpointTurnId = turn.id;
    }
  }
  turn.usage = usage;
  ctx.usage.set(thread.id, addUsage(ctx.usage.get(thread.id) ?? emptyUsage(), usage));
  ctx.finished.push({ at: turn.finishedAt, threadId: thread.id, title: thread.title, projectId: thread.projectId, providerId: thread.providerId, model: thread.model, usage });

  ctx.inFlight.delete(thread.id);
  thread.status = 'idle';
  thread.progress = null;
  // As the core's settlement: a compaction or a stop leaves the thread as read as it was.
  if (!thread.unread && turnIsNews(turn) && !ctx.bus.subscribed.has(thread.id)) {
    thread.unread = true;
    thread.firstUnreadMessageId = thread.messages.find(message => message.turnId === turn.id && message.role === 'assistant')?.id;
  }
  // The context meter grows with every turn, the way a real session's does.
  thread.context = compacted && !measured ? { tokens: 0, window: FAKE_CONTEXT_WINDOW, pending: true, at: ctx.now() } : {
    tokens: compacted ? compactAfter : (contextTokens(thread.context) ?? FAKE_CONTEXT_FLOOR) + FAKE_CONTEXT_PER_TURN + modelPrompt.length * 4,
    window: FAKE_CONTEXT_WINDOW,
    at: ctx.now()
  };
  ctx.touch(thread);
  ctx.emit('turn.finished', structuredClone(turn));
  pushScheduler(ctx, turn, 'finished');
  if (!record.cancelled && prompt.includes('[notices]')) exitNotice(ctx, thread, turn);
  // A move the agent asked for during the turn happens now, as the core's turn runner does.
  ctx.agentModels.finished(thread.id);
  applyFakeMachineMove(ctx, thread);
  applyWaitingMove(ctx, thread.id);
  // Then the Done its agent asked for, as the core's turn runner calls `agentDone.applyWaiting`.
  applyWaitingDone(ctx, thread.id);
  autoCompact(ctx, thread, turn);
  // A mochi's new conversation asked during the turn, as the core's turn runner calls `newSessions.applyWaiting`.
  applyWaitingNewSession(ctx, thread.id);
  finishDelegation(ctx, thread, turn, message, record);
  // A merge seen while the thread worked is asked about once it rests (the core waits `settleMs`; the fake does not).
  if (ctx.mergedPrAfterTurn.delete(thread.id)) queueMicrotask(() => { void sweepMergedPrFixtures(ctx, thread.id); });
}

function finishDelegation(ctx: FakeContext, thread: Thread, turn: Turn, message: Message, record: StreamRecord): void {
  if (turn.execution?.operation === 'delegation' && thread.parentThreadId) {
    const root = thread.parentThreadId;
    const text = message.parts.filter(part => part.type === 'text').map(part => part.text).join('\n').trim().slice(0, 4000);
    const config = delegationConfig(ctx, root);
    // As the core: a turn ended on its own background work leaves a checkpoint, its final result follows.
    const live = turn.status === 'done' ? thread.background ?? [] : [];
    if (!record.cancelled && config.enabled && !config.paused) {
      const letter: AgentLetter = {
        id: `letter-${++ctx.seq}`,
        origin: 'result',
        ...(live.length > 0 ? { checkpoint: true } : {}),
        from: { coreId: 'local', threadId: thread.id, title: thread.title, machine: 'Boite', resources: '', status: thread.status, mode: 'team' },
        to: { coreId: 'local', threadId: root },
        toTitle: ctx.thread(root).title,
        text,
        replyTo: null,
        createdAt: ctx.now(),
        expiresAt: Number.MAX_SAFE_INTEGER,
        status: 'received',
        error: null
      };
      ctx.delegationLetters.set(root, [...(ctx.delegationLetters.get(root) ?? []), letter]);
    }
    pumpDelegation(ctx, root);
    ctx.emit('delegation.changed', { threadId: root });
  }
}

function pushScheduler(ctx: FakeContext, turn: Turn, phase: 'running' | 'finished'): void {
  ctx.scheduler.queued = ctx.scheduler.queued.filter(entry => entry.turnId !== turn.id);
  if (phase === 'running') {
    ctx.scheduler.running = [
      ...ctx.scheduler.running,
      { turnId: turn.id, threadId: turn.threadId, startedAt: turn.startedAt ?? ctx.now() }
    ];
  } else {
    ctx.scheduler.running = ctx.scheduler.running.filter((r) => r.turnId !== turn.id);
  }
  ctx.emit('scheduler.updated', structuredClone(ctx.scheduler));
}

/** How long the fake core leaves a finished turn alone before it compacts, as `AUTO_COMPACT.settleMs` does. */
export const FAKE_AUTO_COMPACT_SETTLE_MS = 400;

/**
 * The `autoCompact` setting, for what a fake thread can show: it has no
 * prompt cache or native tool-boundary compaction. A reached token limit falls
 * back to the end of the turn regardless of moments; otherwise only `turn-end`
 * applies, still gated by a configured limit. A new turn keeps the timer idle.
 */
function autoCompact(ctx: FakeContext, thread: Thread, turn: Turn): void {
  // Checked when the turn ends and again when the timer fires, on the setting and the thread as they are then.
  const wanted = (now: Thread): boolean => {
    const rule = effectiveCompaction(ctx.settings, now).autoCompact;
    if (!rule) return false;
    const reachedLimit = rule.tokens !== null && (contextTokens(now.context) ?? 0) >= rule.tokens;
    if (!reachedLimit && !(rule.tokens === null && rule.moments.includes('turn-end'))) return false;
    return now.activity?.goal?.status !== 'active' && now.activity?.loop?.status !== 'active';
  };
  if (turn.status !== 'done' || turn.execution?.operation === 'compact' || !wanted(thread)) return;
  setTimeout(() => {
    // A closed client keeps its threads for a reconnection: nothing is added to them meanwhile.
    if (ctx.bus.state === 'closed') return;
    // The thread may be gone by now; a refused compaction leaves it as it was.
    try {
      const now = ctx.thread(thread.id);
      if (now.archived || now.status !== 'idle' || !now.sessionId || now.turns.at(-1)?.id !== turn.id || !wanted(now)) return;
      startTurn(ctx, thread.id, '[compact]', [], 'compact', undefined, undefined, [], true);
    } catch { /* see above */ }
  }, FAKE_AUTO_COMPACT_SETTLE_MS);
}
