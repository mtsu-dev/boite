import { RpcErrorCode } from '../../packages/contracts/src/index.ts';
import { failure, type ContractEnv, type Scenario } from './scenarios.ts';

/*
 * `announcements.list` and `announcements.markRead`, the same on the real core
 * and the in-memory client: the shape of the state, an unknown id ignored and
 * a bad one refused by field. The real core's fetch goes to a closed local
 * port, never to GitHub.
 */
export const ANNOUNCEMENTS_SCENARIOS: Record<string, Scenario> = {
  'announcements.list answers the state at once, markRead ignores an unknown id and refuses a bad one by field': async (env: ContractEnv) => {
    const before = process.env.BOITE_ANNOUNCEMENTS_URL;
    process.env.BOITE_ANNOUNCEMENTS_URL = 'http://127.0.0.1:9/announcements.json';
    try {
      const state = await env.call('announcements.list', {});
      if (!Array.isArray(state.items) || state.blocked !== null || !('fetchedAt' in state) || !('error' in state)) throw new Error(`announcements.list answered ${JSON.stringify(state)}`);
      const marked = await env.call('announcements.markRead', { ids: ['no-such-item'] });
      if (marked.items.some(item => item.id === 'no-such-item')) throw new Error('an unknown id became an item');
      let answer: unknown;
      try { answer = await env.call('announcements.markRead', { ids: [''] }); } catch (error) {
        const { code, data } = failure(error);
        if (code !== RpcErrorCode.InvalidParams || data['field'] !== 'ids[0]') throw new Error(`expected invalid ids[0], got code ${code} on ${String(data['field'])}`);
        return;
      }
      throw new Error(`expected invalid ids[0], the call answered ${JSON.stringify(answer)}`);
    } finally {
      if (before === undefined) delete process.env.BOITE_ANNOUNCEMENTS_URL;
      else process.env.BOITE_ANNOUNCEMENTS_URL = before;
    }
  },
};
