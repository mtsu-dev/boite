import { DSH_CONTEXT_WINDOW, type ImageAttachment, type Usage } from '@boite/contracts';
import { isRecord } from '../stdio.ts';
import { TurnParts } from '../turn-parts.ts';
import type { PermissionTicket, QuestionTicket, TurnContext, TurnResult } from '../types.ts';

export function contentBlocks(prompt: string, attachments: ImageAttachment[] = []) {
  return [
    ...attachments.map(({ data, mimeType, name }) => ({ type: 'image', data, mimeType, ...(name ? { name } : {}) })),
    ...(prompt ? [{ type: 'text', text: prompt }] : []),
  ];
}

const object = (value: unknown) => isRecord(value) ? value : {};
const text = (value: unknown) => typeof value === 'string' ? value : '';
const count = (value: unknown) => typeof value === 'number' && Number.isFinite(value) && value >= 0 ? value : 0;
const tokens = (value: unknown) => count(value) || null;

function argumentsOf(value: unknown): unknown {
  if (typeof value !== 'string') return value;
  try { return JSON.parse(value); } catch { return value; }
}

export class DshTurn extends TurnParts {
  readonly #tools = new Map<string, { index: number; input: unknown }>();
  readonly #approvals = new Set<PermissionTicket>();
  readonly #questions = new Map<string, QuestionTicket>();
  readonly ready = Promise.withResolvers<boolean>();
  readonly manual: boolean;
  sessionId: string | null;
  usage: Usage | null = null;
  error?: string;
  steering: Promise<Record<string, unknown>> | undefined;
  accepted = false;
  completed = false;
  compacted = false;
  revision = 0;

  constructor(ctx: TurnContext) {
    super(ctx);
    this.sessionId = ctx.sessionId;
    this.manual = ctx.turn.execution?.operation === 'compact';
  }

  finish(result: Partial<TurnResult> = {}): void {
    if (this.settled) return;
    this.settled = true;
    this.ready.resolve(false);
    this.wake();
    for (const ticket of this.#approvals) ticket.withdraw();
    for (const ticket of this.#questions.values()) this.ctx.withdrawQuestion?.(ticket.questionId);
    const error = result.error ?? this.error;
    const status = this.isStopped ? 'stopped' : error ? 'error' : 'done';
    if (status === 'error' && error) this.part(this.takeIndex(), { type: 'error', message: error });
    this.resolve(status, () => ({
      status, sessionId: this.accepted || this.manual ? this.sessionId : this.ctx.sessionId, usage: this.usage,
      ...(status === 'error' ? { error, sessionLost: result.sessionLost } : {}),
      ...(status === 'done' && result.checkpoint ? { checkpoint: result.checkpoint } : {}),
    }));
  }

  async answer(method: string, params: unknown): Promise<unknown> {
    const p = object(params);
    if (this.settled || this.isStopped || p.sessionId !== this.sessionId) {
      return method === 'approval/request' ? { outcome: 'cancelled' } : { cancelled: true };
    }
    if (method === 'approval/request') {
      const mode = this.ctx.thread.permissionMode;
      if (mode === 'plan' || mode === 'dontAsk') return { outcome: 'rejected' };
      const ticket = this.ctx.requestPermission(text(p.toolName), this.#tools.get(text(p.callId))?.input ?? null, text(p.reason) || null);
      this.#approvals.add(ticket);
      try { return { outcome: await ticket === 'allow' && !this.isStopped ? 'allowed-once' : 'rejected' }; }
      finally { this.#approvals.delete(ticket); }
    }
    if (method !== 'user-question/ask' || !Array.isArray(p.questions)) return { cancelled: true };
    const key = text(p.requestId);
    const answers = [];
    for (const q of p.questions) {
      if (!isRecord(q) || !text(q.question) || this.isStopped || this.settled) return { cancelled: true };
      const options = (Array.isArray(q.options) ? q.options : []).map((opt: unknown) => ({
        id: text(object(opt).label), label: text(object(opt).label), description: text(object(opt).description) || undefined,
      }));
      const ticket = this.ctx.askQuestion({
        text: [q.header, q.question, q.detail].filter(Boolean).join('\n'), options,
        allowText: object(q.intent).kind !== 'approval', multiple: q.multiSelect === true,
      });
      this.#questions.set(key, ticket);
      const answer = await ticket;
      this.#questions.delete(key);
      if (!answer) return { cancelled: true };
      answers.push({ id: q.id, selected: answer.optionIds, custom: answer.text });
    }
    return { answers };
  }

  event(method: string, params: unknown): void {
    if (this.settled || !isRecord(params) || params.sessionId !== this.sessionId) return;
    this.ctx.reportProviderEvent?.();
    if (method === 'user-question.cancelled') {
      const ticket = this.#questions.get(text(params.requestId));
      if (ticket) this.ctx.withdrawQuestion?.(ticket.questionId);
    } else if (method === 'boite.delta') {
      this.revision++;
      this.ctx.reportProgress?.(params.type === 'reasoning-delta' ? 'thinking' : 'working');
      if (params.type === 'text-delta') this.writeText(text(params.text));
      if (params.type === 'reasoning-delta') this.writeThinking(text(params.text));
    } else if (method === 'boite.compacted') {
      this.compacted = true;
      const before = tokens(params.before), after = tokens(params.after);
      this.part(this.takeIndex(), {
        type: 'compaction', trigger: this.manual ? 'manual' : 'auto', preTokens: before, postTokens: after,
        ...(params.background === true ? { background: true as const } : {}),
      });
      this.ctx.context({ window: DSH_CONTEXT_WINDOW, tokens: after ?? 0, ...(!after ? { pending: true as const } : {}) });
    } else if (method === 'session.event') {
      const event = object(params.event);
      this.record(text(event.type), object(event.data));
    }
  }

  private record(type: string, data: Record<string, unknown>): void {
    switch (type) {
      case 'assistant/message':
      case 'compaction/summary': {
        const usage = object(data.usage);
        if (!Object.keys(usage).length) break;
        const total = this.usage ??= { inputTokens: 0, outputTokens: 0, cacheReadTokens: 0, cacheWriteTokens: 0, costUsdEquivalent: null };
        for (const key of ['inputTokens', 'outputTokens', 'cacheReadTokens', 'cacheWriteTokens'] as const) total[key] += count(usage[key]);
        if (type === 'assistant/message') {
          const input = count(usage.inputTokens), cache = count(usage.cacheReadTokens) + count(usage.cacheWriteTokens);
          const output = count(usage.outputTokens);
          this.ctx.context({ tokens: input + cache + output, window: DSH_CONTEXT_WINDOW, breakdown: { input, cache, output } });
        }
        break;
      }
      case 'compaction/start':
        this.ctx.reportProgress?.('compacting');
        break;
      case 'tool/call': {
        this.ctx.reportProgress?.('tool', text(data.name));
        const toolId = text(data.callId), name = text(data.name), input = argumentsOf(data.arguments);
        const index = this.takeIndex();
        this.#tools.set(toolId, { index, input });
        const args = object(input);
        const summary = text(args.description) || text(args.command) || text(args.path) || text(args.file_path);
        this.part(index, { type: 'tool', toolId, name, input, output: null, status: 'running',
          ...(this.ctx.toolSummaries && summary ? { summary: summary.slice(0, 180) } : {}) });
        break;
      }
      case 'tool/result': {
        const message = object(data.message), id = text(message.toolCallId);
        const tool = this.#tools.get(id);
        if (!tool) break;
        const blocks: unknown[] = Array.isArray(message.content) ? message.content : [];
        const output = blocks.map(block => text(object(block).text)).filter(Boolean).join('\n');
        this.ctx.emit.patchTool(this.message(), tool.index, { status: message.isError ? 'error' : 'done', output: output || null });
        this.#tools.delete(id);
        break;
      }
      case 'hook/result': {
        const outcome = data.decision === 'block' || data.decision === 'deny' ? 'blocked' :
          data.decision === 'stop' ? 'stopped' : data.exitCode !== 0 ? 'failed' : 'ok';
        this.ctx.hook?.({ event: text(data.point), name: text(data.handlerId), outcome, message: text(data.stderrSummary) || null });
        break;
      }
      case 'turn/end': {
        const reason = object(data.reason);
        this.completed = reason.kind === 'completed';
        if (!this.completed && !this.isStopped) this.error = text(object(reason.error).message) || 'dsh: ' + text(reason.kind);
        break;
      }
    }
  }
}
