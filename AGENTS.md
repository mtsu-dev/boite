# Working on boite

boite has a Bun core, a Svelte UI and a Tauri desktop shell. Read
[architecture](docs/internals/architecture.md) for the runtime boundaries and
[development](docs/internals/development.md) for setup, tests and captures.

## Commands

```sh
bun install --frozen-lockfile
bun run check
bun run test
bun run test:shell
bun run build:shell
bun run apps/shell/scripts/stage-sidecar.ts
bun run e2e
```

`build:shell` builds the UI and stages the core. Follow
[development](docs/internals/development.md#rebuilding-the-shell-executable) for platform
prerequisites, adjacent runtime files and shell E2E coverage.
[CI](docs/internals/ci.md) explains which checks run for each change.

## Boundaries

- Every agent process goes through `procs.spawn`, `procs.spawnChild` or
  `procs.spawnPiped`. The launcher owns tracing, Job Objects and the guards.
- Native process code belongs behind `ProcessPlatform` in `packages/core/src/platform/`.
  Drivers and RPC handlers must not import an OS backend. The shell's OS
  integration belongs in `apps/shell/src-tauri/src/platform/`.
- Change the contract before implementing an RPC method, event or shared type:
  the domain file in `packages/contracts/src/` (`threads.ts`, `providers.ts`),
  which `index.ts` re-exports. Update the real core and the in-memory client
  together. Follow [Adding an RPC method](docs/internals/development.md#adding-an-rpc-method);
  a branch still editing the single `index.ts` runs
  `bun scripts/migrate/split-contracts.ts` after merging main.
- Tests and benches use a fresh temporary `BOITE_DATA_DIR`. Real data directories
  and CLI logins are only for explicitly enabled live tests.
- Kill only a process whose PID the test captured at spawn, or use
  `resources.killTree`. Never kill by executable name or path pattern.
- Launch the shell from automation only with `BOITE_SHELL_HIDDEN=1`. Browsers
  run hidden and muted. Close the processes you start.
- Reject bad descriptors, paths, origins and tokens with the file or field and
  the expected value. Rejected providers remain visible to the client.
- Keep SDKs and Workers lazy. Nothing heavy loads at core startup.
- New RPC methods are owner-only unless `DEVICE_METHODS` permits paired
  devices or `AGENT_METHODS` permits agents, both in
  `packages/contracts/src/access.ts`. Record the reason beside the permission.
- The shell owns windows, the tray, native dialogs and core startup. Execution
  and application logic belong in the core.
- Reach the main window through `window::main_window`. Tauri's
  `get_webview_window` returns `None` once a browser surface is a child
  webview of that window.
- UI colors, radii and durations come from `app.css`, strings from
  `lib/strings.ts`, which serves them in the language the app speaks. Write
  English in `lib/strings/en/<part>.ts` and mirror it in the same part of every translation
  ([docs/internals/language.md](docs/internals/language.md)); a branch still editing the single
  `strings.en.ts` runs `bun scripts/migrate/split-catalogues.ts` after merging
  main. No native `<select>`,
  `window.confirm` or hard-coded hex.
- Unfinished work carries a tag, `release`, `nightly` or `dev`, and its code stays out of the builds below it:
  [experiments](docs/internals/experiments.md) says how to tag, promote and cut a feature.
- Each connected machine owns its client and Store. Route actions through the
  owning Store; project and thread IDs can collide between machines.

## Check the affected paths

- Desktop and phone. A right-click-only action is unavailable on a phone.
- All affected protocols: Claude, ACP, Codex, Muse, pi and echo. Their
  drivers own runtime behavior; [providers](docs/internals/providers.md) documents the
  current protocol limits.
- Both transports. The real core and `lib/fake-client.ts` share one contract.
- Reverse actions. Create/archive, install/uninstall, subscribe/unsubscribe,
  warm session/shutdown.
- Windows and Linux. Exact process events exist only on Windows; Linux and
  macOS track direct children and do not promise whole-tree termination.

Run the relevant checks before claiming success. Visual changes need captures
opened at desktop and phone widths. Performance claims need fresh measurements,
with the command and date. Live-provider tests spend tokens and stay opt-in.

To try a change in a real Boite, run `bun run dev:instance` from your checkout:
it builds what is stale and starts this branch, headless, on the persistent Dev
data (`boite2-dev`), where the owner's accounts and projects are already set up.
Turns there spend real quota; `--copy`, `--echo` and the refusals are in
[Testing in Boite Dev](docs/internals/development.md#testing-in-boite-dev).
Stop it with `bun run dev:instance stop`.

## Follow through on pull requests

Without write access to this repository, read
[CONTRIBUTING.md](CONTRIBUTING.md) before the first commit: which PRs are
accepted, and the steps of [working from a fork](CONTRIBUTING.md#working-from-a-fork).

A PR marked ready gets an mtsu-patrol review; a draft gets CI only. Read every
finding and the failures
from every applicable CI job before changing code. Verify findings against the
current head, fix valid issues and explain rejected suggestions. Group related
fixes into one verified push. Integrate the base branch when a conflict or a
dependency requires it, not merely because another PR merged.

Reply with the fix commit and evidence, then resolve addressed threads. A bot's
acknowledgement is not a new finding or a prerequisite for completion. Mention
a bot only when a question needs its answer; do not request another review of
a head it is already reviewing. Diagnose a failed job before retrying it and
rerun only the failed jobs when the head is unchanged.

A pull request runs the Linux checks, plus the Windows core suite for
protection and shared toolchain inputs; the full Windows, macOS, desktop and
E2E checks run in the merge queue
([pull request runs](docs/internals/ci.md#pull-request-runs)). A
failure there removes the pull request: fix it like any CI failure, then merge
again.

Check CI and new review findings after a push. Track CI and reviews together;
do not wait for one to finish before inspecting the other. A paused,
quota-limited or delayed review is an explicit status to report.
Finish when required checks pass, automatic reviews of the current head have
finished, or the head only answers a review that found no critical or major
issue, and actionable findings are addressed. If work
remains, report the current head, failing checks, unresolved finding links and
the next action. Never describe an unchecked head or a confirmed unresolved bug
as ready to merge.

Add a regression test for a distinct failure that existing coverage cannot
detect. Extend an existing scenario when it exercises the same behavior. Do not
multiply tests for private helpers, implementation details or equivalent inputs
without naming the additional failure they catch. Preserve meaningful coverage
and assertions when making the suite faster.

## Documentation map

- [User guide](docs/README.md): short pages for people who use the app. No RPC
  names, source paths or internal terms there; name buttons as the app does. A
  user-visible change updates its guide page in the same pull request.
- [Technical reference](docs/internals/README.md): one page per subject for
  contributors and agents. Implementation detail goes there, never in the guide.
- [Architecture](docs/internals/architecture.md): ownership, persistence and protocols.
- [Providers](docs/internals/providers.md) and [accounts](docs/internals/accounts.md): descriptors,
  executable detection, isolation and login.
- [Project icons](docs/internals/project-icons.md): what a project's folder is searched
  for, the bounds on it and how the image reaches a client.
- [Hooks](docs/internals/hooks.md): the user's hooks on isolated accounts, what each
  driver reports and the Settings view.
- [Secrets](docs/internals/secrets.md): the card an agent asks for a key on, refs,
  the system vault per OS, erasure rules and masking limits.
- [Agent updates](docs/internals/agent-updates.md): version checks, the agent's own
  updater and what a remote machine does by itself.
- [Desktop updates](docs/internals/updates.md): signed app updates and switching nightly channels.
- [Restart handoff](docs/internals/restart-handoff.md): the 30 second wait before an update
  stops a turn, and how the next core resumes it.
- [Keeper](docs/internals/keeper.md): the process that holds thread shells across a core
  restart, its socket, what it buffers and when it exits.
- [Workflows](docs/internals/workflows.md): JSON plans of delegated steps and their graph.
- [Council](docs/internals/council.md): several models review one request alone and
  read-only, each with a score, and the salon the owner follows.
- [Mochis](docs/internals/mochis.md): Boite's persistent agents, each a thread with a name,
  memory, routines and a desk, their `boite mochi` commands and their guide.
- [Teams](docs/internals/teams.md): mochis and the owner in one group, routing, delivery
  through coordination letters, the reply envelope and `boite team`.
- [Conversation storage](docs/internals/transcripts.md): the modes that compact and erase
  old conversations, the archive format and how agents read it.
- [Model switching](docs/internals/model-switching.md) and [context](docs/internals/context.md):
  session reuse, queued turns and compaction.
- [Phone](docs/internals/phone.md) and [server](docs/internals/server.md):
  pairing and deployment.
- [Android server](docs/internals/android-server.md): the core and agents on a phone in
  Termux, driven by the Boite Server app.
- [Native Android app](docs/internals/android-native.md): the Tauri client in
  `apps/mobile`, its build, signing and measurements.
- [Machines](docs/internals/machines.md): connections, browser origins and thread views.
- [Groups](docs/internals/groups.md): the roster of one owner's machines, invitations, tickets and the
  addresses a member gives.
- [Contacts](docs/internals/contacts.md): another owner's Boite linked over Tailscale, the
  projects each side opens and the requests between their agents.
- [Trace](docs/internals/trace.md): process events, resource caps and Windows guards.
- [Performance](docs/internals/performance.md): what a remote client is sent, startup
  order and the benches behind every number.
- [Panel](docs/internals/panel.md) and [CLI](docs/internals/cli.md): the surfaces beside the chat
  and the `boite` command an agent uses to reach them.
- [Devices](docs/internals/devices.md): SDK detection, `boite device` and the Device panel.
- [Windows](docs/internals/windows.md): `boite window` captures of desktop windows, consent,
  exclusions, the Window panel and the backend on each OS.
- [Discord rich presence](docs/internals/presence.md): the switch in General that shows
  "Playing Boite" in the chat apps of this computer, its IPC protocol and clients.
- [Virtual desktop](docs/internals/desktop.md): `boite desktop`, a private Linux desktop
  in memory where agent-desktop drives GUI apps, its stack, security and lifetime.
- [Admin policy](docs/internals/enterprise.md) and [network flows](docs/internals/network.md): the
  machine policy file, its keys and enforcement, and every outbound connection
  with the key that blocks it. A new outbound flow updates both.
- [Releasing](docs/internals/releasing.md): build artifacts, channels and installers.

Keep tracked documentation in this worktree and verify source paths before
describing behavior. Commands, captures and reports must belong to the branch
being reviewed.
