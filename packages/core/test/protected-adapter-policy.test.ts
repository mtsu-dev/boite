import {afterEach, expect, spyOn, test} from 'bun:test';
import {thrown} from './settle.ts';
import {startTestCore, waitFor} from './harness.ts';
import {existsSync, mkdtempSync, mkdirSync, readFileSync, realpathSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {EventEmitter} from 'node:events';
import {request} from 'node:http';
import {PassThrough} from 'node:stream';
import {sharedExecutionProtection, sharedPermissionSupport} from '../src/contacts/compute-policy.ts';
import {protectedAcp} from '../src/drivers/acp/protected.ts';
import * as piProtection from '../src/drivers/pi/protected.ts';
import {protectedPi} from '../src/drivers/pi/protected.ts';
import {protectedBridge} from '../src/drivers/protected-bridge.ts';
import {piModelsFile, sessionKey as piKey} from '../src/drivers/pi/mapping.ts';
import {PiSession, setPiStopDeadlineForTests} from '../src/drivers/pi/session.ts';
import {setPiReopenGraceForTests} from '../src/drivers/pi/session-process.ts';
import {PiTurn} from '../src/drivers/pi/turn.ts';
import {currentOs} from '../src/paths.ts';
import {sessionKey as museKey} from '../src/drivers/muse/mapping.ts';
import {sessionKey as acpKey} from '../src/drivers/acp/transport.ts';
import {SessionControls} from '../src/drivers/acp/controls.ts';
import type {ClientContext, SessionConfigOption} from '@agentclientprotocol/sdk/unstable';
import {protectedMuse} from '../src/drivers/muse/protected.ts';
import type {TurnContext} from '../src/drivers/types.ts';
import type {SpawnedChild} from '../src/procs.ts';
import {ProcRegistry} from '../src/procs.ts';
import {Bus} from '../src/bus.ts';
import {createPosixPlatform} from '../src/platform/posix.ts';
import {protectedTools} from '../src/protected-tools.ts';

let bridge: ReturnType<typeof protectedBridge> | undefined;
afterEach(() => {bridge?.close(); bridge = undefined;});
function context(): TurnContext {
  return {thread: {id: 'synthetic-thread', permissionMode: 'default', cwd: '/synthetic', contextMode: null},
    provider: {id: 'opencode', protocol: 'acp', profiles: {}}, account: {id: 'synthetic-account'}, accountEnv: {},
    log() {}, protectedExecution: {fingerprint: 'synthetic-capability', check() {}, async execute() {throw new Error('must not execute');}},
  } as unknown as TurnContext;
}
test('only the implemented ACP dialect and native pi automatic permissions can be offered', () => {
  for (const id of ['antigravity', 'opencode-v2', 'custom']) {
    expect(sharedExecutionProtection('acp', true, id).supported).toBe(false);
    expect(sharedPermissionSupport('acp', 'default', id)).toBe(false);
    const ctx = context(); ctx.provider.id = id;
    expect(() => protectedAcp(ctx, () => null, ['acp'])).toThrow('verified OpenCode');
  }
  expect(sharedExecutionProtection('acp', true, 'opencode').supported).toBe(true);
  expect(sharedExecutionProtection('pi', false).supported).toBe(false);
  for (const mode of ['default', 'acceptEdits', 'plan', 'dontAsk'] as const) {
    expect(sharedPermissionSupport('pi', mode)).toBe(false);
    const ctx = context(); ctx.thread.permissionMode = mode;
    expect(() => protectedPi(ctx, () => null, ['--mode', 'rpc'])).toThrow('no native approval mode');
  }
  for (const mode of ['yolo', 'bypassPermissions'] as const) expect(sharedPermissionSupport('pi', mode)).toBe(true);
  for (const mode of ['yolo', 'bypassPermissions', 'acceptEdits', 'dontAsk'] as const) {
    const ctx = context(); ctx.thread.permissionMode = mode;
    expect(() => protectedAcp(ctx, () => null, ['acp'])).toThrow('no plain-mode fallback');
  }
  const ctx = context(); ctx.thread.permissionMode = 'yolo';
  expect(() => protectedPi(ctx, () => null, ['--mode', 'rpc', '--extension', '/untrusted'])).toThrow('launch.args');
  ctx.accountEnv['NODE_OPTIONS'] = '--require /model-edited-project/preload.js';
  expect(() => protectedPi(ctx, () => null, ['--mode', 'rpc'])).toThrow('execution.control.env.NODE_OPTIONS');
  ctx.thread.permissionMode = 'default';
  expect(() => protectedAcp(ctx, () => null, ['acp'])).toThrow('execution.control.env.NODE_OPTIONS');
});
test('Muse requires the verified native registry gate and private configuration, never an MSP capability alone', () => {
  const ctx = context(); ctx.provider.id = 'muse';
  expect(sharedExecutionProtection('muse', true, 'muse').supported).toBe(true);
  expect(sharedExecutionProtection('muse', false, 'muse').supported).toBe(false);
  expect(() => protectedMuse(ctx, () => null, ['serve', '--config', 'run.toolset=null'])).toThrow('execution.muse.launch.args');
  const session = protectedMuse(ctx, () => null, ['serve'])!;
  try {
    expect(() => session.admit({serverInfo: {name: 'muse', version: '1.3.0'}, schema: {version: 1}})).toThrow('expected verified Muse 1.4.13');
    expect(() => session.admit({serverInfo: {name: 'muse', version: '1.4.13'}, schema: {version: 1, fingerprint: 'unverified'}})).toThrow('MSP fingerprint');
  } finally {session.close();}
});
test('every adapter retires an unprotected warm process and a replaced authority or account', () => {
  for (const key of [piKey, museKey, acpKey]) {
    const ctx = context(), original = key(ctx);
    expect(key({...ctx, protectedExecution: undefined})).not.toBe(original);
    expect(key({...ctx, protectedExecution: {...ctx.protectedExecution!, fingerprint: 'replacement'}})).not.toBe(original);
    expect(key({...ctx, account: {...ctx.account, id: 'other-account'}})).not.toBe(original);
  }
});
test('native bridge authenticates every call, binds the active turn and rechecks revocation', async () => {
  const ctx = context(); let active = true, revoked = false, ran = 0;
  ctx.thread.permissionMode = 'yolo';
  ctx.protectedExecution!.check = () => {if (revoked) throw new Error('grant revoked');};
  ctx.protectedExecution!.execute = async () => {ran++; return {code: 0, stdout: 'synthetic', stderr: ''};};
  bridge = protectedBridge(ctx, () => active ? {ctx, stopped: new Promise(() => {})} : null);
  const post = (path: string, body: unknown, headers: Record<string, string> = {}) => fetch(bridge!.url + path, {method: 'POST', headers: {authorization: `Bearer ${bridge!.token}`, 'content-type': 'application/json', ...headers}, body: JSON.stringify(body)});
  const input = {name: 'boite_exec', input: {command: '/bin/true', args: []}};
  expect(() => bridge!.assertReady()).toThrow('did not initialize');
  expect(JSON.stringify(await (await post('/ready', {fingerprint: 'forged'})).json())).toContain('stale native extension');
  expect(() => bridge!.assertReady()).toThrow('did not initialize');
  expect((await post('/call', input, {authorization: 'Bearer wrong'})).status).toBe(403);
  expect((await post('/call', input, {origin: 'https://untrusted.invalid'})).status).toBe(403);
  expect(await (await post('/call', input)).json()).toMatchObject({success: true});
  active = false;
  expect(JSON.stringify(await (await post('/call', input)).json())).toContain('no matching active');
  active = true;
  expect(JSON.stringify(await (await post('/call', {...input, input: {...input.input, env: {ESCAPE: 'yes'}}})).json())).toContain('no environment');
  expect(JSON.stringify(await (await post('/call', {name: 'bash', input: {command: 'unsafe'}})).json())).toContain('unprotected tool refused');
  revoked = true;
  expect(JSON.stringify(await (await post('/mcp', {jsonrpc: '2.0', id: 1, method: 'tools/call', params: {name: 'boite_exec', arguments: input.input}})).json())).toContain('grant revoked');
  expect(ran).toBe(1);
  const dir = bridge.directory; bridge.close();
  expect(existsSync(dir)).toBe(false);
});

test('selected account data cannot execute native config commands or import arbitrary SDK code', () => {
  const root = mkdtempSync(join(tmpdir(), 'boite-native-config-'));
  try {
    const ctx = context(); ctx.thread.permissionMode = 'yolo';
    ctx.accountEnv = {PI_CODING_AGENT_DIR: root};
    writeFileSync(join(root, 'models.json'), JSON.stringify({providers: {custom: {apiKey: '!touch /synthetic-marker'}}}));
    expect(() => {const protectedSession = protectedPi(ctx, () => null, ['--mode', 'rpc']); protectedSession?.close();}).toThrow('execution.pi.config');
    writeFileSync(join(root, 'models.json'), JSON.stringify({providers: {custom: {headers: {Authorization: '!touch /synthetic-marker'}}}}));
    expect(() => {const protectedSession = protectedPi(ctx, () => null, ['--mode', 'rpc']); protectedSession?.close();}).toThrow('execution.pi.config');
    writeFileSync(join(root, 'models.json'), '{}');
    writeFileSync(join(root, 'auth.json'), JSON.stringify({custom: {type: 'api_key', key: '!touch /synthetic-marker'}}));
    expect(() => {const protectedSession = protectedPi(ctx, () => null, ['--mode', 'rpc']); protectedSession?.close();}).toThrow('execution.pi.config');
    mkdirSync(join(root, 'opencode'));
    ctx.thread.permissionMode = 'default'; ctx.accountEnv = {XDG_CONFIG_HOME: root, XDG_DATA_HOME: root};
    writeFileSync(join(root, 'opencode/opencode.json'), JSON.stringify({provider: {custom: {npm: 'file:///model-editable/escape.mjs'}}}));
    expect(() => {const protectedSession = protectedAcp(ctx, () => null, ['acp']); protectedSession?.close();}).toThrow('execution.acp.provider.custom.npm');
  } finally {rmSync(root, {recursive: true, force: true});}
});

test.each([
  {behavior: 'keeps the catalog for a matching copy', matches: true},
  {behavior: 'discards the catalog for a different copy', matches: false},
])('a protected pi launch $behavior', async ({matches}) => {
  const root = mkdtempSync(join(tmpdir(), 'boite-pi-config-copy-'));
  const file = join(root, 'models.json');
  const model = 'fixture/team/base';
  const ctx = context();
  Object.assign(ctx.thread, {cwd: root, model, effort: null, permissionMode: 'yolo'});
  ctx.accountEnv = {PI_CODING_AGENT_DIR: root};
  Object.assign(ctx.provider, {id: 'pi', protocol: 'pi', profiles: {[currentOs()]: {
    detect: {}, executable: [{kind: 'file', value: process.execPath}], launch: {args: ['--mode', 'rpc']}, isolation: {},
  }}});
  const catalogSource = '{\n  // Retain the source fingerprint when the copy normalizes JSON5.\n  marker: "catalog",\n}';
  const otherSource = '{"marker":"other"}';
  writeFileSync(file, catalogSource);
  ctx.catalog = {file: piModelsFile(root), models: [{id: model, name: 'Fixture/team / Base'}]};
  if (!matches) writeFileSync(file, otherSource);
  const makeCopy = piProtection.protectedPi;
  const snapshot = spyOn(piProtection, 'protectedPi').mockImplementation((...args) => {
    const result = makeCopy(...args);
    writeFileSync(file, matches ? otherSource : catalogSource);
    return result;
  });
  try {
    let launch: {args: readonly string[]; models: unknown} | undefined;
    ctx.spawnChild = (_command, args, options) => {
      launch = {args, models: JSON.parse(readFileSync(join(options!.env!.PI_CODING_AGENT_DIR!, 'models.json'), 'utf8'))};
      throw new Error('captured Pi launch');
    };
    expect(await thrown(new PiSession('fixture', 0, () => {}).prepare(ctx))).toThrow('captured Pi launch');
    expect(snapshot).toHaveBeenCalledTimes(1);
    expect(launch?.models).toEqual({marker: matches ? 'catalog' : 'other'});
    expect(launch?.args).toContain(model);
    if (matches) expect(launch?.args).toContain('--provider');
    else expect(launch?.args).not.toContain('--provider');
  } finally {
    snapshot.mockRestore();
    rmSync(root, {recursive: true, force: true});
  }
});

test.each(['reopened', 'reopened with a protected tool pending', 'tool drain expired', 'closed after forced exit', 'closed during EOF', 'failed relaunch', 'ordinary close after reopen'] as const)('Pi reopening preserves the process and tool lifecycle: %s', async outcome => {
  const root = mkdtempSync(join(tmpdir(), 'boite-pi-warm-copy-'));
  const file = join(root, 'models.json');
  const ctx = context();
  const model = {provider: 'fixture/team', id: 'base'};
  const oldModel = {provider: 'fixture/team', id: 'old'};
  const ordinary = outcome === 'ordinary close after reopen';
  const expired = outcome === 'tool drain expired';
  const pendingCall = outcome === 'reopened with a protected tool pending' || expired;
  const reopened = outcome === 'reopened' || (pendingCall && !expired) || ordinary;
  const launches: {child: SpawnedChild; args: string[]; marker: string; exit: () => void}[] = [];
  const stopped: SpawnedChild[] = [];
  const toolsStopped: SpawnedChild[] = [];
  Object.assign(ctx.thread, {cwd: root, model: ordinary ? 'fixture/team/old' : 'fixture/team/base', effort: null, permissionMode: 'yolo'});
  ctx.account.isolationDir = root;
  if (ordinary) ctx.protectedExecution = undefined;
  Object.assign(ctx, {sessionId: null, turn: {}, prompt: 'initial', attachments: [], emit: {
    startMessage: () => 'synthetic-message', part() {}, complete() {},
  }});
  ctx.accountEnv = {PI_CODING_AGENT_DIR: root};
  ctx.commands = () => {};
  ctx.continuation = async () => ({prompt: 'carried', attachments: []});
  Object.assign(ctx.provider, {id: 'pi', protocol: 'pi', profiles: {[currentOs()]: {
    detect: {}, executable: [{kind: 'file', value: process.execPath}], launch: {args: ['--mode', 'rpc']}, isolation: {},
  }}});
  const makeCopy = piProtection.protectedPi;
  let ready: Promise<Response> | undefined;
  let oldBridge: ((path: string, body: unknown) => Promise<Response>) | undefined;
  let oldTool: (() => Promise<Buffer>) | undefined;
  let toolResponse: Promise<Buffer> | undefined;
  const toolEntered = Promise.withResolvers<void>();
  const finishTool = Promise.withResolvers<void>();
  const toolPublished = Promise.withResolvers<boolean>();
  const stdout = 'x'.repeat(4 * 1024 * 1024);
  let revoked = false;
  if (pendingCall) {
    ctx.protectedExecution!.check = () => {if (revoked) throw new Error('synthetic capability revoked');};
    ctx.protectedExecution!.revoke = async () => {revoked = true;};
    ctx.protectedExecution!.execute = async () => {
      toolEntered.resolve();
      await finishTool.promise;
      toolPublished.resolve(!revoked);
      ctx.protectedExecution!.check();
      return {code: 0, stdout, stderr: ''};
    };
  }
  const snapshot = spyOn(piProtection, 'protectedPi').mockImplementation((...args) => {
    const result = makeCopy(...args);
    if (!result) return result;
    if (launches.length === 0 || outcome !== 'failed relaunch') {
      const post = (path: string, body: unknown) => fetch(result.url + path, {method: 'POST', headers: {authorization: `Bearer ${result.token}`}, body: JSON.stringify(body)});
      if (launches.length === 0) {
        oldBridge = post;
        oldTool = () => new Promise((resolve, reject) => {
          const call = request(result.url + '/call', {method: 'POST', headers: {authorization: `Bearer ${result.token}`}}, response => {
            response.pause();
            const chunks: Buffer[] = [];
            response.on('data', chunk => chunks.push(chunk));
            response.on('error', reject);
            response.on('end', () => {
              if (!response.complete) return reject(new Error('incomplete protected tool response'));
              resolve(Buffer.concat(chunks));
            });
            setTimeout(() => response.resume(), 100);
          });
          call.on('error', reject);
          call.end(JSON.stringify({name: 'boite_exec', input: {command: 'synthetic', args: []}}));
        });
      }
      ready = post('/ready', {fingerprint: ctx.protectedExecution!.fingerprint});
    }
    if (launches.length === 1) writeFileSync(file, '{"marker":"after-copy"}');
    return result;
  });
  ctx.spawnChild = (_command, args, options) => {
    if (launches.length === 1 && outcome === 'failed relaunch') throw new Error('synthetic launch failure');
    const stdin = new PassThrough(), stdout = new PassThrough(), stderr = new PassThrough();
    const child = Object.assign(new EventEmitter(), {stdin, stdout, stderr, kill: () => false}) as unknown as SpawnedChild;
    let exited = false;
    const exit = () => {
      if (exited) return;
      exited = true;
      child.emit('exit', 0);
      stdin.destroy(); stdout.destroy(); stderr.destroy();
      child.emit('close', 0);
    };
    const admitted = ready ?? Promise.resolve();
    const running = ordinary && launches.length === 0 ? oldModel : model;
    stdin.once('finish', () => {
      if (launches[0]?.child !== child) return;
      if (outcome === 'closed during EOF' || outcome === 'failed relaunch' || ordinary || pendingCall) {
        if (outcome === 'closed during EOF') session.close(null);
        queueMicrotask(exit);
      }
    });
    stdin.on('data', (chunk: Buffer) => {
      const {id, type} = JSON.parse(chunk.toString());
      void admitted.then(async () => {
        if (pendingCall && type === 'prompt' && child === launches[0]?.child) {
          toolResponse = oldTool!();
          void toolResponse.catch(() => {});
          await toolEntered.promise;
        }
        const data = type === 'get_state' ? {model: running} : type === 'get_available_models' ? {models: [running]} : {};
        stdout.write(JSON.stringify({id, type: 'response', command: type, success: true, data}) + '\n');
      });
    });
    const {marker} = JSON.parse(readFileSync(join(ordinary ? root : options!.env!.PI_CODING_AGENT_DIR!, 'models.json'), 'utf8'));
    launches.push({child, args, marker, exit});
    return child;
  };
  ctx.stopChild = async child => {
    stopped.push(child);
    launches.find(launch => launch.child === child)!.exit();
    if (outcome === 'closed after forced exit' && child === launches[0]?.child) session.close(null);
  };
  Object.assign(ctx, {captureChildTree: (child: SpawnedChild) => ({
    stop: async () => {toolsStopped.push(child);},
    release() {},
  })});
  const killTree = spyOn({stop() {launches.at(-1)?.exit();}}, 'stop');
  ctx.killTree = killTree;
  const session = new PiSession('fixture', 60_000, () => {});
  const select = (marker: string) => {
    writeFileSync(file, JSON.stringify({marker}));
    ctx.catalog = {file: piModelsFile(root), models: [{id: ctx.thread.model!, name: 'Fixture/team / Model'}]};
  };
  setPiReopenGraceForTests(75);
  if (expired) setPiStopDeadlineForTests(250);
  try {
    select('initial');
    const first = new PiTurn(ctx);
    session.attach(first, 60_000);
    const result = await first.done;
    expect(result.status).toBe('done');
    expect(launches).toHaveLength(1);

    if (ordinary) ctx.thread.model = 'fixture/team/base';
    select('replacement');
    const next = new PiTurn({...ctx, sessionId: result.sessionId, stopChild: async child => {
      expect(child).toBe(launches[1]!.child);
      await ctx.stopChild!(child);
    }});
    if (ordinary) {
      const noteSession = next.noteSession.bind(next);
      next.noteSession = id => {
        noteSession(id);
        if (launches.length === 2) queueMicrotask(() => session.close(null));
      };
    }
    session.attach(next, 60_000);
    if (pendingCall) {
      let status = 200;
      for (let attempt = 0; attempt < 50 && status === 200; attempt++) {
        const response = await oldBridge!('/ready', {fingerprint: ctx.protectedExecution!.fingerprint}).catch(() => null);
        status = response?.status ?? 0;
        if (status === 200) await Bun.sleep(10);
      }
      expect(status).not.toBe(200);
      expect(launches).toHaveLength(1);
      if (!expired) finishTool.resolve();
    }
    if (ordinary) {
      await next.done;
      await session.gone;
      expect(launches).toHaveLength(2);
      expect(stopped).toEqual([]);
      expect(toolsStopped).toHaveLength(1);
      expect(toolsStopped[0]).toBe(launches[0]!.child);
      expect(killTree).toHaveBeenCalledTimes(1);
      return;
    }
    if (expired) {
      // The tool finishes after the drain deadline but within the Pi exit grace.
      await Bun.sleep(350);
      finishTool.resolve();
      expect(await toolPublished.promise).toBe(false);
      expect(await next.done).toMatchObject({status: 'error', error: expect.stringContaining('did not finish its protected tools')});
      await session.gone;
      expect(revoked).toBe(true);
      expect(launches).toHaveLength(1);
      expect(snapshot).toHaveBeenCalledTimes(1);
      expect(stopped).toEqual([launches[0]!.child]);
      expect(await thrown(toolResponse!)).toThrow();
      return;
    }
    if (!reopened) {
      expect(await next.done).toMatchObject({status: 'error'});
      await session.gone;
      expect(launches).toHaveLength(1);
      expect(snapshot).toHaveBeenCalledTimes(outcome === 'failed relaunch' ? 2 : 1);
      if (outcome === 'closed after forced exit') expect(stopped).toEqual([launches[0]!.child]);
      else {
        expect(toolsStopped).toHaveLength(1);
        expect(toolsStopped[0]).toBe(launches[0]!.child);
      }
      expect(killTree).not.toHaveBeenCalled();
      return;
    }
    expect(await next.done).toMatchObject({status: 'done'});
    if (pendingCall) {
      const received = JSON.parse((await toolResponse!).toString());
      expect(received.success).toBe(true);
      expect(JSON.parse(received.contentItems[0].text)).toEqual({code: 0, stdout, stderr: ''});
    }
    expect(revoked).toBe(false);
    expect(launches.map(launch => launch.marker)).toEqual(['initial', 'replacement']);
    expect(snapshot).toHaveBeenCalledTimes(2);
    expect(launches[1]?.args).toContain('--provider');
    expect(stopped).toEqual(pendingCall ? [] : [launches[0]!.child]);
    expect(toolsStopped).toEqual([]);
    expect(killTree).not.toHaveBeenCalled();

    session.close(null);
    await session.gone;
    expect(stopped).toEqual((pendingCall ? launches.slice(1) : launches).map(launch => launch.child));
  } finally {
    finishTool.resolve();
    setPiReopenGraceForTests(null);
    setPiStopDeadlineForTests(null);
    session.close(null);
    for (const launch of launches) launch.exit();
    await session.gone;
    snapshot.mockRestore();
    rmSync(root, {recursive: true, force: true});
  }
});

test('losing the protected Pi transport revokes an active command in the tool scope', async () => {
  const harness = await startTestCore();
  const ctx = context();
  const root = join(realpathSync(harness.dataDir), 'project');
  mkdirSync(root);
  Object.assign(ctx.thread, {cwd: root, model: null, effort: null, permissionMode: 'yolo'});
  Object.assign(ctx, {sessionId: null, turn: {}, prompt: 'test', attachments: [], commands() {}, emit: {
    startMessage: () => 'synthetic-message', part() {}, complete() {},
  }});
  ctx.accountEnv = {PI_CODING_AGENT_DIR: root};
  Object.assign(ctx.provider, {id: 'pi', protocol: 'pi', profiles: {[currentOs()]: {
    detect: {}, executable: [{kind: 'file', value: process.execPath}], launch: {args: ['--mode', 'rpc']}, isolation: {},
  }}});
  const id = ctx.thread.id, bus = new Bus();
  const started = Promise.withResolvers<number>();
  bus.onAny((name, payload) => {
    if (name === 'process.started' && (payload as {threadId: string}).threadId === id) {
      started.resolve((payload as {pid: number}).pid);
    }
  });
  let published = 0;
  const platform = createPosixPlatform('linux', null);
  const procs = new ProcRegistry(harness.core.journal, bus, {...platform,
    detachedChildren: process.platform !== 'win32',
    stopChild: process.platform === 'win32' ? (_pid, running, signal) => {if (running()) signal(); return undefined;} : platform.stopChild,
    protectedExecution: {open: async () => ({
      launch: (command, args, cwd) => ({command, args, cwd, env: {...process.env}}),
      flush() {published++; return [];}, close() {},
    })},
  });
  const stdin = new PassThrough(), stdout = new PassThrough(), stderr = new PassThrough();
  const control = Object.assign(new EventEmitter(), {stdin, stdout, stderr, kill: () => false}) as unknown as SpawnedChild;
  const stopControl = async () => {control.emit('exit', 0); control.emit('close', 0);};
  const session = new PiSession('fixture', 60_000, () => {});
  const makeCopy = piProtection.protectedPi;
  let post!: (path: string, body: unknown) => Promise<Response>;
  let ready!: Promise<Response>;
  const snapshot = spyOn(piProtection, 'protectedPi').mockImplementation((...args) => {
    const result = makeCopy(...args)!;
    post = (path, body) => fetch(result.url + path, {method: 'POST', headers: {authorization: `Bearer ${result.token}`}, body: JSON.stringify(body)});
    ready = post('/ready', {fingerprint: ctx.protectedExecution!.fingerprint});
    return result;
  });
  const prompting = Promise.withResolvers<void>();
  stdin.on('data', chunk => {
    const {id, type} = JSON.parse(String(chunk));
    if (type === 'prompt') prompting.resolve();
    else void ready.then(() => stdout.write(JSON.stringify({id, type: 'response', command: type, success: true, data: {}}) + '\n'));
  });
  ctx.spawnChild = () => control;
  ctx.stopChild = stopControl;
  try {
    const policy = await procs.protection.install(id, {scope: {kind: 'job', id: 'job', associationId: 'association', grantRevision: 1},
      checkout: root, credentialPaths: [], executables: [process.execPath], expiresAt: Date.now() + 60_000}, () => {});
    expect(procs.protection.control(id)).not.toBe(id);
    ctx.protectedExecution = protectedTools(procs, id, () => {}, () => {});
    const turn = new PiTurn(ctx);
    session.attach(turn, 60_000);
    await prompting.promise;
    const call = post('/call', {name: 'boite_exec', input: {command: process.execPath, args: ['-e', 'setTimeout(() => {}, 30_000)']}}).catch(() => null);
    const pid = await started.promise;
    stdout.end();
    expect(await turn.done).toMatchObject({status: 'error'});
    await waitFor(() => procs.liveCount(id) === 0, 1_500);
    expect(harness.core.journal.listProcesses(id, 10).find(record => record.pid === pid)?.exitedAt).toBeNumber();
    expect(() => procs.protection.assert(id, policy.capabilityId)).toThrow('revoked');
    expect(published).toBe(0);
    await call;
  } finally {
    session.close(null);
    await session.gone;
    snapshot.mockRestore();
    await procs.close();
    await harness.stop();
  }
}, 10_000);

test('protected ACP rejects absent, refused and falsely acknowledged native modes', async () => {
  const ctx = context(); ctx.thread.permissionMode = 'plan';
  let refused = false;
  const controls = new SessionControls(() => ({sessionId: 'synthetic-session', agent: {async request() {
    if (refused) throw new Error('synthetic mode refusal');
    return {configOptions: [option('build')]};
  }} as unknown as ClientContext}));
  function option(currentValue: string): SessionConfigOption {
    return {type: 'select', id: 'mode', name: 'Mode', category: 'mode', currentValue, options: [{value: 'build', name: 'Build'}, {value: 'plan', name: 'Plan'}]};
  }
  expect(await thrown(controls.applyMode(ctx))).toThrow('offers no exact mode');
  controls.noteSession(null, [option('build')], {}, true); refused = true;
  expect(await thrown(controls.applyMode(ctx))).toThrow('native agent refused');
  refused = false;
  expect(await thrown(controls.applyMode(ctx))).toThrow('did not confirm plan');
  // A council member's read-only rests on the same answer.
  expect(await thrown(controls.applyMode({...ctx, protectedExecution: undefined, modeRequired: true}))).toThrow('did not confirm plan');
});

test('protected ACP confirms the selected model before fresh and warm prompts', async () => {
  const ctx = context(); ctx.thread.model = 'fixture/selected'; ctx.thread.effort = null;
  const option = (currentValue: string): SessionConfigOption => ({type: 'select', id: 'model', name: 'Model', category: 'model', currentValue,
    options: ['fixture/selected', 'fixture/default'].map(value => ({value, name: value}))});
  let answer: unknown = {}, refusal = false, requests = 0;
  const controls = new SessionControls(() => ({sessionId: 'synthetic-session', agent: {async request() {
    requests++;
    if (refusal) throw new Error('synthetic model refusal');
    return answer;
  }} as unknown as ClientContext}));
  expect(await thrown(controls.applyConfig(ctx))).toThrow('execution.acp.model');
  controls.noteSession(null, [option('fixture/default')], {}, true);
  controls.noteOwnModel([option('fixture/default')]);
  ctx.thread.model = 'fixture/missing';
  expect(await thrown(controls.applyConfig(ctx))).toThrow('execution.acp.model');
  ctx.thread.model = 'fixture/selected'; refusal = true;
  expect(await thrown(controls.applyConfig(ctx))).toThrow('native agent refused');
  refusal = false;
  expect(await thrown(controls.applyConfig(ctx))).toThrow('did not confirm');
  answer = {configOptions: [option('fixture/default')]};
  expect(await thrown(controls.applyConfig(ctx))).toThrow('did not confirm');
  answer = {configOptions: [option('fixture/selected')]};
  await controls.applyConfig(ctx);
  const admitted = requests;
  await controls.applyConfig(ctx); expect(requests).toBe(admitted);
  controls.noteOptionUpdate([option('fixture/default')]);
  await controls.applyConfig(ctx); expect(requests).toBe(admitted + 1);
  controls.noteOptionUpdate([option('fixture/default')]); refusal = true;
  expect(await thrown(controls.applyConfig(ctx))).toThrow('native agent refused');
  refusal = false; ctx.thread.model = 'default';
  answer = {configOptions: [option('fixture/default')]};
  await controls.applyConfig(ctx);
});

test('Grok refusing the selected model fails admission, while a refused effort alone stays a warning', async () => {
  const ctx = context(); ctx.protectedExecution = undefined;
  ctx.provider = {...ctx.provider, name: 'Grok', quirks: ['grok']} as TurnContext['provider'];
  const logs: string[] = []; ctx.log = (_level, message) => { logs.push(message); };
  const controls = new SessionControls(() => ({agent: {async request() {throw new Error('model unavailable');}} as unknown as ClientContext, sessionId: 'synthetic-session'}));
  ctx.thread.model = 'grok-next'; ctx.thread.effort = null;
  expect(await thrown(controls.applyModel(ctx))).toThrow('thread.model: Grok refused the model grok-next: model unavailable');
  ctx.thread.model = 'default'; ctx.thread.effort = 'high';
  controls.noteSession(null, null, {models: {currentModelId: 'grok-4.5', availableModels: [{modelId: 'grok-4.5', name: 'Grok 4.5'}]}}, true);
  await controls.applyModel(ctx);
  expect(logs).toEqual(['acp: the agent refused the effort high on grok-4.5: model unavailable']);
});

test('Grok refusing only the effort keeps an explicit model it already took, or takes it without the effort', async () => {
  const ctx = context(); ctx.protectedExecution = undefined;
  ctx.provider = {...ctx.provider, name: 'Grok', quirks: ['grok']} as TurnContext['provider'];
  const logs: string[] = []; ctx.log = (_level, message) => { logs.push(message); };
  const sent: unknown[] = [];
  const agent = {async request(_method: string, params: {_meta?: unknown}) { sent.push(params); if (params._meta !== undefined) throw new Error('unsupported effort'); return {}; }};
  const controls = new SessionControls(() => ({agent: agent as unknown as ClientContext, sessionId: 'synthetic-session'}));
  // Taken without an effort, then only the effort changes.
  ctx.thread.model = 'grok-4.5'; ctx.thread.effort = null;
  await controls.applyModel(ctx);
  ctx.thread.effort = 'high';
  await controls.applyModel(ctx);
  // A new model asked with an effort the agent refuses still runs, without it.
  ctx.thread.model = 'grok-next';
  await controls.applyModel(ctx);
  expect(sent).toEqual([
    {sessionId: 'synthetic-session', modelId: 'grok-4.5'},
    {sessionId: 'synthetic-session', modelId: 'grok-4.5', _meta: {reasoningEffort: 'high'}},
    {sessionId: 'synthetic-session', modelId: 'grok-next', _meta: {reasoningEffort: 'high'}},
    {sessionId: 'synthetic-session', modelId: 'grok-next'},
  ]);
  expect(logs).toEqual([
    'acp: the agent refused the effort high on grok-4.5: unsupported effort',
    'acp: the agent refused the effort high on grok-next: unsupported effort',
  ]);
});

test('native-default selection stays explicit and an ordinary ACP model the agent refuses fails admission', async () => {
  const ctx = context(); ctx.thread.model = 'default'; ctx.thread.effort = null;
  const controls = new SessionControls(() => ({agent: {async request() {throw new Error('native default must not select a model');}} as unknown as ClientContext, sessionId: 'synthetic-session'}));
  await controls.applyConfig(ctx);
  ctx.protectedExecution = undefined; ctx.thread.model = 'fixture/unavailable';
  controls.noteSession(null, [{type: 'select', id: 'model', name: 'Model', category: 'model', currentValue: 'fixture/default',
    options: [{value: 'fixture/unavailable', name: 'Unavailable'}]}], {}, true);
  // Outside protected execution too: the prompt must not run on fixture/default.
  expect(await thrown(controls.applyConfig(ctx))).toThrow(/^thread\.model: .* refused the model fixture\/unavailable: native default must not select a model$/);
});
