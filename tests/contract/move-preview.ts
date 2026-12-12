import { RpcErrorCode, type AgentProfile } from '../../packages/contracts/src/index.ts';
import { failure, until, type ContractEnv, type Scenario } from './scenarios.ts';

function check(condition: unknown, message: string): asserts condition {
  if (!condition) throw new Error(message);
}

async function refused(call: Promise<unknown>, code: number): Promise<void> {
  let error: unknown = null;
  try { await call; } catch (caught) { error = caught; }
  check(error !== null, `expected code ${code}, the call succeeded`);
  const got = failure(error).code;
  check(got === code, `expected code ${code}, got ${got}`);
}

export const MOVE_PREVIEW_SCENARIOS: Record<string, Scenario> = {
  'a move preview counts a new mochi\'s brain, plain with nothing left behind, writes nothing, and only the owner asks for it': async (env: ContractEnv) => {
    const { loaded } = await env.call('providers.list', {});
    const provider = loaded.find(entry => entry.protocol === 'echo');
    check(provider, 'no echo provider');
    const account = (await env.call('accounts.list', {})).find(entry => entry.providerId === provider.id);
    check(account, 'no echo account');
    const model = (provider.models.find(entry => entry.default === true) ?? provider.models[0])!.id;
    const tag = Math.random().toString(36).slice(2, 7);
    let made: AgentProfile | null = null;
    try {
      // A paused mochi: nothing runs, the preview only reads its records and brain.
      made = await env.call('agents.profile.save', { value: { name: `Ada${tag}`, domain: 'Notes', instructions: '', avatar: '', selection: { providerId: provider.id, accountId: account.id, model, effort: null, permissionMode: 'default' }, status: 'paused' } });
      const agentId = made.id;
      // The core holds a paused mochi's first turn until it resumes; the fake client runs it at once, so the preview waits for it to end.
      await until('its first turn to end', async () => (await env.call('agents.snapshot', {})).status
        .filter(entry => entry.agentId === agentId).every(entry => entry.state !== 'working' && entry.state !== 'queued'));

      // On a machine alone: no member named, so its file names are checked against the strictest system.
      const preview = await env.call('agents.move.preview', { agentId });
      check(preview.problem === null, `a new mochi's brain cannot go: ${preview.problem}`);
      check(preview.plain === true, `a new mochi's brain is not plain: ${JSON.stringify(preview.brain)}`);
      check(preview.brain.files >= 2 && preview.brain.notebooks === 0 && preview.brain.skills === 0 && preview.brain.openItems === 0, `a new mochi's brain: ${JSON.stringify(preview.brain)}`);
      const { left } = preview;
      check(left.triggers === 0 && left.mailboxes === 0 && left.connectors === 0 && left.decisions === 0 && left.threads === 0 && left.grants === 0
        && left.picture === false && left.merged.length === 0 && left.messages === 0, `what a new mochi leaves: ${JSON.stringify(left)}`);
      // Its work folder holds nothing yet, and no routine runs a command: neither line.
      check(left.workFolder === undefined && left.checks?.length === 0, `a new mochi's work folder and commands: ${JSON.stringify({ workFolder: left.workFolder, checks: left.checks })}`);
      // Nothing was written: it is still here, as it was.
      const after = (await env.call('agents.snapshot', {})).profiles.find(profile => profile.id === agentId);
      check(after?.status === 'paused' && after.revision === made.revision, `the mochi after the preview: ${JSON.stringify(after && { status: after.status, revision: after.revision })}`);

      // Its routines that run a command are named, disabled ones too, in the order they were made; the others are not.
      const routine = (name: string, extra: { check?: string; enabled?: boolean }) => env.call('agents.routine.save', {
        value: { agentId, name, prompt: `Do ${name}.`, schedule: { kind: 'interval', everyMinutes: 60 }, enabled: extra.enabled ?? true, nextAt: null, lastTurnId: null, lastScheduledAt: null, ...(extra.check === undefined ? {} : { check: extra.check }) },
      });
      await routine('Sunday', { check: 'git status --short' });
      await routine('Plain', {});
      await routine('Watch', { check: 'ls', enabled: false });
      const checks = (await env.call('agents.move.preview', { agentId })).left.checks;
      check(checks?.join() === 'Sunday,Watch', `the routines that run a command: ${JSON.stringify(checks)}`);

      // A mochi never asks, for itself or any other.
      const { threadId } = await env.call('agents.open', { agentId });
      const agent = await env.peer({ agentThreadId: threadId });
      try {
        await refused(agent.call('agents.move.preview', { agentId }), RpcErrorCode.Refused);
      } finally { agent.disconnect(); }

      // Archived, it cannot go: the preview says why and counts nothing.
      const now = (await env.call('agents.snapshot', {})).profiles.find(profile => profile.id === agentId)!;
      await env.call('agents.profile.save', { id: agentId, expectedRevision: now.revision, value: { ...now, status: 'archived' } });
      const archived = await env.call('agents.move.preview', { agentId });
      check(archived.problem === `agents.move: ${now.name} is archived; restore it before moving it`, `an archived mochi's preview: ${archived.problem}`);
      check(archived.plain === true && archived.brain.files === 0 && archived.brain.bytes === 0, `an archived mochi's brain: ${JSON.stringify(archived.brain)}`);
    } finally {
      if (made) {
        const agent = (await env.call('agents.snapshot', {})).profiles.find(profile => profile.id === made!.id);
        if (agent && agent.status !== 'archived') await env.call('agents.profile.save', { id: agent.id, expectedRevision: agent.revision, value: { ...agent, status: 'archived' } }).catch(() => undefined);
      }
    }
  },
};
