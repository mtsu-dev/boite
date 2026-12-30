// The same engine handles overflow, /compact and the final durable replacement.
// Only the expensive summarization of a stable prefix runs ahead of the boundary.
import { createRequire } from 'node:module';
import { realpathSync } from 'node:fs';
import { isDeepStrictEqual } from 'node:util';

const cli = createRequire(realpathSync(process.argv[1]));
const base = createRequire(cli.resolve('@deepseek-ai/dsh-base'));
const { BasicCompactionEngine } = base('@deepseek-ai/dsh-compaction-basic');
const { toolPairingBalancedBefore } = createRequire(base.resolve('@deepseek-ai/dsh-compaction-basic'))('@deepseek-ai/dsh-compaction');
const policy = JSON.parse(process.env.BOITE_COMPACTION || 'null');

function prefix(session, nodes) {
  const first = session.eventAt(nodes[0].seq).type === 'system/message' ? 1 : 0;
  let keep = nodes.length - 1;
  while (keep > first && !toolPairingBalancedBefore(session, nodes[keep].seq)) keep--;
  if (keep <= first) return null;
  const messages = nodes.slice(0, keep).map(n => session.deriveEventMessage(session.eventAt(n.seq))).filter(Boolean);
  const tools = session.requestHeader()?.tools;
  return { start: nodes[first].seq, end: nodes[keep - 1].seq, input: { messages, ...(tools ? { tools } : {}) } };
}

// What dsh says beside them, such as its own count of the tokens, changes from one version to the next.
const isSame = (a, b) => isDeepStrictEqual([a.tools, a.messages], [b.tools, b.messages]);

export default class BoiteCompaction extends BasicCompactionEngine {
  copies = new WeakMap();
  failures = new WeakMap();
  swapping = new WeakSet();

  constructor(ctx, config) {
    super(ctx, config);
    ctx.on('session/event', (session, event) => {
      if (event.type === 'compaction/end' && !event.data.error) {
        this.failures.delete(session);
        this.drop(session);
      }
      if (event.type === 'turn/end' && event.data.reason.kind !== 'completed') this.drop(session);
    });
  }

  drop(session) {
    this.copies.get(session)?.controller.abort();
    this.copies.delete(session);
  }

  summarizePrefix(input, agent, signal) {
    if (!policy?.instructions) return super.summarize(input, agent, signal);
    const instruction = { role: 'user', content: [{ type: 'text', text: policy.instructions }] };
    return super.summarize({ ...input, messages: [...input.messages, instruction] }, agent, signal);
  }

  async summarize(input, agent, signal) {
    const session = agent.session;
    const copy = this.copies.get(session);
    if (copy?.result && copy.take && isSame(copy.input, input)) {
      this.swapping.add(session);
      return copy.result;
    }
    this.drop(session);
    return this.summarizePrefix(input, agent, signal);
  }

  async compactIfNeeded(agent, trigger, signal) {
    const session = agent.session;
    if (!policy?.tokens || !policy.background || trigger !== 'pressure' || !session.requestHeader()) {
      if (trigger !== 'pressure') this.drop(session);
      return super.compactIfNeeded(agent, trigger, signal);
    }
    const { ratios, tokens: limit } = policy;
    const { totalTokens: tokens, nodes } = this.ctx.tokenMeter.measure(session);
    const start = Math.max(ratios.minTokens, ratios.startRatio * limit);
    let copy = this.copies.get(session);
    if (copy && (tokens - copy.tokens > Math.min(ratios.tailTokens, ratios.tailShare * limit)
        || !session.surface.nodes.includes(copy.end) || copy.controller.signal.aborted)) {
      this.drop(session);
      copy = undefined;
    }
    if (tokens >= limit) {
      if (copy) {
        const cancel = () => copy.controller.abort();
        signal?.addEventListener('abort', cancel, { once: true });
        try { await copy.ready; }
        finally { signal?.removeEventListener('abort', cancel); }
        signal?.throwIfAborted();
        if (copy.result && this.copies.get(session) === copy) {
          copy.take = true;
          try { return await this.compactRegion(copy.start, copy.end, agent, signal); }
          finally { this.swapping.delete(session); this.drop(session); }
        }
      }
      return super.compactIfNeeded(agent, trigger, signal);
    }
    if (!copy && tokens >= start && nodes.length > 1 && (this.failures.get(session) ?? 0) < ratios.maxFailures) {
      const span = prefix(session, nodes);
      if (span) {
        const controller = new AbortController();
        const job = { ...span, tokens, controller };
        const timeout = AbortSignal.timeout(ratios.timeoutMs);
        const abort = AbortSignal.any([controller.signal, signal, timeout]);
        this.copies.set(session, job);
        // At most: dsh keeps room for the answer by it.
        const input = { ...job.input, inputTokens: tokens };
        job.ready = this.summarizePrefix(input, agent, abort).then(result => {
          abort.throwIfAborted();
          job.result = result;
        }).catch(() => {
          if (this.copies.get(session) !== job) return;
          this.failures.set(session, (this.failures.get(session) ?? 0) + 1);
          this.drop(session);
        });
      }
    }
    return super.compactIfNeeded(agent, trigger, signal);
  }
}
