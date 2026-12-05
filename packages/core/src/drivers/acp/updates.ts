/**
 * What the agent sends during a prompt, drawn on its turn: the message and
 * thought chunks, the tool calls, the usage and the plan, and the permission
 * requests and Antigravity's questions, answered by the user.
 */
import type {
  PermissionOption,
  PermissionOptionKind,
  RequestPermissionRequest,
  RequestPermissionResponse,
  SessionNotification,
} from '@agentclientprotocol/sdk/unstable';
import { antigravityLaunchKind, isAntigravityAccountUnavailable, isAntigravityQuestion } from '../antigravity.ts';
import { usdCostOf, type AcpTurn, type BetweenTurns } from './turn.ts';

type Update = SessionNotification['update'];
type Fields = Record<string, unknown>;

const TOOL_STATUSES = new Set(['pending', 'in_progress', 'completed', 'failed']);
const PLAN_STATUSES = new Set(['pending', 'in_progress', 'completed']);
const PLAN_PRIORITIES = new Set(['high', 'medium', 'low']);

function fields(value: unknown): Fields | null {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Fields) : null;
}

function isString(value: unknown): value is string {
  return typeof value === 'string';
}

/** An optional string as the schema reads one: anything else is left out. */
function optionalString(value: unknown): string | null | undefined {
  return isString(value) || value === null ? value : undefined;
}

/** The entries of a list that pass, the others skipped, as the schema's lists do. */
function entries<T>(value: unknown, keep: (entry: Fields) => T | null): T[] {
  if (!Array.isArray(value)) return [];
  const kept: T[] = [];
  for (const entry of value) {
    const record = fields(entry);
    const checked = record === null ? null : keep(record);
    if (checked !== null) kept.push(checked);
  }
  return kept;
}

/** A content block, with the fields Boite reads checked for the text and image kinds. */
function contentBlock(value: unknown): Fields | null {
  const block = fields(value);
  if (block === null || !isString(block['type'])) return null;
  if (block['type'] === 'text' && !isString(block['text'])) return null;
  if (block['type'] === 'image' && (!isString(block['data']) || !isString(block['mimeType']))) return null;
  return block;
}

function toolContent(entry: Fields): Fields | null {
  if (entry['type'] === 'diff') {
    if (!isString(entry['path']) || !isString(entry['newText'])) return null;
    return { ...entry, oldText: optionalString(entry['oldText']) };
  }
  if (entry['type'] === 'content') return contentBlock(entry['content']) === null ? null : entry;
  return isString(entry['type']) ? entry : null;
}

function toolFields(update: Fields, call: boolean): Fields | null {
  if (!isString(update['toolCallId'])) return null;
  if (call && !isString(update['title'])) return null;
  const content = update['content'];
  return {
    ...update,
    ...(call ? {} : { title: optionalString(update['title']) }),
    name: optionalString(update['name']),
    status: isString(update['status']) && TOOL_STATUSES.has(update['status']) ? update['status'] : undefined,
    content: call || Array.isArray(content) ? entries(content, toolContent) : undefined,
  };
}

function configOption(entry: Fields): Fields | null {
  if (!isString(entry['id']) || !isString(entry['name'])) return null;
  const base = { ...entry, category: optionalString(entry['category']) };
  if (entry['type'] === 'boolean') return typeof entry['currentValue'] === 'boolean' ? base : null;
  if (entry['type'] !== 'select' || !isString(entry['currentValue']) || !Array.isArray(entry['options'])) return null;
  const choice = (option: Fields): Fields | null => (isString(option['value']) && isString(option['name']) ? option : null);
  const grouped = entry['options'].length > 0 && fields(entry['options'][0])?.['group'] !== undefined;
  const options = grouped
    ? entries(entry['options'], (group) => (isString(group['group']) && isString(group['name']) ? { ...group, options: entries(group['options'], choice) } : null))
    : entries(entry['options'], choice);
  // A list that is neither all choices nor all groups is refused whole, as the schema does.
  if (options.length !== entry['options'].length) return null;
  return { ...base, options };
}

/**
 * The fields of one update that Boite reads, checked by hand: the SDK's own
 * parse of every `session/update` costs about fifteen times a `JSON.parse`
 * and runs twice per line. A required field that is missing or of the wrong
 * type drops the update; an optional one is left out; a list keeps the
 * entries that pass. Kinds Boite does not draw pass with their tag alone.
 */
function checkedUpdate(update: Fields): Fields | null {
  switch (update['sessionUpdate']) {
    case 'agent_message_chunk':
    case 'agent_thought_chunk':
    case 'user_message_chunk':
      return contentBlock(update['content']) === null ? null : update;
    case 'tool_call':
      return toolFields(update, true);
    case 'tool_call_update':
      return toolFields(update, false);
    case 'plan':
      return {
        ...update,
        entries: entries(update['entries'], (entry) =>
          isString(entry['content']) && isString(entry['status']) && PLAN_STATUSES.has(entry['status'])
          && isString(entry['priority']) && PLAN_PRIORITIES.has(entry['priority']) ? entry : null),
      };
    case 'available_commands_update':
      return {
        ...update,
        availableCommands: entries(update['availableCommands'], (command) => {
          if (!isString(command['name']) || !isString(command['description'])) return null;
          const input = fields(command['input']);
          return { ...command, input: input !== null && isString(input['hint']) ? input : undefined };
        }),
      };
    case 'current_mode_update':
      return isString(update['currentModeId']) ? update : null;
    case 'config_option_update':
      return { ...update, configOptions: entries(update['configOptions'], configOption) };
    case 'usage_update': {
      if (typeof update['used'] !== 'number' || typeof update['size'] !== 'number') return null;
      const cost = fields(update['cost']);
      return { ...update, cost: cost !== null && typeof cost['amount'] === 'number' && isString(cost['currency']) ? cost : undefined };
    }
    case 'compaction_update':
      if (!isString(update['compactionId']) || !isString(update['status'])) return null;
      return { ...update, error: optionalString(update['error']) };
    default:
      return update;
  }
}

/**
 * The SDK's params parser for `session/update`: the notification when the
 * fields Boite reads have the types it reads them as, else null, which the
 * session drops.
 */
export function sessionNotificationOf(params: unknown): SessionNotification | null {
  const notification = fields(params);
  const update = fields(notification?.['update']);
  if (notification === null || update === null || !isString(notification['sessionId']) || !isString(update['sessionUpdate'])) return null;
  const checked = checkedUpdate(update);
  return checked === null ? null : ({ ...notification, update: checked as Update } as SessionNotification);
}

/** One `session/update` of the prompt in flight. */
export function drawUpdate(turn: AcpTurn, update: Update, sessionId = turn.sessionId): void {
  const ownSession = sessionId === turn.sessionId;
  switch (update.sessionUpdate) {
    case 'agent_message_chunk':
    case 'agent_thought_chunk': {
      const { content } = update;
      if (content.type === 'text' && content.text.length === 0) break;
      // An output block can invalidate the tool boundary even when Boite has no renderer for it.
      if (ownSession) turn.outputRevision += 1;
      if (content.type !== 'text') break;
      if (ownSession) turn.flushExecutionError();
      if (update.sessionUpdate === 'agent_thought_chunk') turn.writeThinking(content.text);
      else if (turn.antigravity && ownSession && isAntigravityAccountUnavailable(content.text)) {
        // Antigravity sends this execution failure as a text update, then returns end_turn.
        turn.noteExecutionError(content.text);
      } else turn.writeText(content.text);
      break;
    }
    case 'tool_call':
      if (!ownSession) break;
      turn.flushExecutionError();
      turn.upsertTool(
        update.toolCallId,
        update.name ?? update.title,
        update.rawInput,
        update.rawOutput,
        update.status,
        update.content,
        turn.antigravity ? antigravityLaunchKind(update) : null,
      );
      break;
    case 'tool_call_update':
      if (!ownSession) break;
      turn.upsertTool(
        update.toolCallId,
        update.name ?? (turn.ctx.provider.id === 'opencode-v2' ? null : update.title ?? null),
        update.rawInput,
        update.rawOutput,
        update.status,
        update.content,
        turn.antigravity ? antigravityLaunchKind(update) : null,
        update.title ?? null,
      );
      break;
    case 'usage_update': {
      const cost = usdCostOf(update);
      if (cost !== null) turn.costUsdEquivalent = cost;
      // A subagent's session measures its own context, not this thread's.
      if (ownSession) turn.noteContext(update.used, update.size);
      break;
    }
    case 'plan':
      turn.ctx.tasks?.(update.entries.map((entry, index) => ({ id: String(index), text: entry.content, status: entry.status })));
      break;
    case 'compaction_update': {
      if (!ownSession) break;
      const { compactionId, status, error } = update;
      if (status === 'in_progress') turn.activeCompactions.add(compactionId);
      else if (status === 'completed' || status === 'failed' || status === 'cancelled') turn.activeCompactions.delete(compactionId);
      else break;
      if (status === 'completed') endCompaction(turn, compactionId);
      // A compaction the user asked for that failed fails its turn, even when
      // the prompt then ends normally: a message queued behind it waits on it.
      if (status === 'failed' && turn.ctx.turn?.execution?.operation === 'compact') turn.fail(error ?? 'the compaction failed');
      turn.outputRevision += 1;
      turn.ctx.reportProgress?.(turn.activeCompactions.size > 0 ? 'compacting' : 'working', error ?? null);
      break;
    }
    default:
      // user_message_chunk, plan_update, plan_removed,
      // config_option_update and session_info_update have no MessagePart in
      // the contract, so they are dropped here.
      break;
  }
}

/** A permission request or an Antigravity question, put to the user; with no prompt in flight, cancelled. */
export async function answerPermission(turn: AcpTurn | null, params: RequestPermissionRequest): Promise<RequestPermissionResponse> {
  // `RequestPermissionResponse.outcome` is itself the tagged outcome object.
  if (turn === null || turn.isStopped) return { outcome: { outcome: 'cancelled' } };
  const ownSession = params.sessionId === turn.sessionId;
  if (ownSession) {
    // The agent can request permission for its next tool before announcing the tool call.
    turn.outputRevision += 1;
    turn.flushExecutionError();
  }
  const call = params.toolCall;
  // Antigravity carries questions on this method, using its own option ids.
  const question = turn.antigravity && isAntigravityQuestion(params);
  if (question) {
    const ask = {
      text: call.title ?? 'Antigravity asks',
      options: params.options.map((option) => ({ id: option.optionId, label: option.name })),
      allowText: false, multiple: false,
    };
    const ticket = turn.ctx.askQuestion(ask);
    const index = turn.takeIndex();
    turn.part(index, { type: 'question', questionId: ticket.questionId, ...ask, answer: null });
    const answer = await turn.awaitUser(Promise.race([ticket, turn.stopped.then(() => null)]));
    if (answer === null) return { outcome: { outcome: 'cancelled' } };
    turn.part(index, { type: 'question', questionId: ticket.questionId, ...ask, answer });
    const optionId = answer.optionIds[0];
    if (!params.options.some((option) => option.optionId === optionId)) return { outcome: { outcome: 'cancelled' } };
    return { outcome: { outcome: 'selected', optionId: optionId! } };
  }
  const respond = (decision: 'allow' | 'deny'): RequestPermissionResponse => {
    const optionId = pickOption(params.options, decision);
    if (optionId === null) return { outcome: { outcome: 'cancelled' } };
    if (ownSession && decision === 'allow') turn.expectPermittedTool(call.toolCallId);
    return { outcome: { outcome: 'selected', optionId } };
  };
  if (turn.ctx.thread.permissionMode === 'yolo') return respond('allow');
  const toolName = call.name ?? call.title ?? call.toolCallId;
  const ticket = turn.ctx.requestPermission(toolName, call.rawInput ?? null, call.title ?? null);
  const index = turn.takeIndex();
  turn.part(index, { type: 'permission', requestId: ticket.requestId, toolName, decision: null });
  // Keep the user wait active until the permitted tool is tracked.
  return turn.awaitUser(Promise.race([ticket, turn.stopped.then(() => 'cancelled' as const)]).then(answer => {
    if (answer === 'cancelled') return { outcome: { outcome: 'cancelled' } };
    turn.part(index, { type: 'permission', requestId: ticket.requestId, toolName, decision: answer });
    return respond(answer);
  }));
}

function pickOption(options: PermissionOption[], decision: 'allow' | 'deny'): string | null {
  const wanted: PermissionOptionKind[] =
    decision === 'allow' ? ['allow_once', 'allow_always'] : ['reject_once', 'reject_always'];
  for (const kind of wanted) {
    const found = options.find((option) => option.kind === kind);
    if (found !== undefined) return found.optionId;
  }
  return null;
}

/** A completed compaction: its first report empties the meter, a later patch of it (its summary) ends nothing. */
function endCompaction(turn: AcpTurn, compactionId: string): void {
  if (turn.endedCompactions.has(compactionId)) return;
  turn.endedCompactions.add(compactionId);
  turn.compacted();
}

/**
 * The session's own compaction or reading after the prompt answered, while its
 * turn has not settled yet (a failure still being reported): the turn keeps
 * the meter, so the reading it writes when it settles is not the old one.
 */
export function drawUnsettled(turn: AcpTurn, update: Update): void {
  if (update.sessionUpdate === 'compaction_update' && update.status === 'completed') endCompaction(turn, update.compactionId);
  else if (update.sessionUpdate === 'usage_update') turn.noteContext(update.used, update.size);
}

/**
 * A compaction the agent ends, or the reading it sends, once no turn runs: the
 * meter goes pending, and the first reading after that is written at once.
 * Any reading names the window a later compaction keeps.
 */
export function drawBetweenTurns(meter: BetweenTurns, ended: Set<string>, update: Update): void {
  if (update.sessionUpdate === 'compaction_update' && update.status === 'completed' && !ended.has(update.compactionId)) {
    ended.add(update.compactionId);
    meter.pending = true;
    meter.write({ tokens: 0, window: meter.window, pending: true });
  } else if (update.sessionUpdate === 'usage_update' && Number.isFinite(update.used) && update.used >= 0) {
    if (Number.isFinite(update.size) && update.size > 0) meter.window = update.size;
    if (!meter.pending) return;
    meter.pending = false;
    meter.write({ tokens: update.used, window: meter.window });
  }
}
