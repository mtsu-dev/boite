import type { CanUseTool, HookInput, HookJSONOutput, PermissionResult } from '@anthropic-ai/claude-agent-sdk';
import type { QuestionAnswer } from '@boite/contracts';
import { answerText } from '../../attachments.ts';
import type { TurnContext } from '../types.ts';
import type { ClaudeTurn } from './turn.ts';

const DENIED = 'Denied in Boite';

/** Settles `withdrawn` when the CLI cancels the request `signal` belongs to; never otherwise. */
function abortedBy(signal: AbortSignal | undefined): Promise<'withdrawn'> {
  return new Promise((resolve) => {
    if (signal === undefined) return;
    if (signal.aborted) resolve('withdrawn');
    else signal.addEventListener('abort', () => resolve('withdrawn'), { once: true });
  });
}

/** Claude's tools that work on one file, and the field naming it: only these offer "Always in <folder>". */
const FILE_TOOLS: Readonly<Record<string, string>> = { Read: 'file_path', Write: 'file_path', Edit: 'file_path', MultiEdit: 'file_path', NotebookEdit: 'notebook_path' };

/** The one file a file tool's call names, or undefined for any other call. */
function fileToolPath(toolName: string, input: unknown): string | undefined {
  const field = Object.hasOwn(FILE_TOOLS, toolName) ? FILE_TOOLS[toolName] : undefined;
  if (field === undefined || input === null || typeof input !== 'object') return undefined;
  const value = (input as Record<string, unknown>)[field];
  return typeof value === 'string' && value.length > 0 ? value : undefined;
}

/** The tool whose questions Boite answers itself, as cards. */
const ASK_TOOL = 'AskUserQuestion';

interface AskedQuestion {
  question: string;
  multiSelect: boolean;
  options: { label: string; description?: string }[];
}

/** `AskUserQuestion`'s `questions`, read defensively: a malformed entry is skipped, never thrown. */
function askedQuestions(raw: unknown): AskedQuestion[] {
  if (!Array.isArray(raw)) return [];
  const out: AskedQuestion[] = [];
  for (const entry of raw) {
    if (entry === null || typeof entry !== 'object') continue;
    const record = entry as Record<string, unknown>;
    if (typeof record['question'] !== 'string' || record['question'].length === 0) continue;
    const options = Array.isArray(record['options'])
      ? (record['options'] as unknown[]).flatMap((option) => {
        if (option === null || typeof option !== 'object') return [];
        const fields = option as Record<string, unknown>;
        if (typeof fields['label'] !== 'string' || fields['label'].length === 0) return [];
        return [{ label: fields['label'], ...(typeof fields['description'] === 'string' && fields['description'].length > 0 ? { description: fields['description'] } : {}) }];
      })
      : [];
    out.push({ question: record['question'], multiSelect: record['multiSelect'] === true, options });
  }
  return out;
}

type AskOptions = Parameters<CanUseTool>[2];

/**
 * Auto (`bypassPermissions`) promises a run that never waits on the user, yet
 * Claude Code still asks for its own safety checks there: in 2.1.323 a
 * `rm -rf "$D/$p"` whose variables may be empty stops on a card until someone
 * answers. Such an ask is the one that refuses an "always allow" rule
 * (`suppressAlwaysAllowRule`); a PreToolUse hook's ask does not set it, so the
 * user's own guards keep their card, and so does an ask rule of their settings.
 * The refusal carries the CLI's reason, which says how to write the call so it
 * needs no approval, and the agent goes on with that.
 */
function autoRefusal(mode: string, options: AskOptions): { reason: string; message: string } | null {
  if (mode !== 'bypassPermissions' || options.suppressAlwaysAllowRule !== true || options.matchedAskRule !== undefined) return null;
  // The reason may carry ANSI escapes.
  const reason = (options.decisionReason ?? '').replace(/\x1b\[[0-9;]*[A-Za-z]/g, '').trim() || 'a Claude Code safety check';
  return {
    reason,
    message: `Not run: Claude Code asks for approval here (${reason}), and this thread runs in Auto, where nobody is asked. Do the same thing in a form that needs no approval.`,
  };
}

/** What the gate reads from its session: the turn the CLI is on, and the context of the last turn attached. */
export interface GateHost {
  head(): ClaudeTurn | null;
  ctx(): Pick<TurnContext, 'log'>;
}

/** The permission callback and the two tool hooks one session hands the SDK. */
export interface ToolGate {
  canUseTool: CanUseTool;
  preToolUse: (input: HookInput) => Promise<HookJSONOutput>;
  postToolUse: (input: HookInput) => Promise<HookJSONOutput>;
}

export function toolGate(host: GateHost): ToolGate {
  /** Reached only when the CLI itself needs to ask. Every call is journalled by the hook. */
  const canUseTool: CanUseTool = async (toolName, input, options): Promise<PermissionResult> => {
    const turn = host.head();
    if (turn === null) {
      host.ctx().log('warn', `claude asked for ${toolName} with no turn running: denied`);
      return { behavior: 'deny', message: DENIED };
    }
    if (toolName === ASK_TOOL) return askUser(turn, input);
    if (turn.isStopped || options.signal.aborted) return { behavior: 'deny', message: DENIED };
    if (turn.ctx.thread.permissionMode === 'yolo') return { behavior: 'allow', updatedInput: input };
    const refusal = autoRefusal(turn.ctx.thread.permissionMode, options);
    if (refusal !== null) {
      turn.ctx.log('info', `claude safety check on ${toolName} in Auto: refused without a card (${refusal.reason})`);
      return { behavior: 'deny', message: refusal.message };
    }
    // A call the CLI will not let an always rule cover (a safety check) gets no folder either way.
    const filePath = options.suppressAlwaysAllowRule === true ? undefined : fileToolPath(toolName, input);
    const ticket = turn.ctx.requestPermission(toolName, input, options.title ?? options.description ?? null, filePath);
    const index = turn.takeIndex();
    turn.part(index, { type: 'permission', requestId: ticket.requestId, toolName, decision: null });
    // The ticket alone never settles when the CLI dies with the card open: the
    // turn ends, and the deny the core then writes would land behind
    // `message.completed`. Every other driver races the turn's stop here.
    // The CLI also aborts `signal` when it cancels the call by itself: the card
    // is taken back then, so it does not stay clickable for nobody.
    const decision = await Promise.race([ticket, turn.stopped.then(() => 'cancelled' as const), abortedBy(options.signal)]);
    if (decision === 'cancelled') return { behavior: 'deny', message: DENIED };
    if (decision === 'withdrawn') {
      ticket.withdraw();
      turn.part(index, { type: 'permission', requestId: ticket.requestId, toolName, decision: 'deny' });
      return { behavior: 'deny', message: DENIED };
    }
    turn.part(index, { type: 'permission', requestId: ticket.requestId, toolName, decision });
    if (decision === 'deny') return { behavior: 'deny', message: DENIED };
    return { behavior: 'allow', updatedInput: input };
  };

  /** No matcher: this hook sees every tool call, which is what makes it the single gate. */
  const preToolUse = async (input: HookInput): Promise<HookJSONOutput> => {
    // A subagent's tool calls are its own conversation: no card on the main message.
    // The assistant frame already drew the parsed input: the hook only draws a
    // call no frame announced, so one call is not written twice.
    if (input.hook_event_name === 'PreToolUse' && input.agent_id === undefined) {
      const turn = host.head();
      if (turn !== null && !turn.hasParsedTool(input.tool_use_id)) {
        turn.upsertTool(input.tool_use_id, input.tool_name, input.tool_input);
      }
    }
    return {};
  };

  /**
   * Only the context the turn takes in mid-way: other agents' messages and the
   * user's asynchronous answers that native input has not accepted. The tool's
   * result is the `tool_result` the CLI sends next, with its own text and error
   * flag; `tool_response` here is the raw object, a whole `originalFile` for an
   * Edit, that no card shows.
   */
  const postToolUse = async (input: HookInput): Promise<HookJSONOutput> => {
    // A subagent's tool call is its own conversation: what it took, the main agent would never read.
    if (input.hook_event_name === 'PostToolUse' && input.agent_id === undefined) {
      const additionalContext = host.head()?.ctx.coordination?.();
      if (additionalContext) return { hookSpecificOutput: { hookEventName: 'PostToolUse', additionalContext } };
    }
    return {};
  };

  return { canUseTool, preToolUse, postToolUse };
}

/**
 * `AskUserQuestion`: each question becomes a card, asked in order, and the
 * answers go back in the tool's own input (`answers`, keyed by the question
 * text, labels joined by a comma), which is what the CLI hands the model.
 */
async function askUser(turn: ClaudeTurn, input: Record<string, unknown>): Promise<PermissionResult> {
  const answers: Record<string, string> = {};
  for (const question of askedQuestions(input['questions'])) {
    const options = question.options.map((option, at) => ({
      id: String(at + 1),
      label: option.label,
      ...(option.description ? { description: option.description } : {}),
    }));
    const ask = { text: question.question, options, allowText: true, multiple: question.multiSelect };
    const ticket = turn.ctx.askQuestion(ask);
    const index = turn.takeIndex();
    turn.part(index, { type: 'question', questionId: ticket.questionId, ...ask, answer: null });
    const answer: QuestionAnswer | null = await Promise.race([ticket, turn.stopped.then(() => null)]);
    if (answer === null) return { behavior: 'deny', message: DENIED };
    turn.part(index, { type: 'question', questionId: ticket.questionId, ...ask, answer });
    const labels = answer.optionIds.map(id => options.find(option => option.id === id)?.label ?? id);
    const text = answerText(answer);
    answers[question.question] = [...labels, ...(text ? [text] : [])].join(', ');
  }
  return { behavior: 'allow', updatedInput: { ...input, answers } };
}
