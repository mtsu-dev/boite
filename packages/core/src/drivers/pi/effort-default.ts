import { piArgValue } from './args.ts';
import { launchLevel } from './launch-pair.ts';
import { isRecord } from '../stdio.ts';
import { piThinkingLevel, type PiModel } from './protocol.ts';
import type { PiPair } from './session-model.ts';

const SWITCH_STATUS_KEY = 'boite:model-thinking-level';
const LAUNCH_STATUS_KEY = 'boite:launch-thinking-level';
const EFFORT_MODULE = 'pi-effort-run.mjs';
export const RESTORE_EFFORT_ENV = 'BOITE_PI_RESTORE_EFFORT';

type ModelEffort = PiPair & Pick<PiModel, 'reasoning' | 'thinkingLevelMap'> & { level: string };

/** Restore a resumed session's Pi default before later startup hooks select an effort. */
export function writeEffortExtension(write: (name: string, source: string) => string): string {
  write(EFFORT_MODULE, EFFORT_SOURCE);
  // Pi maps static extension imports to its SDK in npm and standalone builds.
  return write('pi-effort-default.mjs', `import * as sdk from '@mariozechner/pi-coding-agent';
import { install } from './${EFFORT_MODULE}';

export default function boiteEffortDefault(pi) {
  install(pi, sdk.resolveCliModel);
}
`);
}

const EFFORT_SOURCE = `function modelEffort(ctx, options, resolveCliModel) {
  const registry = ctx.modelRegistry;
  if (!ctx.model || !registry?.getAll || !registry?.hasConfiguredAuth || typeof resolveCliModel !== 'function') return undefined;
  const models = registry.getAll();
  const resolved = resolveCliModel({ ...options, modelRuntime: {
    getModels: () => models,
    hasConfiguredAuth: provider => {
      const model = models.find(model => model.provider === provider);
      return model !== undefined && registry.hasConfiguredAuth(model);
    },
  } });
  if (!resolved.model || resolved.model.id !== ctx.model.id || resolved.model.provider !== ctx.model.provider) return undefined;
  return resolved.thinkingLevel ?? null;
}

export function install(pi, resolveCliModel) {
  const launch = JSON.parse(process.env.${RESTORE_EFFORT_ENV} || '{}');
  pi.on('session_start', (event, ctx) => {
    if (event.reason !== 'startup') return;
    const explicit = launch.level ?? (launch.model ? modelEffort(ctx, launch.model, resolveCliModel) : null);
    if (typeof explicit === 'string') {
      ctx.ui.setStatus(${JSON.stringify(LAUNCH_STATUS_KEY)}, explicit);
      return;
    }
    if (explicit !== null || !launch.restore || !ctx.model) return;
    const settings = pi.getSettings?.();
    if (!settings) return;
    const key = ctx.model.provider + '/' + ctx.model.id;
    const level = settings.modelThinkingLevels?.[key] ?? settings.defaultThinkingLevel ?? 'medium';
    pi.setThinkingLevel?.(level);
  });
  pi.on('model_select', (event, ctx) => {
    const level = pi.getThinkingLevel?.();
    if (level !== undefined) {
      const { provider, id, reasoning, thinkingLevelMap } = event.model;
      ctx.ui.setStatus(${JSON.stringify(SWITCH_STATUS_KEY)}, JSON.stringify({ provider, id, level, reasoning, thinkingLevelMap }));
    }
  });
}
`;

export function effortReportOf(message: Record<string, unknown>): ModelEffort | null {
  const status = message['statusText'];
  if (message['type'] !== 'extension_ui_request' || message['method'] !== 'setStatus' || typeof status !== 'string') return null;
  if (message['statusKey'] !== SWITCH_STATUS_KEY) return null;
  let report: unknown;
  try { report = JSON.parse(status); } catch { return null; }
  if (!isRecord(report)) return null;
  const { provider, id, reasoning, thinkingLevelMap } = report;
  const level = piThinkingLevel(report['level']);
  if (typeof provider !== 'string' || typeof id !== 'string' || level === null) return null;
  return {
    provider, id, level,
    ...(typeof reasoning === 'boolean' ? { reasoning } : {}),
    ...(isRecord(thinkingLevelMap) ? { thinkingLevelMap: thinkingLevelMap as Record<string, string | null> } : {}),
  };
}

export function launchEffortOf(message: Record<string, unknown>): string | null {
  return message['type'] === 'extension_ui_request' && message['method'] === 'setStatus' && message['statusKey'] === LAUNCH_STATUS_KEY
    ? piThinkingLevel(message['statusText']) : null;
}

/** Send just the CLI inputs needed to resolve an effort. Pi's extension owns the model decision. */
export function startupEffortSetting(args: readonly string[], resumes: boolean): string {
  const level = launchLevel(args);
  const cliModel = piArgValue(args, '--model');
  // Only call the resolver for a possible suffix. Give it the original reference, including any spaces.
  const suffix = cliModel?.includes(':') && piThinkingLevel(cliModel.slice(cliModel.lastIndexOf(':') + 1).trimEnd()) !== null;
  const model = level === null && suffix ? {
    cliModel, cliProvider: piArgValue(args, '--provider') ?? undefined, inlineApiKey: Boolean(piArgValue(args, '--api-key')),
  } : undefined;
  return JSON.stringify({ restore: resumes, level, model });
}
