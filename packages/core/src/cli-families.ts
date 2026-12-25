/**
 * What the `boite` CLI's commands need, behind one lazy import: cli.ts loads
 * this module when a command runs, never for `boite help`. One boundary rather
 * than one per command family, since each dynamic import splits the core bundle
 * into more chunks. `desktop-cli.ts` and `mcp/server.ts` stay apart: only their
 * own command loads them.
 */
import { experimentRefusal, featureRuns } from '@boite/contracts';
import { ShortUsage } from './cli-args.ts';
import { runVersion } from './version.ts';

export { controlCommand, ownerThreadNew, spawnedLines } from './control-cli.ts';
export { boiteosParams } from './boiteos/thread-address.ts';
export { BROWSER_HELP, browserCommand } from './browser-cli.ts';
export { browserRun } from './browser-run.ts';
export { browserRecipe } from './browser-recipe.ts';
export { deviceCommand, deviceHelp } from './device-cli.ts';
export { WINDOW_HELP, WINDOW_REQUEST_TIMEOUT_MS, windowCommand } from './window-cli.ts';
export { SECRET_HELP, secretCommand } from './secret-cli.ts';
export { designCli } from './design-entry.ts';
export { LOGS_HELP, issueCommand, logsCommand } from './logs-cli.ts';
export { TRANSCRIPTS_HELP, transcriptsCommand } from './transcripts-cli.ts';
export { botCommand } from './agents/cli.ts';
export { MAIL_HELP } from './agents/trigger-cli.ts';
export { DELEGATE_ACTIONS, delegateCommand } from './delegate-cli.ts';
export { AgentsUsage, WAIT_MAX_S, agentsCommand } from './agents-cli.ts';
export { sendCommand } from './send-cli.ts';
export { CONTACTS_HELP, contactsCommand } from './contacts/cli.ts';
export { WORKFLOW_HELP, workflowCommand } from './workflow-cli.ts';
export { projectsCommand } from './projects-cli.ts';
export { viewCheckCommand } from './view-cli.ts';
export { VIEW_EXAMPLE } from './view-example.ts';
export { agentSettingArg, clipped, pictureDataUrl, settingValue, settingsPlace } from './cli-settings.ts';
export { pluginAction, pluginCommand } from './plugin-cli.ts';
export { readSettingsFor, settingsLines, stateCommand } from './cli-state.ts';
export { connect, isMethodNotFound } from './client.ts';
export { applyAgentTaskChange, BOT_CARD_NOTE, VIEW_HELP } from '@boite/contracts';

export async function panelAppsCli(): Promise<typeof import('./panel-apps-cli.ts')> {
  if ((typeof __BOITE_HAS_PANEL_APPS__ === 'undefined' || __BOITE_HAS_PANEL_APPS__) && featureRuns('panel-apps', runVersion())) {
    return import('./panel-apps-cli.ts');
  }
  throw new ShortUsage(`boite app: ${experimentRefusal('panel-apps', runVersion()) ?? 'Panel apps are not in this build'}`);
}
