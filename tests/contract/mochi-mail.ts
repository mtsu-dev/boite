import { GMAIL_MCP_SCOPE, RpcErrorCode, type AgentSelection, type QuestionRequest } from '../../packages/contracts/src/index.ts';
import { until, type ContractEnv, type Scenario } from './scenarios.ts';

/*
 * A mochi's Mail trigger set up from its own conversation, the same on the
 * real core and the in-memory client (docs/internals/mochis.md, Mail
 * trigger): the plan card, the client the owner pastes into the Gmail
 * connector, the access card and the sign-in page Connect opens. No provider
 * is reached: the real core's connector points at a local fake Gmail MCP
 * server, and nobody signs in on the page.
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

/** The echo provider's default route. */
async function echoSelection(env: ContractEnv): Promise<AgentSelection> {
  const { loaded } = await env.call('providers.list', {});
  const provider = loaded.find(entry => entry.protocol === 'echo');
  check(provider !== undefined, 'no echo provider');
  const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
  check(account !== undefined, 'no echo account');
  const model = provider.models.find(entry => entry.default === true) ?? provider.models[0];
  check(model !== undefined, 'the echo provider lists no model');
  return { providerId: provider.id, accountId: account.id, model: model.id, effort: null, permissionMode: 'default' };
}

/** A paused mochi on the echo provider with a turn to ask in, and a plain thread beside it. */
async function mochi(env: ContractEnv, name: string): Promise<{ agentId: string; threadId: string; plainId: string }> {
  const selection = await echoSelection(env);
  const agent = await env.call('agents.profile.save', { value: { name, domain: '', instructions: '', avatar: '', selection, status: 'paused' } });
  const { threadId } = await env.call('agents.open', { agentId: agent.id });
  await env.call('turns.start', { threadId, prompt: 'hello' });
  const project = await env.call('projects.add', { path: await env.newFolder(), name: `${name} plain` });
  const thread = await env.call('threads.create', { projectId: project.id, providerId: selection.providerId, accountId: selection.accountId, title: 'plain' });
  await env.call('turns.start', { threadId: thread.id, prompt: 'hello' });
  return { agentId: agent.id, threadId, plainId: thread.id };
}

async function pending(env: ContractEnv, threadId: string, questionId: string): Promise<QuestionRequest | undefined> {
  return (await env.call('questions.list', { threadId })).find(question => question.id === questionId);
}

/** A Desktop client as Google's console shows one: made up, it opens nothing. */
const CLIENT = { clientId: '123456789012-contracttest0001.apps.googleusercontent.com', clientSecret: 'GOCSPX-contract-only-0001' };
const TRIGGER = { name: 'Mail that matters', prompt: 'Tell me when a mail is important or a good opportunity.', filter: 'no-bulk' as const };

export const MOCHI_MAIL_SCENARIOS: Record<string, Scenario> = {
  'a Mail trigger plan is a mochi\'s own decision card, composed from the plan, and nothing is asked of the mailbox before its Go': async (env) => {
    const { threadId, plainId } = await mochi(env, 'Mail planner');
    await refused(env.call('agents.mail.plan', { threadId: plainId, ...TRIGGER }), RpcErrorCode.Refused, 'threadId');
    await refused(env.call('agents.mail.plan', { threadId, ...TRIGGER, filter: 'everything' as never }), RpcErrorCode.InvalidParams);

    const planned = await env.call('agents.mail.plan', { threadId, ...TRIGGER, cooldownSeconds: 120 });
    check(planned.client === 'create' && planned.mailbox.status === 'waiting' && planned.mailbox.hasClient === false && planned.mailbox.serverId === null && planned.mailbox.connector === null, 'a first plan creates the client and makes a waiting mailbox, linked to no connector yet');
    const card = await pending(env, threadId, planned.questionId);
    check(card?.decision?.mail?.mailboxId === planned.mailbox.id && card.decision.mail.trigger.name === TRIGGER.name && card.decision.mail.trigger.cooldownSeconds === 120, 'the card carries the plan it was composed from');
    check(card.decision.lines.length === 6 && card.decision.lines.some(line => line.includes('gmail.readonly')), 'the core writes its lines, the read-only scope among them');
    check(card.decision.lines[5] === 'No sorting: each mail wakes the mochi', 'without a sort, the card says each mail wakes the mochi');
    check(card.options.map(option => option.id).join(',') === 'go,later' && card.async === true, 'the plan card offers Go and Not yet, without stopping');
    // Before the Go, no access card.
    await refused(env.call('agents.mail.access', { threadId, mailboxId: planned.mailbox.id }), RpcErrorCode.Refused, 'mailboxId');
    const listed = await env.call('agents.snapshot', {});
    check(listed.mailboxes?.some(box => box.id === planned.mailbox.id) === true, 'the snapshot lists the mailbox');
  },
  'after a Go, the owner\'s client lets the mochi ask for access; only the owner answers that card or opens the sign-in page': async (env) => {
    const { threadId } = await mochi(env, 'Mail reader');
    const planned = await env.call('agents.mail.plan', { threadId, ...TRIGGER });
    await env.call('questions.answer', { threadId, questionId: planned.questionId, optionIds: ['go'] });
    const mailboxId = planned.mailbox.id;
    // The plan creates the client: no access card until Boite holds one.
    await refused(env.call('agents.mail.access', { threadId, mailboxId }), RpcErrorCode.Refused, 'mailboxId');
    await refused(env.call('agents.mail.client', { mailboxId, client: { clientId: 'not-a-client', clientSecret: CLIENT.clientSecret } }), RpcErrorCode.InvalidParams);
    const kept = await env.call('agents.mail.client', { mailboxId, client: CLIENT });
    check(kept.mailbox.hasClient === true && kept.mailbox.connector === 'Gmail' && !JSON.stringify(kept).includes(CLIENT.clientSecret), 'the client goes to the Gmail connector, and no answer quotes its secret');
    const connector = (await env.call('mcp.list', {})).servers.find(server => server.id === kept.mailbox.serverId);
    check(connector !== undefined && connector.enabled === false && connector.oauth?.scope === GMAIL_MCP_SCOPE, 'the Gmail connector is in MCP Servers, off for conversations, read-only');

    const { questionId } = await env.call('agents.mail.access', { threadId, mailboxId });
    check(questionId !== undefined, 'with the connector not signed in, access takes a card');
    const card = await pending(env, threadId, questionId);
    check(card?.mailAccess?.mailboxId === mailboxId && card.allowText === false && card.options.map(option => option.id).join(',') === 'later', 'the access card names its mailbox and offers Not now');
    await refused(env.call('agents.mail.access', { threadId, mailboxId }), RpcErrorCode.Refused, 'mailboxId');

    const agent = await env.peer({ agentThreadId: threadId });
    try {
      await refused(agent.call('questions.answer', { threadId, questionId, optionIds: ['later'] }), RpcErrorCode.Refused);
      await refused(agent.call('agents.mail.connect', { mailboxId }), RpcErrorCode.Refused);
    } finally { agent.disconnect(); }
    check((await pending(env, threadId, questionId)) !== undefined, 'a refused answer dropped the card');
    await env.call('questions.answer', { threadId, questionId, optionIds: ['later'] });
    check((await pending(env, threadId, questionId)) === undefined, 'Not now closes the card');

    const started = await env.call('agents.mail.connect', { mailboxId });
    check(started.mailbox.id === mailboxId && started.url !== undefined && new URL(started.url).searchParams.get('scope') === GMAIL_MCP_SCOPE && !started.url.includes(CLIENT.clientSecret), 'Connect answers the sign-in page, for the read-only scope alone and with no secret');
    const stopped = await env.call('agents.mail.disconnect', { mailboxId });
    check(stopped.mailbox.status === 'waiting' && stopped.mailbox.serverId === null && stopped.mailbox.connector === null, 'Disconnect leaves the mailbox waiting and unlinked');
    check((await env.call('mcp.list', {})).servers.some(server => server.id === connector.id), 'the connector stays in MCP Servers');
    await env.call('mcp.oauth.disconnect', { id: connector.id });
  },
  'a mochi lists the models it may sort its mail with, small families first, and its plan card names the sort': async (env) => {
    const { agentId, threadId } = await mochi(env, 'Mail sorter');
    const owned = await env.call('agents.mail.models', { agentId });
    check(owned.models.length > 0 && owned.models.every(entry => entry.name.length > 0 && typeof entry.small === 'boolean'), 'the owner reads the models, each with its name');
    const listed = await env.call('agents.mail.models', { threadId });
    check(JSON.stringify(listed.models) === JSON.stringify(owned.models), 'the mochi reads the same list from its own conversation');
    const firstBig = listed.models.findIndex(entry => !entry.small);
    check(firstBig < 0 || listed.models.slice(firstBig).every(entry => !entry.small), 'small families come first');
    const pick = listed.models[0]!;
    const triage = { providerId: pick.providerId, accountId: pick.accountId, model: pick.model };
    await refused(env.call('agents.mail.plan', { threadId, ...TRIGGER, triage: { ...triage, model: 'no-such-model' } }), RpcErrorCode.Refused, 'triage');
    const planned = await env.call('agents.mail.plan', { threadId, ...TRIGGER, triage });
    const card = await pending(env, threadId, planned.questionId);
    check(card?.decision?.mail?.trigger.triage?.model === pick.model && card.decision.mail.triageName === pick.name, 'the plan carries the sort and its model\'s name');
    check(card.decision.lines.length === 6 && card.decision.lines[5]!.startsWith('Sorting by '), 'the card\'s last line names the sort');
  },
  'a merge takes each mochi\'s mailbox along with its Mail trigger, and the undo gives each back; a Mail trigger made since stays with its mailbox': async (env) => {
    // Paused mochis with no turn of their own: a merge waits for none.
    const selection = await echoSelection(env);
    const make = async (name: string) => ({ agentId: (await env.call('agents.profile.save', { value: { name, domain: '', instructions: '', avatar: '', selection, status: 'paused' } })).id });
    const one = await make('Mail merge one'), two = await make('Mail merge two');
    const ids = [one.agentId, two.agentId];
    await until('their first turns to end', async () => (await env.call('agents.snapshot', {})).status
      .filter(entry => ids.includes(entry.agentId)).every(entry => entry.state !== 'working' && entry.state !== 'queued'));
    const first = (await env.call('agents.mail.connect', { agentId: one.agentId, client: CLIENT })).mailbox;
    const second = (await env.call('agents.mail.connect', { agentId: two.agentId })).mailbox;
    const mailTrigger = (agentId: string, mailboxId: string) => env.call('agents.trigger.save', { value: {
      agentId, name: TRIGGER.name, prompt: TRIGGER.prompt, enabled: true, cooldownSeconds: 60, source: { kind: 'mail', mailboxId, filter: TRIGGER.filter },
    } });
    const { trigger } = await mailTrigger(one.agentId, first.id);
    const owners = async (triggerIds: string[]) => {
      const snapshot = await env.call('agents.snapshot', {});
      return [...[first.id, second.id].map(id => snapshot.mailboxes?.find(box => box.id === id)?.agentId), ...triggerIds.map(id => snapshot.triggers?.find(entry => entry.id === id)?.agentId)].join();
    };
    const merged = await env.call('agents.merge', { agentIds: ids, into: one.agentId, name: 'Mail merged' });
    check(await owners([trigger.id]) === [merged.agentId, merged.agentId, merged.agentId].join(), `after the merge, mailboxes and trigger belong to: ${await owners([trigger.id])}`);
    // The second mailbox is the merged mochi's: a Mail trigger on it is its own.
    const since = (await mailTrigger(merged.agentId, second.id)).trigger;
    await env.call('agents.merge.undo', { agentId: merged.agentId });
    check(await owners([trigger.id, since.id]) === [one.agentId, two.agentId, one.agentId, two.agentId].join(), `after the undo: ${await owners([trigger.id, since.id])}`);
    const connector = (await env.call('mcp.list', {})).servers.find(server => server.id === first.serverId);
    if (connector !== undefined) await env.call('mcp.oauth.disconnect', { id: connector.id });
  },
};