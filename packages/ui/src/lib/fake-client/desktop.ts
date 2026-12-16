import { RpcErrorCode, virtualDesktopCommandError, virtualDesktopSizeError } from '@boite/contracts';
import { RpcFailure } from '../client';
import { refusal } from './shared';
import type { FakeContext, FakeMethods } from './context';

type Methods = 'desktop.status' | 'desktop.start' | 'desktop.run' | 'desktop.stop' | 'desktop.tool' | 'desktop.computerUse';

/** The in-memory client runs no X server: it answers as a machine without the tools would, after the core's checks. */
const REASON = 'the in-memory client has no virtual desktop';

/** The in-memory client has no ChatGPT app: Codex Computer Use is never the backend. */
const COMPUTER_USE_REASON = 'the in-memory client has no Codex Computer Use';

/** What the core's status says when the machine policy turns the desktop off. */
const POLICY_REASON = 'the machine policy turns it off (key agentDesktop)';

/** The core's refusal while the owner's setting is off. */
const SETTING_OFF = 'Codex Computer Use is off: the owner turns it on in Settings > Experiments, or an agent asks with `boite settings request codexComputerUse true --why "..."`';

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
      return { support: { available: false, reason: off ? POLICY_REASON : REASON }, session: null, backend: 'agent-desktop', ...computerUse };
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
  };
}
