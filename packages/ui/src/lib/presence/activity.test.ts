import { describe, expect, test } from 'vitest';
import { formatTokens } from '../format';
import { presenceActivity, type PresenceWork } from './activity';

const work = (status: PresenceWork['status'], project: string | null, child = false, at = 1): PresenceWork => ({ status, project, child, at });
const quiet = { projects: false, startedAt: null, tokensToday: null };

describe('the words of the rich presence', () => {
  test('nothing at work reads Idle, without a timer, and still says what the day burned', () => {
    expect(presenceActivity([work('idle', 'boite'), work('error', null)], quiet)).toEqual({ details: 'Idle', button: 'Get Boite' });
    expect(presenceActivity([], { ...quiet, tokensToday: 4_200_000 })).toEqual({ details: 'Idle', state: `${formatTokens(4_200_000)} tokens burned today`, button: 'Get Boite' });
    // A confirmed zero still says so; only an unknown total leaves the line out.
    expect(presenceActivity([], { ...quiet, tokensToday: 0 })).toEqual({ details: 'Idle', state: '0 tokens burned today', button: 'Get Boite' });
  });

  test('agents and sub agents are counted apart, and the second line is the tokens burned today', () => {
    const busy = [work('running', 'boite', false, 3), work('waiting', 'boite', false, 2), work('running', 'boite', true), work('queued', 'secret-game', true), work('running', null, true)];
    expect(presenceActivity(busy, { projects: false, startedAt: 1_700_000_000_000, tokensToday: 3_400_000 })).toEqual({
      details: '2 agents - 3 sub agents', state: '3.4M tokens burned today', startedAt: 1_700_000_000_000, button: 'Get Boite',
    });
    // Allowed: the latest project follows the counts, the others are counted.
    expect(presenceActivity(busy, { ...quiet, projects: true })).toEqual({ details: '2 agents - 3 sub agents on boite +1', button: 'Get Boite' });
  });

  test('a count of one is singular and a count at zero is left out', () => {
    expect(presenceActivity([work('running', null)], quiet).details).toBe('1 agent');
    expect(presenceActivity([work('running', null, true), work('running', null, true)], quiet).details).toBe('2 sub agents');
    expect(presenceActivity([work('running', null), work('running', null, true)], quiet).details).toBe('1 agent - 1 sub agent');
  });

  test('a long project name is cut to what Discord takes', () => {
    const long = presenceActivity([work('running', 'x'.repeat(200))], { ...quiet, projects: true });
    expect([...long.details].length).toBe(128);
  });
});
