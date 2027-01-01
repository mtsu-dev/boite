# CI and publication

Changes land through squash-merged pull requests. The repository's merge policy
requires the non-advisory checks ([check names](#check-names)),
`PR title` included, forbids direct pushes, force pushes and
deletion of `main`, and permits admin bypass only when merging a PR. No review
is requested or required: the repository has no CODEOWNERS, whose automatic
requests mailed the owner every event of each contributor's pull request. The `release tags` policy protects
`v*` tags from movement and deletion while allowing their creation.

`PR title` runs `scripts/ci/pr-title.ts` on title edits. The squash title is
`type(scope): summary`, with an optional scope and one of `feat`, `fix`, `perf`,
`refactor`, `docs`, `test`, `ci`, `build`, `chore` or `revert`, and no em dash
(U+2014). Its body is empty.

## Merge queue

`main` takes pull requests through a squash merge queue, so each one is tested
on the `main` it lands on, with the pull requests queued ahead of it. Without
it, two pull requests green on their own can break `main` together: the ruleset
does not require an up-to-date branch, and requiring one would rerun every open
pull request's CI after each merge.

`ci`, `rust` and `PR title` also run on `merge_group`. A group runs `ci` in `queue`
mode against the event base, which can be another queued commit. The path
rules also select Windows and Linux x64 desktop, full E2E, stress, Docker
and APK jobs ([pull request runs](#pull-request-runs)). The Mac and Linux
arm64 Core and desktop jobs follow on `main` ([run modes](#run-modes-and-platforms)).
`rust` runs its checks and the tests of Linux there ([the Rust core](#the-checks-of-the-rust-core)).
The server still builds on both Linux architectures. `Bundle size` and `Thread transfer`
skip there, since they compare a pull request with its base. A group's `PR
title` checks the squash title of its last commit, the one `main` receives.

Only in the queue, `queueTests` checks both the event diff and the diff from
the common ancestor of main and the group base to that base. Both must contain
only edits to existing top-level `*.test.ts` files in `packages/core/test` or
`tests/e2e`. A missing history, rename, deletion, new file, shared fixture or
any other input keeps the normal plan.

The queue's `ALLGREEN` rule requires each preceding group to pass its own
checks. After validating both diffs, the plan selects entries edited in this
group alone. The tests of `changes.ts` check that other files do not import
these entries and that browser files launched by the shell keep native coverage.

These isolated edits skip portable desktop builds, server images and stress.
Core edits keep both UI shards (including type checks) and all Linux x64
Core tests. Each changed browser file keeps its entire shard and the shared
UI build. An entry without a known owner restores the normal plan.

Only `shell.test.ts` and the three browser files it starts with the packaged
executable (`browser-parity`, `browser-remote` and `browser-placement`) require
the Windows installer. It builds its own UI and runs native E2E independently
of the browser shards. Editing just `shell.test.ts` runs no browser shard.
A mix of shell and browser edits selects both paths.

On Windows x64, Core runs changed entries and platform checks in their
original shards and order. The filter also keeps native and protection
checks. Native Windows jobs and X11 steps
keep their existing gates. Each file runs in a fresh process.
If filtering would leave a shard empty, it runs every file assigned to it.
A missing or invalid file selection runs the full shards. Main, manual runs
and release builds never use this selection.

The queue builds up to three groups at once, each on top of the ones ahead of
it, without waiting to fill a group: with five, the full matrices shared the
organization's 20 hosted runners and groups timed out (2026-10-28). Pull
requests land in queue order: one whose group passed waits for those ahead of
it. A failed group removes its pull request and rebuilds the groups behind it
without that one; so do checks that have not reported within 120 minutes.
GitHub does not cancel the `ci` runs of a group it drops: they hold their
runners until they finish, so cancel a `merge_group` run whose
`gh-readonly-queue/main/pr-<n>-<sha>` branch no longer exists. A green `ci` run
takes about 12 minutes (2026-10-20): that is the shortest time from entering
the queue to landing, and waits or rebuilds add to it.

An agent merges with `gh pr merge <number> --squash --match-head-commit <sha>`:
the pull request enters the queue once its own checks pass, and lands when its
group passes. One the queue removes needs a fix or a rebase, then the same
command. `--admin` bypasses the queue and its checks.

Whoever queued a pull request owns it until it lands. When the queue removes
it, they read the failed job and its test, fix the change or show that the
test is flaky (the run and the test's name), and only then queue it again. A
pull request queued again unread fails the same way and rebuilds every group
behind it: on 2026-12-17, 23 removals were queued again within 5 seconds each.
Nobody takes a pull request out and back in to move it ahead, since each
removal rebuilds the groups behind it too.

`bun scripts/ci/queue-health.ts` prints how many of the queue's last 10
validations with a verdict passed, over 12 hours at most, and the failed ones.
A group passed when its run did and failed when one of its jobs did, or went
over its time limit: GitHub reports that job as cancelled, first of its run,
with an annotation the script reads. Any other cancelled run, rebuilt behind
another group's failure, has no verdict. The script reports a pass rate
once it has at least 5 verdicts. The rate is informational and never limits
which pull requests enter the queue. With `--flaky`, the script
also lists the tests that passed on their [retry](#run-modes-and-platforms) in
those validations, most frequent first: each is a test to fix. GitHub keeps
ten warnings a step, so a shard with more of them counts short.

## Checks

`scripts/ci/changes.ts` selects jobs from changed paths. Unknown paths run the
complete suite; renames affect both the old and new path. A job left out
skips and still reports its check, which passes; a failed or cancelled job
blocks the merge, and so does a job its failed dependency skipped, since that
dependency is required too.

| Change | Selected checks |
| --- | --- |
| `docs/*.md` and nested Markdown, the pictures and clips under `docs/`, listed root policies, issue/PR templates, CODEOWNERS, labeler rules, topics, `.coderabbit.yaml` | Plan and repository checks only |
| The tests of `scripts/ci/` the Windows installer job runs (`INSTALLER_SCRIPTS`) | Desktop and E2E checks |
| `.oxlintrc.json`, the other tests of `scripts/ci/` except `changes.test.ts`, the scripts in `REPOSITORY_SCRIPTS`, workflows other than `ci.yml` and the three it calls, `apps/mobile/` except its `package.json` | Plan and repository checks only: they run oxlint, actionlint and `bun test scripts/ci`; `mobile.yml` builds the native Android app |
| `tests/contract/` | Core tests, type checks and UI tests: the real core and the fake client both pass its scenarios |
| `scripts/ci/core-durations.json`, `ui-durations.json`, `e2e-durations.json` | The suite those seconds cut into shards: core, UI, or desktop/E2E |
| `apps/shell/` | Windows installer, Rust and native shell E2E; five browser/core E2E shards; portable desktop jobs |
| `tests/e2e/` | Desktop and E2E checks plus `check:e2e`; `tests/e2e/lib/` also selects stress |
| `Dockerfile`, `.dockerignore`, `docker/` | Native x64 and ARM64 Docker smoke tests |
| `packages/ui/` | Full type checks and UI tests, desktop/E2E without the shell's Rust tests, Docker and stress; `preview-picker.js` and `preview-highlight.js`, which `browser.rs` embeds, add them |
| `apps/android-server/` outside `termux/`, `android-server.yml`, `scripts/ci/android-server-apk.ts`, `scripts/ci/android-version.ts` | Unsigned Boite Server APK build |
| `apps/android-server/termux/` | Core tests, type checks and UI tests, desktop/E2E: the release bundle carries it |
| `telemetry/` | Full type checks and UI tests plus the existing relay behavior suite |
| `tests/stress/`, `bench/agent-stress.ts`, `bench/lib/` | Full type checks, UI tests and stress |
| Other `bench/` files, `scripts/architecture/`, `packages/plugin-sdk/`, `examples/plugins/` | Full type checks and UI tests; the repository checks run the SDK's tests |
| `packages/core/` | All checks except the shell's Rust tests and the APKs, and the Linux jobs of `rust.yml` |
| `packages/contracts/` | All checks except the shell's Rust tests and the Boite Server APK |
| `crates/`, `Cargo.toml`, `Cargo.lock`, and [what the core reads outside](#the-checks-of-the-rust-core) | `rust.yml`; for the first three, when builds pack [the Rust core](releasing.md#which-core-is-packed), also desktop/E2E, the shell's Rust tests and Docker, for all but the native window (`crates/app/`) and the tests of the crates |
| Dependencies, shared builds, `ci.yml`, `desktop.yml`, `server-verify.yml`, the selection itself and unknown paths | All checks |
| Release or manual full run | All checks, except jobs the caller replaces through explicit inputs |

Contacts changes exercise the core/fake contract scenarios plus the real
three-core `shared-cores.test.ts` and browser `shared-collaboration.test.ts`
fixtures. A local Linux run verifies path and admission logic but does not
replace the native Windows process/file checks selected by CI. Fixture-only
echo execution must not be reported as external-provider sandbox coverage.

A pull request whose selection includes desktop also runs [Bundle growth](#bundle-growth),
and one that changes the core or the UI runs [Thread transfer](#thread-transfer).

The `Plan` job only runs `changes.ts`, about 15 s, so the jobs it gates start
sooner. On pull requests and merge groups, `Repository checks` runs GitHub
Dependency Review against the event's base and head commits. A newly introduced
vulnerability in the dependency graph fails the check at any severity, including
for development dependencies and dependencies with unknown scope.
For JavaScript, the graph includes ranges from `package.json` and can miss
transitive packages in `bun.lock`. The separate Bun audit checks the locked
versions, including transitive dependencies.

On every change, `Repository checks` installs frozen
dependencies, runs `bun audit` (with the ignored advisories named and justified
in `ci.yml`), local link checks, `bun test scripts/ci ./bench
./apps/shell/scripts`, architecture checks and their tests, translation
validation, the UI copy rules (no em dash, one
apostrophe: `bun run check:copy`), the no-em-dash
rule on every tracked text file (`bun run check:em-dash`; a fixture that needs
U+2014 writes it as an escape), oxlint
(`bun run lint`, every file, no warning allowed) and checksum-verified actionlint 1.7.12. When one job did both, every other job
waited about 54 s for it (median of 27 runs, 2026-11-16), 40 of them for the
script tests.

Architecture checks reject runtime dependency cycles, forbidden package imports
and production files above 900 lines. The graph reads TypeScript, JavaScript and
the scripts of Svelte components; the size check also reads the Rust of the
core, the shell and the launcher and the Kotlin and Java of both Android apps
([development](development.md#architecture-checks)). One file has a
ratcheting allowance in `scripts/architecture/size-budget.json`: no file is
exempt. Complexity reporting is advisory. Missing translations warn on PRs and nightlies; the release version
job requires every sentence ([language](language.md)).

The focused telemetry job runs `bun test packages/core/test/telemetry.test.ts`
when the full core suite is absent. The focused E2E type job runs
`bun run check:e2e` when the web job, which already includes it, is absent.

The required Windows stress job runs all three existing offline scenarios with
`bun run test:stress`: protocol isolation/cancellation/recovery, failed health
reporting, and loaded desktop/phone-width UI. It tests the UI the `Build UI`
job built (below) and retains fixture evidence under `tests/e2e/.artifacts/stress/`. Live-provider tests stay
disabled. See [performance](performance.md#concurrent-agent-stress) for workloads
and [portability](portability.md) for what these fixtures cannot prove.

### Check names

Every job a pull request can run has a fixed name, whether it runs or skips.
The ruleset requires the checks outside the advisory list individually.
This replaced a `CI required` gate job that
started after the last job ended, then waited a median 8.5 minutes for a
runner (38 runs, 2026-10-19). A skipped matrix job reports its unexpanded template
(`Core tests (${{ matrix.name }})`) and a skipped caller of a reusable workflow
reports its own name (`Desktop`), never the inner ones. So:

- The core suite is one job per runner of `CORE_ALL`, or per shard of a runner
  with `shards` (`core-linux-x64-1`, `Core tests (Linux x64) 1/2`), each
  skipped unless `coreRunners` lists its label; the UI tests are `Type checks
  and UI tests 1/2` and `UI tests 2/2`; the E2E suite is `E2E 1/5` to `E2E 5/5`.
  YAML anchors (`&core-steps`, `&web-steps`, `&e2e-steps`) keep one step list.
- `desktop.yml`, `server-verify.yml` and `android-server.yml` take an
  `enabled` input,
  default on. `ci.yml` always calls them and turns it off when their paths did
  not change: every inner job skips, costs no runner, and reports
  `Desktop / Linux x64` as it would running. The portable jobs are one per
  platform of `PORTABLE_ALL`, each skipped unless `platforms` lists its id.
- `mobile.yml`, the native Android app ([android-native](android-native.md)),
  is not part of `ci.yml`: it runs on its own on a pull request that changes
  `apps/mobile/` or the workflow, unsigned, and the nightly signs and
  publishes it. No ruleset requires it.
- `rust.yml` checks the [Rust core](rust.md) on its own on every pull request and
  group, or by hand. It has no path filter: a workflow that does not start
  reports nothing, and a required name would wait forever. Its `Rust core (plan)`
  (`scripts/ci/rust-plan.sh`) skips the other jobs when a change leaves alone
  `crates/`, what the core is built with and what it reads elsewhere, such as
  the contract. The nightly and the release candidate call it on the commit they
  publish, and publish nothing when it fails, whichever core they pack. The
  tests of each system run in parts at once: `scripts/ci/rust-part.sh` gives each
  module of the program tests to the part with the fewest. Its two last jobs run
  the end-to-end suite and the TypeScript core's own tests on the Rust core
  (`scripts/port/suite.ts`, `tests.ts`). They print what fails and never fail, so
  no ruleset requires these two.
- CodeQL reports alerts separately from the required checks. `codeql.yml`
  scans Actions, C/C++, JavaScript/TypeScript and Rust on pull requests and
  pushes to main. `codeql-android.yml` traces both Android builds on changes
  to those projects or Java/Kotlin sources. Both workflows also run weekly.
- A job skipped because its dependency failed counts as passed in a ruleset, so
  the ruleset requires every job of each needs chain (`Plan`, `Build UI`).
  `Build core` is the exception. It makes the Windows program of `crates/` that
  the E2E shards and the stress test start when builds pack
  [the Rust core](releasing.md#which-core-is-packed), and main keeps it by the
  hash of what its build reads. Those jobs run after every result of it, and
  fail without the file.
- Each Mac suite keeps its required check name on a separate job.
  `Core tests (macOS x64)` needs all three Intel shards and
  `Core tests (macOS arm64)` needs both Arm shards. Each check follows the
  same plan as its shards and runs after them (`!cancelled()`). It fails if
  any shard fails, times out, skips or is cancelled. Only the combined check
  is required (`shardJobs` in the script).

`bun scripts/ci/required-checks.ts` prints the names a pull request
reports. Its tests pin all of them, refuse a matrix or an expression in a name,
and check each written-out job against
`CORE_ALL` and `PORTABLE_ALL`. On main and in a release, the `Ruleset check
names` job runs it with `--live`, which reads the rules for `main`
(`repos/mtsu-dev/boite/rules/branches/main`, public) and fails on a check the
ruleset lacks or one no pull request reports. No job needs it: the tests still
run, and once the ruleset matches, a rerun of that job alone turns the run
green. Pull requests skip it, so it is not required. `--ruleset <file>`
compares with saved `gh api` output instead.
`Bundle size` and `Thread transfer` are reported but left out of the ruleset
on purpose (`ADVISORY` in the script): their failure shows on the pull request
and blocks nothing.

- Adding a job: merge the pull request, then add its name to the ruleset in
  the same sitting; until then main's run fails and the new job is unguarded.
  A pull request that was open before never reported that name, and a rerun
  keeps the workflow it began with: push to it, or close it and open it again.
- Renaming or removing a job: a required name no pull request reports blocks
  every pull request. Keep the old job and add the new one, merge, add the new
  name to the ruleset, then remove the old job and its name once no open pull
  request still needs it.
- Removing a job with no replacement: drop its name from the ruleset only once
  the pull request that removes the job is first in the merge queue. Dropped
  earlier, every other merge group fails `Ruleset check names`, since main still
  reports the job.

### The checks of the Rust core

The [Rust core](rust.md) is what the builds pack, and four workflows look at it:

- `rust.yml` tests the program itself. A pull request that changes `crates/`,
  `vendor/`, `.cargo/`, `Cargo.*`, the workflow or its scripts runs all of it on
  the three systems, and the ruleset requires it. So does one that changes what
  the core or its tests read outside: `packages/contracts/`, a few files of
  `packages/core/` and of the interface, the icons of the app (`READS` in
  `scripts/ci/rust-plan.sh`; a test finds what the sources name). A change of the
  rest of `packages/core/` runs the checks and the tests of Linux alone, where a
  server of the TypeScript core becomes this one. So does the merge queue, on top
  of `main`: a head enters it once the other systems have passed. There a test
  that failed runs once more by its name, as in the other suites, and a warning
  says which. A pull request made for another branch than `main` answers for that
  branch too, since moving it to `main` starts no run. Clippy and the format have
  a version of Rust of their own (`CHECKED_WITH`): a new one brings new rules, so
  raise it in a pull request. The nightly and the release
  candidate call it on the commit they publish and publish nothing when it fails.
  The release candidate leaves out the tests of the native window
  (`crates/app/`), which only [a Nightly
  packs](releasing.md#which-window-is-packed).
- `page.yml` builds [the window as a page](rust.md#the-window-as-a-page). A pull
  request runs it when it changes `crates/app/page/`, since `rust.yml` already has
  the compiler read the rest for a browser. The nightly calls it first, and its
  desktop packages and server image wait for what it made.
- `window-apk.yml` builds [the window on Android](rust.md#the-window-on-android). A
  pull request runs it when it changes `crates/app/android/`,
  `crates/app/src/android/`, `crates/app/build.rs`, the dependencies, `vendor/winit`
  or the icons of the phone app, and `rust.yml` has the compiler read the rest.
  The nightly calls it too, signs what it makes and goes on without it when it fails.
- `ci.yml` tests what the builds make of it. A change of `crates/` that reaches
  the program selects the desktop jobs, which pack it and open the installed
  package, the server images, `Bundle size`, and the E2E shards and the stress
  job, which start the program that `Build core` makes.

The Core tests of `ci.yml` and the contract scenarios start the TypeScript core
of `packages/core`, the way back. Green there says nothing of the core that ships.

| Work of `rust.yml` | Where | What it holds back |
| --- | --- | --- |
| `Rust core (checks)`: `cargo fmt --all --check`, and `cargo clippy --workspace --all-targets` with no warning allowed, on Linux, for the program that draws the window's pages there (`boite-page`), and for `aarch64-linux-android`, the target of Boite Server on Android | Linux x64 | a merge and a release |
| `Rust core (Windows x64 checks)`: the same clippy there | Windows x64 | a merge and a release |
| `cargo test --workspace` without `boite-it`: the crates, on Linux with a screen and `boite-page`. `cargo it`: the whole program at work with a data folder of its own. Both in the parts that `scripts/ci/rust-part.sh` makes | Linux x64 (2), Windows x64 (3), macOS arm64 (2) | a merge and a release |
| `scripts/port/wire.ts`: all that these tests heard, against `packages/contracts` | Linux x64 | a merge and a release |
| `scripts/port/update.ts`: a server of the TypeScript core updates itself to this one, and goes back | Linux x64 | a merge and a release |
| `bun test scripts/dev` with this core: `bun run dev:instance`, which `ci.yml` tests with the TypeScript one | Linux x64 | a merge and a release |
| The program asks for no Visual C++ runtime, which a clean Windows does not have | Windows x64 | a merge and a release |
| `Rust core (end-to-end)`: the end-to-end suite on this core (`scripts/port/suite.ts`) | Linux x64 | nothing: it prints what fails in the summary of the job |
| `Rust core (TypeScript tests)`: the TypeScript core's own tests on this core (`scripts/port/tests.ts`) | Linux x64 | nothing, the same way |

The tests that start a real Claude Code, Codex or OpenCode, against a model of
their own, pass over one that is not installed. The workflow installs the versions
they know, with bubblewrap and a virtual screen on Linux, so none is passed over
there. To run one part on a machine, see
[the tests of the core](development.md#the-tests-of-the-core).

`AGENTS` in `rust.yml` names these versions and, with npm's `--before`, a date
after the newest of them. Their dependencies are then the ones of that date too.
Without it, npm takes the latest, and a publisher that is halfway through a
release fails every install: on 2026-12-30, the AWS SDK that pi depends on asked
for a package that came out three minutes later, and each job ended with
`ETARGET`. To raise a version, move the date past the day it came out: npm
refuses a version newer than the date.

Only `main` saves the Cargo caches, through the nightly or a run by hand; pull
requests restore them.

### Run modes and platforms

PRs against any branch use `pr` mode and compare with their base; merge queue
groups use `queue` mode against their event base. Main pushes
use `warm`: they run affected core and E2E suites too, add Linux ARM64 and macOS
Intel desktop legs, and save caches. A push event does not prove that an
equivalent PR tree passed. A main push compares with the last main commit whose
CI passed, not with the previous push, so the changes of a cancelled or failed
run are tested again. A green main commit therefore has every suite passing on
a tree no later change affected, as far as the path rules above hold; the
nightly publishes on that. Without an answer from the API, the run selects every
check. Tags, reusable full calls and manual runs use `full`. The queue's
portable desktop leg is Linux x64, skipped for [isolated test edits](#merge-queue).
Warm/full runs use both architectures of
each OS. The core suite follows the same rule: a group runs it on Linux x64 and
Windows, and warm/full runs add Linux ARM64, macOS ARM64 and `Core tests
(macOS x64)` on `macos-15-intel` (`coreRunners` in `changes.ts`). The Intel
job took 322 to 409 s a PR on a scarce runner (2026-10-17). Its three shards
stop at 20 minutes, not 15: from 2026-12-21 to 2026-12-23 their tests took 588 s
at the median and up to 856 s, and a slow runner took 4 of the last 62 past the
old limit with no test failed. A stuck test file still ends after 5 minutes
(`fileDeadlineMs` in `packages/core/bin/test.ts`). The other Mac jobs
left the queue on 2026-12-17: three groups asked for nine Mac jobs where the
organization runs five at a time, so in the 36 groups that passed from
2026-12-15 to 2026-12-17 the arm64 Mac core suite ended 21.5 minutes after the
group started at the median and 70 at worst, for 10 minutes of tests, and it
failed in 54 of the 210 groups that reached a verdict. A Mac-only or
arm64-only failure now shows on the main push; the nightly publishes only
from a green main commit, so it never ships.

`desktop.yml` holds the desktop builds: the Windows installer job and one job
per portable platform, named after it (`Desktop / macOS x64`). `ci.yml` calls
it with the Rust tests when the `shellRust` plan output is on; the nightly calls
it without them. On Windows they run in `Desktop / Windows x64 Rust tests`, a
job of their own beside the installer build; portable jobs keep them in line.
The tests compile `apps/shell/src-tauri` and the two page scripts `browser.rs`
embeds, and start inline fake cores, so `shellRust` follows those paths and the
ones that select every check. 7 of the 100 PRs before 2026-10-19 touched them,
yet all ran the tests: 3.6 runner minutes on Windows, 3.5 on Apple Silicon and
0.9 on Linux per green PR run. Every check name is required; see
[check names](#check-names) before renaming a job. The `release-candidate.yml`
job names that `server-provenance.ts` checks stay fixed too.

Intel macOS packages are cross-built on the Apple Silicon runner with
`BOITE_TARGET=x86_64-apple-darwin`. The core is built for the same target, and
the Rust tests and installed smoke check run as Intel binaries under Rosetta.
Only the core suite still runs on an Intel runner. On 2026-10-04 the Intel
desktop leg took 14.0 minutes and the Apple Silicon one 8.1 (nightly run
37234148865, the longest job of that run).

Changes of the TypeScript core run its full suite on Windows and Linux x64 in the
queue.
Only [isolated test edits](#merge-queue) narrow the Windows shards. Main and
full runs also cover Linux ARM64 and both Macs. A pull request runs the suite
on Linux x64, plus Windows for protection
inputs ([pull request runs](#pull-request-runs)). The first Linux arm64 and
Linux x64 shards then install `xvfb` and `libxcomposite1` with apt and run
`packages/core/test/window-capture-x11.test.ts` alone under `xvfb-run` at
1280x1024x24: the X11 backend of `boite window` lists, captures and fails on
windows the test itself creates, through Composite and without it. The suite
before it has no `DISPLAY` and skips that file. The same step installs
`dbus-daemon`, `at-spi2-core` and `openbox` and runs
`packages/core/test/desktop.test.ts` again: with the tools present, `boite
desktop` starts a real virtual desktop of its own, runs programs on it and
stops it. Linux desktop packages build on Ubuntu 22.04,
setting a glibc 2.35 floor. Both Linux apt steps, these packages and the X11
capture tools, run `scripts/ci/ubuntu-apt.sh`: it reads only Ubuntu's sources,
downloads the packages, then installs them. Each apt call has a time limit, and
the whole script takes at most 195 seconds in the X11 step and 545 in the desktop
jobs, which set `BOITE_APT_SECONDS`. On 2026-12-22 the logs of the desktop jobs showed
the image's mirror sending files at a trickle, which apt's own timeout never ends. The
same slowness likely explains the X11 step that outlasted its job, where `-qq` hid the
downloads. A stalled download gets a second attempt at the same mirror. If that stalls
too, or when a mirror's name does not resolve, as no `ubuntu.com` name did for hours on
2026-11-11, the script tries Ubuntu's own archive, then slower mirrors on other
domains (kernel.org, MIT, dotsrc) with more time for each download, and moves past
one that fails. On arm64 Ubuntu's server comes last, since the image already reads it.
apt checks each index against Ubuntu's key at every mirror. A missing index or a bad
signature in the image's own sources fails the step, as do an unknown package and an
installation that exceeds its limit, which is never repeated.
Portable jobs run Rust tests and installed smoke checks against Debian, extracted AppImage and macOS application bundles.
These verify startup, UI serving, authenticated RPC and a fixture echo turn
outside the checkout. Native WebView2 E2E remains Windows-only.

New commits cancel an older run of the same PR. A main run is never cancelled:
the newest push waits behind it and replaces any push still waiting, so each
run tests everything merged since the last green commit. After the green run
of 2026-10-18 20:52 UTC, the next merge cancelled 11 of the 12 main runs
started before 2026-10-19 03:30 and the twelfth failed, so the nightly had no
green commit to publish (`commit-ci.ts`). Stable
release and publication groups include the ref and SHA, so different versions
do not replace each other's pending run. Nightlies retain one shared group:
a running publication finishes, while newer pending work can supersede older
pending work.

Artifact uploads retry once, replacing a name reserved by the failed attempt.
A second failure fails the job. Tests and builds are not retried, with two
exceptions. Tests listed in `scripts/ci/quarantine.json` with their reason run
once more, alone and in a fresh process, when they fail in the core suite or
an E2E shard (`scripts/ci/flaky.ts`); the job fails if they fail again, and the
retry leaves a warning on the run. The retry only happens when every failure
of that file (core) or shard (E2E) is quarantined and bun named each one: a
crash, a timed-out file or any other failing test fails at once. The list
started on 2026-10-18 from the 80 runs that passed on rerun since 2026-10-16:
tests that failed at least three first attempts. A fixed test leaves the list;
`flaky.test.ts` fails when an entry no longer exists in its file.
In the merge queue (`BOITE_TEST_RETRY=failed`, set by `ci.yml` on
`merge_group`), every failed test its runner names gets that one retry, listed
or not: alone in a fresh process in the core suite and the E2E shards, in
place in the UI suite (`retry` in `vitest.config.ts`). bun prints `(unnamed)`
for a `beforeAll` or `afterAll` that failed, which no `-t` pattern selects: the
whole file then runs again, every test of it. More than five failures
in a core file or an E2E shard, a crash or a timed-out file still fail at
once, and so does a test that fails its retry or that the retry did not run
again: the job passes only when each one passed there. A test outside the list
that passes it leaves a `Flaky test passed on retry` warning naming it, which
`queue-health.ts --flaky` counts. Pull requests, main and full runs keep the
quarantine rule alone, so a flaky test still fails there until it is fixed.
From 2026-12-15 to 2026-12-17 the queue passed 25 % of its groups; without
the Mac and arm64 jobs the same runs would have passed 42 % at most, the rest
failing on Linux x64 or Windows, mostly on tests that pass alone.
`scripts/ci/hdiutil-retry.ts` bundles the macOS application again,
three attempts at most, when hdiutil reports `Resource busy`. That runner
fault (actions/runner-images#7522) failed the Apple Silicon DMG of nightly
37213994348 and cost a rerun. Before retrying, it detaches what the failed
attempt left attached and removes its partial DMGs. Any other failure ends
the step.

### Hung test runs

A job cut by its `timeout-minutes` keeps no artifact, and its log can be lost
too: E2E 2/3 of run 39321123064 (2026-10-19) left only the annotation
`exceeded the maximum execution time of 35m0s`. So each E2E shard ends its own
run first. Its first step notes when the job started; `scripts/ci/flaky.ts
--job-started --job-minutes 25` runs `bun test` with the Bun inspector and
stops it 4 minutes before the job's limit (`scripts/ci/hang-watch.ts`). From
2026-10-12 to 2026-10-19, 2831 passing shards ran their tests in 7.6 min at the
median and 19.2 min at most, the whole job in 24.5 min at most, with three
shards and a 35 minute limit. Five shards since 2026-11-17 carry about 3/5 of
those tests each, and the limit is 25 minutes. `--job-minutes` must equal the job's `timeout-minutes`
(`e2e-harness.test.ts`).

A stopped run fails with an annotation naming the test that was running and
leaves `tests/e2e/.artifacts/hang/` in the shard's failure captures:

| File | What it holds |
| --- | --- |
| `summary.txt` | The tests running and for how long, the last that ended, whether the test process answered, free memory each minute |
| `tests.txt` | Every test that ended, with its status and duration: bun holds its own result lines while its output is a pipe |
| `test-process.txt` | What the test process reports of itself: its file, memory, and each open browser page or shell (`tests/e2e/lib/hang-report.ts`), with the page's in-flight requests, errors and main-thread state, and the shell's log tail and process tree (`shell-diagnosis.ts`) |
| `process-tree.txt` | The `bun test` process and every descendant, with memory, CPU time and command line |
| `browsers.txt` | `/json/version` and `/json/list` of each browser in the tree |
| `machine.txt` | Free memory and disk, and the 15 largest processes |
| `output-tail.txt` | The end of the run's output |

A test process that does not answer within 10 s on an open inspector is
blocked in synchronous code; the summary says so and the files written from
outside remain. An inspector that refuses the watch before any test ran leaves
a warning, and the tests run once without it under the same deadline: a hang
then reports no test names. An inspector that disconnects later is named in
the summary with its time, and the tests listed are those seen before. Bun
gives no list of open handles and no stack of a test that awaits: its
inspector answers only when the JavaScript thread is free.

### A program killed on a Mac

When a Mac part of the Core tests fails, `scripts/ci/mac-crash-logs.sh` keeps
what macOS wrote of the programs that died during it, for 7 days, as the
artifact `mac-crash-logs-<job>-<attempt>` of the run (`core-macos-x64-1`). A
green part runs none of it, and neither of its two steps can change the result
of the part. A part cut by its `timeout-minutes` keeps nothing.

| Kept | What it says |
| --- | --- |
| `reports/` | The crash reports, whose `termination` names the cause. 50 at most, 4 MB each |
| `system.log` | When each Chrome that had started ended, for any reason (`termination reported`), and what macOS refused or killed for its signature or its memory. 8 MB at most |

The signal is in the message of the failed test, not in `system.log`, where a
Chrome that closed normally has the same line: start from the time of the
failure. A `SIGKILL` with neither a report nor a kernel line at that time may
come from another program, whose name macOS does not keep.

### Pull request runs

A pull request, draft or ready, runs `pr` mode: the plan, the repository
checks, the two Linux x64 core shards, the two UI shards, `Bundle size`,
`Thread transfer`, and
the focused telemetry and E2E type checks, each only when its paths changed.
Protection code, protected fixtures and shared toolchain inputs also select
the two Windows core shards, `Native Windows protection` and `Native Windows
protection (MinGW)`. This includes edits to `packages/core/test/shared-access.test.ts`
in every mode. Its provider scope tests require `BOITE_TEST_NATIVE_EXECUTION=1`,
which both native jobs set. Each Windows core shard builds the userspace sandbox
helper and runs its half of the ordinary suite with it. The two native jobs
build both helpers and run the opt-in native protection fixtures alongside
the core shards, one job per helper (`NATIVE_HELPER`). The SDK job also runs
the diagnostics below. Each native job takes about 7.5 minutes. The previous
job ran both helpers in 12.7 minutes (median of 23 pull requests, 2026-11-21).

Changes to the UI, contracts, E2E fixtures or unknown inputs also run
`E2E 1/5` on Windows. It covers Changes and keyboard focus at desktop and
phone widths, and stopping a running Mochi on a phone. The job uploads its
test log and available captures even if another job fails. The
[merge queue](#merge-queue) runs the affected suites on top of `main`,
including all five browser shards for product changes that select E2E.
For isolated test edits it runs only the browser shards owning changed
entries and builds the Windows installer only for native E2E inputs.

The SDK job also archives `windows-null-access-matrix`: a standalone,
opt-in comparison of host and LPAC NUL opens with four requested access masks.
It derives the frozen historical v1 helper in
`tests/diagnostics/windows-protected-reference.c` and preserves that reference's
admission probe. Its non-blocking result reports experiment completeness;
the native production suites still decide acceptance.
It also compares the captured Null descriptor with duplicated host and LPAC
tokens using AccessCheck; an added package ACE exists only in memory.
These DACL verdicts do not demonstrate a device open or cover the full SACL
and driver checks.
The same capture tests a named suffix under the real Null device, using NT and
Win32 opens in both host and LPAC phases. It records device characteristics and
checks EOF and discarded writes on successful Null opens. A complete refusal
is diagnostic evidence; it does not admit a tool or replace the original probe.

The separate `windows-lpac-parent-spike` artifact records a process-broker
prerequisite under SDK and MinGW. An opt-in fixture tests host-created children
with an LPAC parent, the same job and kernel child-process restrictions.
Its non-blocking result decides only this attribute combination, including
parent identity, inherited client handles and the child's own creation refusal.
It neither brokers NUL nor changes the blocking production admission probe.

The opt-in `windows-null-broker-spike` artifact tests a different primitive:
the host opens the fixed real Null device afresh for each request and duplicates
only that handle into a captured LPAC process. A task-local debugger adapter
exercises ordinary native and Bun callers, ordinary descendants, file modes,
denials, output-pointer failures and cleanup. It requires an exact verified
x64 ntdll image and startup site; an unsupported image or partial capture leaves
the experiment incomplete. Both compiler outcomes must agree. This diagnostic
always reports `productionAccepted=false`; its non-blocking CI step does not
replace the blocking native production protection tests. The production v2 helper has
its own explicitly linked Null broker module; diagnostic reference hashes never
attest that production executable. Required useful-tool, provider/shared and
Muse MSP scenarios execute with both SDK and MinGW helpers, one native job
per helper with a 25-minute budget each; each Windows core shard has 20
minutes for its half of the general suite. A run on 2026-10-27 spent nearly
eight minutes in setup/diagnostics, then exceeded its old 15-minute budget
during the second provider matrix. Individual scenario
deadlines and all admission checks remain unchanged. Shared Git fixtures set
their synthetic identity in each repository, including the commit consumer,
and ignore host system/global Git configuration.
Once the helpers build, provider preparation and the provider matrix of a job run
even if protected-tools tests fail. A failed preparation still blocks those
matrices; cancellation stops them. Each test step retains its failing exit code.
The setup ACL root contains only the private view, runtime and home. Synthetic
host files and the process journal stay outside that subtree so inherited ACL
changes cannot invalidate the host control or prevent journal cleanup. The same
native host-path read must succeed both before and after setup.
Console auxiliaries require kernel-event file identity against the system
reference and an independently captured hash. They retain LPAC, startup, event
and cleanup evidence; workload-child requirements never count them. A job-drain
record must precede any accepted auxiliary exit with code 125. Completed calls
and outstanding scenarios remain in the manifest if a later prerequisite fails.
The adapter snapshots a validated security-quality-of-service descriptor into
host-local storage for the fixed Null open. Invalid output spans pass through
to the original syscall under the captured LPAC token, without a host open or
remote write. Pointer admission still requires matching statuses for both
transports, unchanged sentinels, zero handle growth and a successful valid open.
The x64 adapter decodes `EaLength` as a 32-bit `ULONG`; unused upper stack-slot
bytes cannot reject an ordinary call. It records both halves of that slot to
attribute a remaining rejection. Bun stage markers and forwarded-exception
context locate runtime failures without suppressing application exceptions or
relaxing workload admission.
Credential non-inheritance is checked with a complete handle-table snapshot of
the caller and a live stdout-handle control. The candidate must equal the
captured parent handle and be absent at that instant; a numeric collision or
incomplete query leaves the experiment incomplete. This avoids issuing invalid
handle I/O under a debugger, which can raise an application exception.
The breakaway control accepts either an access-denied creation or a completed
fixed-image probe whose kernel binding proves that it stayed in the private
LPAC job. A successful creation flag alone proves neither escape nor confinement.
Probe children retain all token, image, startup, event and handle checks; they
cannot replace the ordinary workload children. Expiry requires an automatic
stop request after the deadline while the scope was live, followed by actual
session cleanup and zero live processes. The observer waits for that cleanup
within its existing deadline rather than stopping at the first empty process
count. Raw `NtSuspendThread` status identifies a failed suspension. An exact
`STATUS_THREAD_IS_TERMINATING` parks the untouched breakpoint owner using
[`DBG_REPLY_LATER`](https://learn.microsoft.com/en-us/windows/win32/api/debugapi/nf-debugapi-continuedebugevent).
The owner resumes only after every terminating sibling's real thread-exit event
has been continued; its replay is decoded again before any trap removal.
Successful sibling suspensions remain held until the trap is rearmed. A failed
park, an unexpected status or a missing exit/replay still drains the job within
the existing deadline. Failed suspensions never count as held or retired threads.

A skip passes in a ruleset, so a pull request's run satisfies every required
name and the pull request can enter the queue. The group's run reports the same
names on its own commit, and gates the merge on them. There only the path rules
skip a job: `changes.ts` gives a group the `queue` plan whatever its pull
requests' draft flags, and no job condition in `ci.yml` reads the event or the
draft flag, `Bundle size`, `Thread transfer` and `Ruleset check names` aside
(`required-checks.test.ts`). A Windows, desktop or E2E failure therefore shows
first in the queue, which removes the pull request; a macOS or Linux arm64 one
shows on `main`, after the merge.

Marking a draft ready starts no run, nor does a conversion to draft: a draft's
run already reports what a ready one would. mtsu-patrol reviews once the pull
request is ready.

Until 2026-10-28 a ready pull request ran the full matrix, then its merge group
ran it again. GitHub Free allows the organization 20 concurrent jobs: with 20 or
more ready pull requests open, jobs waited up to 47 minutes for a runner. On
2026-10-28 a pull request run cost 12 to 16 runner minutes, all on Linux, and a
full run 91 to 108 (9 runs of that day). Each pull request now pays the full
matrix once, in the queue, instead of twice. Of the 5,632 runner minutes spent
by the 86 pull request runs started on 2026-10-18 between 12:34 and 21:35 UTC,
2,476 went to runs a newer push cancelled, a median 9.8 minutes after the push
they tested: the time a review bot takes to answer.

An agent's pull request flow:

1. `gh pr create --draft`.
2. Fix the draft's CI failures in one push.
3. `gh pr ready <number>` once the draft's checks pass.
4. After that, one push per round: wait for the head's CI run and
   mtsu-patrol's review, then fix everything they found together.
5. `gh pr merge <number> --squash --match-head-commit <sha>`. A failure the
   queue finds removes the pull request: fix it, push, and merge again.

## Build cost

Cargo, Vitest, the Bun store and BuildKit save caches only from `main`. Cargo namespaces
separate Windows release builds and each portable runner. Vitest stores
transforms under `node_modules/.vitest-cache`; its namespace includes the shard,
`bun.lock`, Svelte/Vitest configuration and `packages/ui/icon-plugin.ts`.
Each Docker architecture has its own BuildKit scope, `server-deps-<arch>`,
which holds only the layers that do not depend on the sources: the Bun install,
the agents' CLIs and the runtime OS packages, all built by the Dockerfile's
`cache` target. Only `main` writes it, in a step of its own; every image build
reads it and writes nothing. Agent dependency manifests are copied before
source files, so a core edit does not reinstall CLIs.

Before this split, the image build exported every layer in `mode=max`, the
compiled sources included: about 450 MB per architecture and per main commit
(eight `buildkit-blob` entries of 448 to 453 MB written to the cache between
22:43 and 23:29 UTC on 2026-12-04), which filled the 10 GB repository limit and
evicted the Rust caches, and the export took 186 s of the nightly's 350 s image
job (run 47439844248). With the dependency stages apart, a source change adds
no layer blob, only BuildKit's small cache index, which it rewrites on every
export. On 2026-12-04 (run 47447436527, branch `bench/docker-cache`, a local
cache standing in for GHA), commit B after commit A added 8 blobs and 106 MB
to the old cache and none to the new one, the cache fell from 1734 to 1201 MB,
and the image of commit B built in 98 s from the new cache on a fresh builder
against 93 s with the old one. In that bench, exporting the `cache` target
again once its layers were cached took 34 s; main's own timing comes with its
first runs.

Bun follows `packageManager` and installs with `--frozen-lockfile`. The setup
action restores Bun's download store (`bun pm cache`) keyed on OS,
architecture, Bun version and `bun.lock`, falling back to the newest store of
the same Bun; only `main` saves it. Install still links every package and runs
lifecycle scripts, so a stale store costs downloads only. Uncached, install took
20 to 33 s on the Windows and macOS runners (2026-10-17). UI tests use at most eight workers. Core files run in
fresh Bun processes, four at once by default; `BOITE_TEST_WORKERS` accepts 1 to
8 and `bun run --cwd packages/core test:serial` runs one file at a time. Each
core has a fresh data directory and port. Full per-file output and nonzero
exit failures are retained. A file still running after five minutes, its event
loop blocked where no test timeout can fire, is ended and reported with what it
printed (`BOITE_TEST_FILE_DEADLINE_MS`). The echo agent types 16 characters
every 5 ms, with two exceptions. What Boite writes before the request comes 512
characters at a time: with the guide in 16s, a new session's first turn took
2.2 s alone on a Windows runner and more than 5 s in one run of the suite, and
takes 0.8 s alone since (2026-12-23). In a mochi's own thread a text comes in
at most 100 pieces: its first prompt, echoed whole, took 4 s in every test that
creates one on the echo agent (2026-12-22).

### Core and UI shards

The Linux x64 and Windows core suites run in two jobs each (`shards` in
`CORE_ALL`): Windows took 731 s of tests and Linux x64 491 s, the longest core
job of a group and the one every pull request waits on (medians, 2026-11-16).
`--shard <i>/<n>` or `BOITE_TEST_SHARD` makes `packages/core/bin/test.ts` run
one shard, cut by `scripts/ci/core-shards.ts` on the seconds each file took on
that platform and architecture
([core-durations.json](../../scripts/ci/core-durations.json)), longest first to
the lightest shard as for the E2E shards. Each shard starts its longest files
first, so a slow file does not end a run alone, and a file with no record runs
last. The runner prints each file's seconds (`=== jobs.test.ts (exit 0, 3.21 s)
===`); refresh the record from green runs, and when a slow file is added:
`agents-group-mochi.test.ts`, with no record, ran alone for the last two minutes
of the Intel Mac's shard 2/3, cut at its 15 (run 51191240827, 2026-12-22).

```sh
bun scripts/ci/core-shards.ts refresh <run id> [<run id> ...]
```

A refresh averages the new samples for each file and runner. A filtered log
keeps earlier times for files it did not run. Deleted files leave the record
even when old logs still mention them.

The first record (2026-11-17) was rebuilt from three runs' logs before the
runner printed seconds, replaying its four workers from each file's end time.
Linux arm64 and the arm64 Mac run two shards and the Intel Mac runs three,
each with a 15-minute limit (see [Check names](#check-names)). The Linux arm64
job took 12 min 54 s to 14 min 41 s of its 15 on main and in the merge queue,
and ran out of it there in the Xvfb step after the suite (run 50050747203,
2026-12-17). The
arm64 Mac's took 13 min 23 s to 14 min 57 s of its job's 15 in the merge queue
and ran out of it there, cut in its last file (run 46922391743, 2026-12-02).
The Intel Mac's on 2026-11-20 took 13 min
55 s of its job's 15 and `browser.test.ts` reached its 300 s file deadline
after 14 of its 17 tests, on main three times. `browser-actions.test.ts` took
the refs, actions, windows and native pointer tests (121 s of its 278 s on the
last green Intel run, 44711558586); until a refresh, each runner's record
gives the two files that share of the old file's time. On 2026-12-04 the Intel
Mac cut `acp.test.ts` at its 300 s deadline after 188 of its 191 tests (run
47236302185, attempt 1), and the rerun passed in 296 s. `acp-paused-queue.test.ts`
took the paused-queue family, 45 tests and 131 s of those 296 s (44 to 51 % of
the old file on every runner), with the helpers both files use in `acp-fixture.ts`;
the record splits the same way until a refresh. On 2026-12-18 the Intel Mac
again cut `acp.test.ts` at 300 s (runs 50293399005 and 50362188568).
`acp-queued-input.test.ts` now runs the parallel tool and queued delivery
scenarios. Until a refresh, each runner splits the old file's weight by the
share of test time these scenarios took in run 50373973531 (32 to 39 %).
On 2026-12-23 `codex.test.ts` took 265 s there, a passing run (51213013799).
`codex-turns.test.ts` now runs what a turn takes, streams and asks, the hooks,
forks and rewinds, with the helpers both files use in `codex-fixture.ts`. Until
a refresh, each runner splits the old file's seconds by the share of test time
these tests took in that run (28 to 41 %).
On 2026-12-31 a slow Intel Mac, at 1.5 times its usual seconds, cut
`browser-sharing.test.ts` and `delegation-machine.test.ts` at 300 s (job
164061874773), and `acp-paused-queue.test.ts` had passed in 295 s the day before
(job 163528274839). Their tests, and those of `acp.test.ts`, run in twelve files
instead of four. `browser-sharing.test.ts` keeps the viewers, with
`browser-tab-pages.test.ts`, `browser-desktop-host.test.ts` and
`browser-recordings.test.ts` beside it. `delegation-machine.test.ts` keeps the
start and the results of a remote subagent, `delegation-machine-stops.test.ts`
its Stops and `delegation-machine-resumes.test.ts` what continues it.
`acp-meter.test.ts` and `acp-controls.test.ts` leave `acp.test.ts` the rest, and
`acp-paused-children.test.ts` has the paused queue of subagents and workflow
steps. Until a refresh, each runner splits the old files' seconds by the share
of test time in run 52953433879.

On 2026-12-16 the Intel Mac
reached the deadline in `pi.test.ts`, recorded at 198 s there (run 49931743876).
Its 195 tests now run in five files sharing `pi-fixture.ts`: `pi.test.ts` keeps
the catalogs, settings and launch checks, `pi-driver.test.ts` the prompts,
dialogs and stops, `pi-effort.test.ts` and `pi-effort-reads.test.ts` the effort
of a starting and of a warm pi, and `pi-reopen.test.ts` the reopens, warm images
and shutdowns. The record holds each file's seconds from the first green run of the split on
every runner (49950765424, 2026-12-17): 23 to 70 s on the Intel Mac, 10 to 61 s
elsewhere.

The UI tests run in two jobs; the first also runs the type checks. Vitest's
own `--shard` cuts by file count in hash order and put 1218 s of tests on one
side and 825 s on the other. The sequencer in `packages/ui/test-sequencer.ts`
cuts on [ui-durations.json](../../scripts/ci/ui-durations.json) instead, which
`bun scripts/ci/ui-shards.ts refresh <run id>...` rebuilds from the per-file
times Vitest prints. Each shard has its own Vitest cache. A shard also starts
its longest recorded files first: with no Vitest cache, Vitest starts the
largest files instead, all transforming at once, and `QuestionCard.test.ts`
took 18.8 s instead of 2.4 and timed out (2026-11-17).
The cache keys its transforms on the Vitest config and every file it imports
(the sequencer, `shards.mts`): a change to one leaves the whole cache cold, and
each module is then transformed on Vitest's main thread. With eight workers the
lazy imports of `phone.test.ts` and `editor.test.ts` overran their 8 s waits on
such a run, so a shard whose cache restore matched no key runs four.

Browser command, sharing and profile scenarios run in separate files so their
combined Chromium startup time does not consume one five-minute file budget.
Each file registers its own loopback site and fresh-core hooks through a fixture
factory; individual scenario deadlines and assertions remain unchanged.
Crash-recovery fixtures disarm resident delegation, coordination, workflow and
group readers before closing the journal, without draining interrupted work.
Real-core browser gestures wait for a decoded, enabled frame fitted to the view;
an image can load before the automatic viewport resize has finished.
Deferred-dialog fixtures release a loopback response after the agent's commands
finish and observe the page's completion request before reading its title.
Network-diagnostic assertions wait for the asynchronous response event, which
DOM readiness does not include. Desktop-host fixtures close Chromium and remove
their profiles when setup fails, and register cleanup before returning a host.
They refuse downloads: with one still running, Chrome on macOS answers
`Browser.close`, then waits in a native dialog and ignores SIGTERM. A Chromium
still up after 10 s gets SIGKILL.
The one a test stops with SIGSTOP leads a session of its own: on a Mac runner
the tests share a process group with GitHub's agent, and Git's background
maintenance, started by a fixture's commit, leaves that group with `setsid`. The
first time, macOS sees the group orphaned and, if a member is stopped, sends
SIGHUP to all of it. The runner is gone, and its job stays open with no log
until 5 minutes past its limit (six Intel jobs of `main`, 2026-12-22).
The command/dialog scenario prints a bounded, content-free CDP timing trace only
on failure, retaining the original error and restoring its observers afterward.
Fold-reveal coverage includes lazy rows arriving after the opening animation;
the follow period starts when content is ready, and user input still cancels it.

The Windows job shares release-profile Rust dependencies, builds the installer
once, and stages its existing core beside the shell for native E2E. A build
that does not publish signs its updater payload with a throwaway key, as the
portable jobs do, so every run proves the `.sig` a release needs. The shell's
Rust tests run beside it in their own job, which restores the same
`desktop-release-v2` cache and never saves it: the test build turns on
`tauri/test` and drops `custom-protocol`, so it needs neither the UI nor the
staged core, and in line it added 97 to 102 s after the 221 s build. Installer
regressions set `BOITE_CI_INSTALLER_REQUIRED=1`, so missing NSIS or generated
fixtures fail rather than skip. Unsupported local runs keep intentional skips.
The tested installer becomes the release artifact.

The shipped shell uses fat LTO over one codegen unit. Its final step is serial:
on 2026-10-17, recompiling only the shell crate took 8 min 57 s with fat LTO and
10 min 18 s with thin LTO on the shared 8-thread development machine, against
1 min 32 s with Cargo's defaults (`bun run --cwd apps/shell tauri build
--no-bundle`). `Cargo.toml` therefore keeps Cargo's release defaults, and
`desktop.yml` sets `CARGO_PROFILE_RELEASE_LTO=fat` and
`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1` only on the steps that build a shipped
shell (the Windows installer, the Debian package, the macOS bundle) and only
when `sign-updates` is on: the nightly and a release. Other steps and runs set
neither, so `test:shell --release` keeps Cargo's defaults even in a release run.
Setting the defaults explicitly is not the same: `CODEGEN_UNITS=16` passes
`-C codegen-units=16` to rustc, which changes every crate's fingerprint. On
2026-10-19, `cargo build --release -p libc -v` in `apps/shell/src-tauri` stayed
`Fresh` with `CARGO_PROFILE_RELEASE_LTO=false` and printed `Compiling` with
`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`. In CI, the `Compiling` lines of the
build step (Windows installer, macOS bundle, Debian package) fell from 203, 207
and 260 in pull request run 39165484727 to 1, 33 and 1 in run 39251281108 once
neither was set. The desktop Rust caches moved
to `-v2` keys at the same time: rust-cache never rewrites a key it restored in
full, and the v1 caches of macOS x64 and Linux arm64 held only those crates.
Every desktop job gets 110 minutes instead of 50 when publishing. Those flags
change every crate's fingerprint, so a publishing build has a Rust cache of
its own: the same keys with `-ship` added (`desktop-release-v2-ship`,
`desktop-portable-<runner>-v2-ship`). The nightly saves it from `main`; a
release candidate, on its release branch, restores it and never saves. The
environment variables are set in the build step, after the cache step has
hashed the environment, so without the suffix both profiles shared one key and
rust-cache never rewrites a key it restored in full: every publishing build
recompiled its dependencies. Measured on 2026-12-04 with `tauri build
--no-bundle` on the shipped profile (run 47442227334, branch `bench/ship-lto`),
first with the CI cache, then again on the same runner with the dependencies
the first build left, which is what the `-ship` cache restores. Restoring a
desktop cache of that size took 11 to 18 s in the same jobs, so the measured
saving is that much smaller on a fresh runner:

| runner | fat LTO, CI cache | fat LTO, dependencies built | thin LTO, dependencies built | binary fat / thin |
| --- | ---: | ---: | ---: | ---: |
| Windows x64 | 302 s | 173 s | 110 s | 14.6 / 15.9 MB |
| Linux x64 | 265 s | 144 s | 93 s | 50.3 / 72.1 MB |
| macOS arm64 | 310 s | 137 s | 88 s | 13.0 / 22.9 MB |

The cache saves close to two minutes per platform. Fat LTO stays: thin would save about
one more minute but grow the macOS shell by 77 % and the Linux one by 43 %,
which every user downloads. On Windows `stage:core` no longer compiles `dist/boite-core.exe`:
2026-10-17, four alternating local runs of the old and new command, median
5.4 s against 3.4 s, and a 105 MB write less.

### The Rust core

A core that is published has fat LTO over two codegen units, and its own crates
are compiled for size (`opt-level = "s"`): they ask, wait and hand on. What works
for long is in the crates they depend on, which stay at 3. Only zstd is at 2: it
weighs 0.1 MB less and is as fast. SQLite at 2 would weigh 0.25 MB less, but a
search goes over every word that is known and took up to 5 % longer. Nothing
reads the names of the functions, so they are left out: a core dump is read with
the program of the same commit, built again with
`CARGO_PROFILE_RELEASE_STRIP=debuginfo`. Cargo 1.100.1 and 1.99.1, which the
`Dockerfile` names, forget `strip` for a program whose own package has an
`opt-level` of its own, and leave 10 MB of names in this one. Cargo 1.101.0
takes them out (seen on 2026-12-24 with a program of two crates, built with
all three). The table below is of 1.100.1, with the names taken out by `strip`.

On x86-64 Linux every function keeps a frame pointer (`.cargo/config.toml`). A
table says how to unwind each of them, and it is 0.6 MB smaller when it has not
to follow the stack at every step. The code is 0.5 MB smaller, since a variable
is reached from that pointer in fewer bytes.

The C code has no such table there (0.1 MB): Rust lets no panic out into the C
that called it, so nothing unwinds through that. So it needs no frame pointer
either, and zstd packs up to 5 % slower with one (11 runs in turns on each of
three runners on 2026-12-24: 192 ms for 182, 214 for 214, 365 for 351).
SQLite is slower with it too: `threads.search` took 142 ms for 135 before it in
`bench/answers.ts`, and without it 142 for 141. But the `cc` crate hands the flag
of Rust on to C. `CFLAGS` takes it back.

Cold builds of `boite-cli` on 2026-12-24 with `cargo build --locked --release -p
boite-cli`, each on a shared Linux runner of 4 processors. One such runner can be
a quarter slower than the next, so the weights tell more than the times. On the
two runners that took 563 s and 594 s, the profile and the code of before took
703 s and 750 s:

| how | build | program | compressed | pages of it at rest |
| --- | ---: | ---: | ---: | ---: |
| before: all at 3, thin LTO, 2 units | 693 s, 857 s | 84.9 MB | 26.1 MB | 34.3 MB |
| once each thing is [compiled once](rust.md#house-rules) | 744 s | 72.8 MB | 23.1 MB | not measured |
| own crates at `s`, no LTO | 356 s | 53.0 MB | 17.0 MB | 30.2 MB |
| the same, thin LTO | 443 s | 52.2 MB | 16.3 MB | 28.9 MB |
| the same, thin LTO, 1 unit | 766 s | 51.6 MB | 16.2 MB | 28.1 MB |
| the same, fat LTO, 16 units | 541 s | 49.8 MB | 18.3 MB | 25.8 MB |
| the same, fat LTO, 2 units, SQLite still at 3 | 645 s | 46.8 MB | 17.3 MB | 24.5 MB |
| the same, SQLite at 2 | 563 s, 594 s | 46.7 MB | 17.2 MB | 23.8 MB |
| the same, a type is written in one way, no FTS3 | 542 s | 46.1 MB | 17.0 MB | 23.5 MB |
| the same, frame pointers | 516 s | 45.1 MB | 17.0 MB | 23.4 MB |
| the same, zstd at 2 | 678 s | 45.0 MB | 16.9 MB | 23.5 MB |
| the same, SQLite at 3, a picture is read in one way, no unwinding of C | 530 s | 45.1 MB | 17.0 MB | 23.6 MB |
| the same, no frame pointers in C | 586 s | 45.0 MB | 17.0 MB | 23.3 MB |
| `release`: the same, Rust 1.101.0 | 523 s | 44.9 MB | not measured | not measured |

Only fat LTO sees the functions that are the same in two crates. It does so on
one processor, for about half of the build. Over 20 alternating pairs of
`bench/cores.ts` the last but two holds 39.4 MB at rest for 53.2 before, and 59.3 MB
at most for 77.6. It is ready, starts a turn and answers a command as fast, for
the same processor time.

Nobody runs the core of a package that the merge queue tries, so
`BOITE_CORE_PROFILE=quick` has `apps/shell/scripts/build-core.ts` and the
Dockerfile build it with the `quick` profile of the root `Cargo.toml`: that of a
debug build without its checks, and only what the core depends on is optimised, a
little. `desktop.yml` asks for it unless `sign-updates` is on, and
`server-verify.yml` always. On 2026-12-24 it took 231 s on one runner, against
258 s for a `quick` that inherits `release`. The program is 117 MB, and 33 MB in
the cache of Actions. On Windows it took 400 s on 2026-12-23.

A change that leaves the core as it was compiles none. The composite action
`.github/actions/kept-core` names a core by the hash of all that is compiled in
it, and the runs of `main` save what they built under that name: `Build core` the
debug program of Windows, the desktop jobs the `quick` one of each platform,
`bundle-size.yml` the published one of Linux. `build-core.ts` takes the program
that lies in `BOITE_CORE_KEPT` instead of calling Cargo. A published package, or
one with a version of its own, never does.

### The Intel Mac

`macos-15-intel` has four processors, and the four files the suite runs at once keep
them at 99 % (median of three shards, run 52708835972, 2026-12-30). From 2026-12-27 to 30
four tests failed there on a wait that ran out, each beside a file that drives Chromium.

Three of them wait up to five seconds for a turn of an agent. Over 15 jobs that
wrote down how long each wait took, those three came closest to that limit: 2 s at the
median, 3.5 to 4.4 s at most. Another wait of five seconds, for the end of a turn, passed it
once: the turn ended after 5.4 s, while starting `bun` took 1.3 s instead of 0.02 (run
52729757871). The condition came late; the core was not stuck. `waitFor` and `client.next`
therefore allow twice their limit on an Intel Mac, and five seconds more at most (`waitLimit` in
`packages/core/src/client.ts`). The cap leaves most waits time to say what they waited for. A
wait nearly as long as its test can still be cut by the test's own limit, which does not say it.

A longer wait does not help where the state is never reached. The fourth test set a quota
reset four seconds ahead, then ran a turn; when that turn was slow the reset was past and
nothing was planned (`codex.test.ts`). What a test counts down starts after the step it
follows.

`BOITE_BROWSER_GPU=off` brought nothing measurable there: six shards with it ran at 0.85 to
1.13 times the usual length of their tests, 99 shards without it at 0.83 to 1.18 (tenth to
ninetieth percentile).

### The Storage Service of Windows runners

Starting 11 to 12 minutes after a hosted Windows runner boots, its Storage
Service (`StorSvc`) reads the whole file table of C: (`$Mft`, 1.45 GB). That
takes about 40 s on an idle runner (run 51633727371), and C: stayed busy for 43
to 113 s under the suite (run 51629452302). PowerShell, gcc, Git and Chrome are
all on C:, and one that starts during that read without being in memory waits
for it. In the 207 Windows core shards of 2026-12-23 and 24 that ran with it, 28
tests took over 12 s more than usual between second 540 and 660 of the job, and
9 in all the rest. It is not always the same test, and some passed their time
limit: `terminals.run > Stop ends the command` took 30.3 s instead of 0.3 s (run
51621426855, attempt 2). The Windows core shards, those of the Rust core, the
native protection jobs, the Windows installer job and the update trial of a
release candidate therefore stop the service in their first step.

Six fresh runners kept starting pwsh, gcc and Chrome, each emptied from memory
first (run 51635983095, 2026-12-24). With the service left alone, the slowest
start during the read took 18.8, 27.3 and 44.7 s, one per runner. With it
stopped the read did not happen, and none of 900 starts passed 12.5 s, against 7
of 948, five of them during the read. The suite then ran 12 times with the
service stopped and 4 times without (run 51637680605), all green: no test was
held at that point with it stopped, one for 4.9 s without. A test can still be
held for some seconds in the first minute of the suite, while the first files
load their programs from C:, and that is not this service.

The installer job reaches the same moment in its shell tests: over 168 jobs from
2026-12-20 to 24, 15 of them were held over 12 s in that window and 2 outside
it. The E2E shards run then too and keep the service for now: no paired run has
measured them.

Another stall of the installer job is not this service. The first install of
`installer-shortcuts.test.ts` can hang for 10 s on its first `CreateShortcut`,
while the next ones run at their usual speed. It failed runs 50890178840,
51636563916 and 51658530264, the last one with the service stopped. Its cause is
not known.

A native protection job held the first start of pi for over 19 s in one read of
its program, which had been installed the second before (run 52245171068): its
session may take 20 s to open. `prepare-native-providers.ts` therefore starts pi
once before the tests, with no limit.

### Bundle growth

`bundle-size.yml` builds the UI and the core on Linux for every push to main,
one job that the next push never cancels, and measures four sizes with
`scripts/ci/budgets.ts`: the UI entry chunk, the UI files without their `.br`
and `.gz` copies, the core `dist/main.js`, and all emitted core JavaScript with
lazy chunks and workers, excluding native binaries and source maps. When builds
pack [the Rust core](releasing.md#which-core-is-packed), its program is measured
in place of the last two; a measure of the core that is not built is 0 and
compared with nothing. It keeps
them 90 days as the `bundle-sizes` artifact. The `Bundle size` job in `ci.yml`
measures a pull request the same way when the desktop build covers its change. No file in the repository
holds a limit, so a pull request never edits a shared one to grow.

A pull request is checked twice:

- Against its base: the sizes `bundle-size.yml` kept for the base commit, or
  the base built in the same job when that run is missing or still going. The
  base is the first parent of the merge ref the job checks out, the main commit
  the pull request is merged onto. `pull_request.base.sha` stays at the branch
  point until the branch moves: on 2026-10-19 it charged #665, which touched no
  UI file, with 156e44cf's UI growth over 184e63a7 (run 39319378723). A measure
  growing more than 0.1 % fails until the pull request body explains it under
  a `## Bundle size` heading. The body is read when the job runs: after
  editing it, rerun the failed jobs (`gh run rerun <run-id> --failed`).
- Against a ceiling: the sizes `bundle-size.yml` kept for the newest published
  nightly or release, plus 2 %. Newest means the latest build commit
  (`created_at`), not the latest publication: the 2026-12-15 nightly,
  published after the 16th's, held the ceiling one build back. A reason does not lift it; only publishing
  does. A pull request fails it only for what it adds: when its base is
  already above the ceiling, the measure fails only if the pull request grows
  it, and otherwise the job summary lists it under "Above the ceiling before
  this pull request". That debt is main's: after measuring each main commit,
  `bundle-size.yml` runs `budgets.ts ceiling` and fails while main is above
  the ceiling, until the next nightly publishes or a change shrinks it.

The job summary shows each measure, its base, the growth and the ceiling.
Reproduce a measurement with `bun run build:ui && bun run build:core &&
bun scripts/ci/budgets.ts measure sizes.json`.

### Thread transfer

`bench/transfer/measure.ts` measures what one agent turn costs a phone, in
bytes, never in time. Each of `bench/transfer/fixtures/` holds one turn of
Claude, Codex or OpenCode and replays through the real driver: Claude's SDK
messages through a scripted query, the two others' output through the fake
Codex app server (`CODEX_FAKE_REPLAY`) and the fake ACP agent
(`ACP_FAKE_REPLAY`), which keep the recorded thread and session ids. A client
the core serves as remote, like a phone, opens the empty thread with the
parameters a phone sends (`thread-preload.ts`), watches the turn to
`turn.finished`, then a second one reopens the finished thread. It is the
TypeScript core that replays, whichever core builds pack: identifiers and the
clock have to stand still for the bytes to be the same twice, and only that core
lets a bench hold them.

The timers that join deltas before they go out, the bus's 16 ms window, a
remote socket's 80 ms and 250 ms holds and the 1 s beat of a running Codex
command's output, run on `pacing.ts`. The bench holds
them: none fires on its own, and a phase ends by firing the pending ones until
600 ms pass with no frame and no timer left. Text then joins until the next
event, as from an agent faster than every window, however the replay spaces
its output; the core takes no load samples (`loadSampling: false`), which
would cut a stream at a moment the runner's speed picks. `measure.test.ts`
replays Codex and OpenCode with a 1.1 s pause, longer than every timer, before
every 39th item (`REPLAY_PAUSE_MS`), one of Codex's command output deltas, and
expects the same numbers as without.

| Measure | What it counts |
| --- | --- |
| `total` | Wire bytes of the three phases |
| `snapshot` | Wire bytes of the reopening |
| `liveWire` | Wire bytes of the live turn |
| `liveDecoded` | UTF-8 bytes of the live turn's messages, uncompressed |
| `liveMessages` | WebSocket messages of the live turn |

A frame's wire bytes are computed from the frame (`wireBytes`), the way the
core's socket sends it with the Bun `package.json` pins. Bun compresses each
frame alone, with no context carried from the last: zlib's raw deflate with a
sync flush, minus its 4-byte tail, and a 2-byte header, 4 from a 126-byte
payload, 10 from 65536. Every phase checks the computed sum against the bytes
the relay counted on the socket and throws when they differ, so a change in
Bun's compressor shows as an error, not as growth. What belongs to the machine
running the bench is left out before counting: `core.log`, `process.*` and
`thread.load` frames, the data folder's path (written `/data`), memory and CPU readings.
Random ids come from a seeded generator and the clock stands still, so a
commit gives the same numbers on every run of one OS: about 15 s for the three
agents. CI measures on its Linux runners; a Windows run counts a few dozen
bytes more, so compare runs of the same OS.

`thread-transfer.yml` measures every main commit, one job the next push never
cancels, and keeps the numbers 90 days as the `thread-transfer` artifact. The
`Thread transfer` job in `ci.yml` measures a pull request that changes the core
or the UI (`changes.ts`) twice and fails when the two runs differ. It compares
with the main commit the merge ref sits on, like [Bundle growth](#bundle-growth):
that commit's artifact, or a worktree of it measured in the same job with the
Bun that commit pins (`bun x bun@<version>`), or nothing when the commit
predates the bench. A byte count may grow 1 % over
main (rounded down) and the message count not at all; above, the job fails
until the pull request body explains the growth under a `## Thread transfer`
heading, read when the job runs. The job is advisory, like `Bundle size`.

Reproduce a measurement with `bun scripts/ci/transfer.ts measure out.json`.

`bench/transfer/reasoning.ts` is run by hand, never in CI: it reads the long
Claude and Codex transcripts and the OpenCode database of the machine it runs
on, read-only (`--claude`, `--codex`, `--opencode` name other places), writes
them into a fresh test core as imported threads, and opens the first page of
each as a phone, with and without `compactThinking`, and once more without it
held to the messages the first read held. It prints sizes only, per agent:
decoded and wire bytes, the reasoning's bytes and the median messages a page
holds; `--json out.json` keeps them.
`bench/transfer/record.ts` records the fixtures again from live turns: its
header lists the logins it uses. OpenCode runs on the OpenCode Go subscription
only and refuses any other model. `anonymize.ts` replaces paths, ids and names
before a fixture is written, and `anonymize.test.ts` fails on a fixture that
still names a path, an address or a skill of the recording machine.

### Pull request comment

Each pull request gets one comment, "Thread transfer impact", edited in place
on every push: a table per agent (main, the pull request, the impact, the
ceiling and whether it holds), the bundle sizes from [Bundle growth](#bundle-growth),
the base and head commits and the conclusion of the `ci` run.

The jobs that measure run the pull request's code with read access only. Each
leaves a JSON report as an artifact named after the attempt:
`transfer-report.json` in `thread-transfer-report-<attempt>`,
`bundle-report.json` in `bundle-report-<attempt>`. The comment reads each
report from the attempt its job last ran in: a rerun carries a job over with
its first start time, earlier than the attempt's, and a job a rerun replaced
never lends its old report.
`pr-comment.yml` runs on `workflow_run` once `ci` completes, from the default
branch, with `pull-requests: write` and `actions: read`, and never checks out
the pull request. `scripts/ci/pr-comment.ts` downloads each report only when
the artifact holds at most 64 KiB, reads it only as a plain file, and accepts
it only in the exact shape of `parseReport` in `scripts/ci/pr-report.ts`:
known keys, integers in range, 40-character commit hashes, and the run's own
pull request number and head commit. The ceilings and verdicts the comment
shows are computed again from the numbers by the default branch's code. Only a
pull request into the default branch gets the comment, and only when GitHub
ties the run to that one pull request: a branch open against two targets runs
once for each, and those runs are left alone. One from a fork is found by its
head branch; a run whose head the pull request has already left changes
nothing. The comment is the newest one by
`github-actions[bot]` that starts with `<!-- boite:thread-transfer-impact -->`.

A report holds the pull request's own numbers and the main commit it was
compared with, nothing else. The comment uses that commit only when it is
main's tip at the run's creation: the head of the last push run on main
created before the run's first attempt, which a rerun keeps. It then reads
main's numbers there from the push runs of `thread-transfer.yml` and
`bundle-size.yml`, the bundle ceiling from the published release, and the
reasons from the pull request body. Any other base, or main's numbers missing
there, leaves the impact column at n/a; a push to main in the same seconds as
the run can do so too. The measuring job's own verdict stays in its run.
Before writing, the job checks again that the pull request is open, targets
the default branch and still has the run's head, and skips when a newer run
or attempt of `ci` exists for the same pull request and commit. A job that
ran and left no report shows as such, never as a pull request that changes
nothing. A job that passed without a report ran a workflow from before the
reports, on a branch that has not merged main since: it counts as absent, and
a run with neither report writes no comment.

A `pull_request_target` job would also hold write access, but it starts before
the measurements exist; `workflow_run` starts once they do. A change to
`pr-comment.yml` or `pr-comment.ts` takes effect only once merged; until
then, `pr-comment.ts --run <run id>` with `GITHUB_REPOSITORY=mtsu-dev/boite`
posts the comment from a finished run as the signed-in `gh` user, who edits
only their own comment.

### E2E preparation

`BOITE_E2E_PREBUILT_UI=1` tests the built production UI and refuses missing
artifacts; local E2E rebuilds by default. `shell.test.ts` runs against the
installer in the desktop job. Every other E2E file enters one of five Windows
shards. Files run sequentially within a shard with separate ports, data and
browser profiles. Matrix `fail-fast: false` preserves other shards' results
after a failure.

The `Build UI` job builds both UIs once on Linux: the production UI
(`bun tests/e2e/lib/prod-ui.ts`, artifact `ui-dist`) and the fake-client bundle
(`bun tests/e2e/lib/warm.ts --build-only`, artifact `ui-e2e-fake`). The shards
and stress download them instead of building about 31 s each on Windows. Both
are the suite's build, a Dev one whatever the tree is stamped
(`tests/e2e/lib/suite-build.ts`), and both live under `tests/e2e/.artifacts`:
`packages/ui/dist`, which the server packagers and `tauri bundle` take as it
is, keeps the stamped build. No release job downloads them; the desktop,
server and Docker builds build the UI again from the stamped version.
On `6004522f` (2026-10-17), the Linux UI of `app.yml` run 39065496375 and a
Windows build of the same commit had the same 459 files and, chunk hashes aside,
the same JavaScript, HTML and manifest. The only differences: lightningcss
rounds one `lab()` value in the CSS at its sixth decimal (`.857866` against
`.857878`), which renames every chunk importing that stylesheet and the service
worker's build id, and each `.gz` carries its OS byte (3 or 10). The installer
still builds its own UI on Windows.

Shards are cut by `scripts/ci/e2e-shards.ts` from
[e2e-durations.json](../../scripts/ci/e2e-durations.json), the seconds each file
took on recorded green runs: files go longest first to the lightest shard, and
a file with no record counts as the median. `bun test --shard` cut by file
count and ran 285 to 317, 410 to 417 and 501 to 519 s of tests; the recorded
seconds of 2026-10-17 split into 376, 376 and 376 s. Three shards held the
merge queue at about 15 minutes, its longest job (`E2E 2/3`, median of 17
groups, 2026-11-16); those of 2026-11-17 split 1993 s into five shards of 399 s.
Refresh the record after adding or reshaping heavy files. Use green `ci.yml`
runs in which all five browser shards completed their full file lists.
A focused PR run or a queue run with skipped shards cannot supply the record.

```sh
bun scripts/ci/e2e-shards.ts refresh <run id> [<run id> ...]
```

It reads each run's `E2E n/5` logs with `gh`, where `bun test` opens a group
per file, averages the runs and prints the new split. `bun scripts/ci/e2e-shards.ts
<shard> 5` prints a shard's files. `e2e-shards.test.ts` fails when the record
splits the current files more than 15 % apart.

`tests/e2e/lib/warm.ts` logs phase starts, elapsed times and errors, optimizes
Vite once with `NODE_ENV=test`, and builds `BOITE_E2E_FAKE_UI` with the same
fixture plugin used by `startDevUi`; in CI it runs `--prebuilt` on the
downloaded bundle and refuses a directory without `index.html`. It consumes the optimized dependency body
before closing Vite. Tests importing or blocking `/src/` URLs still use a dev
server, warming reachable modules within its 60-second hook. Job deadlines are
25 minutes. Failure captures are attempted on cancellation too.

The first Chrome of a hosted Windows runner can take over 30 seconds to open
its debugging port, which failed the first browser test of a shard on `main`
and on branches on 2026-10-07. `warm.ts` therefore opens the fake-client bundle
in a browser once before the tests, where nothing has a deadline, and only
warns when that browser does not come up. `BrowserPage.launch` starts a fresh
browser once more when the first never reached its page: no debugging port,
no devtools socket, or a first navigation that did not commit in 20 seconds.
It logs `[e2e] the browser did not start` when it does. Nothing the page does
after it has loaded is retried.

Both E2E steps point `TEMP` and `TMP` at `runner.temp`, on the runner's D:
drive, so browser profiles and core data directories leave C:. With them on
C:, Chrome held page loads for 15 to 60 s after the UI server had answered every
request, while a fresh connection to the same server got the file in
milliseconds: 8 such stalls in 5 of 9 shard runs, against none in 9 on D:, and
706 s of tests against 420 s (PR #513, 2026-10-15). They had failed about one
shard in five since 2026-10-10, on `main` as on branches, a different test each
time. `scripts/ci/e2e-harness.test.ts` keeps both variables on both steps.

The desktop job's native shell E2E step does the same for test shells, whose
data directory holds their WebView2 profile. WebView2 holds a fresh profile's
first document request until the profile's cookie database has opened: in 249
of 250 launches on C: the host got the request within 5 ms of that open ending.
On C: the request came 1.1 s after the navigation started on average and
10.4 s at worst, 3 of 250 launches past 5 s; on D: 0.18 s and 0.5 s, none of 150
past 5 s (run 39417347690). The slow tail left the page on `about:blank` past
the 15 s bridge wait in five runs, on `main` as on branches (2026-10-19 and
20). `e2e-harness.test.ts` keeps both variables on that step too.

CI Chromium uses CPU compositing with software GL disabled. Browser launch
failures retain bounded stderr; exited browsers fail promptly. Navigation waits
for committed state and asynchronous conditions, reporting page state, JS errors
and requests still in flight on failure. Background timer throttling is disabled.
WebView2 receives the hidden shell's debug port through its API; normal launches
ignore it. Hardware-audio tests skip hosts without a render endpoint, while
guard logic tests still run. Scripted Claude tests need no CLI login.

Shared Cargo targets are snapshotted into the checkout before shell tests so
another build cannot replace the tested executable. Thread-removal tests assert
RPC errors through `catch` and `toMatchObject` to avoid Bun 1.4.2 Windows
`.rejects` crashes. Kernel-handle assertions use a dedicated child through
`procs.spawn`; mobile Back tests await `popstate`.

### Measuring the E2E partition

`bench/e2e.ts` compares serial and sharded runs using JUnit case identities;
its shards are the CI ones.
It refuses failures, skips or a changed case list. Build/staging commands,
the 2026-09-28 local comparison and the first hosted PR #108 run are preserved
in the [dated report](../../bench/results/2026-09-29-resources.md#e2e-partition-measurements-2026-09-28).
Measure local latency separately from hosted CI and review latency. More runners
can shorten elapsed time while increasing total runner minutes.

## boite (de nuit)

The nightly runs at 03:23 UTC and accepts manual dispatches on `main`.
`NIGHTLY_ENABLED=false` disables both; removing it or setting it to `true`
enables them. An already published commit skips every build. An unpublished or
failed build is eligible next time.

The nightly does not run CI again, `rust.yml` apart, which `ci.yml` does not
include. Its `CI passed` job (`scripts/ci/commit-ci.ts`)
accepts a green `ci` run for this exact commit, whether the push to main started
it or the merge queue that landed it, manual runs on main included: a
merge-queue merge's push run can be dropped or fail to start, and the queue's own
run covers the same tree. A green candidate passes at once, an unfinished one is
waited for, and the newest completed one has its failed jobs rerun once before
the gate fails; a commit with no such run after ten minutes fails. A
main run is only cancelled while pending,
when a newer push replaces it, so a cancelled run has no verdict: the job then
follows the newest main run that was not cancelled, normally the one that
replaced it, and waits for that commit instead. With no newer run it takes the
newest older main commit whose run passed; anything else fails. On 2026-10-19
the 08:59 UTC nightly started on 30287eef while its run was pending; that run
and the next two were each replaced while pending, 9c974e65's passed at 09:33,
and the night was lost on `ended cancelled` (run 39226757576). The job writes the commit it passed as
its `sha` output, and every later job checks out, tags and publishes that
commit, never `github.sha`; the version step runs that commit's `nightly.ts`
with `GITHUB_SHA` set to it. `desktop.yml`, `android-server.yml`, `mobile.yml`,
`server.yml`, `server-verify.yml`, `page.yml` and `window-apk.yml` take it as their `ref` input. The whole
wait is bounded at two hours: 35 minutes behind the main run ahead, 35 for the
followed run and 35 for its rerun.

`desktop.yml` builds and signs each desktop package once and tests what ships:
installer regressions and the installed app on Windows, the installed Debian
package, the extracted AppImage and the macOS bundle. The Rust tests of the shell
are skipped because the commit's CI already ran them. The native shell E2E drives
the web page of `apps/shell`, so it runs in CI and not on the window of a Nightly.

Each of those jobs then runs `bun scripts/ci/feature-cut.ts` on the UI it just
packaged: it fails when the bundle holds the marker of a feature cut from it
(`FEATURE_CUTS`) and tagged above the build's kind, so a Release with a Nightly
feature's code, or a Nightly with a Dev one's, is not published. The Rust core is
one program for the three kinds and holds no marker, so only a TypeScript core
is read too.
The Linux x64 job also runs it with `--build`, which builds the UI for
the three kinds aside and reads them all
([out of the build](experiments.md#the-proof)). They are steps of the
existing jobs, not checks of their own.

A dispatch with `dry-run` builds any branch with throwaway signing keys, even a
commit that already has a nightly. It accepts that branch's pull request CI run
without rerunning or following it, skips reservation and every
publication, and has its own concurrency group.

A failed nightly is rerun when GitHub, not the code, failed it.
`nightly-retry.yml` starts on `workflow_run` when a `boite (de nuit)` run
completes as a failure. `scripts/ci/nightly-retry.ts` reads the run again and
drops the event when a newer attempt has started since, then judges every job
of that exact attempt that did not succeed or skip, except the window on Android,
which a nightly goes out without. A job no runner picked up
ends `cancelled`, with "The job was not acquired by Runner of type hosted" in
its annotations and no log (job 129797415964 of run 42806494714): that
annotation is the one thing that makes a cancelled job infrastructure. A failed
job is infrastructure when it has that annotation or when its failed step's
log holds a registry's failure (`INFRA_PATTERNS`): a 429 or a 5xx answered to
Gradle, its wrapper, npm, bun or cargo, a 5xx answered to docker push, a
connection Gradle could not open or lost, or docker push's `unknown blob` (job
153508204368 of run 49822070840, 2026-12-16). A 401, 403 or 404 is not one, nor
is a test that names a 429, a request retried in a step that passed, or cargo's
warning that it is trying again. A request a Maven registry refused (`REFUSED`)
makes the failure real even when the same log holds an outage.

Gradle's `Could not find <module>` is judged apart, since an outage prints it
exactly as a version that does not exist does: on 2026-12-21 (job 157026235750
of run 50873412861) plugins.gradle.org had no Kotlin 2.0.21, which it served
again within the half hour. The script reads the addresses listed under each missing
artifact (`missingArtifacts`) and asks for them, up to four times a minute
apart (`nowServed`). The job is infrastructure only when every missing artifact
is served by one of its addresses, whatever else its log holds; a wrong version
stays a 404 and leaves the run failed, and so does a dynamic version, whose
version list is served whether or not one matches. A missing plugin's log lists no address, so its marker is
looked up on plugins.gradle.org and Google's repository. The registries are not
asked when another job failed for real.

The step's lines are cut from the job log by its start and end times, which are
whole seconds. A second it shares with another step that ran is left out, since
a step's marks cannot be told from its neighbour's (an action step may start
without a `##[group]Run` line). The one exception is the last second of a step spanning several: its
lines up to the first `##[error]` line, the runner's "Process completed with
exit code", are its own, and that is where a build prints the 429 that ended
it. When every judged job is infrastructure, the script reads the run
once more and calls `rerun-failed-jobs` only if it is still that attempt,
completed as a failure, so a manual rerun started meanwhile gets no extra
attempt; one other job, a run
on another branch than `main` or a run titled as a dry run (the nightly's
`run-name`, since `workflow_run` carries no inputs) leaves it failed. Attempts
1 and 2 are rerun, attempt 3 is not (`MAX_ATTEMPTS`): macOS x64 got no runner
on the 2026-11-08, 11-10 and 11-12 schedules, which published nothing, and the
2026-11-16 dispatch (run 43926328921) got one on its third attempt, after a
Maven Central 429 on the Android app in the first. Each unplaced attempt waits
15 minutes before GitHub ends it, so two reruns bound the extra wait near 30
minutes; past that, the next night takes the unpublished commit again. A manual
rerun counts as an attempt. The job needs `actions: write`, `checks: read` for
the annotations and `contents: read`. It runs from `main`, never from the
failed run's commit, and no pull request reports its check, so no ruleset
requires it ([check names](#check-names)). `NIGHTLY_ENABLED=false` stops it
too.

Versions use `2.0.0-nightly.YYYYMMDD.N`, taking the base from the manifest and
resetting the counter each UTC day. For example, September 15's first build is
`2.0.0-nightly.20260915.1`, then `.2` for a new commit. Build inputs stamp the
version; source manifests retain theirs.

The run has two small Ubuntu jobs around the builds. `CI passed` checks CI,
since it decides which commit gets built, then computes the version on that
commit; the desktop builds, APKs and native image builds follow on it,
alongside one another. A scheduled run usually finds its CI long finished, so
the wait costs nothing there; a dispatch right after a merge waits for that
run before building. Only after all pass does `Publish release` start, but for
[the window on Android](rust.md#the-window-on-android), which it waits for and does
without when that job did not pass. It
reserves the tag on the exact commit, promotes the tested image digests to
`nightly`, the version and commit tags (the `server-manifest` action, which
`server-manifest.yml` also runs for main), creates the release, moves the
desktop feed and deletes the nightly releases past the newest 30
([retention](releasing.md#nightly-retention)). A publishing failure keeps that tag for retry, including on a
later day. A reserved tag alone is not a successful release. The tag is
created only when GitHub answers 404 for it; any other failed read stops the
job with its reason, since `gh api` prints an error body on stdout even with
`--jq` (run 47558527313 took that body for a tag on another commit). A rerun of
the job keeps a tag that names its commit and refuses, naming both commits, one
that names another; it goes straight to the feed when the prerelease is already
published, and does not move `nightly` once a newer nightly is published. It
never moves stable Docker `latest` or GitHub's latest stable release.

These were six jobs, each waiting for a runner of its own: on 2026-12-04 the
tag reservation alone waited 1 min 12 s behind merge queue runs for a 7 s step,
and the image promotion after it was queued again (run 47439844248). One job
pays that wait once. A dry run stops before `Publish release`.

Stable and nightly desktop tracks share the regular install and data; Boite Dev
is separate ([updates](updates.md)). The server uses `dev`; use separate Compose
volumes ([server](server.md)). The signed native Android app is required too
([Android app](android-native.md)), and so is the Boite Server APK, signed
with the same key or reused while `apps/android-server` outside `termux/` is
unchanged ([Android server](android-server.md#publishing-the-app)).

### The bench of a nightly

`nightly-bench.yml` starts when a `boite (de nuit)` run on `main` ends well. It
takes the core out of the Debian package of that run, makes a journal of 1.2 GB
and 651 conversations with `bench/heavy-journal.ts --scale 0.08`, and has
`bench/answers.ts --limits` ask it everything a person asks, five times over. The
bench is the one of the commit that was built, by the tag of the package. It
fails when a change holds the journal, or an answer takes, longer than
`bench/lib/limits.ts` says. It is a workflow of its own, so its result holds
nothing back: the nightly is out by then, as a draft or for everybody, and a red
job in the nightly's own run would keep `nightly-retry.yml` from running it again.
A night that built no package and a dry run are passed over. By hand, for a
nightly that has this bench:
`gh workflow run nightly-bench.yml -f run=<the id of a nightly>`.

A runner shares its machine, and anything can be slow there once. So only the best
of the repeats counts, answers are judged with the journal in memory, and a change
has to hold the journal in each repeat. A start reads the journal from the disk, as
a person's does; the questions and the writes are asked of a copy in `/dev/shm`,
since the disk of a runner held one change for 18 to 104 ms in four repeats of five.

The limits come from hosted machines, on 2026-12-30, at about a minute and a half
each. The core of this change passed on the six that ran the bench as it is now, and
no change held the journal over 10 ms there. The core from before `recover` was made
quick fails on that change alone: 29.5 ms at the best of five starts.

What the bench does not see:

- the upgrade of an older journal, since the core makes the one it is asked about;
- a conversation as long as the table says: at this scale the one of 5,000 messages
  has 800;
- the deleted conversations that leave the journal after a month, since the core
  looks for them an hour after one is put away;
- a change that holds the journal during a question asked from the disk, or while
  agents write (`--only load`, which the job leaves out);
- a nightly that failed after its release was made: start the job by hand.

An answer that is known to be slow has a ceiling of its own in `KNOWN`. Whoever
makes it quick takes it off that list.

## Pull request reviews

mtsu-patrol reviews each ready head; it is not a required check.
`.coderabbit.yaml` turns CodeRabbit's automatic reviews and chat replies off:
its free quota left most pull requests with a limit notice instead of a review.

A review with no critical or major finding is the last one: the push that
only answers it needs no second review. mtsu-patrol skips a push of at most
150 changed lines after such a review (a setting in its panel) and says so in
its summary.

### Following a pull request

- A ready PR gets an mtsu-patrol review; a draft gets CI only. Without write
  access, follow [working from a fork](../../CONTRIBUTING.md#working-from-a-fork).
- Read every finding and the failures of every applicable job before changing
  code. Verify each finding against the current head, fix the valid ones and
  explain the rejected ones. Group related fixes into one verified push.
- Track CI and reviews together; do not wait for one before reading the other.
  A paused, quota-limited or delayed review is a status to report.
- Reply in each thread with the fix commit and evidence, then resolve it. A
  bot's acknowledgement is not a finding and needs no reply; mention a bot only
  when a question needs its answer, and never request another review of a head
  it is already reviewing.
- Diagnose a failed job before retrying it; with the head unchanged, rerun only
  the failed jobs. A merge-queue failure removes the PR
  ([merge queue](#merge-queue)): its owner fixes it like any failure, or shows
  the test is flaky, then queues it again.
- Merge the base only when a conflict or a dependency requires it.
- Done means required checks pass, the automatic review of the current head
  has finished (or the head only answers a review with no critical or major
  finding), and actionable findings are addressed. Otherwise report the head,
  failing checks, unresolved finding links and the next action.
- Commands, captures and reports cite the branch under review.
- A regression test must catch a failure existing coverage cannot; extend an
  existing scenario when it exercises the same behavior, and keep meaningful
  assertions when making the suite faster.

## Security and labels

The [CodeQL workflows](#check-names) use advanced setup so the scanner can
trace both Android builds. GitHub also runs secret scanning with push
protection and Dependabot alerts and security updates. Vulnerability reports
use the private channel in [SECURITY.md](../../SECURITY.md). Actions are
pinned to full commit SHAs.
Hosted rulesets and security settings are managed separately from these files.

Dependabot runs monthly for the Bun workspace, `docker/agents`, Cargo, Docker
and Actions. Actions, agent CLIs and Cargo share the `monthly` multi-ecosystem
group. Workspace minor/patch updates share another PR; majors are separate.

The labeler uses `.github/labeler.yml` for `core`, `ui`, `shell`, `server`, `ci`
and `documentation`. It runs on `pull_request_target` without checking out or
executing PR code, with write scope limited to pull-request labels. A newer
push cancels the pull request's labeler run still queued or running: on
2026-10-19, 43 labeler runs were queued at once.

## Releases and server images

A `v<version>` tag must match package, Cargo and Tauri versions. Manual `release`
uses those versions and creates its tag after checks; neither entry increments
them. The release branch's push runs full CI in `release-candidate.yml`, which
produces the tested signed desktop/server artifacts; `release.yml` only drafts
from that run, with the updater manifest and checksums, for a maintainer-reviewed
draft ([the release candidate](releasing.md#the-release-candidate)). Nightlies publish a
prerelease automatically. [Releasing](releasing.md#signed-update-artifacts)
owns signing and the nine updater targets.

Stable release images build and smoke-test once per architecture in the release
candidate's `server.yml` call, using release-intended telemetry flags with
networking disabled for smoke. Run-specific staging tags retain the tested
digests, and the candidate keeps the digest artifacts 30 days. The draft stores
`server-images.json` (schema 2) with SHA, version, tag, the candidate's
run ID/attempt, ref, event and both digests, and includes it in checksums. This
metadata survives the workflow artifacts.

On publication, `publish-server.yml` validates that metadata against the exact
release, tag commit, `release-candidate.yml` run/attempt and its successful
version, verification and image jobs. Skipped or unrelated runs cannot supply proof. Publication
promotes those digests without rebuilding to the version tag and the compatible
`sha-<full commit>` alias. The SHA alias is mutable: stable and nightly builds
of the same commit can have different channels and versions, and either can
replace it. Pin a version tag or digest when that distinction matters.

Version promotions remain independent across releases. A separate job serializes
Docker `latest` promotion across the repository, without cancelling an active
promotion. After acquiring that group, it checks GitHub's current stable release
before writing `latest`; an older release cannot finish its write after a newer
promotion. An API or validation failure leaves `latest` unchanged. Retry by
dispatching publication on the same published tag.

The registry is `ghcr.io/<owner>/<repository>/boite-server`. Anonymous pulls
require public GHCR package visibility. Publishing uses `GITHUB_TOKEN`, without
a registry-password secret. CI does not contact a production host or migrate
Boite Legacy's separate `ghcr.io/beboite/boite-server` package. Images published
before the move to `mtsu-dev` stay under `ghcr.io/beboite/boite/boite-server`.

## Automatic changelog

`release.yml` and `nightly.yml` generate a download table from the artifacts
they will attach, before the automatic changelog. It links each system and
architecture directly to its installer. The nightly includes its independently
versioned Android APKs and opens with an instability warning. Draft retries
refresh the notes along with the artifacts. [Release notes](releasing.md#release-notes)
cover the tables, commit ranges, grouping and announcements.

## Repository presentation

`.github/topics.json` holds the GitHub topics. Review it before applying:

```sh
gh api repos/mtsu-dev/boite/topics --method PUT --input .github/topics.json
```

This changes topics only; the About description is separate repository metadata.
