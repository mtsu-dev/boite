import { RpcErrorCode } from '../../packages/contracts/src/index.ts';
import { failure, type ContractEnv, type Scenario } from './scenarios.ts';

async function invalidField(call: Promise<unknown>, field: string): Promise<void> {
  try {
    await call;
  } catch (error) {
    const { code, data } = failure(error);
    if (code !== RpcErrorCode.InvalidParams || data['field'] !== field) throw new Error(`expected invalid ${field}, got code ${code} on ${String(data['field'])}`);
    return;
  }
  throw new Error(`expected invalid ${field}, the call succeeded`);
}

export const ANNOUNCEMENTS_SCENARIOS: Record<string, Scenario> = {
  'announcements.list answers the state at once, markRead ignores an unknown id and refuses a bad one by field': async (env: ContractEnv) => {
    const before = process.env.BOITE_ANNOUNCEMENTS_URL;
    process.env.BOITE_ANNOUNCEMENTS_URL = 'http://127.0.0.1:9/announcements.json';
    try {
      const state = await env.call('announcements.list', {});
      if (!Array.isArray(state.items) || state.blocked !== null || !('fetchedAt' in state) || !('error' in state)) throw new Error(`announcements.list answered ${JSON.stringify(state)}`);
      const marked = await env.call('announcements.markRead', { ids: ['no-such-item'] });
      if (marked.items.some(item => item.id === 'no-such-item')) throw new Error('an unknown id became an item');
      await invalidField(env.call('announcements.markRead', { ids: [''] }), 'ids[0]');
    } finally {
      if (before === undefined) delete process.env.BOITE_ANNOUNCEMENTS_URL;
      else process.env.BOITE_ANNOUNCEMENTS_URL = before;
    }
  },
  'announcements.translate refuses a version outside the installed history': async (env: ContractEnv) => {
    await invalidField(env.call('announcements.translate', { version: '0.0.0-missing', locale: 'fr' }), 'version');
  },
};
