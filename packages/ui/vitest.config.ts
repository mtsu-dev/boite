import { defineConfig } from 'vitest/config';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { VERSION as svelteCompilerVersion } from 'svelte/compiler';
import { lucideGlyphs } from './icon-plugin.ts';
import { completeCatalogues } from './catalogue-plugin.ts';
import { DurationSequencer } from './test-sequencer.ts';
import { FlakyReporter } from './flaky-reporter.ts';

/* ci.yml sets it in the merge queue (docs/internals/ci.md#run-modes-and-platforms). */
const retryFailed = process.env.BOITE_TEST_RETRY === 'failed';

/**
 * Vitest 5 runs on the same Vite 8 the app builds on, so the tests use the real
 * svelte plugin and `svelte.config.js` (vitePreprocess, runes) instead of a
 * hand-rolled one. Nothing here touches the TypeScript JS API, which version 7
 * no longer ships.
 */
export default defineConfig({
  plugins: [
    lucideGlyphs(),
    completeCatalogues(),
    svelte(),
    {
      name: 'boite:svelte-cache-version',
      configureVitest({ defineCacheKeyGenerator }) {
        // The lockfile can change before Bun updates the installed compiler.
        defineCacheKeyGenerator(() => svelteCompilerVersion);
      },
    },
  ],
  resolve: { conditions: ['browser'] },
  test: {
    maxWorkers: 8,
    fsModuleCache: true,
    environment: 'jsdom',
    setupFiles: ['./test-setup.ts'],
    include: ['src/**/*.test.ts'],
    globals: false,
    /* CI runs the suite in two shards of about equal recorded seconds. */
    sequence: { sequencer: DurationSequencer },
    /* The app suite runs the fake on the wall clock (install steps, probes,
       retitles), and one long list renders for seconds on a CI runner: 5 s
       left too little room. The app suite's waits (src/test/app.ts) stop at 8 s, inside this. */
    testTimeout: 15_000,
    /* In the merge queue a failed test runs once more, and says so when it then passes. */
    ...(retryFailed ? { retry: 1, reporters: ['default', 'github-actions', new FlakyReporter()] } : {}),
    /* lucide ships .svelte sources; inlined so the plugin above compiles them too */
    server: { deps: { inline: ['@lucide/svelte'] } }
  }
});
