// Loaded by dsh's SDK profile. Resolve its own packages, including the exact Cordis instance it uses.
import { createRequire } from 'node:module';
import { realpathSync } from 'node:fs';
import { rm } from 'node:fs/promises';
import { basename, dirname, join } from 'node:path';

const cli = createRequire(realpathSync(process.argv[1]));
const sdk = createRequire(cli.resolve('@deepseek-ai/dsh-sdk-app'));
const runtime = createRequire(sdk.resolve('@deepseek-ai/dsh-sdk-jsonrpc-server'));
const { HarnessSdkJsonRpcServer } = sdk('@deepseek-ai/dsh-sdk-jsonrpc-server');
const { JsonRpcLineTransport } = runtime('@deepseek-ai/dsh-sdk-protocol');
const { createUserMessage } = runtime('@deepseek-ai/dsh-llm');
const { admitEncodedImages } = runtime('@deepseek-ai/dsh-attachment');

const isPrivate = process.env.BOITE_PRIVATE === '1';

export const name = 'boite-sdk';
export const inject = ['agents', 'sessionData', 'sessionPersistence', 'tokenMeter', 'attachments', 'compaction'];

async function steer(ctx, agent, blocks) {
  if (agent.status !== 'running') return { accepted: false };
  const images = blocks.filter(b => b.type === 'image');
  const refs = images.length ? await admitEncodedImages(ctx.attachments,
    images.map(b => ({ data: b.data, mediaType: b.mimeType, name: b.name }))) : [];
  // Admission can yield long enough for the turn to finish.
  if (refs.length && agent.status !== 'running') return { accepted: false };
  let next = 0;
  agent.steer(createUserMessage({
    source: { kind: 'user' },
    content: blocks.map(b => b.type === 'image' ? { type: 'image', attachment: refs[next++] } : b),
  }));
  return { accepted: true };
}

async function fork(ctx, { sessionId, into, at }) {
  const source = await ctx.sessionData.open(sessionId, { mode: 'read' });
  if (!Number.isSafeInteger(at) || at < 0 || at >= source.persistedEventCount) throw Error('Invalid dsh checkpoint');
  const child = await source.fork(into, { at, meta: { cwd: process.cwd(), origin: source.header.origin } });
  try { await child.flush(); } finally { await child.close(); }
  return {};
}

// Nothing stays of a conversation that is not to be kept.
async function discard(ctx, sessionId) {
  const file = (await ctx.sessionPersistence.stat(sessionId))?.location;
  if (file?.kind !== 'jsonl') return;
  const dir = dirname(realpathSync(file.path));
  if (basename(dir) !== sessionId || dirname(dirname(dir)) !== realpathSync(join(process.env.DSH_HOME, 'sessions'))) return;
  await rm(dir, { recursive: true });
}

// The SDK emits the entire durable log, including tools, prompts and a second copy of the
// stream. Only pass the events Boite draws. Model deltas arrive before the durable record.
function project(event) {
  const { type, seq, data } = event;
  switch (type) {
    case 'assistant/message': return { type, seq, data: { usage: data.usage } };
    case 'tool/result': {
      const { toolCallId, isError, content } = data.message;
      const text = Array.isArray(content) ? content.filter(b => b.type === 'text') : [];
      return { type, seq, data: { message: { toolCallId, isError, content: text } } };
    }
    case 'compaction/summary': return { type, seq, data: { usage: data.usage } };
    case 'turn/start': return { type, seq };
    case 'turn/end':
    case 'tool/call':
    case 'hook/result':
    case 'compaction/start':
    case 'compaction/end': return event;
  }
}

export function apply(ctx, config) {
  const rpc = new JsonRpcLineTransport(process.stdin, process.stdout);
  const peer = {
    request: rpc.request.bind(rpc),
    notify(method, params) {
      if (method === 'session.event') {
        const event = project(params.event);
        if (!event) return;
        return rpc.notify(method, { sessionId: params.sessionId, event });
      }
      rpc.notify(method, params);
    },
  };
  const server = new HarnessSdkJsonRpcServer(ctx, peer, config);
  ctx.provide('sdkSessionActivation', { ready: true });
  ctx.on('agent/assistant-stream', ({ agent, frame }) => {
    if (frame.type !== 'chunk') return;
    const { type, text } = frame.chunk;
    if (type === 'text-delta' || type === 'reasoning-delta') rpc.notify('boite.delta', { sessionId: agent.session.id, type, text });
  });
  // What it left running ends with this process, and the agent goes on by itself after that. A command that a turn still
  // waits for is no part of it.
  ctx.inject(['jobs'], ctx => {
    ctx.jobs.events?.subscribe({ owners: 'all' }, ({ type, job }) => {
      if (!job?.owner || job.attached || !['registered', 'detached', 'settled'].includes(type)) return;
      if (type === 'settled') rpc.notify('boite.over', { sessionId: job.owner, id: job.id, status: job.status });
      const jobs = ctx.jobs.list(job.owner).filter(job => job.owner && !job.attached && !job.finishedAt)
        .map(({ id, kind, label, description }) => ({ id, kind, description: description || label }));
      rpc.notify('boite.jobs', { sessionId: job.owner, jobs });
    });
  });
  const cuts = new Map();
  ctx.on('session/event', (session, event) => {
    if (event.type === 'compaction/start') cuts.set(session, ctx.tokenMeter.measure(session).totalTokens);
    if (event.type === 'compaction/end') {
      const before = cuts.get(session);
      cuts.delete(session);
      if (!event.data.error) rpc.notify('boite.compacted', {
        sessionId: session.id, before, after: ctx.tokenMeter.measure(session).totalTokens,
        background: ctx.compaction?.swapping?.has(session) === true,
      });
    }
  });
  const disposable = new Set();
  rpc.onRequest(async (method, p) => {
    if (method === 'initialize') await ctx.get('loader')?.await();
    if (method === 'boite/fork') {
      await fork(ctx, p);
      if (isPrivate) disposable.add(p.into);
      return {};
    }
    if (isPrivate && method === 'session/prompt') disposable.add(p.sessionId);
    if (method === 'session/resume' && !await ctx.sessionPersistence.stat(p.sessionId)) return { missing: true };
    if (method.startsWith('boite/')) {
      const agent = ctx.agents.get(p.sessionId);
      if (!agent) throw Error('Unknown dsh session');
      if (method === 'boite/stop') { agent.cancel({ kind: 'user' }); return {}; }
      if (method === 'boite/steer') return steer(ctx, agent, p.contentBlocks);
      if (method === 'boite/effort') { agent.model.select(p.selection); return {}; }
    }
    if (method !== 'session/wait') return server.handleRequest(method, p);
    for (;;) {
      await server.handleRequest(method, p);
      await ctx.sessionPersistence.flush();
      const agent = ctx.agents.get(p.sessionId);
      if (!agent) throw Error('Unknown dsh session');
      // A job that ended as this was written has it at work again, which is of the same turn.
      if (agent.status !== 'idle') continue;
      return { entry: String(agent.session.seq - 1), tokens: ctx.tokenMeter.measure(agent.session).totalTokens };
    }
  });
  ctx.effect(() => {
    rpc.start();
    return async () => {
      await server.shutdown();
      for (const sessionId of disposable) await discard(ctx, sessionId).catch(() => {});
      rpc.close();
    };
  });
}
