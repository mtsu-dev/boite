import { RpcErrorCode } from '../../packages/contracts/src/index.ts';
import { failure, type ContractEnv, type Scenario } from './scenarios.ts';

/* `brain.linkSkills`, the same on the real core and the in-memory client. Linking itself writes harness profiles: packages/core/test/brain-skills.test.ts covers it in a temporary home. */

async function refusal(call: Promise<unknown>): Promise<{ code: number; data: Record<string, unknown> }> {
  let answer: unknown;
  try { answer = await call; } catch (error) { return failure(error); }
  throw new Error(`expected a refusal, the call answered ${JSON.stringify(answer)}`);
}

export const BRAIN_SKILL_SCENARIOS: Record<string, Scenario> = {
  'brain.linkSkills refuses an unknown harness by its field, and any harness while no brain folder is connected': async (env: ContractEnv) => {
    await env.call('brain.configure', { path: null, enabled: false });
    const unknown = await refusal(env.call('brain.linkSkills', { harness: 'emacs' as never }));
    if (unknown.code !== RpcErrorCode.InvalidParams || unknown.data['field'] !== 'harness') throw new Error(`an unknown harness answered ${unknown.code} on ${String(unknown.data['field'])}`);
    const unconnected = await refusal(env.call('brain.linkSkills', { harness: 'codex' }));
    if (unconnected.code !== RpcErrorCode.Refused) throw new Error(`no brain folder answered ${unconnected.code}`);
  },
};
