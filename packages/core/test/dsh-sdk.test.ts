import { existsSync, mkdirSync, writeFileSync, mkdtempSync, realpathSync } from 'node:fs';
import { expect, spyOn, test } from 'bun:test';
import { join } from 'node:path';
import { DSH_GATEWAY_ROUTE } from '@boite/contracts';
import { png } from './fixtures/fake-sdk.ts';
import { tmpdir } from 'node:os';
import { DshPeer } from '../src/drivers/dsh/rpc.ts';
import { processPlatform } from '../src/platform/index.ts';
import { removeDir, startTurn } from './harness.ts';
import { dshHarness, gatewayFixture } from './dsh-harness.ts';

// Real SDK + local, deterministic chat completions. No subscription or installed account required.
const bin = process.env.BOITE_DSH_BIN;
test.skipIf(!bin || !processPlatform.isolateAgent)('dsh summarizes concurrently and replaces the same prefix at the next step, then resumes a fork', async () => {
  let tools: string[] = [];
  let imagePath = '';
  let step = 0, summaries = 0, concurrent = false;
  const secondRequest = Promise.withResolvers<void>();
  const efforts: (string | undefined)[] = [];
  let thinking: unknown;
  const go = gatewayFixture(async req => {
    const body = await req.json() as { tools?: { function: { name: string } }[]; messages: unknown[]; model: string; stream: boolean; reasoning_effort?: string; thinking?: unknown };
    if (body.model !== DSH_GATEWAY_ROUTE || !req.headers.get('x-opencode-session')) return new Response(null, { status: 400 });
    if (body.tools) tools = body.tools.map(t => t.function.name);
    efforts.push(body.reasoning_effort);
    if (!body.stream) return Response.json({ usage: { opencode: { billing_source: 'go' } }, choices: [{ message: { content: 'Test' } }] });
    thinking = body.thinking;
    const summary = JSON.stringify(body.messages.at(-1)).includes('CONTEXT CHECKPOINT');
    if (summary) {
      summaries++;
      await secondRequest.promise;
      if (summaries === 1) concurrent = step === 2;
    } else if (++step === 2) {
      secondRequest.resolve();
      const text = JSON.stringify(body.messages);
      imagePath = text.match(/(\/[^"\s\\]+\/objects\/[a-f0-9]{2}\/[a-f0-9]{64})/)?.[1] ?? '';
    }
    const id = 'cmpl-' + crypto.randomUUID();
    const chunk = (delta: object, finish_reason: string | null = null, usage?: object) => 'data: ' + JSON.stringify({
      id, object: 'chat.completion.chunk', created: 123, model: body.model, choices: [{ index: 0, delta, finish_reason }], usage,
    }) + '\n\n';
    const tool = !summary && step <= 2;
    const prompt_tokens = !tool ? 120 : step === 1 ? 85000 : 101000;
    const delta = tool ? { tool_calls: [{ index: 0, id: 'read' + step, type: 'function',
      function: { name: step === 1 ? 'read' : 'read_image',
        arguments: JSON.stringify({ file_path: step === 1 ? 'sample.txt' : imagePath }) } }] } : { content: summary ? 'Summary' : 'Done' };
    return new Response(chunk({ role: 'assistant', reasoning_content: 'thinking' }) + chunk(delta) +
      chunk({}, tool ? 'tool_calls' : 'stop', { prompt_tokens, completion_tokens: 5, total_tokens: prompt_tokens + 5, billing_source: 'go' }) +
      'data: [DONE]\n\n', { headers: { 'content-type': 'text/event-stream' } });
  });
  const driver = await dshHarness(go.url.origin + '/v1', bin);
  const { dir, threadId, client, last } = driver;
  const initialize = spyOn(DshPeer.prototype, 'initialize');
  const ledger = spyOn(driver.h.core.hooks, 'record');
  try {
    await client.call('threads.update', { threadId, permissionMode: 'yolo' });
    await client.call('mcp.save', { name: 'Local tools', enabled: true, scope: 'global', projectIds: [],
      transport: 'stdio', command: process.execPath, args: [join(import.meta.dir, 'fixtures', 'stdio-mcp.ts')] });
    const hooks = join(driver.account.isolationDir!, 'hooks');
    if (existsSync(hooks)) throw Error('This test requires an isolated hooks directory');
    mkdirSync(hooks);
    const canary = join(driver.h.dataDir, 'private-fixture');
    writeFileSync(canary, 'private test fixture');
    const verify = [
      'if env | grep -q ^BOITEOS_; then exit 2; fi',
      'if cat ' + JSON.stringify(canary) + ' 2>/dev/null; then exit 2; fi',
      'if ! test -s where.txt; then boite where > where.txt || exit 2; fi',
    ];
    for (const dialect of ['claude', 'codex']) {
      writeFileSync(join(hooks, dialect + '.json'), JSON.stringify({ hooks: { PreToolUse: [
        { matcher: '.*', hooks: [{ type: 'command', command: [...verify, 'echo ' + dialect + ' >> hooks.log'].join('; ') }] },
      ] } }));
    }
    await Bun.write(join(dir, 'sample.txt'), 'ordinary content');
    const finished = client.next('turn.finished', t => t.threadId === threadId, 40000);
    await client.call('turns.start', { threadId, prompt: 'Hi there '.repeat(13000), attachments: [
      { kind: 'image', data: Buffer.from(png(192, 192, [0, 0, 255])).toString('base64'), mimeType: 'image/png', name: 'sample.png' },
    ] });
    const done = await finished;
    expect(done.error).toBeNull();
    expect(done.usage?.outputTokens).toBe(20);
    const reply = await last();
    const cards = reply.parts.filter(p => p.type === 'tool');
    expect(imagePath).toContain('/objects/');
    expect(await Bun.file(join(dir, 'where.txt')).text()).toContain(threadId);
    console.log('boite where from the isolated SDK returned the current thread');
    expect(cards.map(p => p.name)).toEqual(['read', 'read_image']);
    expect(cards.filter(p => p.status !== 'done')).toEqual([]);
    const compact = reply.parts.find(p => p.type === 'compaction');
    expect(compact).toMatchObject({ trigger: 'auto', background: true });
    expect(compact!.preTokens).toBeGreaterThan(compact!.postTokens!);
    expect(tools.includes('mcp__mcp__search')).toBe(true);
    expect(ledger.mock.calls.map(([, report]) => report.outcome)).toEqual(['ok', 'ok', 'ok', 'ok']);
    const runs = await Bun.file(join(dir, 'hooks.log')).text();
    expect(runs.trim().split(/\s+/).sort()).toEqual(['claude', 'claude', 'codex', 'codex']);
    expect(summaries).toBe(1);
    expect(concurrent).toBe(true);
    expect(new Set(efforts)).toEqual(new Set(['max']));
    const peer = initialize.mock.contexts.at(-1) as DshPeer;
    const objects = () => [...new Bun.Glob('**/objects/*/*').scanSync(driver.account.isolationDir!)].sort();
    const before = objects();
    expect(before.length).toBeGreaterThan(0);
    const late = Buffer.from(png(192, 192, [255, 0, 0])).toString('base64');
    expect(await peer.call('boite/steer', { sessionId: done.checkpoint!.sessionId,
      contentBlocks: [{ type: 'image', data: late, mimeType: 'image/png' }] })).toEqual({ accepted: false });
    expect(objects()).toEqual(before);
    const fork = await client.call('threads.fork', { threadId, messageId: reply.id });
    await client.call('threads.subscribe', { threadId: fork.id });
    await client.call('threads.update', { threadId: fork.id, effort: 'off' });
    const next = await startTurn(client, fork.id, 'continue', 30000);
    expect((await next.finished).error).toBeNull();
    expect(thinking).toEqual({ type: 'disabled' });
    expect(efforts.at(-1)).toBeUndefined();
    const manual = client.next('turn.finished', t => t.threadId === fork.id, 30000);
    await client.call('threads.compact', { threadId: fork.id });
    expect((await manual).error).toBeNull();
    console.log('SDK in-turn copy', JSON.stringify(compact), 'concurrent=' + concurrent, 'fork resumed');
  } finally {
    initialize.mockRestore();
    ledger.mockRestore();
    await driver.close();
    await go.stop(true);
  }
}, 100000);

test.skipIf(process.platform !== 'darwin' && !(bin && process.platform === 'linux'))('isolated Node can reach the loopback relay but cannot connect to a Unix socket in the project', async () => {
  const root = realpathSync(mkdtempSync(join(tmpdir(), 'dsh-net-')));
  const home = join(root, 'data', 'accounts', 'dsh'), cwd = join(root, 'repo'), scratch = join(root, 'tmp');
  const socket = { data() {} };
  const relay = Bun.listen({ hostname: '127.0.0.1', port: 0, socket });
  let daemon;
  try {
    mkdirSync(home, { recursive: true });
    mkdirSync(cwd);
    mkdirSync(scratch);
    daemon = Bun.listen({ unix: join(cwd, 'local.sock'), socket });
    // Prefer Homebrew's dynamically linked Node even when CI prepends a standalone build.
    const brew = '/opt/homebrew/bin/node';
    const node = process.platform === 'darwin' && existsSync(brew) ? brew : Bun.which('node')!;
    const config = '/opt/homebrew/etc/openssl@3/openssl.cnf';
    const script = `
      const fs = require('node:fs'), net = require('node:net');
      if (process.platform === 'darwin') fs.readFileSync('/System/Library/CoreServices/SystemVersion.plist');
      if (${existsSync(config)}) require('node:assert').throws(
        () => fs.openSync(${JSON.stringify(config)}, 'r'), e => ['EPERM', 'EACCES'].includes(e.code));
      require('node:crypto').createHash('sha256').update('dsh').digest();
      fs.closeSync(fs.openSync(process.env.HOME + '/..', 'r'));
      net.connect(${relay.port}, '127.0.0.1').on('connect', function () {
        this.end();
        net.connect('local.sock').on('connect', () => process.exit(1))
          .on('error', e => process.exit(['EPERM', 'EACCES'].includes(e.code) ? 0 : 2));
      });
    `;
    const { command, args, env } = processPlatform.isolateAgent!({ executable: node, program: node, args: ['-e', script], home, cwd, scratch });
    const result = Bun.spawnSync({ cmd: [command, ...args], cwd, env: { HOME: home, ...env }, stderr: 'pipe', timeout: 5000 });
    expect(result.exitCode, result.stderr.toString()).toBe(0);
  } finally { daemon?.stop(true); relay.stop(true); await removeDir(root); }
});

test.skipIf(!bin || process.platform !== 'linux')('dsh shell can use a linked worktree without access to the core', async () => {
  const root = mkdtempSync(join(tmpdir(), 'dsh-worktree-'));
  const project = join(root, 'repo'), cwd = join(root, 'tree'), scratch = join(root, 'tmp');
  const home = join(root, 'data', 'accounts', 'dsh');
  const env = { HOME: home, PATH: process.env.PATH, GIT_CONFIG_NOSYSTEM: '1' };
  try {
    mkdirSync(home, { recursive: true });
    mkdirSync(scratch);
    const run = (dir: string, ...cmd: string[]) => {
      const result = Bun.spawnSync({ cmd, cwd: dir, env, stdout: 'pipe', stderr: 'pipe' });
      if (!result.success) throw Error(result.stderr.toString() || 'Command failed: ' + cmd[0]);
      return result.stdout.toString();
    };
    run(root, 'git', 'init', '-q', project);
    run(project, 'git', '-c', 'user.name=Test', '-c', 'user.email=test@example.invalid', 'commit', '-qm', 'init', '--allow-empty');
    run(project, 'git', 'worktree', 'add', '-q', '--detach', cwd);
    writeFileSync(join(root, 'data', 'canary'), 'private');
    const { command, args } = processPlatform.isolateAgent!({ executable: '/bin/sh', program: bin!, home, scratch, cwd, project,
      args: ['-ec', 'mkdir a b && touch a/file && mv a/file b/file && git add b/file && git status --short; ' +
        'if cat ../data/canary 2>/dev/null; then exit 1; fi'] });
    expect(run(cwd, command, ...args)).toContain('A  b/file');
  } finally { await removeDir(root); }
});
