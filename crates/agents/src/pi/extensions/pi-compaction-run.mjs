export const MARKER = 'boiteBackground';

export function install(pi, setting, deps) {
  const limit = setting.tokens, ratios = setting.ratios;
  const start = Math.max(ratios.minTokens, ratios.startRatio * limit);
  const tail = Math.min(ratios.tailTokens, ratios.tailShare * limit);
  let copy = null;
  // Copies that failed since the context was last compacted.
  let failures = 0;

  function drop() {
    const gone = copy;
    if (gone === null) return;
    copy = null;
    clearTimeout(gone.timer);
    gone.unlink();
    gone.controller.abort();
    gone.settle();
  }
  // A Stop aborts the operation that runs: the copy goes with it. The listener
  // follows the current operation and leaves once the copy settles.
  function link(entry, signal) {
    if (signal === entry.signal) return;
    entry.unlink();
    entry.signal = signal;
    if (signal === undefined) return;
    const stop = () => { if (copy === entry) drop(); };
    signal.addEventListener('abort', stop, { once: true });
    entry.unlink = () => { signal.removeEventListener('abort', stop); entry.unlink = () => {}; entry.signal = undefined; };
    if (signal.aborted) stop();
  }
  function fail(entry) {
    if (copy !== entry) return;
    failures += 1;
    drop();
  }
  function begin(ctx, anchor, tokens) {
    const model = ctx.model;
    const preparation = model ? prepareUpTo(ctx.sessionManager.buildSessionProjection(), anchor, tokens, deps.settings) : undefined;
    if (preparation === undefined) return;
    const entry = { anchor, tokens, controller: new AbortController(), result: null, timer: null, settle: () => {}, signal: undefined, unlink: () => {} };
    entry.done = new Promise((resolve) => { entry.settle = resolve; });
    copy = entry;
    // A copy still running after the timeout is stopped, and counts as failed.
    entry.timer = setTimeout(() => fail(entry), ratios.timeoutMs);
    entry.timer.unref?.();
    link(entry, ctx.signal);
    summarize(ctx, model, preparation, entry.controller.signal).then((result) => {
      if (copy !== entry) return;
      clearTimeout(entry.timer);
      entry.unlink();
      entry.result = result;
      entry.settle();
    }, () => fail(entry));
  }
  async function summarize(ctx, model, preparation, signal) {
    const auth = await ctx.modelRegistry.getApiKeyAndHeaders(model);
    if (!auth.ok) throw new Error(auth.error);
    const target = auth.baseUrl ? { ...model, baseUrl: auth.baseUrl } : model;
    return deps.compact(preparation, target, auth.apiKey, auth.headers, undefined, signal, ctx.thinkingLevel, undefined, auth.env);
  }
  // The ready copy, taken; null and dropped when the context grew past the tail limit or left its anchor.
  function take(ctx, tokens) {
    const taken = copy;
    if (taken === null || taken.result === null) return null;
    if (tokens - taken.tokens > tail || !ctx.sessionManager.getBranch().some((entry) => entry.id === taken.anchor)) {
      drop();
      return null;
    }
    copy = null;
    failures = 0;
    return taken;
  }
  function details(taken) {
    return { ...(taken.result.details ?? {}), [MARKER]: true };
  }

  pi.on('turn_end', async (event, ctx) => {
    const tokens = ctx.getContextUsage()?.tokens;
    // The end of an aborted turn is no boundary, and its copy is dropped.
    if (event.outcome === 'aborted' || ctx.signal?.aborted) {
      drop();
      return undefined;
    }
    if (typeof tokens !== 'number') return undefined;
    if (copy !== null && copy.result === null) link(copy, ctx.signal);
    if (tokens >= limit) {
      // A copy the context already outgrew is of no use: stopped, not awaited.
      if (copy !== null && tokens - copy.tokens > tail) drop();
      if (copy !== null) await copy.done;
      const taken = take(ctx, tokens);
      if (taken === null) return undefined;
      // The chain's entries so far go on: a handler's list replaces them.
      const draft = { type: 'compaction', summary: taken.result.summary, firstKeptEntryId: taken.anchor, details: details(taken), usage: taken.result.usage };
      return { entries: [...(event.entries ?? []), draft] };
    }
    if (copy !== null && copy.result !== null && tokens - copy.tokens > tail) drop();
    if (copy === null && tokens >= start && failures < ratios.maxFailures && event.messageEntryId) begin(ctx, event.messageEntryId, tokens);
    return undefined;
  });

  pi.on('session_before_compact', (event, ctx) => {
    if (event.reason !== 'threshold') return undefined;
    const taken = take(ctx, ctx.getContextUsage()?.tokens ?? event.preparation.tokensBefore);
    if (taken === null) return undefined;
    return { compaction: { summary: taken.result.summary, firstKeptEntryId: taken.anchor, tokensBefore: event.preparation.tokensBefore, usage: taken.result.usage, details: details(taken) } };
  });

  // Any compaction starts a new context: a copy of the one before is of nothing.
  pi.on('session_compact', () => { drop(); failures = 0; });
  pi.on('session_shutdown', () => { drop(); });
  pi.on('agent_settled', (event) => { if (event.aborted) drop(); });
}

// What pi's prepareCompaction makes, cut at the anchor: the messages since the
// last compaction and before the anchor, which the summary replaces.
export function prepareUpTo(projection, anchor, tokensBefore, settings) {
  const entries = projection.entries;
  const end = entries.findIndex((entry) => entry.sourceEntry.id === anchor);
  const previous = entries.findIndex((entry) => entry.sourceEntry.type === 'compaction' && entry.messages.length > 0);
  if (end < 0 || end <= previous) return undefined;
  const messagesToSummarize = entries.slice(previous + 1, end)
    .flatMap((entry) => entry.sourceEntry.type === 'compaction' ? [] : entry.messages.filter((message) => message.role !== 'system'));
  if (messagesToSummarize.length === 0) return undefined;
  const earlier = previous < 0 ? null : entries[previous].sourceEntry;
  const fileOps = { read: new Set(), written: new Set(), edited: new Set() };
  if (earlier !== null && earlier.details && (!earlier.fromHook || earlier.details[MARKER] === true)) {
    for (const path of earlier.details.readFiles ?? []) fileOps.read.add(path);
    for (const path of earlier.details.modifiedFiles ?? []) fileOps.edited.add(path);
  }
  for (const message of messagesToSummarize) noteFiles(message, fileOps);
  return { firstKeptEntryId: anchor, messagesToSummarize, turnPrefixMessages: [], isSplitTurn: false, tokensBefore,
    previousSummary: earlier === null ? undefined : earlier.summary, fileOps, settings };
}

function noteFiles(message, fileOps) {
  if (message.role !== 'assistant' || !Array.isArray(message.content)) return;
  for (const block of message.content) {
    const path = block && block.type === 'toolCall' && typeof block.arguments?.path === 'string' ? block.arguments.path : null;
    if (path === null) continue;
    if (block.name === 'read') fileOps.read.add(path);
    else if (block.name === 'write') fileOps.written.add(path);
    else if (block.name === 'edit') fileOps.edited.add(path);
  }
}
