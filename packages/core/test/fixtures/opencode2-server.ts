/** OpenCode 2's native API, with an ACP fallback to reproduce the old refusal. */
import { appendFileSync, existsSync, readFileSync, writeFileSync } from 'node:fs';
import { instructionsOf } from './history.ts';

if (!process.argv.includes('serve')) {
  await import('./acp-agent.ts');
} else {
  const streams = new Set<ReadableStreamDefaultController<Uint8Array>>();
  const encoder = new TextEncoder();
  const sessionID = 'ses_fixture';
  const costFile = process.env['OPENCODE_FIXTURE_COST'];
  let cost = costFile && existsSync(costFile) ? Number(readFileSync(costFile, 'utf8')) : 0;
  const charge = (amount: number) => {
    cost += amount;
    if (costFile) writeFileSync(costFile, String(cost));
  };
  let timer: ReturnType<typeof setTimeout> | undefined;
  let ended = false;
  let failedCostReadsLeft = 0;
  let holdCostReload = false;
  let inboxSequence = 0;
  let lateAdmission = false;
  let cancelAdmission = false;
  let admitAfterInterrupt: (() => void) | undefined;
  // A spent quota's retry: OpenCode answers the interrupt once the cost read the turn's end makes is answered, and a little later.
  let quotaRetry: ReturnType<typeof Promise.withResolvers<void>> | undefined;
  const traceFile = process.env['OPENCODE_FIXTURE_TRACE'];
  const trace = (line: string) => { if (traceFile) appendFileSync(traceFile, `${line}\n`); };
  if (costFile) trace('cost server started');
  const event = (type: string, data: Record<string, unknown>) => {
    const bytes = encoder.encode(`data: ${JSON.stringify({ type, data: { sessionID, ...data } })}\n\n`);
    for (const stream of streams) stream.enqueue(bytes);
  };
  // Opt in: each process appends the inline configuration it was started with, and lists a model of that window.
  // A folder ending in "small" defaults to another model of the small window, or gives the same model that window
  // (`OPENCODE_FIXTURE_SAME_MODEL`), as an OpenCode project's configuration can.
  const configLog = process.env['OPENCODE_FIXTURE_CONFIG_LOG'];
  if (configLog) await Bun.write(configLog, `${await Bun.file(configLog).text().catch(() => '')}${process.env['OPENCODE_CONFIG_CONTENT'] ?? '{}'}\n`);
  const small = process.env['OPENCODE_FIXTURE_SMALL_WINDOW'] !== undefined && process.cwd().endsWith('small');
  const window = small ? process.env['OPENCODE_FIXTURE_SMALL_WINDOW'] : process.env['OPENCODE_FIXTURE_WINDOW'];
  const model = { id: small && process.env['OPENCODE_FIXTURE_SAME_MODEL'] === undefined ? 'small' : 'model', providerID: 'fixture', name: 'Fixture model', enabled: true, variants: [{ id: 'high' }], limit: { context: Number(window ?? 32000) } };
  const session = () => ({ id: sessionID, cost, model: { id: model.id, providerID: model.providerID }, agent: 'build', location: { directory: process.cwd() } });
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(request) {
    const url = new URL(request.url);
    if (request.headers.get('authorization') !== `Basic ${Buffer.from(`opencode:${process.env['OPENCODE_PASSWORD']}`).toString('base64')}`) return new Response('Unauthorized', { status: 401 });
    if (url.pathname === '/api/event') return new Response(new ReadableStream({ start(controller) {
      streams.add(controller); controller.enqueue(encoder.encode('data: {"type":"server.connected","data":{}}\n\n'));
    }, cancel() {} }), { headers: { 'Content-Type': 'text/event-stream' } });
    if (url.pathname === '/api/model') return Response.json({ data: [model] });
    if (url.pathname === '/api/model/default') return Response.json({ data: { providerID: model.providerID, id: model.id } });
    if (url.pathname === '/api/agent') return Response.json({ data: [{ id: 'build', name: 'Build' }, { id: 'plan', name: 'Plan' }] });
    if (url.pathname === '/api/command') return Response.json({ data: [] });
    if (url.pathname === `/api/session/${sessionID}` && request.method === 'GET') {
      if (failedCostReadsLeft > 0 || process.env['OPENCODE_FIXTURE_COST_ERROR']) {
        if (failedCostReadsLeft > 0) failedCostReadsLeft -= 1;
        return new Response('Unavailable', { status: 503 });
      }
      if (holdCostReload) {
        holdCostReload = false;
        trace('cost reload waiting');
        await new Promise<void>(resolve => request.signal.addEventListener('abort', () => resolve(), { once: true }));
      }
      quotaRetry?.resolve();
      return Response.json({ data: session() });
    }
    if (url.pathname === '/api/session') return Response.json({ data: session() });
    if (url.pathname.endsWith('/prompt')) {
      const body = await request.json() as { text: string; delivery: string; files?: unknown[] };
      const instructions = instructionsOf(body.text);
      if (body.delivery !== 'steer') return new Response('delivery must be steer', { status: 400 });
      const inbox = { id: `msg_fixture_${++inboxSequence}`, delivery: 'steer' };
      if (instructions.includes('[hold-ack]')) {
        trace('steer waiting');
        await new Promise<void>(resolve => request.signal.addEventListener('abort', () => resolve(), { once: true }));
      }
      if (instructions.includes('[early-interrupt]')) {
        const admission = Promise.withResolvers<void>();
        admitAfterInterrupt = admission.resolve;
        trace('initial prompt waiting');
        await admission.promise;
        trace('admitted');
        event('session.inbox.delivered', { inboxID: inbox.id });
        event('session.execution.started', {});
        return Response.json({ data: inbox });
      }
      if (lateAdmission) {
        clearTimeout(timer);
        event('session.execution.succeeded', {});
        if (cancelAdmission) event('session.inbox.cancelled', { inboxID: inbox.id });
        else {
          event('session.execution.started', {});
          setTimeout(() => {
            event('session.inbox.delivered', { inboxID: inbox.id });
            event('session.text.delta', { delta: 'Late follow-up answered' });
            event('session.step.ended', { tokens: { input: 17, output: 3 } });
            event('session.execution.succeeded', {});
          }, 50);
        }
        lateAdmission = false;
        return Response.json({ data: inbox });
      }
      event('session.inbox.delivered', { inboxID: inbox.id });
      if (instructions.includes('[background-work]')) {
        event('session.created', { sessionID: 'ses_child', parentID: sessionID, title: 'Review the async parser' });
        event('session.execution.started', { sessionID: 'ses_child' });
        event('experimental.job.updated', { info: { sessionID, id: 'child-job', kind: 'subagent', childSessionID: 'ses_child', description: 'Review the async parser', status: 'running' } });
        for (const [id, command] of [['shell-live', 'Watch the build'], ['shell-done', 'Already ended']] as const) {
          const info = { id, kind: 'shell', sessionID, command };
          event('experimental.job.updated', { info: { ...info, status: 'running' } });
          if (id === 'shell-done') event('experimental.job.updated', { info: { ...info, status: 'completed' } });
        }
      }
      if (instructions.includes('[child-work]')) {
        event('session.created', { sessionID: 'ses_followup', parentID: sessionID, title: 'Review the follow-up' });
        event('session.execution.started', { sessionID: 'ses_followup' });
        event('session.text.delta', { delta: 'child started' });
      }
      if (instructions.includes('[quota-retry]') || instructions.includes('[rate-retry]')) {
        // OpenCode's retry of a provider error: a spent quota retries until interrupted, a passing rate limit then answers.
        const quota = instructions.includes('[quota-retry]');
        if (quota) quotaRetry = Promise.withResolvers<void>();
        event('session.execution.started', {});
        event('session.retry.scheduled', { assistantMessageID: 'msg_answer', attempt: 2, at: Date.now() + 900_000, error: quota
          ? { type: 'provider.rate-limit', message: 'OpenCode Go usage limit reached (weekly, resets in 2d 18h).', status: 429, retryAfterMs: 237_600_000 }
          : { type: 'provider.rate-limit', message: 'Too many requests', status: 429 } });
        if (!quota) {
          event('session.text.delta', { delta: 'answered after a retry' });
          event('session.execution.succeeded', {});
        }
        return Response.json({ data: inbox });
      }
      if (instructions.includes('[interrupted]')) {
        event('session.execution.interrupted', {});
        return Response.json({ data: inbox });
      }
      if (body.text === '[child-permission]') {
        event('session.created', { sessionID: 'ses_child', parentID: sessionID });
        event('permission.asked', { sessionID: 'ses_child', id: 'permission_child', action: 'shell', metadata: { command: 'git status' } });
        return Response.json({ data: inbox });
      }
      if (instructions.includes('[slow]')) {
        ended = false;
        lateAdmission = instructions.includes('[late-admission]');
        cancelAdmission = instructions.includes('[cancelled]');
        event('session.execution.started', {});
        const tool = async () => {
          const gate = process.env['OPENCODE_FIXTURE_TOOL_GATE'];
          while (gate && !await Bun.file(gate).exists()) await Bun.sleep(10);
          event('session.tool.input.started', { id: 'shell-1', name: 'shell' });
          event('session.tool.called', { id: 'shell-1', input: { command: 'git status', cwd: process.cwd() } });
          event('session.tool.success', { id: 'shell-1', content: [{ type: 'text', text: 'working tree clean' }], metadata: { exit: 0 } });
          if (instructions.includes('[usage-after-tool]')) {
            charge(0.01);
            failedCostReadsLeft = instructions.includes('[fail-cost-read]') ? 1 : 0;
            event('session.step.ended', { tokens: { input: 17, output: 3 } });
            trace('step ended');
          }
          if (instructions.includes('[finish-after-tool]')) {
            clearTimeout(timer);
            ended = true;
            event('session.execution.succeeded', {});
            trace('execution ended');
          }
        };
        setTimeout(() => void tool(), 400);
        if (!process.env['OPENCODE_FIXTURE_TOOL_GATE']) timer = setTimeout(() => { charge(0.01); event('session.execution.succeeded', {}); }, 4000);
      } else if (instructions.includes('[idle-compact]')) {
        // A run on the old conversation, then, once it ended and the trace holds
        // `later`, a compaction OpenCode ends between runs and (at `later-measure`)
        // a step on what is left.
        event('session.step.ended', { tokens: { input: 25000, output: 500 } });
        event('session.execution.succeeded', {});
        void (async () => {
          while (!existsSync(traceFile!) || !readFileSync(traceFile!, 'utf8').includes('later\n')) await Bun.sleep(10);
          event('session.compaction.started', {});
          event('session.compaction.ended', {});
          trace('idle-compacted');
          while (!readFileSync(traceFile!, 'utf8').includes('later-measure\n')) await Bun.sleep(10);
          event('session.step.ended', { tokens: { input: 4000, output: 200 } });
          trace('idle-measured');
        })();
      } else if (instructions.includes('[compact]')) {
        // An automatic compaction inside the run: a step on the old conversation,
        // the compaction, then (once the trace holds `measure`) a step on what is left.
        event('session.execution.started', {});
        void (async () => {
          event('session.step.ended', { tokens: { input: 25000, output: 500 } });
          event('session.compaction.started', {});
          event('session.compaction.ended', {});
          trace('compacted');
          while (!readFileSync(traceFile!, 'utf8').includes('measure\n')) await Bun.sleep(10);
          event('session.step.ended', { tokens: { input: 4000, output: 200 } });
          trace('measured');
          while (!readFileSync(traceFile!, 'utf8').includes('end\n')) await Bun.sleep(10);
          event('session.text.delta', { delta: 'compacted' });
          event('session.execution.succeeded', {});
        })();
      } else {
        event('session.text.delta', { delta: `Received: ${body.text}; images: ${body.files?.length ?? 0}\n` });
        if (body.text.includes('[done]') || body.text.includes('Background work did not finish')) {
          if (instructions.includes('[fail-cost-read]')) failedCostReadsLeft = 1;
          if (instructions.includes('[fail-two-cost-reads]')) failedCostReadsLeft = 2;
          if (instructions.includes('[hold-cost-reload]')) holdCostReload = true;
          if (costFile) charge(0.02);
          event('session.step.ended', { tokens: { input: 17, output: 3 } });
          event('session.execution.succeeded', {});
        }
      }
      return Response.json({ data: inbox });
    }
    if (url.pathname.endsWith('/interrupt')) {
      trace('interrupt');
      const retry = quotaRetry;
      if (retry) {
        await retry.promise;
        quotaRetry = undefined;
        await Bun.sleep(200);
        trace('retry stopped');
      }
      clearTimeout(timer);
      if (!ended) event('session.execution.interrupted', {});
      const admit = admitAfterInterrupt;
      admitAfterInterrupt = undefined;
      admit?.();
    }
    if (url.pathname === '/api/session/ses_child/permission/permission_child/reply') {
      const body = await request.json() as { decision: string };
      event('permission.replied', { sessionID: 'ses_child', requestID: 'permission_child' });
      event('session.text.delta', { delta: body.decision === 'once' ? 'child allowed' : 'child denied' });
      event('session.execution.succeeded', {});
    }
    return Response.json({});
  } });
  console.log(JSON.stringify({ url: server.url.origin }));
  await Bun.stdin.text();
  server.stop(true);
  process.exit(0);
}
