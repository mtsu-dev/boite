/**
 * Real client latency on the in-memory transport in muted headless Chrome.
 * Run: bun bench/ui-latency.ts [--browser <chrome>] [--runs 3]
 *         [--only typing,switch,tabs,mochi,settings,panels,stream,heap] [--trace <dir>]
 * Build once with --build <dir>, then use --bundle <dir> across runs.
 * --only also accepts a case's full name (see the JSON results).
 *
 * --moves goes through what a person opens, folds, picks and leaves instead,
 * on a desktop and a phone (move-steps.ts), and prints one table, worst first:
 *   bun bench/ui-latency.ts --moves --bundle <dir> [--against <older dir>]
 *     [--cpu 1|4] [--rtt 5|150] [--runs 5] [--only threads,phone/threads] [--json <file>]
 * --against runs both bundles turn by turn and prints them side by side.
 * --work watches, types and scrolls while an agent writes (work-fixture.ts),
 * with the same --bundle, --against, --cpu, --runs, --only, --json and --trace:
 *   bun bench/ui-latency.ts --work --bundle <dir> [--only answer-fast,phone/table]
 * --compose does the same for the composer: a long text, a paste of 1 MB, ten
 * photos, a mention, undo (compose.ts).
 * --census counts what one message of each kind is made of: elements, those
 * nobody sees, listeners, effects and components (census.ts); same --bundle, --against, --json.
 * --presses presses what a person sees while the screen moves and says whether the click
 * reached it (presses.ts); same --bundle, --against, --cpu, --runs, --only.
 * --build <dir> --ui <checkout>/packages/ui builds another checkout's interface.
 */
import { join, resolve } from 'node:path';
import { parseArgs } from 'node:util';
import { buildUiFixture } from './lib/ui-fixture.ts';

const { values } = parseArgs({ options: {
  build: { type: 'string' },
  ui: { type: 'string' },
  bundle: { type: 'string' },
  browser: { type: 'string' },
  runs: { type: 'string', default: '3' },
  only: { type: 'string' },
  trace: { type: 'string' },
  moves: { type: 'boolean' },
  work: { type: 'boolean' },
  compose: { type: 'boolean' },
  census: { type: 'boolean' },
  presses: { type: 'boolean' },
  against: { type: 'string' },
  cpu: { type: 'string', default: '1' },
  rtt: { type: 'string', default: '5' },
  json: { type: 'string' },
} });

if (values.build) {
  const ui = resolve(values.ui ?? join(import.meta.dir, '../packages/ui'));
  const source = ui.replaceAll('\\', '/') + '/src/lib/';
  const fixture = join(import.meta.dir, 'ui-latency/fixture.ts').replaceAll('\\', '/');
  await buildUiFixture(ui, resolve(values.build), id => {
    // Every effect and derived Svelte makes, for `--census`.
    if (id.endsWith('/svelte/src/internal/client/reactivity/effects.js')) return [{ find: 'var e = effect;', replace: 'var e = effect; globalThis.__born?.(effect, false);' }];
    if (id.endsWith('/svelte/src/internal/client/reactivity/deriveds.js')) return [{ find: 'if (DEV && tracing_mode_flag) {', replace: 'globalThis.__born?.(signal, true);\n\n\tif (DEV && tracing_mode_flag) {' }];
    if (id === source + 'fake-client.ts') {
      return [
        { find: 'seed(ctx);', replace: 'seed(ctx); seedLatency(ctx, longThread, count => seedIdle(ctx, count)); seedWork(ctx, longThread, new ClientEvents());' },
        // Every question asked of the core, for `--moves`.
        { append: '\nconst __call = FakeClient.prototype.call as any;\nFakeClient.prototype.call = function (this: FakeClient, method: any, ...rest: any[]) { const done = (globalThis as any).__latencyAsked?.(method); return __call.call(this, method, ...rest).finally(done); } as any;' },
        { append: `\nimport { seedLatency } from ${JSON.stringify(fixture)};\nimport { seedWork } from ${JSON.stringify(fixture.replace('fixture', 'work-fixture'))};\nimport { longThread } from './fake-client/threads-seed.ts';\nimport { ClientEvents } from './ws-client-frames.ts';\n` },
      ];
    }
    if (id === source + 'fake-client/threads.ts') {
      // Use one full snapshot to prepare a previously read transcript. Every
      // timed open, resume and page request uses the standard fake limits.
      return [
        { find: 'const maxBytes = pageBytes(params.maxBytes);\n      const asked = params.limit ?? MESSAGE_PAGE;',
          replace: 'const preload = globalThis.__latencyPreload === thread.id;\n      const maxBytes = pageBytes(preload ? undefined : params.maxBytes);\n      const asked = params.limit ?? MESSAGE_PAGE;' },
        { find: 'const limit = Math.min(Math.max(1, Math.trunc(asked)), MESSAGE_PAGE_MAX);',
          replace: 'const limit = preload ? thread.messages.length : Math.min(Math.max(1, Math.trunc(asked)), MESSAGE_PAGE_MAX);' },
        { find: 'const from = params.after === undefined ? -1 : thread.messages.findIndex',
          replace: 'const from = preload || params.after === undefined ? -1 : thread.messages.findIndex' },
        { find: 'aroundOf(thread.messages, params.around, limit, project, maxBytes)',
          replace: 'aroundOf(thread.messages, preload ? undefined : params.around, limit, project, maxBytes)' },
        { find: 'const sent = new Set(page.messages.map(message => message.turnId));',
          replace: 'if (preload) globalThis.__latencyPreloadCount = page.messages.length;\n      const sent = new Set(page.messages.map(message => message.turnId));' },
      ];
    }
  });
} else {
  const runs = Number(values.runs);
  if (!Number.isSafeInteger(runs) || runs < 1) throw new Error('--runs must be a positive integer');
  if (values.census) {
    const { runCensus } = await import('./ui-latency/census.ts');
    await runCensus(values);
  } else if (values.presses) {
    const { runPresses } = await import('./ui-latency/presses.ts');
    await runPresses({ ...values, runs, cpu: Number(values.cpu) });
  } else if (values.work) {
    const { runWork } = await import('./ui-latency/work.ts');
    await runWork({ ...values, runs, cpu: Number(values.cpu) });
  } else if (values.compose) {
    const { runCompose } = await import('./ui-latency/compose.ts');
    await runCompose({ ...values, runs, cpu: Number(values.cpu) });
  } else if (values.moves) {
    const { runMoves } = await import('./ui-latency/moves.ts');
    await runMoves({ ...values, runs, cpu: Number(values.cpu), rtt: Number(values.rtt) });
  } else {
    const { runLatency } = await import('./ui-latency/run.ts');
    await runLatency({ ...values, runs });
  }
}
