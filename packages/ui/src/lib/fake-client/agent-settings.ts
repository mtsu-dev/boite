/**
 * Agent setting cards on the in-memory client, as `packages/core/src/agents/setting-cards.ts`
 * draws them: a thread, or a persistent agent about itself, asks the user to
 * change one of an agent's settings; Apply writes it through the agent's own
 * settings, and any change to the agent settles the cards it answers. A
 * thread asks for the bot the user asked for as the core's
 * `agents/create.ts`: a card the owner approves, or the bot at once where
 * `agentBotCreation` is `free`.
 */
import {
  AGENT_SETTING_KEYS, AGENT_STATUSES, RpcErrorCode, agentMorningRoutine, agentMorningTime, agentBotCreation, agentModelRoute, botCard, agentSettingProposal, agentSettingValue, providerEnabled, checkAgentCreate, checkAgentSettingRequest, normalizeAgentSetting, settledAgentSetting,
  type AgentCreateContext, type AgentCreated, type AgentCreation, type AgentProfile, type AgentSelection, type AgentSettingAsk, type AgentSettingContext, type AgentSettingReading, type AgentSettingRequestParams,
  type DelegationConfig, type RpcParams, type RpcResult, type Thread, type Turn,
} from '@boite/contracts';
import { RpcFailure } from '../client';
import type { AgentSettingMethod } from '../fake-agents';
import { newSession } from './new-session';
import type { FakeContext } from './context';
import { pickModel } from './delegation';
import { modelsOf } from './provider-catalog';
import { askAgentSetting, askSetting } from './requests';
import { checkAloneProposal, spendGo } from './decisions';
import { BUILTIN_LOCKED, BUILTIN_NEVER_ARCHIVED } from './builtin-bots';

const refused = (message: string, data?: Record<string, unknown>) => new RpcFailure({ code: RpcErrorCode.Refused, message, ...(data ? { data } : {}) });
/** As the core: a new bot may run on any installed model, whatever the thread's subagent settings. */
const CREATE_ROUTES: DelegationConfig = { enabled: true, paused: false, profiles: [], anyModel: true };

/** The agent a call names, by id or name; unnamed, the agent whose session the thread is. */
function agentFor(ctx: FakeContext, threadId: string, name: string | undefined): AgentProfile {
  const live = ctx.agents.liveProfiles();
  if (name === undefined || name.trim() === '') {
    const own = ctx.agents.ownerOf(threadId);
    const profile = own === null ? null : ctx.agents.profileOf(own);
    if (profile) return profile;
    throw refused(`agent: this thread is no agent's conversation; name one: ${live.map(agent => agent.name).join(', ') || 'there are no agents yet'}`, { field: 'agent' });
  }
  const wanted = name.trim();
  const byId = live.find(agent => agent.id === wanted);
  if (byId) return byId;
  const named = live.filter(agent => agent.name.toLowerCase() === wanted.toLowerCase());
  if (named.length === 1) return named[0]!;
  if (named.length > 1) throw refused(`agent: ${named.length} agents are named ${JSON.stringify(wanted)}; name it by id: ${named.map(agent => agent.id).join(', ')}`, { field: 'agent' });
  throw refused(`agent: no agent ${JSON.stringify(wanted)}; the agents are ${live.map(agent => agent.name).join(', ') || 'none yet'}`, { field: 'agent', expected: live.map(agent => agent.name) });
}

/** As the core: the agent's own login on its provider; on another, that provider's signed-in login, the default location first. */
function accountOn(ctx: FakeContext, agent: AgentProfile, providerId: string): string | undefined {
  if (providerId === agent.selection.providerId) return agent.selection.accountId;
  const usable = ctx.accounts.filter(account => account.providerId === providerId && account.status !== 'unauthenticated');
  return (usable.find(a => a.isolationDir === null && a.status === 'ok') ?? usable.find(a => a.status === 'ok')
    ?? usable.find(a => a.isolationDir === null) ?? usable[0])?.id;
}

/** As the core: `<provider>/<model>` of an available provider, or a model id of the agent's own; else the core's refusal. */
function modelRoute(ctx: FakeContext, agent: AgentProfile, wanted: string, refs = false): { providerId: string; accountId: string; model: string } | string {
  const { providerId, accountId: own } = agent.selection;
  const ownRoute = modelsOf(ctx, providerId, own).some(entry => entry.id === wanted) ? { providerId, accountId: own, model: wanted } : 'the provider does not offer this model';
  const slash = wanted.indexOf('/');
  const named = slash > 0 ? ctx.providers.find(provider => provider.id === wanted.slice(0, slash)) : undefined;
  if (named === undefined) return refs ? `model: ${wanted} names no provider of this machine` : ownRoute;
  const model = wanted.slice(slash + 1);
  const usable = named.id === providerId || (named.available && providerEnabled(named));
  const accountId = usable ? accountOn(ctx, agent, named.id) : undefined;
  if (accountId !== undefined && modelsOf(ctx, named.id, accountId).some(entry => entry.id === model)) return { providerId: named.id, accountId, model };
  if (!refs && typeof ownRoute !== 'string') return ownRoute;
  if (!usable) return `model: ${named.id} is not installed or is turned off on this machine`;
  if (accountId === undefined) return `model: ${named.id} has no signed-in account on this machine`;
  return 'the provider does not offer this model';
}

function context(ctx: FakeContext, agent: AgentProfile, refs = false): AgentSettingContext {
  const { providerId, accountId } = agent.selection;
  const config = ctx.agents.configOf(agent.id);
  const models = () => modelsOf(ctx, providerId, accountId);
  return {
    profile: agent,
    config,
    projects: ctx.projects.filter(project => project.kind !== 'drafts').map(project => ({ id: project.id, label: project.name })),
    bots: ctx.agents.liveProfiles(),
    model: model => {
      const route = modelRoute(ctx, agent, model, refs);
      if (typeof route === 'string') return { ok: false, message: route };
      const ref = `${route.providerId}/${route.model}`;
      // As the core: a model the settings do not allow yet is the owner's to allow by applying the card.
      if (!ctx.agents.accountAllowed(agent.id, route.accountId)) return { ok: false, message: `model: ${ref} runs on an account the owner has not granted ${agent.name}` };
      return { ok: true, value: ref };
    },
    effort: effort => {
      if (effort === null) return { ok: true, value: null };
      const levels = models().find(entry => entry.id === agent.selection.model)?.effort?.levels ?? [];
      return levels.some(level => level.id === effort) ? { ok: true, value: effort } : { ok: false, message: 'the model does not offer this reasoning effort' };
    },
    picture: avatar => ctx.agents.hasPicture(avatar),
    morning: morningOf(ctx, agent.id),
  };
}

/** The time of the agent's morning brief, null while it has none or it is off. */
function morningOf(ctx: FakeContext, agentId: string): string | null {
  return agentMorningTime(agentMorningRoutine(ctx.agents.routinesOf(agentId), agentId));
}

/** The agent setting cards open on a thread, one per agent and key. */
function openOn(ctx: FakeContext, threadId: string): AgentSettingAsk[] {
  return [...ctx.pendingQuestions.values()].flatMap(pending => (pending.request.threadId === threadId && pending.request.agentSetting ? [pending.request.agentSetting] : []));
}

/** `agents.settings.request` on a thread whose turn is known; the fake agent's `[agent-settings]` marker comes here too. */
export function requestAgentSetting(ctx: FakeContext, thread: Thread, turn: Turn, params: AgentSettingRequestParams): { questionId: string; setting: AgentSettingAsk } {
  const agent = agentFor(ctx, thread.id, params.agent);
  // As the core: a built-in bot's domain and instructions are Boite's, and it is never archived.
  if (agent.builtin && (params.key === 'domain' || params.key === 'instructions')) throw refused(BUILTIN_LOCKED(params.key), { field: 'key', key: params.key });
  if (agent.builtin && params.key === 'status' && params.value === 'archived') throw refused(BUILTIN_NEVER_ARCHIVED, { field: 'value', key: 'status' });
  const checked = checkAgentSettingRequest(params, context(ctx, agent), openOn(ctx, thread.id));
  if (!checked.ok) throw refused(checked.message, checked.data);
  // As the core: a line for Alone is the mochi's own proposal, once per Go on a decision card.
  if (checked.setting.key === 'alone') checkAloneProposal(ctx, thread, agent, params.value);
  const questionId = askAgentSetting(ctx, thread, turn, checked.reason, checked.options, checked.setting);
  if (checked.setting.key === 'alone') spendGo(ctx, agent.id);
  return { questionId, setting: checked.setting };
}

/** Every open card the agents' settings now answer settles; one about a removed or archived agent closes. */
export function settleAgentSettings(ctx: FakeContext, agentId?: string): void {
  for (const [questionId, pending] of [...ctx.pendingQuestions]) {
    const ask = pending.request.agentSetting;
    if (ask === undefined || (agentId !== undefined && ask.agentId !== agentId) || !ctx.pendingQuestions.has(questionId)) continue;
    const profile = ctx.agents.profileOf(ask.agentId);
    const answer = settledAgentSetting(ask, profile, profile && profile.status !== 'archived' ? ctx.agents.configOf(profile.id) : null, profile ? morningOf(ctx, profile.id) : null);
    if (answer === null) continue;
    ctx.pendingQuestions.delete(questionId);
    pending.resolve(answer === 'close' ? null : answer);
  }
}

function write(ctx: FakeContext, agent: AgentProfile, key: AgentSettingAsk['key'], value: unknown): AgentProfile {
  const config = ctx.agents.configOf(agent.id);
  switch (key) {
    case 'name':
    case 'domain':
    case 'instructions':
    case 'avatar': return ctx.agents.writeSetting(agent.id, { profile: { [key]: value as string } });
    case 'status': return ctx.agents.writeSetting(agent.id, { profile: { status: value as AgentProfile['status'] } });
    case 'projects': return ctx.agents.writeSetting(agent.id, { projectIds: value as string[] });
    case 'model': {
      const { providerId, model } = agentModelRoute(value as string);
      const accountId = accountOn(ctx, agent, providerId);
      if (accountId === undefined) throw refused(`model: ${providerId} has no signed-in account on this machine`, { field: 'value', key });
      // A level the new model lacks goes back to its default rather than refusing the change.
      const levels = modelsOf(ctx, providerId, accountId).find(entry => entry.id === model)?.effort?.levels ?? [];
      const effort = agent.selection.effort !== null && levels.some(level => level.id === agent.selection.effort) ? agent.selection.effort : null;
      const selection = { ...agent.selection, providerId, accountId, model, effort };
      if (!ctx.agents.hasPolicy(agent.id)) return ctx.agents.writeSetting(agent.id, { selection });
      // As the core: applying the card allows the route in the agent's settings.
      const routes = config.allowedRoutes, ref = `${providerId}/${model}`;
      const listed = routes.some(route => route.providerId === providerId && route.accountId === accountId && route.model === model);
      const name = (modelsOf(ctx, providerId, accountId).find(entry => entry.id === model)?.name ?? model).slice(0, 100);
      // The route's id is the reference, numbered until no route holds it.
      let id = ref.slice(0, 64);
      for (let n = 2; routes.some(route => route.id === id); n++) id = `${ref.slice(0, 60)}-${n}`;
      const allowedRoutes = listed ? routes : [...routes, { id, name, providerId, accountId, model, effort }];
      return ctx.agents.writeSetting(agent.id, { selection, config: { ...config, defaultRoute: selection, allowedRoutes } });
    }
    case 'effort': return ctx.agents.writeSetting(agent.id, { selection: { ...agent.selection, effort: value as string | null } });
    case 'autoMemory': return ctx.agents.writeSetting(agent.id, { config: { ...config, autoMemory: value as boolean } });
    case 'eventWakes': return ctx.agents.writeSetting(agent.id, { config: { ...config, eventWakes: value as boolean } });
    case 'addProjects': return ctx.agents.writeSetting(agent.id, { config: { ...config, addProjects: value as boolean } });
    case 'nightlyTidy': return ctx.agents.writeSetting(agent.id, { config: { ...config, nightlyTidy: value as boolean } });
    case 'subagents': return ctx.agents.writeSetting(agent.id, { config: { ...config, subagents: { ...config.subagents, enabled: value as boolean } } });
    case 'dailyBudget': return ctx.agents.writeSetting(agent.id, { config: { ...config, dailyBudgetUsd: value as number | null } });
    case 'notify': return ctx.agents.writeSetting(agent.id, { profile: { notify: value as AgentProfile['notify'] } });
    case 'watch': return ctx.agents.writeSetting(agent.id, { profile: { watchMinutes: value as number | null } });
    // The morning brief is a routine: the profile stays as it was.
    case 'morningBrief': ctx.agents.morning(agent.id, value as string | null); return ctx.agents.profileOf(agent.id)!;
    case 'alone': return ctx.agents.writeSetting(agent.id, { profile: { rights: { alone: value as string[], ask: agent.rights?.ask ?? [], never: agent.rights?.never ?? [] } } });
  }
}

type Handlers = { [M in AgentSettingMethod]: (params: RpcParams<M>) => RpcResult<M> };

/** The core's `AgentSettingCards.entrust`: a project the bot just added joins those entrusted to it, as an applied `projects` card writes it. */
export function entrustProject(ctx: FakeContext, agent: AgentProfile, projectId: string): AgentProfile {
  const normalized = normalizeAgentSetting('projects', { add: [projectId] }, context(ctx, agent));
  if (!normalized.ok) throw refused(normalized.message, { field: 'projects' });
  const saved = write(ctx, agent, 'projects', normalized.value);
  settleAgentSettings(ctx, agent.id);
  return saved;
}

/** As the core's creation route: the calling thread's own, or the model named; effort only when asked, permissions as the Bots page. */
function createRoute(ctx: FakeContext, thread: Thread): AgentCreateContext['route'] {
  return (model, effort) => {
    try {
      const models = modelsOf(ctx, thread.providerId, thread.accountId);
      // A thread on its provider's default takes the model marked default, else the first, as the core does.
      const route = model === undefined
        ? { providerId: thread.providerId, accountId: thread.accountId, model: thread.model ?? models.find(entry => entry.default === true)?.id ?? models[0]?.id ?? null }
        : pickModel(ctx, thread, CREATE_ROUTES, model, effort);
      if (route.model === null) return { ok: false, message: 'model: this thread runs on its provider\'s default model; name one with --model' };
      if (model === undefined && effort !== undefined && !(modelsOf(ctx, route.providerId, route.accountId).find(entry => entry.id === route.model)?.effort?.levels ?? []).some(level => level.id === effort)) {
        return { ok: false, message: 'the model does not offer this reasoning effort' };
      }
      const selection: AgentSelection = { providerId: route.providerId, accountId: route.accountId, model: route.model, effort: effort ?? null, permissionMode: 'bypassPermissions' };
      return { ok: true, value: selection };
    } catch (error) {
      if (error instanceof RpcFailure) return { ok: false, message: error.message };
      throw error;
    }
  };
}

function saveBot(ctx: FakeContext, bot: AgentCreation): AgentCreated {
  const { name, domain, instructions, projectIds, selection } = bot;
  const agent = ctx.agents.create({ name, domain, instructions, avatar: '', status: 'active', projectIds, selection });
  return { agent, threadId: ctx.agents.conversationOf(agent.id) };
}

export function agentSettingMethods(ctx: FakeContext): Handlers {
  return {
    // A mochi's new conversation drops its thread's session (new-session.ts).
    'agents.session.new': params => newSession(ctx, params),
    'agents.create': params => {
      const thread = ctx.thread(params.threadId);
      if (thread.archived) throw refused('an archived thread cannot create a mochi', { threadId: thread.id });
      const checked = checkAgentCreate(params, {
        bots: ctx.agents.liveProfiles(),
        projects: ctx.projects.filter(project => project.kind !== 'drafts').map(project => ({ id: project.id, label: project.name })),
        route: createRoute(ctx, thread),
      });
      if (!checked.ok) throw refused(checked.message, checked.data);
      if (agentBotCreation(ctx.settings) === 'free') return saveBot(ctx, checked.value);
      // As the core: on `ask` nothing is created, the owner reads a card in the calling thread.
      const bot = checked.value;
      if ([...ctx.pendingQuestions.values()].some(pending => pending.request.threadId === thread.id && pending.request.setting?.kind === 'bot' && pending.request.setting.bot.name.toLowerCase() === bot.name.toLowerCase())) {
        throw refused(`a card asking to create the mochi ${JSON.stringify(bot.name)} is already open in this thread`, { field: 'name' });
      }
      const turn = thread.turns.find(entry => entry.status === 'running') ?? thread.turns.at(-1);
      if (!turn) throw refused('the thread has no turn to ask in yet', { threadId: thread.id });
      const model = modelsOf(ctx, bot.selection.providerId, bot.selection.accountId).find(entry => entry.id === bot.selection.model)?.name ?? bot.selection.model ?? '';
      const card = botCard(bot, bot.projectIds.map(id => ctx.projects.find(project => project.id === id)?.name ?? id), model);
      return { questionId: askSetting(ctx, thread, turn, card.text, card.options, card.setting), setting: card.setting };
    },
    'agents.create.approve': params => {
      const pending = ctx.pendingQuestions.get(params.questionId);
      const ask = pending?.request.setting;
      if (pending?.request.threadId !== params.threadId || ask?.kind !== 'bot') {
        throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `agents.create.approve: ${String(params.questionId)} is no open mochi card of thread ${String(params.threadId)}`, data: { field: 'questionId' } });
      }
      const { name, domain, instructions, projectIds, selection } = ask.bot;
      // As the core: checked again, the name may have been taken since the card was drawn.
      const checked = checkAgentCreate({ name, domain, instructions, projects: projectIds }, {
        bots: ctx.agents.liveProfiles(),
        projects: ctx.projects.filter(project => project.kind !== 'drafts').map(project => ({ id: project.id, label: project.name })),
        route: () => ({ ok: true, value: selection }),
      });
      if (!checked.ok) throw refused(checked.message, checked.data);
      const made = saveBot(ctx, checked.value);
      ctx.pendingQuestions.delete(params.questionId);
      pending.resolve({ optionIds: ['applied'], value: { agentId: made.agent.id, threadId: made.threadId } });
      return made;
    },
    'agents.settings.read': params => {
      ctx.thread(params.threadId);
      const agent = agentFor(ctx, params.threadId, params.agent);
      const checks = context(ctx, agent);
      const model = modelsOf(ctx, agent.selection.providerId, agent.selection.accountId).find(entry => entry.id === agent.selection.model);
      // As the core: its provider's models, then the current ones of each other provider signed in here.
      const providers = ctx.providers.filter(provider => provider.available && providerEnabled(provider))
        .sort((a, b) => Number(b.id === agent.selection.providerId) - Number(a.id === agent.selection.providerId));
      const models = providers.flatMap(provider => {
        const accountId = accountOn(ctx, agent, provider.id);
        const own = provider.id === agent.selection.providerId;
        return accountId === undefined ? [] : modelsOf(ctx, provider.id, accountId).filter(entry => own || !entry.legacy).map(entry => ({ id: `${provider.id}/${entry.id}`, label: entry.name }));
      });
      const settings = AGENT_SETTING_KEYS.map((key): AgentSettingReading => {
        const value = agentSettingValue(agent, checks.config, key, checks.morning);
        if (key === 'status') return { key, value, choices: AGENT_STATUSES.map(status => ({ id: status, label: status })) };
        if (key === 'projects') return { key, value, choices: [...checks.projects] };
        if (key === 'model') return { key, value, choices: models.filter(entry => checks.model(entry.id).ok) };
        if (key === 'effort' && model?.effort?.levels.length) return { key, value, choices: model.effort.levels.map(level => ({ id: level.id, label: level.label })) };
        return { key, value };
      });
      return { agentId: agent.id, agentName: agent.name, settings };
    },
    'agents.settings.request': params => {
      const thread = ctx.thread(params.threadId);
      if (thread.archived) throw refused('cannot ask on an archived thread', { threadId: thread.id });
      const turn = thread.turns.find(entry => entry.status === 'running') ?? thread.turns.at(-1);
      if (!turn) throw refused('the thread has no turn to ask in yet', { threadId: thread.id });
      return requestAgentSetting(ctx, thread, turn, params);
    },
    'agents.settings.apply': params => {
      const ask = ctx.pendingQuestions.get(params.questionId)?.request;
      if (ask?.threadId !== params.threadId || ask.agentSetting === undefined) {
        throw new RpcFailure({ code: RpcErrorCode.NotFound, message: `agents.settings.apply: ${String(params.questionId)} is no open agent setting card of thread ${String(params.threadId)}`, data: { field: 'questionId' } });
      }
      const setting = ask.agentSetting;
      const agent = ctx.agents.profileOf(setting.agentId);
      if (!agent) throw refused(`unknown profile ${setting.agentId}`);
      if (agent.status === 'archived') throw refused(`agents.settings.apply: ${agent.name} is archived`, { field: 'questionId' });
      let value = setting.value;
      // As the core: a name is checked again, another card may have given it away since; a model and an Alone line too.
      if (params.value !== undefined || setting.key === 'name' || setting.key === 'model' || setting.key === 'alone') {
        const normalized = normalizeAgentSetting(setting.key, params.value ?? agentSettingProposal(setting, agent), context(ctx, agent, true));
        if (!normalized.ok) throw refused(normalized.message, { field: 'value', key: setting.key });
        value = normalized.value;
      }
      const saved = write(ctx, agent, setting.key, value);
      settleAgentSettings(ctx, agent.id);
      return saved;
    },
    // As the core: a thread dresses a bot, itself or another, with no card.
    'agents.avatar.set': params => {
      const thread = ctx.thread(params.threadId);
      if (thread.archived) throw refused('an archived thread cannot change a mochi', { threadId: thread.id });
      const agent = agentFor(ctx, thread.id, params.agent);
      const normalized = normalizeAgentSetting('avatar', params.avatar, context(ctx, agent));
      if (!normalized.ok) throw refused(normalized.message, { field: 'avatar' });
      const saved = write(ctx, agent, 'avatar', normalized.value);
      settleAgentSettings(ctx, agent.id);
      return saved;
    },
  };
}
