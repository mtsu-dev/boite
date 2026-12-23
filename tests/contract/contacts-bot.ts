import { RpcErrorCode } from '../../packages/contracts/src/index.ts';
import type { ContractEnv, Scenario } from './scenarios.ts';

/* The Contacts bot's own methods and the Bots role, the same on the real core and the in-memory client. */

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

export const CONTACTS_BOT_SCENARIOS: Record<string, Scenario> = {
  'only the Contacts mochi thread settles requests, and an unknown request, flag or relation is refused by its field': async (env: ContractEnv) => {
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
    const project = await env.call('projects.add', { path: await env.newFolder(), name: 'Mochi contract' });
    const thread = await env.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Not the mochi' });
    const bot = await env.call('agents.builtin.ensure', { kind: 'contacts' });
    const { threadId: botThread } = await env.call('agents.open', { agentId: bot.id });

    const view = await env.call('contacts.bot.view', { threadId: botThread });
    check(Array.isArray(view.requests) && Array.isArray(view.relations) && Array.isArray(view.flags) && Array.isArray(view.contacts), 'the mochi view lists requests, relations, flags and contacts');
    check(view.projects.some(entry => entry.id === project.id), 'the mochi view names the projects it may start a thread on');

    // Another thread of this owner is not the bot.
    const other = thread.id;
    await refused(env.call('contacts.bot.view', { threadId: other }), RpcErrorCode.Refused, 'threadId');
    const chat = { threadId: other, coreId: 'core-contact' };
    await refused(env.call('contacts.bot.chat', chat), RpcErrorCode.Refused, 'threadId');
    await refused(env.call('contacts.bot.reply', { ...chat, mention: 1, text: 'Ready.' }), RpcErrorCode.Refused, 'threadId');
    await refused(env.call('contacts.bot.work', { ...chat, mention: 1, project: project.id, brief: 'Check the docs.' }), RpcErrorCode.Refused, 'threadId');
    await refused(env.call('contacts.bot.connect', { threadId: other, id: 'creq-none', target: other }), RpcErrorCode.Refused, 'threadId');
    await refused(env.call('contacts.bot.start', { threadId: other, id: 'creq-none', project: project.id, brief: 'Help them.' }), RpcErrorCode.Refused, 'threadId');
    await refused(env.call('contacts.bot.share', { threadId: other, id: 'creq-none', project: project.id, reason: 'They asked.' }), RpcErrorCode.Refused, 'threadId');
    await refused(env.call('contacts.bot.askOwner', { threadId: other, id: 'creq-none', text: 'Should I?' }), RpcErrorCode.Refused, 'threadId');
    await refused(env.call('contacts.bot.refuse', { threadId: other, id: 'creq-none', reason: 'No.' }), RpcErrorCode.Refused, 'threadId');
    await refused(env.call('contacts.bot.cut', { threadId: other, contact: 'Nobody', reason: 'Done.' }), RpcErrorCode.Refused, 'threadId');
    await refused(env.call('contacts.bot.flag', { threadId: other, id: 'cflag-none', deliver: false }), RpcErrorCode.Refused, 'threadId');

    // The bot itself, with nothing of that id to settle.
    await refused(env.call('contacts.bot.connect', { threadId: botThread, id: 'creq-none', target: other }), RpcErrorCode.InvalidParams, 'id');
    await refused(env.call('contacts.bot.start', { threadId: botThread, id: 'creq-none', project: project.id, brief: 'Help them.' }), RpcErrorCode.InvalidParams, 'id');
    await refused(env.call('contacts.bot.share', { threadId: botThread, id: 'creq-none', project: project.id, reason: 'They asked.' }), RpcErrorCode.InvalidParams, 'id');
    await refused(env.call('contacts.bot.askOwner', { threadId: botThread, id: 'creq-none', text: 'Should I?' }), RpcErrorCode.InvalidParams, 'id');
    await refused(env.call('contacts.bot.refuse', { threadId: botThread, id: 'creq-none', reason: 'No.' }), RpcErrorCode.InvalidParams, 'id');
    await refused(env.call('contacts.bot.flag', { threadId: botThread, id: 'cflag-none', deliver: true }), RpcErrorCode.InvalidParams, 'id');
    await refused(env.call('contacts.cutRelation', { id: 'crel-none' }), RpcErrorCode.InvalidParams, 'id');
  },

  'the Mochis role names one machine of the group or none': async (env: ContractEnv) => {
    const group = await env.call('group.create', { name: 'Mochis contract' });
    const self = group.cores[0]!.coreId;
    await refused(env.call('group.botsHome', { coreId: 'core-elsewhere' }), RpcErrorCode.InvalidParams, 'coreId');
    check((await env.call('group.botsHome', { coreId: self })).botsHome === self, 'the Mochis role is this machine');
    check((await env.call('group.get', {}))?.botsHome === self, 'the Mochis role read back');
    check((await env.call('group.botsHome', { coreId: null })).botsHome === undefined, 'the Mochis role cleared');
    // The other scenarios start with no group.
    await env.call('group.leave', {});
  },

  'the owner cancels a pending outgoing request, and the contact\'s copy ends too; an agent may not, a decided one stays, an unknown one is refused': async (env: ContractEnv) => {
    const contact = await env.newContact();
    await contact.call('contacts.join', { link: (await env.call('contacts.invite', { share: false })).link });
    for (const side of [env, contact]) await side.call('contacts.settings', { settings: { minTier: 2 } });
    await contact.call('agents.builtin.ensure', { kind: 'contacts' });
    const coreId = (await contact.call('collaboration.identity', {})).coreId;
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
    const project = await env.call('projects.add', { path: await env.newFolder(), name: 'Cancel contract' });
    const thread = await env.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Asks then withdraws' });
    // Each says what it is able to do once the link is up, which may be after all of this.
    await until(async () => (await env.call('contacts.get', {})).contacts.find(entry => entry.coreId === coreId)?.capabilities?.contactsBot === 1, 'requests were not negotiated');
    const asked = await env.call('collaboration.ask', { threadId: thread.id, contact: coreId, want: 'talk', text: 'Who keeps the release notes?' });
    const copy = async () => (await contact.call('contacts.get', {})).requests.find(request => request.direction === 'in' && request.text === 'Who keeps the release notes?');
    await until(async () => (await copy())?.status === 'pending', 'the contact never received the request');

    await refused((await env.peer({ agentThreadId: thread.id })).call('contacts.cancelRequest', { id: asked.id }), RpcErrorCode.Refused);
    await refused(env.call('contacts.cancelRequest', { id: 'creq-none' }), RpcErrorCode.InvalidParams, 'id');
    await refused(contact.call('contacts.cancelRequest', { id: (await copy())!.id }), RpcErrorCode.InvalidParams, 'id');
    check((await env.call('contacts.cancelRequest', { id: asked.id })).cancelled, 'a pending request was not cancelled');
    check((await env.call('contacts.get', {})).requests.find(request => request.id === asked.id)?.status === 'cancelled', 'the request does not read cancelled');
    await until(async () => (await copy())?.status === 'cancelled', 'the contact\'s copy still waits');
    check(!(await env.call('contacts.cancelRequest', { id: asked.id })).cancelled, 'a cancelled request was cancelled again');
  },
};

async function until(test: () => Promise<boolean>, reason: string): Promise<void> {
  const end = Date.now() + 10_000;
  while (!await test()) { check(Date.now() < end, reason); await new Promise(resolve => setTimeout(resolve, 10)); }
}
