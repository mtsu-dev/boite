/**
 * A mochi's Mail trigger set up on the in-memory client, as
 * `packages/core/src/agents/mail/mailboxes.ts` does it: the plan card (a
 * decision card whose lines come from the plan), the client file handed over
 * after its Go, the access card, and the owner's sign-in, which here completes
 * by itself a moment after its page opens, on a demo address. No provider is
 * reached and no client or token exists.
 */
import {
  AGENT_MAIL_ACCESS_OPTIONS, AGENT_MAIL_ACCESS_TEXT, AGENT_MAIL_FILTERS, AGENT_MAIL_PLAN_TEXT, GOOGLE_MAIL_SCOPE, mailPlanLines, mailSmallRank, mailTriageOrder, RpcErrorCode,
  type AgentMailbox, type AgentMailFilter, type AgentMailPlan, type AgentMailTriageModel, type AgentMailRpcMethods, type AgentProfile, type RpcParams, type RpcResult, type Thread,
} from '@boite/contracts';
import { RpcFailure } from '../client';
import { FAKE_MAIL_ADDRESS } from '../fake-agent-mail';
import type { FakeContext } from './context';
import { decisionGoAt, recordDecision } from './decisions';
import { drawAsync } from './requests';

type Handlers = { [M in keyof AgentMailRpcMethods]: (params: RpcParams<M>) => RpcResult<M> };

const refused = (message: string, data?: Record<string, unknown>) => new RpcFailure({ code: RpcErrorCode.Refused, message, ...(data ? { data } : {}) });
/** As the core's `checkGoogleClient`: what Google's console shows for a Desktop client. */
const CLIENT_ID = /^[0-9]{4,40}-[a-z0-9]{8,64}\.apps\.googleusercontent\.com$/;
const CLIENT_SECRET = /^[\x21-\x7e]{8,256}$/;
function checkClient(client: { clientId?: unknown; clientSecret?: unknown }): void {
  const id = typeof client.clientId === 'string' ? client.clientId.trim() : '';
  const secret = typeof client.clientSecret === 'string' ? client.clientSecret.trim() : '';
  if (!CLIENT_ID.test(id)) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'client.clientId: expected the client ID Google shows, ending in .apps.googleusercontent.com' });
  if (!CLIENT_SECRET.test(secret)) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'client.clientSecret: expected the client secret Google shows with it' });
}
/** How long the fake's sign-in takes once its page opened, as a user clicking through Google's page. */
const SIGN_IN_MS = 800;

export function agentMailMethods(ctx: FakeContext): Handlers {
  const mail = ctx.agents.mail;
  mail.goAt = (agentId, questionId) => decisionGoAt(ctx, agentId, questionId);
  mail.now = () => ctx.now();
  mail.models = agent => sortModels(ctx, agent);
  const signIns = new Map<string, ReturnType<typeof setTimeout>>();

  /** No plugin reaches these, and an agent only from its own conversation. */
  const reach = (method: string, threadId?: unknown) => {
    const principal = ctx.bus.principal;
    if (principal === 'plugin') throw refused(`${method} is not open to plugins`);
    if (principal === 'agent' && threadId !== ctx.agentThreadId) throw refused(`${method}: an agent acts for itself only`, { field: 'threadId' });
  };
  const ownerOnly = (method: string) => {
    if (ctx.bus.principal !== 'owner') throw refused(`${method} is the owner's: the sign-in opens on the computer that runs Boite`);
  };
  const ownMochi = (threadId: unknown, method: string): { agent: AgentProfile; thread: Thread } => {
    const thread = ctx.thread(String(threadId));
    const agentId = thread.parentThreadId ? null : ctx.agents.ownerOf(thread.id);
    const agent = agentId === null ? null : ctx.agents.profileOf(agentId);
    if (agent === null) throw refused(`${method}: only a mochi sets up its own Mail trigger, from its own conversation`, { field: 'threadId', threadId: thread.id });
    return { agent, thread };
  };
  const ownMailbox = (agent: AgentProfile, id: unknown): AgentMailbox => {
    const box = mail.get(id);
    if (box.agentId !== agent.id) throw refused(`mailboxId: ${box.id} is not one of ${agent.name}'s mailboxes; boite mochi mail lists them`, { field: 'mailboxId' });
    return box;
  };
  const turnOf = (thread: Thread) => {
    const turn = thread.turns.find(entry => entry.status === 'running') ?? thread.turns.at(-1);
    if (!turn) throw refused('the thread has no turn to ask in yet', { threadId: thread.id });
    return turn;
  };
  const anyClient = (except: string) => mail.list().some(box => box.id !== except && box.hasClient);

  /** The sign-in finished: the mailbox reads from now, and its access cards settle with the address. */
  const complete = (mailboxId: string) => {
    signIns.delete(mailboxId);
    const box = mail.find(mailboxId);
    if (!box) return;
    mail.update(mailboxId, { status: 'connected', address: FAKE_MAIL_ADDRESS, connectedAt: Date.now() });
    for (const [questionId, pending] of [...ctx.pendingQuestions]) {
      if (pending.request.mailAccess?.mailboxId !== mailboxId) continue;
      ctx.pendingQuestions.delete(questionId);
      pending.resolve({ optionIds: ['connected'], value: FAKE_MAIL_ADDRESS });
    }
    ctx.agents.deliverDemoMail(mailboxId);
  };

  return {
    'agents.mail.plan': params => {
      reach('agents.mail.plan', params.threadId);
      const { agent, thread } = ownMochi(params.threadId, 'agents.mail.plan');
      const invalid = (message: string) => new RpcFailure({ code: RpcErrorCode.InvalidParams, message });
      const name = typeof params.name === 'string' ? params.name.trim() : '';
      const prompt = typeof params.prompt === 'string' ? params.prompt.trim() : '';
      if (!name || String(params.name).length > 80) throw invalid('name: expected 1 to 80 characters');
      if (!prompt || String(params.prompt).length > 4000) throw invalid('prompt: expected 1 to 4000 characters');
      if (!AGENT_MAIL_FILTERS.includes(params.filter)) throw invalid(`filter: expected one of ${AGENT_MAIL_FILTERS.join(', ')}`);
      const cooldownSeconds = params.cooldownSeconds ?? 60;
      if (!Number.isSafeInteger(cooldownSeconds) || cooldownSeconds < 1 || cooldownSeconds > 86_400) throw invalid('cooldownSeconds: expected an integer from 1 to 86400');
      const sort = params.triage === undefined || params.triage === null ? undefined : mail.checkTriage(agent, params.triage, 'triage');
      const mine = mail.list(agent.id);
      const box = mine.find(entry => entry.status === 'connected') ?? mine.find(entry => entry.status !== 'connected') ?? mail.create(agent);
      const client: AgentMailPlan['client'] = box.hasClient || anyClient(box.id) ? 'existing' : 'create';
      const plan: AgentMailPlan = { provider: 'google', client, mailboxId: box.id, scope: GOOGLE_MAIL_SCOPE, trigger: { name, prompt, filter: params.filter as AgentMailFilter, cooldownSeconds, ...(sort ? { triage: { providerId: sort.providerId, accountId: sort.accountId, model: sort.model } } : {}) }, ...(sort ? { triageName: sort.name } : {}), ...(box.status === 'connected' && box.address !== null ? { address: box.address } : {}) };
      const decision = { ...mailPlanLines(plan), mail: plan };
      const questionId = drawAsync(ctx, thread, turnOf(thread), null, { text: AGENT_MAIL_PLAN_TEXT, options: [{ id: 'go', label: 'Go' }, { id: 'later', label: 'Not yet' }], allowText: false, multiple: false, decision });
      recordDecision(ctx, agent.id, questionId, decision);
      mail.planned(questionId, agent.id, plan);
      return { questionId, mailbox: mail.get(box.id), client };
    },
    'agents.mail.client': params => {
      reach('agents.mail.client', params.threadId);
      if (params.threadId !== undefined) {
        const { agent } = ownMochi(params.threadId, 'agents.mail.client');
        const box = ownMailbox(agent, params.mailboxId);
        if (params.client !== undefined) throw refused('client: a mochi never handles a client secret; name the file its browser downloaded with downloadId', { field: 'client' });
        const go = mail.go(agent.id, box.id);
        if (go === null || go.plan.client !== 'create' || go.spent.has('client')) {
          throw refused('agents.mail.client: a mochi hands over a client file once, after the user answered Go on a plan card that creates the client (boite mochi mail plan)', { field: 'mailboxId' });
        }
        if (typeof params.downloadId !== 'string' || !params.downloadId.trim()) throw refused('downloadId: expected the id of the file the browser downloaded', { field: 'downloadId' });
        mail.spendClient(go);
        return { mailbox: mail.update(box.id, { hasClient: true }) };
      }
      ownerOnly('agents.mail.client');
      if (ctx.plainLink && params.client?.clientSecret) throw refused('agents.mail.client: a client secret travels only over an encrypted link', { field: 'connection', expected: 'loopback, Tailscale or HTTPS' });
      if (params.client === undefined) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'client: expected { clientId, clientSecret }' });
      checkClient(params.client);
      return { mailbox: mail.update(mail.get(params.mailboxId).id, { hasClient: true }) };
    },
    'agents.mail.access': params => {
      reach('agents.mail.access', params.threadId);
      const { agent, thread } = ownMochi(params.threadId, 'agents.mail.access');
      const box = ownMailbox(agent, params.mailboxId);
      if (box.status === 'connected') throw refused(`mailbox ${box.id} is connected (${box.address ?? 'no address'}); there is nothing to ask`, { field: 'mailboxId' });
      const go = mail.go(agent.id, box.id);
      if (go === null && box.connectedAt === null) throw refused('agents.mail.access: ask for access after the user answered Go on your plan card (boite mochi mail plan), or to connect again a mailbox that was connected', { field: 'mailboxId' });
      if (!box.hasClient) {
        if (go?.plan.client !== 'existing' || !anyClient(box.id)) throw refused(`mailbox ${box.id} has no OAuth client yet: create it in Google's console and hand the downloaded file over with boite mochi mail client ${box.id} <download-id>`, { field: 'mailboxId' });
        mail.update(box.id, { hasClient: true });
      }
      const open = [...ctx.pendingQuestions.values()].find(pending => pending.request.mailAccess?.mailboxId === box.id);
      if (open !== undefined) throw refused(`the access card for this mailbox is still open (${open.request.id}); wait for the user`, { field: 'mailboxId', questionId: open.request.id });
      const questionId = drawAsync(ctx, thread, turnOf(thread), null, {
        text: AGENT_MAIL_ACCESS_TEXT, options: AGENT_MAIL_ACCESS_OPTIONS.map(option => ({ ...option })), allowText: false, multiple: false,
        mailAccess: { agentId: agent.id, mailboxId: box.id, provider: box.provider },
      });
      return { questionId };
    },
    'agents.mail.connect': params => {
      ownerOnly('agents.mail.connect');
      if (ctx.plainLink && params.client?.clientSecret) throw refused('agents.mail.connect: a client secret travels only over an encrypted link', { field: 'connection', expected: 'loopback, Tailscale or HTTPS' });
      if (params.client !== undefined) checkClient(params.client);
      let box: AgentMailbox;
      if (params.mailboxId !== undefined) box = mail.get(params.mailboxId);
      else {
        const agent = ctx.agents.profileOf(String(params.agentId));
        if (agent === null) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `agentId: unknown agent ${String(params.agentId)}` });
        const existing = mail.list(agent.id).find(entry => entry.status !== 'connected');
        if (existing === undefined && params.client === undefined && !anyClient('')) throw refused('client: Boite holds no Google client yet; paste the client ID and secret of your Desktop client', { field: 'client' });
        box = existing ?? mail.create(agent);
      }
      if (params.client !== undefined) {
        box = mail.update(box.id, { hasClient: true });
      } else if (!box.hasClient) {
        if (!anyClient(box.id)) throw refused('client: this mailbox has no Google client yet; paste the client ID and secret of your Desktop client', { field: 'client', mailboxId: box.id });
        box = mail.update(box.id, { hasClient: true });
      }
      clearTimeout(signIns.get(box.id));
      const id = box.id;
      signIns.set(id, setTimeout(() => complete(id), SIGN_IN_MS));
      const state = crypto.randomUUID();
      return { mailbox: box, url: `https://accounts.example.test/o/oauth2/v2/auth?response_type=code&scope=${encodeURIComponent(GOOGLE_MAIL_SCOPE)}&state=${state}` };
    },
    'agents.mail.models': params => {
      reach('agents.mail.models', params.threadId);
      if (params.threadId !== undefined) return { models: sortModels(ctx, ownMochi(params.threadId, 'agents.mail.models').agent) };
      ownerOnly('agents.mail.models');
      const agent = ctx.agents.profileOf(String(params.agentId));
      if (agent === null) throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `agentId: unknown agent ${String(params.agentId)}` });
      return { models: sortModels(ctx, agent) };
    },
    'agents.mail.disconnect': params => {
      reach('agents.mail.disconnect', params.threadId);
      let box = mail.get(params.mailboxId);
      if (params.threadId !== undefined) box = ownMailbox(ownMochi(params.threadId, 'agents.mail.disconnect').agent, box.id);
      else ownerOnly('agents.mail.disconnect');
      clearTimeout(signIns.get(box.id));
      signIns.delete(box.id);
      return { mailbox: mail.update(box.id, { status: 'waiting' }) };
    },
  };
}

/**
 * As the core's `MailSorter.models`: every model of the signed-in accounts of
 * available providers, the mochi's own when the catalog lacks it, small
 * families first. The fake grants every account to every mochi.
 */
function sortModels(ctx: FakeContext, agent: AgentProfile): AgentMailTriageModel[] {
  const found: Omit<AgentMailTriageModel, 'small'>[] = [];
  const add = (providerId: string, accountId: string, model: string, name: string) => {
    if (!found.some(entry => entry.providerId === providerId && entry.accountId === accountId && entry.model === model)) found.push({ providerId, accountId, model, name });
  };
  for (const account of ctx.accounts) {
    const provider = ctx.providers.find(entry => entry.id === account.providerId && entry.available && entry.enabled !== false);
    if (account.status === 'ok' && provider) for (const model of provider.models) add(provider.id, account.id, model.id, model.name);
  }
  const { providerId, accountId, model } = agent.selection;
  if (model) add(providerId, accountId, model, model);
  return mailTriageOrder(found).map(entry => ({ ...entry, small: mailSmallRank(entry.model) >= 0 }));
}
