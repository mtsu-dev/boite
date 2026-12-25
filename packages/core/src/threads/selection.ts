import { join } from 'node:path';
import { resolveModelSelection, subscriptionProxyOnly, tierOf } from '@boite/contracts';
import type { AccountId, AgentProfile, AgentSelection, ModelInfo, Protocol, ProviderDescriptor, Thread } from '@boite/contracts';
import type { Core } from '../core.ts';
import type { NativeMedia, PiCatalog } from '../drivers/types.ts';
import { antigravityVariant } from '../drivers/acp/antigravity-catalog.ts';
import { AGENT_DEFAULT_EFFORT } from '../drivers/acp/models.ts';
import { isAntigravity } from '../drivers/antigravity.ts';
import { agentEnv as piLaunchEnv, piAgentDir, piAgentDirFollowsCwd, piCatalogModels, piModelsFile, sessionDirOf } from '../drivers/pi/mapping.ts';
import { AGENT_OWN_MODEL } from '../drivers/pi/protocol.ts';
import { piModelOf } from '../drivers/pi/models.ts';
import { sessionModelOf } from '../drivers/pi/session-model.ts';
import type { PiPair } from '../drivers/pi/session-model.ts';
import { folderExtends, folderStartModel, piLaunchChoices } from '../drivers/pi/start-model.ts';
import { getDriver, probedModelsOf } from '../drivers/index.ts';
import { refused } from '../errors.ts';
import { DISK_VIEW, type FileView } from '../file-view.ts';
import { diskView } from './checkpoint-files.ts';
import { profileFor } from '../providers/resolve.ts';
import { readSavedCatalog } from '../providers/saved-catalogs.ts';

/** The protocols whose models come from the agent, not from the descriptor. */
export const PROBED_PROTOCOLS: readonly Protocol[] = ['claude-sdk', 'acp', 'codex-appserver', 'muse', 'pi', 'dsh'];

/**
 * The provider a persistent agent runs on. A profile saved on a provider this
 * Boite does not have, one retired since (`providers/retired.ts`) or a user
 * descriptor removed, still loads; whatever would start it refuses here and
 * asks for another model, which `agents.profile.save` checks as any choice.
 */
export function agentProvider(core: Core, agent: Pick<AgentProfile, 'name' | 'selection'>): ProviderDescriptor {
  const provider = core.providers.get(agent.selection.providerId);
  if (provider !== undefined) return provider;
  throw refused(`selection.providerId: ${agent.name} runs on ${agent.selection.providerId}, which is not installed here; choose another model for this mochi`, {
    field: 'selection.providerId', providerId: agent.selection.providerId, expected: 'an installed provider',
  });
}

/**
 * What this account may run: the descriptor's models, plus the ones the last
 * probe read from the agent for a provider that owns its own list. Nothing is
 * probed here; a model the agent could list but nobody asked for is not offered
 * yet.
 */
export function modelsFor(provider: ProviderDescriptor, accountId: AccountId): ModelInfo[] {
  const probed = probedModelsOf(provider.protocol, provider.id, accountId);
  if (probed === null) return provider.models;
  const known = new Set(probed.map((model) => model.id));
  return [...probed, ...provider.models.filter((model) => !known.has(model.id))];
}

export function selectionFor(provider: ProviderDescriptor, accountId: AccountId, model: string | null, effort?: string | null) {
  return resolveModelSelection(modelsFor(provider, accountId), model, effort);
}

/**
 * The models an account is known to list. An agent that owns its list has
 * none read after a restart until something probes it: the list saved by the
 * last read stands for it, as in the picker. Null when nothing is known yet.
 */
export function knownModels(core: Core, provider: ProviderDescriptor, accountId: AccountId): ModelInfo[] | null {
  if (!PROBED_PROTOCOLS.includes(provider.protocol) || probedModelsOf(provider.protocol, provider.id, accountId) !== null) return modelsFor(provider, accountId);
  const saved = readSavedCatalog(core, provider.id, accountId);
  return saved === null ? null : [...saved.models, ...provider.models];
}

/**
 * The sounds and videos a turn on `model` sends natively: the kinds the
 * model's catalog entry lists (`ModelInfo.media`) that the provider's driver
 * carries (`DriverCapabilities.media`), with the extensions it takes. Empty
 * for the agent's own model, a model no list knows yet, or a driver that
 * carries none: those files go as files only, which every agent reads.
 */
export function nativeMediaOf(core: Core, provider: ProviderDescriptor, accountId: AccountId, model: string | null): NativeMedia {
  if (model === null) return {};
  let carried: NativeMedia | undefined;
  try { carried = getDriver(provider.protocol).capabilities?.media; } catch { return {}; }
  if (!carried) return {};
  const listed = knownModels(core, provider, accountId);
  const media = listed === null ? undefined : resolveModelSelection(listed, model)?.model.media;
  return Object.fromEntries((media ?? []).flatMap(kind => carried[kind] ? [[kind, carried[kind]]] : []));
}

/**
 * The pair a pi launch may name, with the file the catalog was read from. A turn can hold this across preparation
 * or a reopen, so the driver checks the file again when it uses the list. Undefined for the other protocols.
 */
export function piCatalogOf(core: Core, provider: ProviderDescriptor, accountId: AccountId): PiCatalog | null | undefined {
  if (provider.protocol !== 'pi') return undefined;
  const saved = readSavedCatalog(core, provider.id, accountId);
  return saved?.piFile === undefined ? null : { models: saved.models, file: saved.piFile };
}

/**
 * The model an image goes to. pi's own model (`default`, or none) is the one a
 * resumed session restores, else the one a new session starts on in `cwd`
 * (`folderStartModel`), else the account's. Undefined when only pi can tell.
 * Image admission also uses pi's saved list before the first probe after a restart.
 */
export function imageInputModel(
  core: Core, provider: ProviderDescriptor, { accountId, model, id, sessionId, cwd, runsIn = id, files }: Pick<Thread, 'accountId' | 'model'> & Partial<Pick<Thread, 'id' | 'sessionId' | 'cwd'>> & {
    /** The thread the run belongs to, when `id` names no session to resume (another account's goal). */
    runsIn?: string;
    /** The folder's files as pi will find them: the disk, or the disk as an edit's restore leaves it. */
    files?: FileView;
  },
  /**
   * For pi, the list a running turn was given (`piCatalogOf` then): its process runs the pair that list named, which
   * a refresh since does not move. Undefined reads the account's list now.
   */
  launched?: PiCatalog | null,
): ModelInfo | undefined {
  const pi = provider.protocol === 'pi';
  const wanted = model ?? (pi ? AGENT_OWN_MODEL : null);
  if (!wanted || !provider.capabilities.images) return undefined;
  const held = pi && launched !== undefined;
  const probed = !pi ? null : held ? launched?.models ?? null : probedModelsOf(provider.protocol, provider.id, accountId);
  const saved = pi && !held && probed === null ? readSavedCatalog(core, provider.id, accountId) : null;
  const launch = piLaunchChoices(pi ? profileFor(provider)?.launch?.args ?? [] : []);
  const account = pi ? core.accounts.list().find(entry => entry.id === accountId) : undefined;
  // pi reads its settings and models where the environment the driver starts it with says. A relative configuration
  // folder is another one in each folder pi starts in: the probe, run elsewhere, read another one's settings and
  // models, so neither its model nor its catalog tells this folder's, for a named model, a resumed session or a new one.
  const env = account ? piLaunchEnv(core.accounts.profileEnv(account, provider)) : null;
  if (env && piAgentDirFollowsCwd(env)) return undefined;
  // The folder's files, read for pi only: the disk as an edit or a send finds it, links left to pi.
  const view = env && cwd ? files ?? diskView(cwd) : DISK_VIEW;
  // pi reads each model's inputs from `models.json` as it starts. One written, replaced or removed since the account's
  // last probe no longer matches the saved list (`readSavedCatalog`), and an edit's restore may put back another in a
  // configuration folder inside the project: until a probe reads that file, pi alone tells.
  const textOnly = (entry: ModelInfo | undefined) => {
    if (!env || entry?.images !== false) return entry;
    const dir = piAgentDir(env, cwd ?? '/');
    const file = join(dir, 'models.json');
    if (view.linked(file) || view.read(file) !== DISK_VIEW.read(file)) return undefined;
    if (held) return piCatalogModels(launched, piModelsFile(dir)) === null ? undefined : entry;
    return readSavedCatalog(core, provider.id, accountId) === null ? undefined : entry;
  };
  const listed = (choice: string) => textOnly(held
    ? resolveModelSelection(probed === null ? provider.models : [...probed, ...provider.models.filter(entry => !probed.some(known => known.id === entry.id))], choice)?.model
    : (saved && resolveModelSelection(saved.models, choice)?.model) || selectionFor(provider, accountId, choice)?.model);
  // The folder's own extensions may register any pair over the catalog's, a named one or the profile's included, for
  // a resumed session as for a new one.
  if (env && cwd && folderExtends(piAgentDir(env, cwd), cwd, launch, view)) return undefined;
  // A `--model` in the profile beats the session, as it does in pi.
  if (pi && wanted === AGENT_OWN_MODEL && cwd && !launch.model) {
    // A protected run starts a new pi session with `--no-approve` and settings of its own: pi alone knows that model.
    if (runsIn && core.sharedAccess.bound(runsIn) !== null) return undefined;
    const resumed = account && id && sessionId ? sessionModelOf(sessionDirOf({ account, thread: { id } }), sessionId, cwd) : null;
    if (resumed) {
      // pi restores the session's own pair; a catalog entry spelled the same for another pair says nothing of it.
      const pair = (model: PiPair) => {
        const entry = listed(`${model.provider}/${model.id}`);
        const held = entry && piModelOf(entry);
        return held && (held.provider !== model.provider || held.id !== model.id) ? undefined : entry;
      };
      // A registered virtual model holds over the physical models it answered through. pi resumes a model gone
      // from the catalog on its saved default, outside any scope, which only it reads.
      // A router the catalog does not hold may still be one pi registers in this folder (a project extension).
      if (!resumed.router) return pair(resumed.model);
      const router = pair(resumed.router);
      return router === undefined ? undefined : router.virtual ? router : pair(resumed.model);
    }
    // A new session starts where the folder's own pi settings say, which the account's probe, run elsewhere, cannot
    // see. When only pi can name that model, it handles the images itself. Boite's own `default` entry names no model.
    const catalog = (probed ?? saved?.models ?? null)?.filter(entry => entry.id !== AGENT_OWN_MODEL) ?? null;
    const start = env ? folderStartModel(piAgentDir(env, cwd), cwd, catalog, launch, view) : 'account';
    if (start === null) return undefined;
    if (start !== 'account') return listed(start);
  }
  return listed(wanted);
}

/**
 * Whether `models` offers `model`: listed, aliased, or for Antigravity a pre-1.4
 * leveled id of a listed base family when its catalog carries no explicit alias yet.
 */
export function listsModel(provider: ProviderDescriptor, models: readonly ModelInfo[], model: string): boolean {
  if (resolveModelSelection(models, model) !== undefined) return true;
  if (!isAntigravity(provider)) return false;
  const variant = antigravityVariant(model);
  if (variant === undefined) return false;
  const family = models.find(entry => entry.id === variant.family);
  return family !== undefined && (family.effort === undefined || family.effort.levels.some(level => level.id === variant.effort));
}

/** Read missing native metadata before validating a new choice, including ACP's per-model scale. */
export function needsModelDiscovery(
  provider: ProviderDescriptor, accountId: AccountId, model: string | null, effort: string | null, speed: string | null,
): boolean {
  if (model === null || !PROBED_PROTOCOLS.includes(provider.protocol)) return false;
  const listed = selectionFor(provider, accountId, model)?.model;
  const missingEffort = effort !== null && listed?.effort === undefined;
  if (provider.protocol === 'acp' && missingEffort) return true;
  return probedModelsOf(provider.protocol, provider.id, accountId) === null &&
    (listed === undefined || missingEffort || (speed !== null && listed.speeds === undefined));
}

/**
 * Null is always allowed and means the provider's own default. Anything else
 * must be a model the descriptor lists or one the last probe read.
 */
export function checkModel(provider: ProviderDescriptor, accountId: AccountId, model: string | null): string | null {
  if (model === null) return null;
  const models = modelsFor(provider, accountId);
  const resolved = resolveModelSelection(models, model);
  if (resolved) return resolved.model.id;
  if (listsModel(provider, models, model)) return model;
  throw refused(
    PROBED_PROTOCOLS.includes(provider.protocol) && probedModelsOf(provider.protocol, provider.id, accountId) === null
      ? 'the agent has not listed this model: open the model picker so Boite reads its models first'
      : 'the provider does not offer this model',
    { providerId: provider.id, accountId, model, expected: models.map((entry) => entry.id) },
  );
}

/**
 * Null is always allowed and means the model's own default. Anything else must
 * be one of the levels that model lists, from the descriptor or from the probe,
 * or the call is refused.
 */
export function checkEffort(
  provider: ProviderDescriptor,
  accountId: AccountId,
  model: string | null,
  effort: string | null,
): string | null {
  if (effort === null) return null;
  const levels = selectionFor(provider, accountId, model)?.model?.effort?.levels ?? [];
  if (levels.some((level) => level.id === effort)) return effort;
  // An ACP agent's own level was stored under the value the agent lists for it: it is "no effort".
  if (provider.protocol === 'acp' && effort === AGENT_DEFAULT_EFFORT) return null;
  throw refused('the model does not offer this reasoning effort', {
    providerId: provider.id,
    model,
    effort,
    expected: levels.length === 0 ? 'null: this model has no effort levels' : levels.map((level) => level.id),
  });
}

/** The conversation a choice comes from. */
export type HeldSelection = Pick<Thread, 'providerId' | 'accountId' | 'model' | 'effort' | 'speed'>;

/**
 * Validate and store the resolved model and the effort represented by an old ID.
 * `held` is the conversation the choice comes from: the model it runs on, with
 * its own effort and speed or none, was checked when it was chosen and stays
 * valid once the agent stops listing it.
 */
export function checkSelection(provider: ProviderDescriptor, accountId: AccountId, model: string | null, effort: string | null, speed: string | null, held?: HeldSelection) {
  if (held && model !== null && held.model === model && held.providerId === provider.id && held.accountId === accountId
    && (effort === null || effort === held.effort) && (speed === null || speed === held.speed)
    && !listsModel(provider, modelsFor(provider, accountId), model)) return { model, effort, speed };
  const id = checkModel(provider, accountId, model);
  const resolved = selectionFor(provider, accountId, model, effort);
  return { model: id, effort: checkEffort(provider, accountId, id, resolved?.effort ?? effort), speed: checkSpeed(provider, accountId, id, speed) };
}

/** Keep an approved choice through catalog changes; new models and effort still need validation. */
export function checkSavedSelection(
  provider: ProviderDescriptor,
  accountId: AccountId,
  value: Pick<AgentSelection, 'model' | 'effort'>,
  previous?: Pick<AgentSelection, 'providerId' | 'accountId' | 'model' | 'effort'>,
): void {
  const kept = previous?.providerId === provider.id && previous.accountId === accountId && previous.model === value.model;
  if (!kept) checkModel(provider, accountId, value.model);
  if (!kept || previous.effort !== value.effort) checkEffort(provider, accountId, value.model, value.effort);
}

/**
 * The effort a thread already carries was checked when it was chosen. A probed
 * scale lives in memory, so after a core restart it may not be read yet: only a
 * scale that is known and lacks the level refuses the turn.
 */
export function checkStoredEffort(
  provider: ProviderDescriptor,
  accountId: AccountId,
  model: string | null,
  effort: string | null,
): void {
  if (effort === null) return;
  const known = selectionFor(provider, accountId, model)?.model?.effort;
  if (known === undefined) return;
  checkEffort(provider, accountId, model, effort);
}

export function defaultModel(provider: ProviderDescriptor): string | null {
  const preferred = provider.models.find((model) => model.default === true);
  if (preferred !== undefined) return preferred.id;
  return provider.models[0]?.id ?? null;
}

/**
 * The model a bot takes when its route names none: the descriptor's default,
 * else the account's listed default or first model. Claude's descriptor lists
 * none, so until its agent has listed them (`modelsFor`) there is no default
 * and the caller reads them first (`BuiltinBots`). A gateway-only agent takes the
 * default of the gateway's list, once read, over its descriptor's.
 */
export function botDefaultModel(provider: ProviderDescriptor, accountId: AccountId): string | null {
  const listed = modelsFor(provider, accountId);
  return (subscriptionProxyOnly(provider) ? null : defaultModel(provider)) ?? listed.find(model => model.default === true)?.id ?? listed[0]?.id ?? null;
}

export function checkSpeed(provider: ProviderDescriptor, accountId: string, model: string | null, speed: string | null): string | null {
  if (speed === null) return null;
  const options = selectionFor(provider, accountId, model)?.model?.speeds ?? [];
  const tier = tierOf(options, speed);
  if (tier !== null) return tier;
  throw refused('the model does not offer this speed', { providerId: provider.id, model, speed, expected: options.map(option => option.id) });
}

/** Like stored effort, a validated speed survives the loss of the in-memory catalog. */
export function checkStoredSpeed(provider: ProviderDescriptor, accountId: AccountId, model: string | null, speed: string | null): void {
  if (speed === null || selectionFor(provider, accountId, model)?.model?.speeds === undefined) return;
  checkSpeed(provider, accountId, model, speed);
}
