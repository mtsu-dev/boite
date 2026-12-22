/**
 * The last list each account's agent answered, kept in the journal so it
 * outlives a restart. Reading it again starts the agent: Antigravity unpacks
 * itself first, 12.3 s on a desktop (2026-10-22) and 45 to 54 s on a laptop,
 * and OpenCode 2 took 3 to 5 s on the server. A picker that has no list yet is
 * answered from here while a fresh read runs behind it.
 */
import { logMessageOf } from '../log-errors.ts';
import { createHash } from 'node:crypto';
import type { AccountId, ModelInfo, ProviderId } from '@boite/contracts';
import type { Core } from '../core.ts';
import { activeSubscriptionProxy, mergeProxyModels } from '../subscription-proxy.ts';

import { attachedAgy, isAgyCli } from './antigravity-cli.ts';
import { antigravityCatalog } from '../drivers/acp/antigravity-catalog.ts';
import { isAntigravity } from '../drivers/antigravity.ts';
import { forgetProbes } from '../drivers/index.ts';
import { resolve } from 'node:path';
import { agentEnv as piLaunchEnv, configuredAgentDir, piModelsFile, piPathFollowsCwd } from '../drivers/pi/mapping.ts';
import type { PiModelsFile } from '../drivers/types.ts';

const PREFIX = 'model-catalog:';

export interface SavedCatalog {
  models: ModelInfo[];
  probedAt: number;
}

interface Stored extends SavedCatalog {
  /** What the list was read under, see `savedCatalogContext`. */
  context: string;
  /** Gateway rows in this format can advertise speeds themselves. */
  capabilityCatalog?: true;
}

const keyOf = (providerId: ProviderId, accountId: AccountId): string => `${PREFIX}${JSON.stringify([providerId, accountId])}`;

/**
 * What an agent's list depends on: its descriptor, the program that answers,
 * the gateway it goes through, the login and, for pi, the configuration folder
 * the driver starts it on (the core's own environment may name it, so a restart
 * can change it) and the `models.json` there. Hashed, since the gateway settings name an address. Null when
 * the provider or the account is gone.
 */
export function savedCatalogContext(core: Core, providerId: ProviderId, accountId: AccountId): { key: string; piFile?: PiModelsFile } | null {
  const provider = core.providers.get(providerId);
  const account = core.journal.getAccount(accountId);
  if (provider === undefined || account === null || account.providerId !== providerId) return null;
  const proxy = activeSubscriptionProxy(core, provider);
  const cli = isAgyCli(account);
  const executable = cli ? attachedAgy(core) : core.providers.list().loaded.find(summary => summary.id === providerId)?.executable ?? null;
  if (cli && (proxy || !executable)) return null;
  const login = { status: account.status, identity: account.identity, isolationDir: account.isolationDir };
  // Only pi's rows carry the folder: another protocol's saved list keeps the key it was saved under. pi reads each
  // model's inputs from that folder's `models.json`, so the list holds only while that file, or its absence, does.
  const folder = provider.protocol === 'pi' ? configuredAgentDir(piLaunchEnv(core.accounts.profileEnv(account, provider))) : null;
  const piFile = folder !== null && !piPathFollowsCwd(folder) ? piModelsFile(resolve(folder)) : undefined;
  const piFolder = folder === null ? [] : [folder, piFile?.stamp ?? null];
  // A list Codex or an ACP agent gave before `default` left the effort scale and `fast` merged into `priority` is read again.
  // So is a list saved while every Claude model started at `high`: nothing in it tells that level from an announced one.
  const scales = provider.protocol === 'codex-appserver' || provider.protocol === 'acp' ? ['scales-2'] : provider.protocol === 'claude-sdk' ? ['start-levels'] : [];
  const key = createHash('sha256')
    .update(JSON.stringify([provider, executable, proxy, login, ...piFolder, ...scales]))
    .digest('base64url');
  return { key, piFile };
}

/** The saved list when it was read under what stands now, else null. */
export function readSavedCatalog(core: Core, providerId: ProviderId, accountId: AccountId): (SavedCatalog & { context: string; piFile?: PiModelsFile }) | null {
  // A row that does not parse costs the instant list, never the probe.
  let stored: Partial<Stored> | null | undefined;
  try { stored = core.journal.getSetting(keyOf(providerId, accountId)) as Partial<Stored> | null | undefined; }
  catch { return null; }
  if (stored === null || typeof stored !== 'object' || !Array.isArray(stored.models) || !Number.isFinite(stored.probedAt)) return null;
  if (undeletedBefore(core, providerId, stored.probedAt)) return null;
  const context = savedCatalogContext(core, providerId, accountId);
  if (context === null || stored.context !== context.key) return null;
  const provider = core.providers.require(providerId);
  const models = isAntigravity(provider) ? antigravityCatalog(stored.models)
    : provider.protocol === 'claude-sdk' ? mergeProxyModels([], stored.models, 'claude-sdk') : stored.models;
  return { models, probedAt: stored.probedAt as number, context: context.key, piFile: context.piFile };
}

export function saveCatalog(core: Core, providerId: ProviderId, accountId: AccountId, catalog: SavedCatalog, capabilityCatalog?: true, context = savedCatalogContext(core, providerId, accountId)?.key): void {
  if (context === undefined) return;
  // Written on every read, so the list a restart answers carries when it was read.
  core.journal.setSetting(keyOf(providerId, accountId), { context, models: catalog.models, probedAt: catalog.probedAt, capabilityCatalog } satisfies Stored);
}

/** Old gateways never advertised tiers, so these rows came from the native probe. */
export function readLegacyNativeList(core: Core, providerId: ProviderId, accountId: AccountId): ModelInfo[] | undefined {
  let stored: Partial<Stored> | null | undefined;
  try { stored = core.journal.getSetting(keyOf(providerId, accountId)) as Partial<Stored> | null | undefined; }
  catch { return undefined; }
  if (stored?.capabilityCatalog) return undefined;
  return readSavedCatalog(core, providerId, accountId)?.models.filter(row => (row.speeds?.length ?? 0) > 0);
}

export function forgetSavedCatalog(core: Core, accountId: AccountId): void {
  core.journal.db.query('DELETE FROM settings WHERE key GLOB ?').run(`${PREFIX}*${JSON.stringify(accountId)}]`);
}

/**
 * How many times each provider's lists were dropped, per core: by a new
 * release, or by a change of its descriptor, switch or policy. A read started
 * before the last drop is outdated, even when the setup came back since.
 */
const catalogDrops = new WeakMap<Core, Map<ProviderId, number>>();

export function catalogDropsOf(core: Core, providerId: ProviderId): number {
  return catalogDrops.get(core)?.get(providerId) ?? 0;
}

export function countCatalogDrop(core: Core, providerId: ProviderId): void {
  let drops = catalogDrops.get(core);
  if (drops === undefined) catalogDrops.set(core, drops = new Map());
  drops.set(providerId, (drops.get(providerId) ?? 0) + 1);
}

/**
 * Every list of one provider a new release, or its removal, outdates: what its
 * driver holds, and what was saved, native parts included, since an update run
 * from Boite keeps the program's path and the saved key would take the old
 * list back. Clients hear it at once, before the program is read again, so no
 * look meanwhile answers the old list and no list read since is dropped late.
 */
/** When each provider's saved lists could not be deleted, per core. */
const undeleted = new WeakMap<Core, Map<ProviderId, number>>();
function undeletedBefore(core: Core, providerId: ProviderId, probedAt: number | undefined): boolean {
  const at = undeleted.get(core)?.get(providerId);
  return at !== undefined && (probedAt ?? 0) <= at;
}

export function forgetReleaseCatalogs(core: Core, providerId: ProviderId): void {
  countCatalogDrop(core, providerId);
  forgetProbes({ providerId });
  // `[[]` is a literal `[` in a GLOB.
  const id = JSON.stringify(providerId).replace(/[[\]*?]/g, char => `[${char}]`);
  // The release is in place either way: a database that refuses the delete leaves rows a later read replaces, not a failed install.
  try {
    const forget = core.journal.db.query('DELETE FROM settings WHERE key GLOB ?');
    forget.run(`${PREFIX}[[]${id},*`);
    forget.run(`${PREFIX}native:[[]${id},*`);
  } catch (error) {
    // Rows read before now answer nothing on this core, until a read replaces them.
    let at = undeleted.get(core);
    if (at === undefined) undeleted.set(core, at = new Map());
    at.set(providerId, Date.now());
    core.log('warn', `dropping the saved ${providerId} model lists: ${logMessageOf(error)}`);
  }
  core.bus.emit('providers.catalogsDropped', { providerIds: [providerId] });
}

/**
 * The agent's own part of a list read through a gateway, kept apart from the
 * gateway rows: when the agent fails behind a gateway that answers, this part
 * still describes its models, speed tiers included, after a restart.
 */
const nativeKeyOf = (providerId: ProviderId, accountId: AccountId): string => `${PREFIX}native:${JSON.stringify([providerId, accountId])}`;

export function saveNativeList(core: Core, providerId: ProviderId, accountId: AccountId, models: ModelInfo[]): void {
  const context = savedCatalogContext(core, providerId, accountId)?.key;
  if (context === undefined) return;
  core.journal.setSetting(nativeKeyOf(providerId, accountId), { context, models, probedAt: Date.now() } satisfies Stored);
}

export function readNativeList(core: Core, providerId: ProviderId, accountId: AccountId): ModelInfo[] | null {
  let stored: Partial<Stored> | null | undefined;
  try { stored = core.journal.getSetting(nativeKeyOf(providerId, accountId)) as Partial<Stored> | null | undefined; }
  catch { return null; }
  if (stored === null || typeof stored !== 'object' || !Array.isArray(stored.models)) return null;
  if (undeletedBefore(core, providerId, stored.probedAt)) return null;
  const context = savedCatalogContext(core, providerId, accountId);
  return context !== null && stored.context === context.key ? stored.models : null;
}
