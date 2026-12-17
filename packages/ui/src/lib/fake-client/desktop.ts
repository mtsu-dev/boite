import { DESKTOP_POINT, experimentStartRefusal, RpcErrorCode, virtualDesktopCommandError, virtualDesktopSizeError } from '@boite/contracts';
import { RpcFailure } from '../client';
import { refusal } from './shared';
import type { FakeContext, FakeMethods } from './context';

type Methods = 'desktop.status' | 'desktop.start' | 'desktop.run' | 'desktop.stop' | 'desktop.tool' | 'desktop.computerUse' | 'desktop.point' | 'desktop.pointerKey';

/** The in-memory client runs no X server: it answers as a machine without the tools would, after the core's checks. */
const REASON = 'the in-memory client has no virtual desktop';

/** The in-memory client has no ChatGPT app: Codex Computer Use is never the backend. */
const COMPUTER_USE_REASON = 'the in-memory client has no Codex Computer Use';

/** What the core's status says when the machine policy turns the desktop off. */
const POLICY_REASON = 'the machine policy turns it off (key agentDesktop)';

/** The core's refusal while the owner's setting is off. */
const SETTING_OFF = 'Codex Computer Use is off: the owner turns it on in Settings > Experiments, or an agent asks with `boite settings request codexComputerUse true --why "..."`';

/** The core's refusal while the Dexter pointer setting is off. */
const POINTER_OFF = 'the Dexter pointer is off: the owner turns it on in Settings > Experiments (Dev builds), or an agent asks with `boite settings request dexterPointer true --why "..."`';

const invalid = (message: string, data: Record<string, unknown>) => new RpcFailure({ code: RpcErrorCode.InvalidParams, message, data });

export function desktopMethods(ctx: FakeContext): Pick<FakeMethods, Methods> {
  return {
    'desktop.status': async ({ threadId }) => {
      ctx.thread(threadId);
      const off = ctx.policy.present && ctx.policy.values.agentDesktop === false;
      // As the core: Codex Computer Use shows only while the owner's setting is on.
      const computerUse = ctx.settingsInForce().codexComputerUse === true
        ? { computerUse: { support: { available: false as const, reason: off ? POLICY_REASON : COMPUTER_USE_REASON }, broker: null } }
        : {};
      // As the core: the Dexter pointer shows only while the owner's setting is on; the key never shows.
      const settings = ctx.settingsInForce();
      const pointer = settings.dexterPointer === true
        ? { pointer: { available: false, reason: `no virtual desktop on this machine: ${off ? POLICY_REASON : REASON}`, url: ctx.bus.principal === 'owner' ? settings.dexterPointerUrl ?? null : null, keySaved: ctx.dexterKeySaved } }
        : {};
      return { support: { available: false, reason: off ? POLICY_REASON : REASON }, session: null, backend: 'agent-desktop', ...computerUse, ...pointer };
    },
    'desktop.start': async ({ threadId, width, height }) => {
      const problem = virtualDesktopSizeError(width, height);
      if (problem) throw invalid(problem, { width, height });
      ctx.thread(threadId);
      throw refusal(`no virtual desktop on this machine: ${REASON}`, { threadId });
    },
    'desktop.run': async ({ threadId, command, cwd }) => {
      const problem = virtualDesktopCommandError(command);
      if (problem) throw invalid(problem, { field: 'command' });
      if (typeof cwd !== 'string' || !(cwd.startsWith('/') || /^[A-Za-z]:[\\/]/.test(cwd))) throw invalid('cwd: expected the absolute path of an existing folder', { field: 'cwd' });
      ctx.thread(threadId);
      throw refusal(`no virtual desktop on this machine: ${REASON}`, { threadId });
    },
    'desktop.stop': async ({ threadId }) => {
      ctx.thread(threadId);
      return { stopped: false };
    },
    'desktop.tool': async ({ threadId }) => {
      ctx.thread(threadId);
      throw refusal(`no virtual desktop on this machine: ${REASON}`, { threadId });
    },
    'desktop.computerUse': async ({ threadId, tool, arguments: args }) => {
      if (typeof tool !== 'string' || tool.length === 0 || tool.length > 64) throw invalid('tool: expected the name of a Codex Computer Use tool', { field: 'tool' });
      if (typeof args !== 'object' || args === null || Array.isArray(args)) throw invalid('arguments: expected a JSON object', { field: 'arguments' });
      ctx.thread(threadId);
      if (ctx.settingsInForce().codexComputerUse !== true) throw refusal(SETTING_OFF, { threadId });
      throw refusal(`no Codex Computer Use on this machine: ${COMPUTER_USE_REASON}`, { threadId });
    },
    'desktop.point': async ({ threadId, instruction, timeoutSeconds, until }) => {
      const text = typeof instruction === 'string' ? instruction.trim() : '';
      if (!text || text.length > DESKTOP_POINT.maxInstructionChars || /\p{Cc}/u.test(text)) {
        throw invalid(`instruction: expected one line of 1 to ${DESKTOP_POINT.maxInstructionChars} characters, such as "Click the Save button"`, { field: 'instruction' });
      }
      const timeout = timeoutSeconds ?? DESKTOP_POINT.defaultTimeoutSeconds;
      if (typeof timeout !== 'number' || !Number.isFinite(timeout) || timeout < 1 || timeout > DESKTOP_POINT.maxTimeoutSeconds) {
        throw invalid(`timeoutSeconds: expected 1 to ${DESKTOP_POINT.maxTimeoutSeconds} seconds`, { field: 'timeoutSeconds' });
      }
      if (until !== undefined && until !== 'done' && until !== 'release') throw invalid('until: expected done or release', { field: 'until' });
      ctx.thread(threadId);
      if (ctx.settingsInForce().dexterPointer !== true) throw refusal(POINTER_OFF, { threadId });
      throw refusal(`no virtual desktop on this machine: ${REASON}`, { threadId });
    },
    'desktop.pointerKey': async ({ key }) => {
      if (key === undefined) return { keySaved: ctx.dexterKeySaved };
      if (key === null) {
        ctx.dexterKeySaved = false;
        return { keySaved: false };
      }
      const problem = experimentStartRefusal('dexter-pointer', ctx.core.version);
      if (problem) throw refusal(problem, { field: 'key' });
      if (typeof key !== 'string' || key.length < 1 || key.length > 4096 || !/^[\x21-\x7e]+$/.test(key)) {
        throw invalid('key: expected the server key, 1 to 4096 printable characters without spaces', { field: 'key' });
      }
      // The fake keeps only that a key is saved, never the key.
      ctx.dexterKeySaved = true;
      return { keySaved: true };
    },
  };
}
