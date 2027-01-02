/** Core settings, the scheduler they size, keybindings and telemetry. */
import { KEYBINDING_COMMANDS, MACHINE_SETTINGS, parseKeybindingEntry, RpcErrorCode, checkSettingsPatch, experimentalSettingRefusal, followedPatch, keepLaterFavorites, keepStoredExperimentalSettings, withBoiteInstruction, mergedStorage, withConversationStorage } from '@boite/contracts';
import type { Settings } from '@boite/contracts';
import { RpcFailure } from '../client';
import type { FakeContext, FakeMethods } from './context';
import { gatewayQuotas, syncGatewayOnlyAccounts } from './accounts';
import { fakeCore } from './coordination';
import { settleMachineSetting, settleSettings } from './requests';
import { applyPolicy, checkPolicySettings } from './policy';
import { cancelLimitRetries } from './retry';

export function settingsMethods(ctx: FakeContext) {
  const methods = {
    'subscriptionProxy.configure': async ({ subscriptionProxy, key }) => {
      if (!subscriptionProxy || typeof subscriptionProxy !== 'object') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'subscriptionProxy configuration is required' });
      if (key !== undefined && key !== null && (typeof key !== 'string' || key.length > 4096 || !key.trim() || /[\u0000-\u0020\u007f]/.test(key))) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'subscriptionProxy.configure key must be null or a non-empty token without whitespace' });
      const checked = checkSettingsPatch({ subscriptionProxy });
      if (!checked.ok) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: checked.message, data: { field: checked.field } });
      // As the core: local mode stores the Douane plugin's loopback URLs, whatever was sent.
      const proxy = checked.patch.subscriptionProxy;
      if (proxy?.mode === 'local') {
        const port = ctx.plugins.gatewayPort('douane');
        checked.patch.subscriptionProxy = { ...proxy, kind: 'douane', baseUrl: `http://127.0.0.1:${port}/v1`, dashboardUrl: `http://127.0.0.1:${port}/admin/` };
      }
      ctx.settings = { ...ctx.settings, ...checked.patch };
      ctx.emit('settings.updated', ctx.settingsInForce());
      // As the core: another gateway starts its quotas over.
      ctx.emit('subscriptionProxy.quotasUpdated', gatewayQuotas(ctx));
      syncGatewayOnlyAccounts(ctx);
      return ctx.settingsInForce();
    },
    'subscriptionProxy.setEnabled': async ({ enabled }) => {
      if (typeof enabled !== 'boolean') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'subscriptionProxy.setEnabled enabled must be a boolean', data: { field: 'enabled' } });
      const proxy = ctx.settings.subscriptionProxy;
      if (!proxy?.baseUrl) throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'no subscription proxy is configured: the owner sets one up in Settings > Accounts', data: { field: 'subscriptionProxy' } });
      if (proxy.enabled === enabled) return ctx.settingsInForce();
      ctx.settings = { ...ctx.settings, subscriptionProxy: { ...proxy, enabled } };
      ctx.emit('settings.updated', ctx.settingsInForce());
      ctx.emit('subscriptionProxy.quotasUpdated', gatewayQuotas(ctx));
      // As the core: an agent that runs behind the gateway alone signs in or out with it.
      syncGatewayOnlyAccounts(ctx);
      return ctx.settingsInForce();
    },
    'scheduler.get': async () => {
      return structuredClone(ctx.scheduler);
    },
    'telemetry.state': async () => ({ ...ctx.telemetry }),
    'policy.get': async () => structuredClone(ctx.policy),
    'telemetry.configure': async ({ mode, countChoice }) => {
      if (!['off', 'basic', 'enhanced'].includes(mode)) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'mode: expected off, basic or enhanced' });
      if (countChoice !== undefined && typeof countChoice !== 'boolean') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'countChoice: expected a boolean' });
      if (ctx.telemetryMode === 'enhanced' && mode !== 'enhanced') ctx.telemetry.pendingDeletion = true;
      ctx.telemetryMode = mode;
      delete ctx.telemetry.undecided;
      applyPolicy(ctx);
      return { ...ctx.telemetry };
    },
    'telemetry.retryForget': async () => {
      ctx.telemetry.pendingDeletion = false;
      return { ...ctx.telemetry };
    },
    'telemetry.export': async () => {
      if (ctx.telemetry.mode !== 'enhanced') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'telemetry export: expected enhanced mode', data: { field: 'mode', expected: 'enhanced' } });
      return { events: [], truncated: false };
    },
    'settings.get': async (params) => {
      // As the core: `stored` hands the copy to a following machine what is saved, not what a Release reads as off.
      return params?.stored === true ? { ...ctx.settings } : ctx.settingsInForce();
    },
    'keybindings.get': async () => {
      return structuredClone(ctx.keybindings);
    },
    'keybindings.set': async (params) => {
      const { command, chord } = params;
      if (!(KEYBINDING_COMMANDS as readonly string[]).includes(command)) {
        throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `command: "${command}" is not a command Boite has` });
      }
      const parsed = parseKeybindingEntry(command, chord);
      if (!parsed.ok) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `chord: ${parsed.reason}` });
      // The core rewrites the file and reads it back: the line it had refused for this command is gone.
      ctx.keybindings = { ...ctx.keybindings, bindings: { ...ctx.keybindings.bindings, [command]: parsed.entry }, errors: ctx.keybindings.errors.filter((error) => !error.startsWith(`keybindings.json: "${command}"`)) };
      ctx.emit('keybindings.updated', structuredClone(ctx.keybindings));
      return structuredClone(ctx.keybindings);
    },
    'keybindings.reset': async (params) => {
      const { command } = params;
      const bindings = { ...ctx.keybindings.bindings };
      if (command === undefined) for (const id of KEYBINDING_COMMANDS) delete bindings[id];
      else delete bindings[command];
      const errors = ctx.keybindings.errors.filter((error) => command !== undefined && !error.startsWith(`keybindings.json: "${command}"`));
      ctx.keybindings = { ...ctx.keybindings, bindings, errors };
      ctx.emit('keybindings.updated', structuredClone(ctx.keybindings));
      return structuredClone(ctx.keybindings);
    },
    'settings.follow': async (params: { patch: unknown }): Promise<Settings> => {
      const patch: unknown = params?.patch;
      if (typeof patch !== 'object' || patch === null || Array.isArray(patch)) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'patch: expected an object of settings', data: { field: 'patch' } });
      const followed = followedPatch(ctx.settings, patch);
      // As the core: what the settings home holds is stored as it is, an experiment included, and read as off on a Release.
      return Object.keys(followed).length === 0 ? ctx.settingsInForce() : save({ ...followed }, true);
    },
    'settings.set': async (params) => save(params, false),
    // As the core: one block changed on the edits held now, so another window's block stays.
    'settings.boiteInstruction': async (params) => {
      const next = withBoiteInstruction(ctx.settings.boiteInstructions, params);
      if (!next.ok) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: next.message, data: { field: next.field } });
      return save({ boiteInstructions: next.value }, false);
    },
  } satisfies Partial<FakeMethods>;

  async function save(params: Partial<Settings>, followed: boolean): Promise<Settings> {
    // The core's own check, so a value the core refuses is refused here too.
    const checked = checkSettingsPatch(params);
    if (!checked.ok) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: checked.message, data: { field: checked.field } });
    const experiment = followed ? null : experimentalSettingRefusal(checked.patch, ctx.core.version);
    if (experiment !== null) throw new RpcFailure({ code: RpcErrorCode.Refused, message: experiment.message, data: { field: experiment.key } });
    const titleModel = checked.patch.titleModel;
    if (titleModel && ctx.providers.find(p => p.id === titleModel.providerId)?.titles !== true) {
      throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `titleModel names ${titleModel.providerId}, which is not a loaded provider that writes titles`, data: { field: 'titleModel' } });
    }
    checkPolicySettings(ctx, checked.patch);
    const before = Object.fromEntries(MACHINE_SETTINGS.map(key => [key, ctx.settings[key] === true]));
    // A Release only shows the experiments as off: a save that hands that back leaves them as stored.
    const merged = mergedStorage(ctx.settings, keepLaterFavorites(ctx.settings, followed ? checked.patch : keepStoredExperimentalSettings(checked.patch, ctx.core.version)), ctx.storageChosen);
    ctx.storageChosen = merged.isChosen;
    const next = withConversationStorage(merged.settings, merged.isChosen);
    if (ctx.settings.conversationStorage === 'persistent' && next.conversationStorage === 'thirty-days') ctx.storageTurned = Date.now();
    const isTurned = ctx.settings.conversationStorage !== next.conversationStorage;
    ctx.settings = next;
    // When each of the deleted ones is erased goes by it.
    if (isTurned) ctx.emit('thread.deletionsUpdated', {});
    // As the core's `setting.changed`: the other members' cards about this machine settle.
    for (const key of MACHINE_SETTINGS) {
      if ((ctx.settings[key] === true) === before[key]) continue;
      for (const core of ctx.roster?.cores ?? []) {
        const other = core.coreId === ctx.identity.coreId ? undefined : fakeCore(core.coreId);
        if (other) settleMachineSetting(other, ctx.identity.coreId, key, ctx.settings[key] === true);
      }
    }
    ctx.emit('scheduler.updated', structuredClone(ctx.scheduler));
    ctx.emit('settings.updated', ctx.settingsInForce());
    // As `LimitResumes`: automatic resume off cancels every limit resume, planned or still open to a switch.
    if (ctx.settings.autoResumeLimitedThreads === false) cancelLimitRetries(ctx, 'automatic resume was turned off');
    settleSettings(ctx, ctx.settingsInForce());
    if (checked.patch.subscriptionProxy) {
      ctx.emit('subscriptionProxy.quotasUpdated', gatewayQuotas(ctx));
      syncGatewayOnlyAccounts(ctx);
    }
    return ctx.settingsInForce();
  }
  return methods;
}
