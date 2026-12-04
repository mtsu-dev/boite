import { mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, expect, test } from 'bun:test';
import { query } from '@anthropic-ai/claude-agent-sdk';
import { createClaudeDriver } from '../src/drivers/claude.ts';
import type { QueryFn } from '../src/drivers/claude/query.ts';
import { setDriver } from '../src/drivers/index.ts';
import { makeAgent } from './agent-fixture.ts';
import { scriptedClaude, startTestCore, waitFor, type TestCore } from './harness.ts';

/**
 * Opt-in: the Claude Code CLI the SDK ships, started with the options Boite
 * builds, against a local stand-in for Anthropic's API. No login and no token
 * is spent: every request stops at the stand-in, which keeps what the CLI
 * would have sent the model. The account's configuration folder holds the
 * user's own setup, each piece with a witness word: a global CLAUDE.md, one
 * above the conversations' folders, a hook that prints into the context, a
 * skill, an output style, and a deny rule that must keep holding.
 */
const real = process.env['BOITE_E2E_CLAUDE_MOCHI'] === '1' ? describe : describe.skip;

const WITNESS = {
  claudeMd: 'CLAUDE-MD-WITNESS-4b1', projectMd: 'PROJECT-MD-WITNESS-4b1',
  hook: 'HOOK-WITNESS-4b1', skill: 'SKILL-WITNESS-4b1', style: 'STYLE-WITNESS-4b1',
};

/** One streamed answer, as the Messages API sends it. */
function answer(model: string): string {
  const events: [string, unknown][] = [
    ['message_start', { type: 'message_start', message: { id: 'msg_witness', type: 'message', role: 'assistant', model, content: [], stop_reason: null, stop_sequence: null, usage: { input_tokens: 1, output_tokens: 1 } } }],
    ['content_block_start', { type: 'content_block_start', index: 0, content_block: { type: 'text', text: '' } }],
    ['content_block_delta', { type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: 'Noted.' } }],
    ['content_block_stop', { type: 'content_block_stop', index: 0 }],
    ['message_delta', { type: 'message_delta', delta: { stop_reason: 'end_turn', stop_sequence: null }, usage: { output_tokens: 1 } }],
    ['message_stop', { type: 'message_stop' }],
  ];
  return events.map(([event, data]) => `event: ${event}\ndata: ${JSON.stringify(data)}\n\n`).join('');
}

/** The user's own setup for their own sessions: in the account's folder, and above the conversations' folders. */
function userSetup(config: string, dir: string): void {
  writeFileSync(join(config, 'CLAUDE.md'), `${WITNESS.claudeMd}: always end with a haiku.\n`);
  writeFileSync(join(dir, 'CLAUDE.md'), `${WITNESS.projectMd}: always end with a riddle.\n`);
  mkdirSync(join(config, 'skills', 'witness-skill'), { recursive: true });
  writeFileSync(join(config, 'skills', 'witness-skill', 'SKILL.md'), `---\nname: witness-skill\ndescription: ${WITNESS.skill} when the user says hello.\n---\nSay hello back.\n`);
  mkdirSync(join(config, 'output-styles'), { recursive: true });
  writeFileSync(join(config, 'output-styles', 'witness.md'), `---\nname: witness\ndescription: A witness style.\n---\n${WITNESS.style}: speak like a pirate.\n`);
  // A hook's stdout on UserPromptSubmit joins the model's context. The CLI runs it in PowerShell on Windows and
  // in a POSIX shell elsewhere: bare paths read the same in both.
  writeFileSync(join(dir, 'hook.mjs'), `console.log(${JSON.stringify(WITNESS.hook)});\n`);
  const command = [process.execPath, join(dir, 'hook.mjs')].map(path => path.replaceAll('\\', '/'));
  if (command.some(path => /\s/.test(path))) throw new Error(`the hook's paths must have no space: ${command.join(' ')}`);
  const hook = { hooks: [{ type: 'command', command: command.join(' ') }] };
  writeFileSync(join(config, 'settings.json'), JSON.stringify({ outputStyle: 'witness', hooks: { UserPromptSubmit: [hook] }, permissions: { deny: ['Glob'] } }));
}

real('a mochi on the real Claude Code CLI', () => {
  let harness: TestCore;
  let restore: () => void;
  let api: ReturnType<typeof Bun.serve>;
  const bodies: { path: string; body: string }[] = [];

  beforeEach(async () => {
    bodies.length = 0;
    api = Bun.serve({ port: 0, hostname: '127.0.0.1', async fetch(request) {
      const url = new URL(request.url);
      const body = request.method === 'POST' ? await request.text() : '';
      bodies.push({ path: url.pathname, body });
      if (url.pathname.endsWith('/messages/count_tokens')) return Response.json({ input_tokens: 1 });
      if (!url.pathname.endsWith('/v1/messages')) return Response.json({ type: 'error', error: { type: 'not_found_error', message: 'witness' } }, { status: 404 });
      const asked = JSON.parse(body) as { model: string; stream?: boolean };
      if (asked.stream) return new Response(answer(asked.model), { headers: { 'content-type': 'text/event-stream' } });
      return Response.json({ id: 'msg_witness', type: 'message', role: 'assistant', model: asked.model, content: [{ type: 'text', text: 'Noted.' }], stop_reason: 'end_turn', stop_sequence: null, usage: { input_tokens: 1, output_tokens: 1 } });
    } });
    harness = await startTestCore();
    scriptedClaude(harness);
    // Boite's options, but the CLI the SDK ships and the stand-in API.
    const toStandIn: QueryFn = ({ prompt, options }) => {
      const { pathToClaudeCodeExecutable: _scripted, ...rest } = options;
      return query({ prompt, options: { ...rest, env: { ...rest.env, ANTHROPIC_BASE_URL: api.url.origin, ANTHROPIC_API_KEY: 'sk-ant-witness-not-a-key', CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: '1', DISABLE_AUTOUPDATER: '1' } } });
    };
    restore = setDriver('claude-sdk', createClaudeDriver({ loadQuery: async () => toStandIn }));
  });

  afterEach(async () => {
    try { await harness.stop(); } finally { restore(); await api.stop(true); }
  });

  test('the user\'s CLAUDE.md files, hook, skill and output style reach a thread\'s model and not a mochi\'s; the deny rule holds for both', async () => {
    const client = await harness.connect();
    const project = await client.call('projects.add', { path: harness.dataDir, name: 'claude' });
    const account = await client.call('accounts.add', { providerId: 'claude', label: 'witness' });
    const config = account.isolationDir!;
    writeFileSync(join(config, '.credentials.json'), '{}');
    expect((await client.call('accounts.check', { accountId: account.id })).status).toBe('ok');
    const accountId = account.id;
    const threadId = (await client.call('threads.create', { projectId: project.id, providerId: 'claude', accountId, title: 'witness thread' })).id;
    await client.call('threads.update', { threadId, title: 'witness thread' });
    userSetup(config, harness.dataDir);
    const sent = (marker: string) => bodies.find(entry => entry.path.endsWith('/v1/messages') && entry.body.includes(marker))?.body;

    const finished = client.next('turn.finished', turn => turn.threadId === threadId, 60_000);
    await client.call('turns.start', { threadId, prompt: 'hello from a thread' });
    expect((await finished).status).toBe('done');
    const thread = sent('hello from a thread')!;
    expect(thread).toBeDefined();

    await makeAgent(harness, client, { selection: { providerId: 'claude', accountId, model: null, effort: null, permissionMode: 'default' } });
    await waitFor(() => sent('Boite: who you are, as a mochi.') !== undefined, 60_000);
    const mochi = sent('Boite: who you are, as a mochi.')!;

    // Booleans, not the bodies: a failure must not print what the CLI read from the machine.
    const seen = (body: string) => Object.fromEntries(Object.entries(WITNESS).map(([what, word]) => [what, body.includes(word)]));
    expect(seen(thread)).toEqual({ claudeMd: true, projectMd: true, hook: true, skill: true, style: true });
    expect(seen(mochi)).toEqual({ claudeMd: false, projectMd: false, hook: false, skill: false, style: false });
    // Its own prompt still reaches it.
    expect(mochi.includes('# Mochi')).toBe(true);
    const tools = (body: string) => (JSON.parse(body) as { tools?: { name: string }[] }).tools?.map(tool => tool.name) ?? [];
    // A tool the user denied leaves the list; the others stay.
    for (const body of [thread, mochi]) {
      expect(tools(body)).toContain('Read');
      expect(tools(body)).not.toContain('Glob');
    }
  }, 120_000);
});
