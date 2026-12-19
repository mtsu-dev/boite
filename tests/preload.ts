import { afterAll } from 'bun:test';
import { sweepStaleDirectories } from './e2e/lib/cleanup.ts';
// The entry point a run stopped at its deadline asks (scripts/ci/hang-watch.ts).
import './e2e/lib/hang-report.ts';
import { SUITE_ENV } from './e2e/lib/suite-build.ts';

// Tests never send production analytics. Telemetry tests inject their own relay.
process.env.BOITE_TELEMETRY_URL = '';

// Tests never fetch model prices. Pricing tests inject their own fetch.
process.env.BOITE_MODEL_PRICES_URL = '';

// Tests never hold the machine awake. Keep-awake tests inject their own hold.
process.env.BOITE_KEEP_AWAKE = '0';

// Tests read no BoiteOS guide from the machine they run on. Guide tests pass their own files.
process.env.BOITE_BOITEOS_GUIDE = '';

// Tests watch no BoiteOS root requests on the machine they run on. Root request tests turn it on.
process.env.BOITE_ROOT_REQUESTS = '0';

// Tests start no keeper, whose process would outlive the test's core. Keeper tests turn it on.
process.env.BOITE_KEEPER = '0';

// Tests run as a Dev build whatever the tree is stamped: the UI they build or
// serve and the cores they start from the sources (e2e/lib/suite-build.ts).
Object.assign(process.env, SUITE_ENV);

// Profiles and data directories an interrupted run left behind, an hour old or more.
sweepStaleDirectories();

// A page a file launched and never closed, a `beforeAll` that timed out
// mid-launch for one: its browser and profile go when the run ends.
afterAll(async () => {
  const { closeAllBrowsers } = await import('./e2e/lib/cdp.ts');
  await closeAllBrowsers();
});
