import { afterEach, expect, test } from 'vitest';
import { errorText } from './errors';
import { setLocaleSetting } from './i18n.svelte';
import { unansweredFailure } from './rpc-error';

afterEach(async () => { await setLocaleSetting('en'); });

test('a call the machine did not answer in time reads in the app language, without the method name', async () => {
  const failure = unansweredFailure('todos.update');
  expect(errorText(failure, 'studio')).toBe('studio did not answer in time. Check the conversation before trying again: it may have been done.');
  expect(errorText(failure)).not.toContain('todos.update');
  await setLocaleSetting('fr');
  expect(errorText(failure, 'studio')).toBe("studio n'a pas répondu à temps. Vérifiez le fil avant de réessayer : c'est peut-être déjà fait.");
  // The failure itself still names the method, for the logs.
  expect(failure.message).toContain('todos.update timed out');
});
