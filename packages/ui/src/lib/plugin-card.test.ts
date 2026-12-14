import { afterEach, expect, test } from 'vitest';
import type { PluginState } from '@boite/contracts';
import recommended from '../../../core/src/plugins/recommended.json';
import { pluginDescription } from './plugin-card';
import { setLocaleSetting } from './i18n.svelte';
import { strings } from './strings';

afterEach(async () => { await setLocaleSetting('en'); });

const plugin = (id: string, origin: PluginState['origin'], description: string) => ({ id, origin, description }) as PluginState;

test('every recommended plugin the core ships has its description in the app\'s words', async () => {
  for (const locale of ['en', 'fr'] as const) {
    await setLocaleSetting(locale);
    for (const entry of recommended) {
      const own = (strings.plugins.recommendedDescriptions as Record<string, string | undefined>)[entry.id];
      expect(own, `${locale} ${entry.id}`).toBeTruthy();
      expect(pluginDescription(plugin(entry.id, 'recommended', entry.description))).toBe(own);
    }
  }
  // English says what the manifest says.
  await setLocaleSetting('en');
  for (const entry of recommended) expect(pluginDescription(plugin(entry.id, 'recommended', entry.description))).toBe(entry.description);
});

test('a recommended plugin reads in French, and one added from a URL keeps its manifest\'s words', async () => {
  await setLocaleSetting('fr');
  expect(pluginDescription(plugin('bots', 'recommended', 'Little robots on your desktop.'))).toMatch(/^De petits robots/);
  expect(pluginDescription(plugin('bots', 'url', 'Little robots on your desktop.'))).toBe('Little robots on your desktop.');
});
