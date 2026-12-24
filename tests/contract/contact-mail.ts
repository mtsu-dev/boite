/** Contact mail outside a shared project, held for the owner, behaves alike on the real core and the in-memory transport. */
import { RpcErrorCode } from '../../packages/contracts/src/index.ts';
import type { ContractEnv, Scenario } from './scenarios.ts';

function check(ok: unknown, reason: string): asserts ok { if (!ok) throw new Error(reason); }
async function refused(call: Promise<unknown>, code: number) {
  let failure: unknown;
  try { await call; } catch (error) { failure = error; }
  const e = failure as { code?: number; rpc?: { code: number } } | undefined;
  check((e?.rpc?.code ?? e?.code) === code, `expected ${code}, got ${String(failure)}`);
}
async function until(test: () => Promise<boolean>, reason: string) {
  const end = Date.now() + 10_000;
  while (!await test()) { check(Date.now() < end, reason); await new Promise(resolve => setTimeout(resolve, 10)); }
}

export const CONTACT_MAIL_SCENARIOS: Record<string, Scenario> = {
  'private contact messages reach the owner exactly once without an agent conversation': async env => {
    const peer = await env.newContact();
    const host = await peer.call('contacts.join', { link: (await env.call('contacts.invite', { share: false })).link });
    const coreId = (await peer.call('collaboration.identity', {})).coreId;
    const remote = async () => (await env.call('contacts.get', {})).contacts.find(entry => entry.coreId === coreId);
    await until(async () => (await remote())?.capabilities?.directMessages === 1, 'private messages were not negotiated');
    const request = { coreId, text: 'Ready to talk?', requestId: 'private-note' };
    await peer.call('settings.set', { contacts: false });
    const first = await env.call('contacts.message', request);
    check(first.status === 'pending', 'an unavailable contact was credited with receiving a message');
    check(!(await peer.call('contacts.history', { coreId: host.coreId })).messages.length, 'a contact with Contacts off received a message');
    await peer.call('settings.set', { contacts: true });
    check((await env.call('contacts.message', request)).seq === first.seq, 'repeating a send duplicated it');
    const inbox = async () => (await peer.call('contacts.history', { coreId: host.coreId })).messages;
    await until(async () => (await inbox()).length > 0, 'private message did not arrive');
    await until(async () => (await env.call('contacts.history', { coreId })).messages[0]?.status === 'delivered', 'sender never received a receipt');
    check((await env.call('contacts.message', request)).seq === first.seq, 'repeating after delivery created another message');
    const messages = await inbox();
    check(messages.length === 1 && messages[0]?.text === request.text && messages[0].direction === 'in', 'incorrect private history');
    const unread = async () => (await peer.call('contacts.get', {})).contacts.find(entry => entry.coreId === host.coreId)?.latest?.unread;
    check(await unread() === 1, 'expected one unread message');
    for (const invalid of [undefined, null, 0, -1, 1.5, '1', Number.MAX_SAFE_INTEGER + 1]) {
      await refused(peer.call('contacts.read', { coreId: host.coreId, through: invalid as number }), RpcErrorCode.InvalidParams);
      if (invalid !== undefined) await refused(peer.call('contacts.history', { coreId: host.coreId, before: invalid as number }), RpcErrorCode.InvalidParams);
    }
    check(await unread() === 1, 'a malformed cursor cleared the unread badge');
    for (const id of [undefined, null, 123, '', 'not valid']) {
      const bad = { coreId, requestId: id as string };
      await refused(env.call('contacts.message', { ...bad, text: 'invalid' }), RpcErrorCode.InvalidParams);
      await refused(env.call('contacts.cancelMessage', bad), RpcErrorCode.InvalidParams);
    }
    await peer.call('contacts.read', { coreId: host.coreId, through: messages[0].seq });
    check(await unread() === 0, 'reading did not clear the badge');
    check(!(await env.call('contacts.cancelMessage', request)).cancelled, 'a delivered message was cancelled');
    await refused(env.call('contacts.topicHistory', { coreId, threadId: 'no-thread', remoteThreadId: 'no-target' }), RpcErrorCode.Refused);
    await env.call('contacts.remove', { coreId });
    await refused(env.call('contacts.history', { coreId }), RpcErrorCode.InvalidParams);
  },

  'a contact\'s answer outside a shared project waits for the owner, who alone delivers or refuses it': async (env: ContractEnv) => {
    const contact = await env.newContact();
    await contact.call('contacts.join', { link: (await env.call('contacts.invite', { share: false })).link });
    for (const side of [env, contact]) await side.call('contacts.settings', { settings: { minTier: 2 } });
    const coreId = (await contact.call('collaboration.identity', {})).coreId;
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
    const project = await env.call('projects.add', { path: await env.newFolder(), name: 'Mail contract' });
    // Echo in default mode reads contact mail without tools; this thread may edit files, so its mail waits.
    const thread = await env.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Asks a contact', permissionMode: 'acceptEdits' });
    // Each says what it is able to do once the link is up, which may be after all of this.
    await until(async () => (await env.call('contacts.get', {})).contacts.find(entry => entry.coreId === coreId)?.capabilities?.contactsBot === 1, 'requests were not negotiated');
    const status = async (id: string) => (await env.call('collaboration.get', { threadId: thread.id })).messages.find(letter => letter.id === id)?.status;
    const held = async () => (await env.call('contacts.get', {})).mail ?? [];
    // A thread's ask that names its contact goes straight there; the contact has no Contacts bot, so its owner decides on a project.
    const answered = async (text: string) => {
      await env.call('collaboration.ask', { threadId: thread.id, contact: coreId, want: 'share', text });
      const incoming = async () => (await contact.call('contacts.get', {})).requests.find(request => request.direction === 'in' && request.status === 'pending' && request.text === text);
      await until(async () => Boolean(await incoming()), 'the contact never received the request');
      await contact.call('contacts.decide', { id: (await incoming())!.id, accept: false, reason: `No: ${text}` });
      const find = async () => (await held()).find(letter => letter.threadId === thread.id && letter.text.includes(`No: ${text}`));
      await until(async () => Boolean(await find()), 'the answer never waited for the owner');
      return (await find())!;
    };

    const first = await answered('First note');
    check(first.coreId === coreId && first.thread === 'Asks a contact', `wrong held letter: ${JSON.stringify(first)}`);
    check(await status(first.id) === 'received', 'a held letter reached the agent');
    check(!(await env.call('threads.get', { threadId: thread.id })).contactHold, 'held mail paused its thread');
    // Only the owner decides, with a boolean.
    await refused((await env.peer({ agentThreadId: thread.id })).call('contacts.decideMail', { id: first.id, accept: true }), RpcErrorCode.Refused);
    await refused(env.call('contacts.decideMail', { id: first.id, accept: 'yes' as never }), RpcErrorCode.InvalidParams);
    await env.call('contacts.decideMail', { id: first.id, accept: false });
    check(await status(first.id) === 'rejected', 'a refused letter was not rejected');
    check(!(await held()).some(letter => letter.id === first.id), 'a refused letter still waits');
    await refused(env.call('contacts.decideMail', { id: first.id, accept: true }), RpcErrorCode.InvalidParams);

    const second = await answered('Second note');
    await env.call('contacts.decideMail', { id: second.id, accept: true });
    await until(async () => await status(second.id) === 'delivered', 'a delivered letter never reached the agent');
    check(!(await held()).some(letter => letter.id === second.id), 'a delivered letter still waits');
  },
  'a request may name a group member\'s thread at its Mochis host, <thread>~<16 hex>, and nothing looser': async (env: ContractEnv) => {
    const contact = await env.newContact();
    await contact.call('contacts.join', { link: (await env.call('contacts.invite', { share: false })).link });
    for (const side of [env, contact]) await side.call('contacts.settings', { settings: { minTier: 2 } });
    const coreId = (await contact.call('collaboration.identity', {})).coreId;
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === 'echo')!;
    const project = await env.call('projects.add', { path: await env.newFolder(), name: 'Alias contract' });
    const thread = await env.call('threads.create', { projectId: project.id, providerId: 'echo', accountId: account.id, title: 'Names a member thread' });
    const bot = await env.call('agents.builtin.ensure', { kind: 'contacts' });
    const { threadId: botThread } = await env.call('agents.open', { agentId: bot.id });
    await until(async () => (await env.call('contacts.get', {})).contacts.find(entry => entry.coreId === coreId)?.capabilities?.contactsBot === 1, 'requests were not negotiated');
    const alias = 'thr_member1~0123456789abcdef';
    // The contact's own Contacts bot receives a request that names a thread to talk to.
    await contact.call('agents.builtin.ensure', { kind: 'contacts' });
    const asked = await env.call('collaboration.ask', { threadId: thread.id, target: `${coreId}/${alias}`, text: 'Talk to the member thread' });
    check(asked.target?.threadId === alias, `the alias target was not kept: ${JSON.stringify(asked.target)}`);
    // One that names no contact waits for the bot here, whose forward takes the same form.
    const open = await env.call('collaboration.ask', { threadId: thread.id, text: 'Whoever keeps the member thread' });
    for (const bad of ['thr_member1~0123', 'thr_member1~0123456789ABCDEF', 'thr~0123456789abcdef~0123456789abcdef']) {
      await refused(env.call('collaboration.ask', { threadId: thread.id, target: `${coreId}/${bad}`, text: 'Loose' }), RpcErrorCode.InvalidParams);
      await refused(env.call('contacts.bot.forward', { threadId: botThread, id: open.id, contact: coreId, target: bad }), RpcErrorCode.InvalidParams);
    }
    await env.call('contacts.bot.forward', { threadId: botThread, id: open.id, contact: coreId, target: alias });
    const incoming = async () => (await contact.call('contacts.get', {})).requests.find(request => request.direction === 'in' && request.text === 'Talk to the member thread');
    await until(async () => Boolean(await incoming()), 'the contact never received the request naming the alias');
    check((await incoming())!.target?.threadId === alias, `the contact read another target: ${JSON.stringify((await incoming())!.target)}`);
  },
};
