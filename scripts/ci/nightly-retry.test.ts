import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { confirmRerun, decide, DRY_RUN_TITLE, failedStepLog, INFRA_PATTERNS, type Job, MAX_ATTEMPTS, missingArtifacts, nowServed, type Step } from './nightly-retry.ts';

// Desktop / macOS x64 as the API returned it for run 42806494714 (job
// 129797415964, 2026-11-10): no runner picked it up, GitHub ended it
// `cancelled` and wrote the reason only as an annotation; the job has no log.
const notAcquired: Job = {
  name: 'Desktop / macOS x64',
  conclusion: 'cancelled',
  annotations: [
    'The job was not acquired by Runner of type hosted even after multiple attempts',
    'Due to capacity constraints, jobs targeting macOS arm64 runners may experience longer queue times.',
  ],
  log: '',
};
// Android app / Native Android app in run 43926328921 attempt 1 (job
// 133507065887, 2026-11-16): lines of its failed step, Build the APK.
const maven429: Job = {
  name: 'Android app / Native Android app',
  conclusion: 'failure',
  annotations: ['Process completed with exit code 1.'],
  log: [
    'FAILURE: Build failed with an exception.',
    '> Could not resolve all artifacts for configuration \'classpath\'.',
    '         > Could not get resource \'https://plugins.gradle.org/m2/org/jetbrains/kotlin/kotlin-stdlib/2.0.21/kotlin-stdlib-2.0.21.pom\'.',
    '            > Could not GET \'https://repo.maven.apache.org/maven2/org/jetbrains/kotlin/kotlin-stdlib/2.0.21/kotlin-stdlib-2.0.21.pom\'. Received status code 429 from server: Too Many Requests',
  ].join('\n'),
};
// The same job in run 50873412861 attempt 1 (job 157026235750, 2026-12-21):
// the registry could not find versions it served again within the half hour.
const PORTAL = 'https://plugins.gradle.org/m2/org/jetbrains/kotlin';
const missing: Job = {
  name: 'Android app / Native Android app',
  conclusion: 'failure',
  annotations: ['Process completed with exit code 1.'],
  log: [
    'FAILURE: Build failed with an exception.',
    '> Could not resolve all artifacts for configuration \'classpath\'.',
    '   > Could not find org.jetbrains.kotlin:kotlin-stdlib:2.0.21.',
    '     Searched in the following locations:',
    `       - ${PORTAL}/kotlin-stdlib/2.0.21/kotlin-stdlib-2.0.21.pom`,
    '     Required by:',
    '         project :buildSrc',
    '   > Could not resolve org.jetbrains.kotlin:kotlin-gradle-plugin:2.0.21.',
    `         > Could not parse POM ${PORTAL}/kotlin-gradle-plugin/2.0.21/kotlin-gradle-plugin-2.0.21.pom`,
    '            > Could not find org.jetbrains.kotlin:kotlin-gradle-plugins-bom:2.0.21.',
    '              Searched in the following locations:',
    `                - ${PORTAL}/kotlin-gradle-plugins-bom/2.0.21/kotlin-gradle-plugins-bom-2.0.21.pom`,
    '> There are 2 more failures with identical causes.',
  ].join('\n'),
};
const realFailure: Job = {
  name: 'Desktop / Windows x64',
  conclusion: 'failure',
  annotations: ['Process completed with exit code 1.'],
  log: 'error: expect(received).toBe(expected)\n(fail) installer keeps the data directory',
};
const green: Job = { name: 'CI passed', conclusion: 'success', annotations: [], log: '' };
const skipped: Job = { name: 'Reserve tag', conclusion: 'skipped', annotations: [], log: '' };
const first = { runAttempt: 1, currentAttempt: 1, dryRun: false };

test('a job no runner was acquired for is rerun, though GitHub ends it cancelled', () => {
  expect(decide({ ...first, jobs: [green, notAcquired, skipped] })).toMatchObject({ rerun: true });
});

test('a cancel without that annotation is no reason to rerun', () => {
  const cancelled: Job = { name: 'Desktop / Linux x64', conclusion: 'cancelled', annotations: ['The operation was canceled.'], log: '' };
  expect(decide({ ...first, jobs: [green, cancelled] })).toMatchObject({ rerun: false, reason: expect.stringContaining('Desktop / Linux x64') });
  expect(decide({ ...first, jobs: [notAcquired, cancelled] })).toMatchObject({ rerun: false });
});

test('a job a dependency registry rate limited is rerun', () => {
  expect(decide({ ...first, jobs: [green, maven429] })).toMatchObject({ rerun: true });
  // Both causes in one run, as in 43926328921's first attempt.
  expect(decide({ ...first, jobs: [notAcquired, maven429, skipped] })).toMatchObject({ rerun: true });
});

test('one real step failure among them stops the rerun and names that job', () => {
  expect(decide({ ...first, jobs: [notAcquired, realFailure, maven429] }))
    .toMatchObject({ rerun: false, reason: expect.stringContaining('Desktop / Windows x64') });
});

test('the application on trial, which a nightly goes out without, neither stops a rerun nor asks for one', () => {
  const trial: Job = { ...realFailure, name: 'Window on Android / The window on Android' };
  expect(decide({ ...first, jobs: [notAcquired, trial] })).toMatchObject({ rerun: true });
  expect(decide({ ...first, jobs: [green, { ...notAcquired, name: trial.name }] })).toMatchObject({ rerun: false });
});

test('a 429 that is not a dependency download is a real failure', () => {
  const mixed: Job = { ...realFailure, log: '(pass) handles Too Many Requests\n(pass) retries on status code 429\nerror: expect(received).toBe(expected)\n(fail) installer keeps the data directory' };
  expect(decide({ ...first, jobs: [mixed] })).toMatchObject({ rerun: false });
  // A cancelled job's log never makes it infrastructure: only the runner annotation does.
  expect(decide({ ...first, jobs: [{ ...maven429, conclusion: 'cancelled', annotations: [] }] })).toMatchObject({ rerun: false });
});

test('an artifact Gradle could not find is an outage only once its registry serves it', () => {
  // Alone, the message is also what a version that does not exist prints.
  expect(decide({ ...first, jobs: [green, missing] })).toMatchObject({ rerun: false });
  expect(decide({ ...first, jobs: [green, { ...missing, nowServed: false }] })).toMatchObject({ rerun: false });
  expect(decide({ ...first, jobs: [green, { ...missing, nowServed: true }] })).toMatchObject({ rerun: true });
  expect(decide({ ...first, jobs: [{ ...missing, nowServed: true }, realFailure] })).toMatchObject({ rerun: false });
});

test('each missing artifact is read with the addresses it was searched at', () => {
  expect(missingArtifacts(missing.log!)).toEqual([
    [`${PORTAL}/kotlin-stdlib/2.0.21/kotlin-stdlib-2.0.21.pom`],
    [`${PORTAL}/kotlin-gradle-plugins-bom/2.0.21/kotlin-gradle-plugins-bom-2.0.21.pom`],
  ]);
  // Several repositories, a file rather than a module (no dash), and one with no address at all.
  expect(missingArtifacts([
    '> Could not find com.example:one:1.0.',
    '  Searched in the following locations:',
    '    - https://dl.google.com/dl/android/maven2/one.pom',
    '    - https://repo.maven.apache.org/maven2/one.pom',
    '> Could not find two-1.0.jar (com.example:two:1.0).',
    '  Searched in the following locations:',
    '      https://repo.maven.apache.org/maven2/two-1.0.jar',
    '> Could not find com.example:three:1.0.',
    '  Required by:',
    '      https://example.com/not-an-address-of-three',
  ].join('\n'))).toEqual([
    ['https://dl.google.com/dl/android/maven2/one.pom', 'https://repo.maven.apache.org/maven2/one.pom'],
    ['https://repo.maven.apache.org/maven2/two-1.0.jar'],
    [],
  ]);
  expect(missingArtifacts(realFailure.log!)).toEqual([]);
});

test('every missing artifact must be served by one of its registries', async () => {
  const has = (...urls: string[]) => (url: string) => Promise.resolve(urls.includes(url));
  const once = { rounds: 1, wait: () => Promise.resolve() };
  expect(await nowServed([['google', 'central'], ['two']], { ...once, probe: has('central', 'two') })).toBe(true);
  expect(await nowServed([['google', 'central'], ['two']], { ...once, probe: has('central') })).toBe(false);
  // Nothing missing, or nowhere to look, proves no outage.
  expect(await nowServed([], { ...once, probe: has() })).toBe(false);
  expect(await nowServed([['one'], []], { ...once, probe: has('one') })).toBe(false);
});

test('a registry still down is asked again, and an address it served is not', async () => {
  const asked: string[] = [];
  let waits = 0;
  const probe = (url: string) => { asked.push(url); return Promise.resolve(url === 'one' || waits === 2); };
  expect(await nowServed([['one'], ['two']], { rounds: 4, probe, wait: () => { waits++; return Promise.resolve(); } })).toBe(true);
  expect(asked).toEqual(['one', 'two', 'two', 'two']);
  waits = 10;
  expect(await nowServed([['two']], { rounds: 3, probe: () => Promise.resolve(false), wait: () => { waits++; return Promise.resolve(); } })).toBe(false);
  expect(waits).toBe(12);
});

test('a registry or connection failure is rerun, a refusal of the request is not', () => {
  const failed = (log: string) => decide({ ...first, jobs: [{ ...realFailure, log }] }).rerun;
  const get = "> Could not GET 'https://repo.maven.apache.org/maven2/x.pom'.";
  for (const log of [
    `${get} Received status code 503 from server: Service Unavailable`,
    `   ${get}\n      > Read timed out`,
    // Gradle 9 puts the status on a line of its own.
    `   ${get}\n      > Received status code 503 from server: `,
    // The connection was lost while the file was downloading.
    "> Could not get resource 'https://repo.maven.apache.org/maven2/x.jar'.\n   > Premature end of Content-Length delimited body (expected: 5,242; received: 1,024)",
    "> Could not get resource 'https://repo.maven.apache.org/maven2/x.jar'.\n   > Read timed out",
    `   ${get}\n      > repo.maven.apache.org:443 failed to respond`,
    `   ${get}\n      > Connect to repo.maven.apache.org:443 [repo.maven.apache.org/199.232.196.215] failed: Connection timed out`,
    `   ${get}\n      > repo.maven.apache.org: Temporary failure in name resolution`,
    'Exception in thread "main" java.io.IOException: Downloading from https://services.gradle.org/distributions/gradle-8.14.3-bin.zip failed: timeout (10000ms)',
    'Exception in thread "main" java.io.IOException: Server returned HTTP response code: 502 for URL: https://services.gradle.org/distributions/gradle-8.14.3-bin.zip',
    `   ${get}\n      > Got socket exception during request. It might be caused by SSL misconfiguration\n         > Connection reset`,
    `   ${get}\n      > The server may not support the client's requested TLS protocol versions: (TLSv1.2, TLSv1.3).\n         > Remote host terminated the handshake`,
    'Exception in thread "main" java.io.IOException: Server returned HTTP response code: 502 for URL: https://github.com/gradle/gradle-distributions/releases/download/v8.14.3/gradle-8.14.3-bin.zip',
    'Downloading https://services.gradle.org/distributions/gradle-8.14.3-bin.zip\n\nException in thread "main" java.net.UnknownHostException: services.gradle.org',
    // Gradle 9's wrapper logs each attempt before it gives up.
    'Downloading https://services.gradle.org/distributions/gradle-9.8.1-bin.zip\n\nAttempt 1/1 failed. Reason: services.gradle.org\n\nException in thread "main" java.net.UnknownHostException: services.gradle.org',
    'received unexpected HTTP status: 503 Service Unavailable',
    'npm error 503 Service Unavailable - GET https://registry.npmjs.org/left-pad',
    'error: GET https://registry.npmjs.org/left-pad - 502',
    'failed to get successful HTTP response from `https://index.crates.io/config.json` (151.101.1.137), got 503',
    // Server image (arm64) in run 49822070840 (job 153508204368, 2026-12-16).
    'c261741c116c: Pushed\n1fab0c5208c9: Pushed\nunknown blob\n##[error]Process completed with exit code 1.',
  ]) expect([log, failed(log)]).toEqual([log, true]);
  for (const log of [
    `${get} Received status code 401 from server: Unauthorized`,
    `${get} Received status code 403 from server: Forbidden`,
    `${get}\n   > Received status code 403 from server: `,
    'error: GET https://registry.npmjs.org/left-pad - 404',
    'npm error 404 Not Found - GET https://registry.npmjs.org/left-pad',
    'error: expected the store to answer unknown blob',
  ]) expect([log, failed(log)]).toEqual([log, false]);
});

test('an outage in the log does not hide a real failure beside it', () => {
  const failed = (log: string, nowServed?: boolean) => decide({ ...first, jobs: [{ ...realFailure, log, ...(nowServed === undefined ? {} : { nowServed }) }] }).rerun;
  const get = "> Could not GET 'https://repo.maven.apache.org/maven2/x.pom'.";
  const down = `${get} Received status code 503 from server: Service Unavailable`;
  // A version that does not exist, beside a 503: the registries decide.
  expect(failed(`${down}\n${missing.log}`)).toBe(false);
  expect(failed(`${down}\n${missing.log}`, true)).toBe(true);
  // A refused request is never an outage, whatever else the log holds.
  const refused = `${get} Received status code 403 from server: Forbidden`;
  expect(failed(`${refused}\n${missing.log}`, true)).toBe(false);
  expect(failed(`${refused}\n${down}`)).toBe(false);
  expect(failed(`${get}\n   > Received status code 403 from server: \n${down}`)).toBe(false);
  // The Gradle wrapper tried again, or did without the checksum: the step failed later, on its own.
  const timeout = 'Downloading from https://services.gradle.org/distributions/gradle-9.8.1-bin.zip failed: timeout (10000ms)';
  expect(failed(`Attempt 1/3 failed. Reason: ${timeout}\n(fail) installer keeps the data directory`)).toBe(false);
  expect(failed(`Reason: ${timeout}\n(fail) installer keeps the data directory`)).toBe(false);
  // Cargo retried and went on: the step failed later, on its own.
  const warning = 'warning: spurious network error (3 tries remaining): failed to get successful HTTP response from `https://index.crates.io/x` (151.101.1.137), got 503';
  expect(failed(`${warning}\n(fail) installer keeps the data directory`)).toBe(false);
  expect(failed('Caused by:\n  failed to get successful HTTP response from `https://index.crates.io/x` (151.101.1.137), got 503')).toBe(true);
});

test('a missing plugin is looked up at its marker, a dynamic version nowhere', () => {
  expect(missingArtifacts([
    "Plugin [id: 'org.gradle.kotlin.kotlin-dsl', version: '5.2.0'] was not found in any of the following sources:",
    "Plugin [id: 'com.android.application', version: '8.11.0', apply: false] was not found in any of the following sources:",
    "Plugin [id: 'local'] was not found in any of the following sources:",
    '> Could not find com.example:one:1.0.',
    '  Searched in the following locations:',
    '    - https://repo.maven.apache.org/maven2/one.pom',
    '> Could not find any version that matches com.example:two:9.+.',
    '  Searched in the following locations:',
    '    - https://repo.maven.apache.org/maven2/two/maven-metadata.xml',
  ].join('\n'))).toEqual([
    ['https://plugins.gradle.org/m2/org/gradle/kotlin/kotlin-dsl/org.gradle.kotlin.kotlin-dsl.gradle.plugin/5.2.0/org.gradle.kotlin.kotlin-dsl.gradle.plugin-5.2.0.pom', 'https://dl.google.com/dl/android/maven2/org/gradle/kotlin/kotlin-dsl/org.gradle.kotlin.kotlin-dsl.gradle.plugin/5.2.0/org.gradle.kotlin.kotlin-dsl.gradle.plugin-5.2.0.pom'],
    ['https://plugins.gradle.org/m2/com/android/application/com.android.application.gradle.plugin/8.11.0/com.android.application.gradle.plugin-8.11.0.pom', 'https://dl.google.com/dl/android/maven2/com/android/application/com.android.application.gradle.plugin/8.11.0/com.android.application.gradle.plugin-8.11.0.pom'],
    [],
    ['https://repo.maven.apache.org/maven2/one.pom'],
    [],
  ]);
});

test('only the failed step of a job is read', () => {
  const steps: Step[] = [
    { name: 'Run bun install --frozen-lockfile', conclusion: 'success', started_at: '2026-11-16T18:13:34Z', completed_at: '2026-11-16T18:13:35Z' },
    { name: 'Build the APK', conclusion: 'failure', started_at: '2026-11-16T18:13:36Z', completed_at: '2026-11-16T18:15:41Z' },
    { name: 'Post Run actions/checkout', conclusion: 'success', started_at: '2026-11-16T18:15:47Z', completed_at: '2026-11-16T18:15:47Z' },
  ];
  const log = [
    '﻿2026-11-16T18:13:34.7109624Z error: GET https://registry.npmjs.org/left-pad - 429',
    '2026-11-16T18:13:36.5472914Z ##[group]Run set -euo pipefail',
    '2026-11-16T18:15:41.2099244Z             > Could not GET \'https://repo.maven.apache.org/x.pom\'. Received status code 429 from server: Too Many Requests',
    '2026-11-16T18:15:41.5546725Z ##[error]Process completed with exit code 1.',
    '2026-11-16T18:15:47.1000000Z Post job cleanup.',
  ].join('\n');
  expect(failedStepLog(log, steps).split('\n')).toEqual([
    '##[group]Run set -euo pipefail',
    '            > Could not GET \'https://repo.maven.apache.org/x.pom\'. Received status code 429 from server: Too Many Requests',
    '##[error]Process completed with exit code 1.',
  ]);
  // A 429 retried in a step that passed, then a real failure later: not infrastructure.
  const late = log.replace(/\n2026-11-16T18:15:41.*/, '\n2026-11-16T18:15:41.2099244Z error: expect(received).toBe(expected)');
  expect(decide({ ...first, jobs: [{ ...realFailure, log: failedStepLog(late, steps) }] })).toMatchObject({ rerun: false });
  expect(failedStepLog(log, [])).toBe('');
});

test('a step sharing a second with the failed one does not leak into it', () => {
  // Steps are timed to the second: the log's own markers split that second.
  const steps: Step[] = [
    { name: 'Run bun install --frozen-lockfile', conclusion: 'success', started_at: '2026-11-16T18:20:10Z', completed_at: '2026-11-16T18:20:12Z' },
    { name: 'Run bun test', conclusion: 'failure', started_at: '2026-11-16T18:20:12Z', completed_at: '2026-11-16T18:20:30Z' },
    { name: 'Post Run actions/checkout', conclusion: 'success', started_at: '2026-11-16T18:20:30Z', completed_at: '2026-11-16T18:20:31Z' },
  ];
  const log = [
    '2026-11-16T18:20:10.0000000Z ##[group]Run bun install --frozen-lockfile',
    '2026-11-16T18:20:12.1000000Z error: GET https://registry.npmjs.org/left-pad - 429',
    '2026-11-16T18:20:12.2000000Z ##[group]Run bun test',
    '2026-11-16T18:20:29.0000000Z error: expect(received).toBe(expected)',
    '2026-11-16T18:20:30.1000000Z ##[error]Process completed with exit code 1.',
    '2026-11-16T18:20:30.2000000Z Post job cleanup.',
    '2026-11-16T18:20:30.3000000Z npm error 429 Too Many Requests - GET https://registry.npmjs.org/left-pad',
  ].join('\n');
  // The first second is shared: nothing ties its lines to one step for certain.
  expect(failedStepLog(log, steps).split('\n')).toEqual([
    'error: expect(received).toBe(expected)',
    '##[error]Process completed with exit code 1.',
  ]);
  expect(decide({ ...first, jobs: [{ ...realFailure, log: failedStepLog(log, steps) }] })).toMatchObject({ rerun: false });
  // With no marker to split a shared second, its lines are left out rather than guessed.
  const unmarked = log.replace('##[group]Run bun test', 'tests start').replace('##[error]Process completed with exit code 1.', 'done');
  expect(failedStepLog(unmarked, steps)).toBe('error: expect(received).toBe(expected)');
});

test('a step that starts and ends in the failed step\'s first second does not leak through its own mark', () => {
  // Sol's review case: the test action starts without a Run mark, so the last
  // mark of that second is the install's and its 429 would read as the test's.
  const steps: Step[] = [
    { name: 'Run bun install --frozen-lockfile', conclusion: 'success', started_at: '2026-11-16T18:20:12Z', completed_at: '2026-11-16T18:20:12Z' },
    { name: 'Run ./.github/actions/test', conclusion: 'failure', started_at: '2026-11-16T18:20:12Z', completed_at: '2026-11-16T18:20:30Z' },
  ];
  const log = [
    '2026-11-16T18:20:12.0000000Z ##[group]Run bun install --frozen-lockfile',
    '2026-11-16T18:20:12.1000000Z error: GET https://registry.npmjs.org/left-pad - 429',
    '2026-11-16T18:20:12.2000000Z Prepare all required actions',
    '2026-11-16T18:20:29.0000000Z error: expect(received).toBe(expected)',
    '2026-11-16T18:20:30.1000000Z ##[error]Process completed with exit code 1.',
  ].join('\n');
  expect(failedStepLog(log, steps)).not.toContain('429');
  expect(decide({ ...first, jobs: [{ ...realFailure, log: failedStepLog(log, steps) }] })).toMatchObject({ rerun: false });
});

test('the rerun is sent only while the run still stands as the failed attempt judged', () => {
  expect(confirmRerun(2, { run_attempt: 2, status: 'completed', conclusion: 'failure' })).toMatchObject({ rerun: true });
  // A manual rerun started, or already finished, while the logs were read.
  expect(confirmRerun(2, { run_attempt: 3, status: 'in_progress', conclusion: null })).toMatchObject({ rerun: false, reason: expect.stringContaining('attempt 3') });
  expect(confirmRerun(2, { run_attempt: 3, status: 'completed', conclusion: 'failure' })).toMatchObject({ rerun: false });
  expect(confirmRerun(2, { run_attempt: 2, status: 'queued', conclusion: null })).toMatchObject({ rerun: false });
  expect(confirmRerun(2, { run_attempt: 2, status: 'completed', conclusion: 'success' })).toMatchObject({ rerun: false });
});

test('the attempt at the bound is not rerun', () => {
  const at = (attempt: number) => ({ runAttempt: attempt, currentAttempt: attempt, dryRun: false, jobs: [notAcquired] });
  expect(decide(at(MAX_ATTEMPTS - 1))).toMatchObject({ rerun: true });
  expect(decide(at(MAX_ATTEMPTS))).toMatchObject({ rerun: false, reason: expect.stringContaining(`attempt ${MAX_ATTEMPTS}`) });
});

test('an event older than the run\'s current attempt is not rerun', () => {
  expect(decide({ runAttempt: 2, currentAttempt: 3, dryRun: false, jobs: [notAcquired] }))
    .toMatchObject({ rerun: false, reason: expect.stringContaining('attempt 3') });
  expect(decide({ runAttempt: 1, currentAttempt: 2, dryRun: false, jobs: [notAcquired] })).toMatchObject({ rerun: false });
});

test('a dry run is never rerun, and a run with no failed job either', () => {
  expect(decide({ ...first, dryRun: true, jobs: [notAcquired] })).toMatchObject({ rerun: false, reason: expect.stringContaining('dry run') });
  expect(decide({ ...first, jobs: [green, skipped] })).toMatchObject({ rerun: false });
});

test('every pattern recognises the message it was written for', () => {
  const samples: Record<string, string> = {
    annotation: notAcquired.annotations[0]!,
    gradle: maven429.log!,
    npm: 'npm error 429 Too Many Requests - GET https://registry.npmjs.org/left-pad',
    bun: 'error: GET https://registry.npmjs.org/left-pad - 429',
    cargo: 'failed to get successful HTTP response from `https://index.crates.io/config.json` (151.101.1.137), got 429',
    'gradle connection': "> Could not GET 'https://repo.maven.apache.org/maven2/x.pom'.\n   > Read timed out",
    'gradle wrapper': 'Exception in thread "main" java.io.IOException: Downloading from https://services.gradle.org/distributions/gradle-8.14.3-bin.zip failed: timeout (10000ms)',
    docker: 'unknown blob',
    'docker push': 'received unexpected HTTP status: 503 Service Unavailable',
  };
  for (const { tool, pattern } of INFRA_PATTERNS) expect([tool, pattern.test(samples[tool] ?? '')]).toEqual([tool, true]);
});

test('the nightly titles a dry run so the retry can tell it apart', () => {
  // workflow_run carries no inputs: the run's title is what says dry run.
  const workflow = Bun.YAML.parse(readFileSync(join(import.meta.dir, '../../.github/workflows/nightly.yml'), 'utf8')) as { 'run-name'?: string };
  const title = /inputs\.dry-run && '([^']+)' \|\| '([^']+)'/.exec(workflow['run-name'] ?? '');
  expect(title).not.toBeNull();
  expect(DRY_RUN_TITLE.test(title![1]!)).toBe(true);
  expect(DRY_RUN_TITLE.test(title![2]!)).toBe(false);
});
