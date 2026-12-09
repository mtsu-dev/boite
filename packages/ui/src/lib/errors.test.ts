import { afterEach, beforeAll, expect, test } from 'vitest';
import { RpcErrorCode } from '@boite/contracts';
import { errorText } from './errors';
import { loadLocale, setLocaleSetting } from './i18n.svelte';
import { RpcFailure } from './rpc-error';

beforeAll(() => loadLocale('fr'));
afterEach(() => setLocaleSetting('system'));

const providerOff = () => new RpcFailure({ code: RpcErrorCode.Unavailable, message: 'Echo is turned off on this machine. Turn it on in Settings > Providers to use it', data: { providerId: 'echo', disabled: true } });

test('a provider the user turned off reads in the screen language, naming the page by its name', () => {
  setLocaleSetting('en');
  expect(errorText(providerOff())).toBe('Echo is turned off on this machine. Turn it on in Settings, Providers to use it.');
  setLocaleSetting('fr');
  expect(errorText(providerOff())).toBe("Echo est désactivé sur cette machine. Activez-le dans Réglages, Fournisseurs pour l'utiliser.");
});

test('an admin policy refusal, from the core or the desktop shell, names its key and file in the screen language', () => {
  setLocaleSetting('fr');
  const shell = "Desktop app updates: blocked by your organization's policy, key updates.app in /etc/boite/policy.json";
  expect(errorText(shell)).toBe('Géré par votre organisation. La clé updates.app de /etc/boite/policy.json fixe ce réglage, seul un administrateur peut la changer.');
  expect(errorText(shell)).not.toContain('blocked');
});

test('any other failure keeps its own words', () => {
  expect(errorText(new Error('disk full'))).toBe('disk full');
});
