import { RpcErrorCode, type AgentProfile, type AgentSelection, type DecisionAsk, type QuestionRequest } from '../../packages/contracts/src/index.ts';
import type { ContractEnv, Scenario } from './scenarios.ts';

/*
 * A mochi's decision card (`questions.ask` with `decision`) and its rights in
 * three lists, the same on the real core and the in-memory client
 * (docs/internals/mochis.md, Decision cards and Rights).
 */

function check(condition: boolean, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

async function refused(call: Promise<unknown>, code: number, field?: string): Promise<void> {
  let error: unknown = null;
  try { await call; } catch (caught) { error = caught; }
  check(error !== null, `expected code ${code}, the call succeeded`);
  const raw = error as { code?: number; data?: { field?: unknown }; rpc?: { code?: number; data?: { field?: unknown } } };
  const got = raw.rpc ?? raw;
  check(got.code === code, `expected code ${code}, got ${String(got.code)} (${error instanceof Error ? error.message : String(error)})`);
  if (field !== undefined) check(got.data?.field === field, `expected field ${field}, got ${String(got.data?.field)}`);
}

async function until(what: string, test: () => Promise<boolean>, timeoutMs = 5000): Promise<void> {
  const end = Date.now() + timeoutMs;
  while (!(await test())) {
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await new Promise(resolve => setTimeout(resolve, 10));
  }
}

async function idle(env: ContractEnv, threadId: string): Promise<void> {
  await until('the thread to settle', async () => {
    const row = (await env.call('threads.list', { includeArchived: true })).find(entry => entry.id === threadId);
    return row !== undefined && !['queued', 'running', 'waiting'].includes(row.status);
  });
}

/** A mochi saved on the echo provider; `rights: null` saves it without lists, as one made before them. */
async function saved(env: ContractEnv, name: string, rights?: null): Promise<{ agent: AgentProfile; selection: AgentSelection }> {
  const { loaded } = await env.call('providers.list', {});
  const provider = loaded.find(entry => entry.protocol === 'echo');
  check(provider !== undefined, 'no echo provider');
  const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
  check(account !== undefined, 'no echo account');
  const model = provider.models.find(entry => entry.default === true) ?? provider.models[0];
  check(model !== undefined, 'the echo provider lists no model');
  const selection: AgentSelection = { providerId: provider.id, accountId: account.id, model: model.id, effort: null, permissionMode: 'default' };
  const agent = await env.call('agents.profile.save', { value: { name, domain: '', instructions: '', avatar: '', selection, status: 'active', ...(rights === null ? { rights: null } : {}) } });
  return { agent, selection };
}

/** A mochi whose conversation settled with a turn to ask in, and with `plain`, a plain thread beside it. */
async function mochi(env: ContractEnv, name: string, plain = false): Promise<{ agentId: string; threadId: string; plainId: string | null }> {
  const { agent, selection } = await saved(env, name);
  const { threadId } = await env.call('agents.open', { agentId: agent.id });
  await idle(env, threadId);
  await env.call('turns.start', { threadId, prompt: 'hello' });
  await idle(env, threadId);
  if (!plain) return { agentId: agent.id, threadId, plainId: null };
  const project = await env.call('projects.add', { path: await env.newFolder(), name: `${name} plain` });
  const thread = await env.call('threads.create', { projectId: project.id, providerId: selection.providerId, accountId: selection.accountId, title: 'plain' });
  await env.call('turns.start', { threadId: thread.id, prompt: 'hello' });
  await idle(env, thread.id);
  return { agentId: agent.id, threadId, plainId: thread.id };
}

async function pending(env: ContractEnv, threadId: string, questionId: string): Promise<QuestionRequest | undefined> {
  return (await env.call('questions.list', { threadId })).find(question => question.id === questionId);
}

const PUSH: DecisionAsk = { lines: ['git push origin fix/login', 'one commit: fix the login redirect'], notDone: 'no pull request, no merge' };

async function decide(env: ContractEnv, threadId: string, decision: DecisionAsk, optionId: 'go' | 'later'): Promise<string> {
  const { questionId } = await env.call('questions.ask', { threadId, text: 'Push the fix?', decision });
  await env.call('questions.answer', { threadId, questionId, optionIds: [optionId] });
  return questionId;
}

export const DECISION_SCENARIOS: Record<string, Scenario> = {
  // Each scenario pays for a new mochi, whose first turn on echo streams its whole context: they stay short.
  'a decision card is a mochi\'s own and carries exactly its lines, and the same card is not asked twice while open': async (env) => {
    const { threadId, plainId } = await mochi(env, 'Decider', true);
    await refused(env.call('questions.ask', { threadId: plainId!, text: 'Push the fix?', decision: PUSH }), RpcErrorCode.Refused, 'decision');
    await refused(env.call('questions.ask', { threadId, text: 'Push the fix?', options: ['Yes'], decision: PUSH }), RpcErrorCode.Refused, 'decision');
    await refused(env.call('questions.ask', { threadId, text: 'Push the fix?', decision: { lines: [], notDone: 'nothing' } }), RpcErrorCode.Refused, 'decision.lines');
    await refused(env.call('questions.ask', { threadId, text: 'Push the fix?', decision: { lines: Array.from({ length: 7 }, (_, i) => `line ${i}`), notDone: 'nothing' } }), RpcErrorCode.Refused, 'decision.lines');
    await refused(env.call('questions.ask', { threadId, text: 'Push the fix?', decision: { lines: ['push'], notDone: '' } }), RpcErrorCode.Refused, 'decision.notDone');

    const { questionId } = await env.call('questions.ask', { threadId, text: 'Push the fix?', decision: PUSH });
    const card = await pending(env, threadId, questionId);
    check(card?.decision?.lines.join('|') === PUSH.lines.join('|') && card.decision.notDone === PUSH.notDone, 'the card carries exactly its lines and what is not done');
    check(card.options.map(option => option.id).join(',') === 'go,later' && card.allowText === false && card.async === true, 'the card offers Go and Not yet only, without stopping');
    await refused(env.call('questions.ask', { threadId, text: 'Push it now?', decision: PUSH }), RpcErrorCode.Refused, 'decision');
  },
  'only the owner answers a decision card, Not yet holds the same card back, and a changed card keeps its lines and its Go': async (env) => {
    const { threadId } = await mochi(env, 'Answered');
    const { questionId } = await env.call('questions.ask', { threadId, text: 'Push the fix?', decision: PUSH });

    // The mochi itself cannot answer or dismiss its card.
    const agent = await env.peer({ agentThreadId: threadId });
    try {
      await refused(agent.call('questions.answer', { threadId, questionId, optionIds: ['go'] }), RpcErrorCode.Refused);
      await refused(agent.call('questions.skip', { threadId, questionId }), RpcErrorCode.Refused);
    } finally { agent.disconnect(); }
    check((await pending(env, threadId, questionId)) !== undefined, 'a refused answer dropped the card');

    await refused(env.call('questions.answer', { threadId, questionId, optionIds: ['go'], text: 'and merge' }), RpcErrorCode.Refused);
    await env.call('questions.answer', { threadId, questionId, optionIds: ['later'] });
    check((await pending(env, threadId, questionId)) === undefined, 'Not yet closes the card');
    await refused(env.call('questions.ask', { threadId, text: 'Push the fix?', decision: PUSH }), RpcErrorCode.Refused, 'decision');
    // What changed is a new card; its Go is written on it.
    const changed = await decide(env, threadId, { ...PUSH, lines: [...PUSH.lines, 'with the test it lacked'] }, 'go');
    const parts = (await env.call('threads.get', { threadId })).messages.flatMap(message => message.parts);
    const answered = parts.find(part => part.type === 'question' && part.questionId === changed);
    check(answered?.type === 'question' && answered.answer?.optionIds[0] === 'go' && answered.decision?.lines.length === 3, 'the card keeps its lines and its Go');
  },
  'a new mochi starts from the proposed rights, one saved without them keeps none, and a list holds at most 8 lines of 120 characters': async (env) => {
    const { agent: profile } = await saved(env, 'Rights new');
    check(profile.rights !== undefined && profile.rights !== null && profile.rights.alone.length > 0 && profile.rights.ask.length > 0 && profile.rights.never.length > 0, 'a new mochi has the proposed lists');
    const { agent: before } = await saved(env, 'Rights old', null);
    const old = { agentId: before.id };
    check((before.rights ?? null) === null, 'a mochi saved without lists has none');
    const { id: _id, revision, createdAt: _created, updatedAt: _updated, ...value } = before;
    await refused(env.call('agents.profile.save', { id: old.agentId, expectedRevision: revision, value: { ...value, rights: { alone: Array.from({ length: 9 }, (_, i) => `rule ${i}`), ask: [], never: [] } } }), RpcErrorCode.InvalidParams);
    await refused(env.call('agents.profile.save', { id: old.agentId, expectedRevision: revision, value: { ...value, rights: { alone: ['x'.repeat(121)], ask: [], never: [] } } }), RpcErrorCode.InvalidParams);
    const written = await env.call('agents.profile.save', { id: old.agentId, expectedRevision: revision, value: { ...value, rights: { alone: ['read'], ask: ['push'], never: ['force-push'] } } });
    check(written.rights?.never[0] === 'force-push', 'the owner writes the lists');
    const { id: _again, revision: next, createdAt: _c, updatedAt: _u, rights: _rights, ...form } = written;
    const kept = await env.call('agents.profile.save', { id: old.agentId, expectedRevision: next, value: { ...form, name: 'Rights kept' } });
    check(kept.rights?.ask[0] === 'push', 'a save that leaves the lists out keeps them');
  },
  'a mochi proposes an Alone line only after a Go, never a Never line, and one proposal at a time': async (env) => {
    const { threadId } = await mochi(env, 'Proposer');
    const propose = (value: string) => env.call('agents.settings.request', { threadId, key: 'alone', value, reason: 'Pushing this branch went fine.' });
    await refused(propose('push to my own branches'), RpcErrorCode.Refused, 'key');
    await decide(env, threadId, PUSH, 'go');
    await refused(propose('force-push'), RpcErrorCode.Refused, 'value');
    await propose('push to my own branches');
    await refused(propose('push tags'), RpcErrorCode.Refused, 'key');
  },
  'a mochi never proposes again a line the user refused, and an applied card adds its line to Alone and leaves Never as it was': async (env) => {
    const { agentId, threadId } = await mochi(env, 'Refused');
    const propose = (value: string) => env.call('agents.settings.request', { threadId, key: 'alone', value, reason: 'Pushing this branch went fine.' });
    await decide(env, threadId, PUSH, 'go');
    const first = await propose('push to my own branches');
    await env.call('questions.answer', { threadId, questionId: first.questionId, optionIds: ['refuse'] });
    await decide(env, threadId, { ...PUSH, lines: ['git push origin fix/logout'] }, 'go');
    await refused(propose('Push to my own branches'), RpcErrorCode.Refused, 'value');
    const second = await propose('push tags');
    await env.call('agents.settings.apply', { threadId, questionId: second.questionId });
    const profile = (await env.call('agents.snapshot', {})).profiles.find(entry => entry.id === agentId);
    check(profile?.rights?.alone.at(-1) === 'push tags' && profile.rights.never.includes('force-push'), 'an applied card adds the line to Alone and leaves Never as it was');
  },
};
