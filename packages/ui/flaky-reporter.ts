import type { Reporter, TestCase } from 'vitest/node';

/**
 * The merge queue runs a failed test once more (`retry` in vitest.config.ts).
 * One that then passes leaves the warning the core and E2E retries leave
 * (scripts/ci/flaky.ts), so a flaky test never passes unseen.
 */
export class FlakyReporter implements Reporter {
  onTestCaseResult(test: TestCase): void {
    if (test.result().state !== 'passed' || !test.diagnostic()?.retryCount) return;
    console.log(`::warning file=packages/ui/${test.module.relativeModuleId},title=Flaky test passed on retry::${test.fullName} failed, then passed on retry: fix it`);
  }
}
