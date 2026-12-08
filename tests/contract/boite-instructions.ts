import { RpcErrorCode } from '../../packages/contracts/src/index.ts';
import { failure, type ContractEnv, type Scenario } from './scenarios.ts';

/* `settings.boiteInstruction`, the same on the real core and the in-memory client: one block changed on the edits held now. */

async function refusedField(call: Promise<unknown>, field: string): Promise<void> {
  let answer: unknown;
  try { answer = await call; } catch (error) {
    const { code, data } = failure(error);
    if (code !== RpcErrorCode.InvalidParams || data['field'] !== field) throw new Error(`expected invalid ${field}, got code ${code} on ${String(data['field'])}`);
    return;
  }
  throw new Error(`expected invalid ${field}, the call answered ${JSON.stringify(answer)}`);
}

export const BOITE_INSTRUCTION_SCENARIOS: Record<string, Scenario> = {
  // Two windows saving apart are covered in packages/core/test/boite-instructions.test.ts: the fake's peers do not share settings.
  'settings.boiteInstruction keeps a block saved before, resets one block and refuses a read-only id or a text that is not a string': async (env: ContractEnv) => {
    await env.call('settings.boiteInstruction', { id: 'agent.intro', text: 'Intro from the desktop.' });
    const both = await env.call('settings.boiteInstruction', { id: 'agent.where', text: 'Checkout from the phone.' });
    if (JSON.stringify(both.boiteInstructions) !== JSON.stringify({ 'agent.intro': 'Intro from the desktop.', 'agent.where': 'Checkout from the phone.' })) throw new Error(`two blocks saved one after the other answered ${JSON.stringify(both.boiteInstructions)}`);
    const reset = await env.call('settings.boiteInstruction', { id: 'agent.intro', text: null });
    if (JSON.stringify(reset.boiteInstructions) !== JSON.stringify({ 'agent.where': 'Checkout from the phone.' })) throw new Error(`a reset answered ${JSON.stringify(reset.boiteInstructions)}`);
    await refusedField(env.call('settings.boiteInstruction', { id: 'delegation.role', text: 'x' }), 'id');
    await refusedField(env.call('settings.boiteInstruction', { id: 'agent.intro', text: 3 as never }), 'text');
    const cleared = await env.call('settings.set', { boiteInstructions: {} });
    if (JSON.stringify(cleared.boiteInstructions) !== '{}') throw new Error(`Reset all answered ${JSON.stringify(cleared.boiteInstructions)}`);
  },
};
