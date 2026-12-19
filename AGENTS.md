# Working on boite

A Bun core, a Svelte UI and a Tauri desktop shell. Runtime boundaries:
[architecture](docs/internals/architecture.md). Setup, tests, captures and
shell rebuilds: [development](docs/internals/development.md). Which checks run
where: [CI](docs/internals/ci.md).

```sh
bun install --frozen-lockfile
bun run check
bun run test
bun run test:shell
bun run build:shell   # builds the UI and stages the core
bun run apps/shell/scripts/stage-sidecar.ts
bun run e2e
```

## Boundaries

- Agent processes start only through `procs.spawn`, `procs.spawnChild` or
  `procs.spawnPiped`, which own tracing, Job Objects and the guards.
- Native process code sits behind `ProcessPlatform` in
  `packages/core/src/platform/`; drivers and RPC handlers never import an OS
  backend. Shell OS code goes in `apps/shell/src-tauri/src/platform/`.
- An RPC method, event or shared type starts in its domain file in
  `packages/contracts/src/`. Update the real core and `lib/fake-client.ts`
  together ([Adding an RPC method](docs/internals/development.md#adding-an-rpc-method)).
- New RPC methods are owner-only unless `DEVICE_METHODS` or `AGENT_METHODS` in
  `packages/contracts/src/access.ts` permit them, with the reason beside it.
- Tests and benches use a fresh temporary `BOITE_DATA_DIR`. Real data and CLI
  logins only in opt-in live tests, which spend tokens.
- Kill only a PID the test captured at spawn, or use `resources.killTree`;
  never by executable name or path. Launch the shell from automation only with
  `BOITE_SHELL_HIDDEN=1`; browsers hidden and muted; close what you start.
- Reject bad descriptors, paths, origins and tokens naming the file or field
  and the expected value. Rejected providers stay visible to the client.
- SDKs and Workers load lazily: nothing heavy at core startup.
- The shell owns windows, the tray, native dialogs and core startup; logic
  belongs in the core. Reach the main window through `window::main_window`
  (`get_webview_window` returns `None` once a browser surface is its child).
- UI colors, radii and durations come from `app.css`. Strings: English in
  `lib/strings/en/<part>.ts`, mirrored in every translation
  ([language](docs/internals/language.md)). No native `<select>`,
  `window.confirm` or hard-coded hex.
- Unfinished work carries a `release`, `nightly` or `dev` tag and stays out of
  lower builds ([experiments](docs/internals/experiments.md)).
- Each connected machine owns its client and Store; route actions through the
  owning Store, since project and thread IDs collide across machines.
- A new outbound connection updates [network flows](docs/internals/network.md)
  and [admin policy](docs/internals/enterprise.md).

## Check the affected paths

Desktop and phone (no right-click-only action); every affected protocol
(Claude, ACP, Codex, Muse, pi, echo; limits in
[providers](docs/internals/providers.md)); the real core and the fake client;
reverse actions (create/archive, install/uninstall, subscribe/unsubscribe,
warm session/core shutdown);
Windows and Linux (exact process events exist only on Windows).

Run the relevant checks before claiming success. Visual changes need captures
opened at desktop and phone widths; performance claims need a fresh
measurement with its command and date. Add a regression test only for a
failure existing coverage cannot catch.

`bun run dev:instance` runs this branch headless on the owner's Dev data
(real quota); `bun run dev:instance stop` ends it
([Testing in Boite Dev](docs/internals/development.md#testing-in-boite-dev)).

## Documentation

- [User guide](docs/README.md): pages for people who use the app. Name
  buttons and settings exactly as the app shows them; no RPC names, source
  paths, implementation detail or change history. A user-visible change
  updates its page in the same pull request.
- [Technical reference](docs/internals/README.md): one page per subject,
  indexed there. Verify source paths before describing behavior.

Edit tracked docs in this worktree, never through an absolute path that can
change another checkout.

## Pull requests

Without write access, read [CONTRIBUTING.md](CONTRIBUTING.md) first. Before
pushing or answering a review, read
[pull request reviews](docs/internals/ci.md#pull-request-reviews). Never call
an unchecked head, or one with a confirmed open bug, ready to merge.

Whoever queues a pull request owns it until it lands
([merge queue](docs/internals/ci.md#merge-queue)). Read the failed job before
queuing a removed one again, and never dequeue or requeue to reorder.
Use `bun scripts/ci/queue-health.ts` to diagnose failures. Never delay a pull
request because of the queue's pass rate.
