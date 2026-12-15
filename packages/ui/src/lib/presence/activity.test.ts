import { afterEach, describe, expect, test } from 'vitest';
import { setLocaleSetting } from '../i18n.svelte';
import { presenceActivity, type PresenceWork } from './activity';

const work = (project: string | null, child = false, at = 1): PresenceWork => ({ project, child, at });
const quiet = { projects: false, startedAt: null, tokensToday: null };

afterEach(() => setLocaleSetting('en'));

describe('the words of the rich presence', () => {
  test('nothing at work reads Idle, without a timer, and still says what the day burned', () => {
    expect(presenceActivity([], quiet)).toEqual({ details: 'Idle', button: 'Get Boite' });
    expect(presenceActivity([], { ...quiet, tokensToday: 4_200_000 })).toEqual({ details: 'Idle', state: '4.2M tokens burned today', button: 'Get Boite' });
    // A confirmed zero still says so; only an unknown total leaves the line out.
    expect(presenceActivity([], { ...quiet, tokensToday: 0 })).toEqual({ details: 'Idle', state: '0 tokens burned today', button: 'Get Boite' });
  });

  test('agents and sub agents are counted apart, and the second line is the tokens burned today', () => {
    const busy = [work('boite', false, 3), work('boite', false, 2), work('boite', true), work('secret-game', true), work(null, true)];
    expect(presenceActivity(busy, { projects: false, startedAt: 1_700_000_000_000, tokensToday: 3_400_000 })).toEqual({
      details: '2 agents - 3 sub agents', state: '3.4M tokens burned today', startedAt: 1_700_000_000_000, button: 'Get Boite',
    });
    // Allowed: the latest project follows the counts, the others are counted.
    expect(presenceActivity(busy, { ...quiet, projects: true })).toEqual({ details: '2 agents - 3 sub agents on boite +1', button: 'Get Boite' });
  });

  test('a count of one is singular and a count at zero is left out', () => {
    expect(presenceActivity([work(null)], quiet).details).toBe('1 agent');
    expect(presenceActivity([work(null, true), work(null, true)], quiet).details).toBe('2 sub agents');
    expect(presenceActivity([work(null), work(null, true)], quiet).details).toBe('1 agent - 1 sub agent');
  });

  test('the words stay in English when the app speaks another language: friends read them in theirs', async () => {
    await setLocaleSetting('fr');
    expect(presenceActivity([], { ...quiet, tokensToday: 84_400 })).toEqual({ details: 'Idle', state: '84.4K tokens burned today', button: 'Get Boite' });
    expect(presenceActivity([work('boite'), work(null, true), work(null, true)], { projects: true, startedAt: null, tokensToday: 1_200_000 })).toEqual({
      details: '1 agent - 2 sub agents on boite', state: '1.2M tokens burned today', button: 'Get Boite',
    });
  });

  test('a long project name is cut to what Discord takes', () => {
    const long = presenceActivity([work('x'.repeat(200))], { ...quiet, projects: true });
    expect([...long.details].length).toBe(128);
  });

  test('the whips of the day join the second line only when shown, and stand alone without tokens', () => {
    expect(presenceActivity([], { ...quiet, tokensToday: 4_200_000, whipsToday: 12 }).state).toBe('4.2M tokens burned today - 12 whips');
    expect(presenceActivity([], { ...quiet, whipsToday: 1 }).state).toBe('1 whip today');
    expect(presenceActivity([], { ...quiet, whipsToday: 0 }).state).toBe('0 whips today');
    expect(presenceActivity([], { ...quiet, tokensToday: 4_200_000, whipsToday: null }).state).toBe('4.2M tokens burned today');
  });
});
