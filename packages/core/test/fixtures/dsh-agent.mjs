// The SDK profile as a small JSON-RPC peer, including requests from the server.
import { readFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
import { strict as assert } from 'node:assert';
const patch = readFileSync(process.argv[process.argv.indexOf('--patch') + 1], 'utf8');
assert.equal(process.argv[process.argv.indexOf('--profile') + 1], 'sdk');
assert.equal(process.env.DSH_TELEMETRY_MODE, 'OFF');
assert.equal(process.env.DSH_HOME, process.env.HOME);
assert(!Object.keys(process.env).some(name => name.startsWith('BOITEOS_')));
assert(!process.env.BOITE_SUBSCRIPTION_PROXY_KEY && !process.env.BOITE_SUBSCRIPTION_PROXY_URL && !process.env.DEEPSEEK_API_KEY);
assert(!patch.includes('test-core-only') && !JSON.stringify(process.env).includes('test-core-only'));
const config = JSON.parse(patch);
const { baseURL, models } = config.find(row => row.id === 'llm-pi-ai').config.providers.douane;
assert(config.some(row => row.id === 'llm-deepseek' && row.disabled));
const send = (frame) => process.stdout.write(JSON.stringify({ jsonrpc: '2.0', ...frame }) + '\n');
let sessionId, wait, slow = false, resumed = false, allowed = false;
const notify = (method, data) => send({ method, params: { sessionId, ...data } });
const event = (type, data) => notify('session.event', { event: { type, data } });
function finish() {
  event('tool/result', { message: { toolCallId: 'read1', content: [{ type: 'text', text: 'ok' }] } });
  event('assistant/message', { usage: { inputTokens: 41, cacheReadTokens: 12, outputTokens: 7 } });
  notify('boite.delta', { type: 'text-delta', text: resumed ? 'resumed' : 'done' });
  event('turn/end', { reason: { kind: 'completed' } });
  send({ id: wait, result: { entry: '15', tokens: 60 } });
  wait = undefined;
}
for await (const line of createInterface({ input: process.stdin })) {
  const { id, method, params, result } = JSON.parse(line);
  const reply = (value = {}) => send({ id, result: value });
  if (id === 'approval') {
    assert.equal(result.outcome, 'allowed-once');
    allowed = true;
    if (wait && !slow) finish();
  } else if (method === 'initialize') {
    assert.equal(params.reasoningEffort, 'max');
    assert.equal(params.model, models[0].id);
    reply({ serverInfo: { name: 'deepseek-harness-sdk-runtime' } });
  } else if (method === 'session/prompt') {
    sessionId = params.sessionId;
    const prompt = params.contentBlocks.at(-1).text;
    slow = prompt.includes('[slow]');
    allowed = !prompt.includes('[approve]');
    if (prompt.includes('[image]')) assert.equal(params.contentBlocks[0].type, 'image');
    const post = model => fetch(baseURL + '/chat/completions', { method: 'POST', headers: { authorization: 'Bearer local' },
      body: JSON.stringify({ model, stream: true, messages: params.contentBlocks }) });
    assert.equal((await post('deepseek-official')).status, 400);
    assert.equal((await post(models[0].id)).status, 200);
    reply({ messageId: 'prompt-1' });
    notify('boite.delta', { type: 'reasoning-delta', text: 'thinking' });
    event('tool/call', { name: 'read_image', callId: 'read1', arguments: JSON.stringify({ file_path: 'sample.png' }) });
    if (!allowed) send({ id: 'approval', method: 'approval/request', params: { sessionId, toolName: 'read_image', callId: 'read1' } });
  } else if (method === 'session/wait') {
    wait = id;
    if (allowed && !slow) finish();
  } else if (method === 'boite/steer') {
    if (!slow) { reply({ accepted: false }); continue; }
    reply({ accepted: true });
    notify('boite.delta', { type: 'text-delta', text: params.contentBlocks.at(-1).text });
  } else if (method === 'boite/stop') {
    reply();
    event('turn/end', { reason: { kind: 'cancelled' } });
    send({ id: wait, result: {} });
  } else if (method === 'session/resume') {
    resumed = true;
    reply();
  } else if (method === 'boite/fork') {
    assert.equal(params.at, 15);
    assert.notEqual(params.into, params.sessionId);
    reply();
  } else throw Error('Unhandled method ' + method);
}
