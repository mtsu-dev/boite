# Development

Run commands from the repository root after `bun install --frozen-lockfile`.
[Build from source](building.md) owns the setup of a fresh machine (Git, Rust,
the pinned Bun, the system packages) and the desktop build.
[AGENTS.md](../../AGENTS.md) defines code boundaries;
[CI](ci.md) defines automated check selection and
[portability](portability.md) records platform coverage and gaps.

## Shared-project fixtures

Shared compute admission acknowledges a durable queued job before preparing its
checkout. Completion includes Git provenance inspection after the worker's turn
finishes. Tests use `waitForComputeJob` to observe durable changes, within the
test's own deadline, without extra peer reads or a shorter helper cutoff.
The fanout test retains four local and five remote workers.

Two remote browser viewers share one page viewport. A viewer fits a page
nobody sized to its available area, the last to act keeping it; an agent
preset or a size chosen in Display pins its dimensions.
The real-core E2E test checks that the first viewer fitted the page, a decoded,
usable frame without distortion on the second viewer, and that its input still
reaches the page.

## The core

The core is the program `boite`, called with `core` (`crates/cli`). It needs a
stable Rust toolchain ([Build from source](building.md)); `.cargo/config.toml`
caps every build at eight jobs. A scratch core needs its own data directory:

```sh
bun run build:ui            # what the core serves
scratch_dir=$(mktemp -d)
BOITE_UI_DIR=packages/ui/dist BOITE_ECHO=1 BOITE_HOST_AGENTS=0 \
  cargo run -p boite-cli -- core --port 0 --data-dir "$scratch_dir"
```

The ready line is `boite-core ready http://127.0.0.1:<port>`. It contains no
pairing grant or token. The owner token is stored in `<dataDir>/core.json`
with mode `0600`; the owner requests a phone link through Settings or
`pairing.grant`. Without `BOITE_UI_DIR` the core serves the folder `ui` beside
its program.

Ctrl+C ends the core and all that it started. SIGTERM ends the core alone: its
host goes on with the agents for the next core of that folder, for an hour after
their last word. SIGQUIT ends them too, and the next core takes their turns up.
`BOITE_KEEPER=0` has nothing outlive a scratch core. Stop it before removing its
directory.

One core holds `<dataDir>/core.lock` (`crates/core/src/server/lock.rs`). Another
refuses to start on the same data and names the process that has it. The
operating system holds the lock and drops it when its holder dies, so a dead
holder never blocks a start and two starts never both get in. The TypeScript core
takes the same lock.

| Option | Meaning |
| --- | --- |
| `--port` | Port; 0 asks the OS for a free one |
| `--host`, `--lan` | Bind address; `--lan` binds all IPv4 interfaces |
| `--data-dir` | Explicit data directory |
| `--channel stable\|dev` | Selects the default `boite2` or `boite2-dev` directory |
| `--public-url` | The HTTPS origin that pairing links name |
| `--import <folder>` | Brings in what another Boite has ([a trial core](#a-trial-core-beside-the-real-one)) |

Directory selection is `--data-dir`, then `BOITE_DATA_DIR`, then the platform
default (`crates/client/src/folder.rs`): `%LOCALAPPDATA%\boite2`,
`$XDG_DATA_HOME/boite2` (an absolute value, otherwise `~/.local/share/boite2`;
conversations that are already in the second and not in the first stay there) or
`~/Library/Application Support/boite2`. A debug build says `boite3` where a
release says `boite2`, so a program under work never opens the folder of every
day. It contains the journal, accounts, providers and managed installs. Tests
must use fresh directories.

### A trial core beside the real one

To see a change on real conversations while the Boite of every day goes on,
bring its data into another folder:

```sh
trial_dir=$(mktemp -d)
BOITE_UI_DIR=packages/ui/dist cargo run --release -p boite-cli -- \
  core --import ~/.local/share/boite2 --data-dir "$trial_dir" --port 0
```

The folder that is named is only ever read. In the trial nothing starts by
itself: routines, triggers, goals, plugins, MCP servers and all that opens the
machine to others are off ([what is held back](rust.md#a-trial-beside-it)).
Importing again brings what never came or went on there since. The accounts stay
where they are, so a turn there spends the real quota: keep it few and short, or
add `BOITE_ECHO=1` and use the [echo provider](#the-echo-provider).

`--import` reads the `journal.db` of the TypeScript core, and only that. What a
Rust core has written in `boite.db` is for the core that runs in that folder.

### The TypeScript core

`packages/core` is the core that shipped before, kept as the way back. No build
packs it, so a change there reaches nobody. It still runs from its sources:

```sh
bun run dev:core            # watch its sources
bun run core                # its built bundle when present, sources otherwise
```

`bun run test` tests this one. `BOITE_E2E_CORE=ts` has `bun run dev:instance` and
`bun run e2e` start it instead of the core that ships.

### Without compiling

`bun run dev:instance` and `bun run e2e` start `target/debug/boite`, which
`cargo build -p boite-cli` makes: they never build it, and stop when it is not
there. For a change of the UI, `BOITE_E2E_CORE` names a core that is built
already, such as the `boite-core` beside the program of an installed Boite:

```sh
BOITE_E2E_CORE=<path of a boite-core> bun run dev:instance --scratch --echo
BOITE_E2E_CORE=<path of a boite-core> BOITE_E2E_SKIP_SHELL=1 bun run e2e
```

It has to be about as recent as the checkout: an older one lacks the methods that
came since.

## The UI

The composer's slash menu reads global manual skills from `brain.commands`, including on drafts and drivers without commands; `disable-model-invocation: true` hides them from model catalogs and enables core expansion on explicit invocation.

The Windows shell forwards its eight client-area edges and corners to Tauri's
native resize loop. Windows 10 uses `shadow(false)` to avoid a grey frame;
WebView2 then covers the native hit-test area. `WindowResizeHandles.svelte`
keeps resizing available without restoring that frame. Handles disappear
when maximized or fullscreen and are absent in browsers, Linux and macOS.
`TitleBar.test.ts` exercises the directions and window-state transitions.
The caption buttons retain their full hit areas: the northeast grip sits to
their left, and the east grip starts below the title bar. `ui-polish.test.ts`
checks caption hit targets and reachability of all eight resize directions.

```sh
bun run dev:ui              # Vite at http://localhost:5173
bun run build:ui            # packages/ui/dist, served by a real core
```

The same `Client` interface supports local and remote RPC and the in-memory
client. Development fixtures spend no provider tokens:

| Query | Fixture |
| --- | --- |
| `?fake=1` | In-memory core; no service worker |
| `?fake=1&long=1` | Four-hundred-message conversation |
| `?fake=1&heavy=1` | Forty messages and 11.5 MiB of tool calls, the last turn 1,300 of them |
| `?fake=1&run=1000&open=recent` | One turn whose work is a single run of 1,000 calls, the opened run's window |
| `?fake=1&stream=tokens` | Sixteen-character streaming deltas |
| `?fake=1&rtt=200` | Every call waits a 200 ms round trip, half each way; pushed events are not delayed |
| `?fake=1&open=recent` | Opens the latest thread instead of a new draft |
| `?fake=1&readability=1&open=recent` | A request over three days: narration between calls, a mid-turn and an automatic compaction, pull-request and review wakes, day dividers |
| `?fake=1&council=1` | A thread with a running and a finished council and an older debate, with their cards and salon ([council](council.md)) |
| `?fake=1&asks=1&open=recent` | The opened thread asked the Contacts mochi four times: one request with the mochi, one sent to Chris, one answered, one refused ([contacts](contacts.md#in-the-conversation)) |
| `?fake=1&machines=1&spare=1` | A second machine, Builder, in the group Home; each runs its own Contacts mochi and this window's machine is the Mochis machine, so Builder's is a copy its menu archives ([mochis](mochis.md#built-in-mochis)) |
| `?fake=1&folderGone=1&open=recent` | The opened thread's worktree folder and branch are gone: its turn failed and the recovery card replaces the composer ([a thread whose folder is gone](#a-thread-whose-folder-is-gone)) |
| `?fake=1&pluginArchive=1` | "Finish the trace tab" is done, marked by the plugin Bureau through `threads.archive`, permission `threads.write` ([plugins](plugins.md#permissions)) |
| `?fake=1&activity=1` | Activity holds a failure, "Review the descriptor loader" put toward Done by its agent and not read yet, a question and a permission |
| `?fake=1&uninstalled=1` | No connected provider |
| `?fake=1&uninstalled=1&free=1` | A fresh install that found OpenCode 2 with nobody signed in: it runs its free models, beside the test agent Echo |
| `?fake=1&uninstalled=1&found=1` | A fresh install that found Claude signed in and Codex signed out, as the tour's "On this computer" rows show them ([onboarding](onboarding.md)) |
| `?fake=1&policy=managed` | An admin policy that locks every key a control shows; `broken` adds problems, `closed` fails closed ([enterprise](enterprise.md)) |
| `?fake=1&os=linux` | A Linux core: the Windows-only switches and the CPU cap are greyed out; `macos` also reads no agent CPU |
| `?fake=1&awake=missing` | A machine with no sleep inhibitor: Keep awake says so under its name |
| `?fake=1&reasoning=1` | "Export loses its last line": a long finished reasoning step sent as its title and first words, loaded on open, and a short one sent whole ([performance](performance.md)) |

Production bundles exclude the fake client and Svelte development runtime.
Vite removes an orphan fake-client chunk and rejects shipped references to it.
`ensureProductionUi` in `tests/e2e/lib/prod-ui.ts` rebuilds missing, stale or
development assets with `NODE_ENV=production`, as the suite's build
(`tests/e2e/lib/suite-build.ts`) in `tests/e2e/.artifacts/prod-ui`, never in
`packages/ui/dist`, which the packagers take as it is. A `suite-build.json`
beside it names the stamp and the build, so a restamped tree builds again. The
core fixture serves that directory and clears an inherited `BOITE_UI_DIR`
unless the test explicitly supplies one, so installed assets cannot replace
this checkout's UI.

The service worker never registers under `?fake=1`, so a rebuild is always what
a reload shows. Run `svelte-check` before source-based browser scenarios: writing
its generated tsconfig makes Vite reload the page and can reset a fixture mid-test.

Fake browser fixtures do not always need a development server.
`tests/e2e/lib/ui.ts` selects a prebuilt fixture from `BOITE_E2E_FAKE_UI`, builds
one per test process with `BOITE_E2E_PREBUILT_UI=1`, or falls back to Vite.
Both modes expose the fixture workspace through `globalThis.__boiteTest`, so
tests that only need the Store can use the prebuilt bundle. Close each scenario's
browsers in `afterEach` to release their rendering resources before the next test.
Give browser shutdown hooks an explicit 60-second budget: captured-process exit
can take 30 seconds and profile removal retries for another 15 seconds. Close
the fixture server in `finally` so a browser cleanup failure still releases it.
Pages importing `/src/...` call `startDevUi` directly. That server warms their
reachable modules before browser interactions. Fixture bundles enable the fake
client separately from the production assets staged in installers.

For native mouse selection, move to the text and await `document.hasFocus()`
before pressing. A headless page can already have an active element while its
window is unfocused; the first mouse move activates it asynchronously.

Pairing, token and remote-core query parameters are removed from the address
bar. The grant is exchanged once; only an authenticated endpoint and the
resulting client credential are retained. See [machines](machines.md) and
[phone](phone.md) for connection behavior.

## Projects and worktrees

A project's action menu offers Rename on desktop and phone. It changes the
display name through `projects.rename`, retains the folder and conversations,
and broadcasts `project.updated` to other clients. Paired devices may rename
too. Trimmed names must contain 1 to 1024 UTF-16 code units; the core rejects
larger names before journaling or broadcasting. The system drafts project
keeps its localized name.

The owner, and a paired device whose core has `deviceProjects`, open a folder
through the project dialog by selecting its machine and browsing or typing an
absolute path; `store.addsProjects` says which machines take one
([phone](phone.md#what-a-paired-device-may-call)). The native folder picker is
available only on the shell's local core. Dropping a desktop
folder switches to that core. A delayed dialog response remains tied to its
original machine and dialog revision.

`Project.repository` and `missing` come from asynchronous folder checks.
Unreadable shares retain their last known state; they do not count as missing.
A removed folder makes thread creation, worktree creation and Git reads refuse
with the path. `projects.list` refreshes the state and emits `project.updated`
when it changes. Client-supplied `cwd` must be an existing directory lexically
and physically inside the project. The core checks resolved symlinks or
junctions at admission; this is not a filesystem sandbox against later edits.
Core-created worktrees can live outside the project through the storage setting.

Owners toggle Worktree by default in Manage project. The core persists
`Project.worktreeDefault` through `projects.setWorktreeDefault` and broadcasts
`project.updated` to connected clients. New drafts use this default; an explicit
composer choice overrides it. Moving a draft uses the target's default unless
explicitly chosen; restored drafts keep their choice. Enabling the default
requires a Git repository other than Drafts.

Settings > Appearance > Buttons can hide the Worktree switch on desktop and in
the phone's options sheet. This device preference preserves the draft's choice
and the project's default.

Thread worktree registration, recovery, branch rename and rollback commands serialize
by the canonical Git common directory. Linked checkouts share that queue; other
repositories and running jobs remain independent. Queued preparation rechecks
cancellation before spawning, and queue time counts against an explicit timeout.

With `worktree: {}`, `threads.create` records the reservation and reserves the
branch ref at the project's default branch commit before running `git worktree
add` and writing the thread. Boite asks the remote what its default branch has.
An agent waits up to 2.5 s for the answer; a person never does
(`crates/core/src/worktrees/remote.rs`). The client says so as soon as a draft
with Worktree on is on screen (`drafts.expect`), and that answer serves for 10 s.
Typing prepares the worktree, and Send ends the wait of that preparation. A
question goes on when nobody waits any more, up to 60 s: if the remote then says
it has the commit the worktree started from, the row drops its `fallback`.
Without an answer Boite compares the cached remote tip to the local tip.
It prefers the cached tip if the local branch is missing or strictly behind.
Otherwise it keeps the local tip. The thread records the starting commit and
any fallback branch and divergence in `worktreeStart`.
Checkout runs with `-c checkout.workers=0` (one checkout worker per core) unless
the repository's or the user's git config sets `checkout.workers`; the core
reads that once per repository. The temporary branch is `boite/wt-<id>`, unless explicitly named;
the directory is `<project>/.boite/worktrees/wt-<id>` by default. A missing Git
executable, a non-repository project or an existing branch is refused by name
without writing a thread. Git calls appear in the thread's trace. The header
shows the recorded branch.

#### The seed

On Linux, when the worktrees are on btrfs, a worktree is a snapshot of a copy
that Boite keeps ready (`crates/core/src/worktrees/seed/`). Anywhere else, and
after any failure on the way, `git worktree add` makes it as above.

- The seed is the subvolume `.boite-seed/ready` beside the worktrees, one per
  project and read-only. Where a worktree has its `.git` file, it has a folder
  with its index and `seed.json`: its commit, a hash of the Git settings its
  files were written by. It is in no list of worktrees. That folder also has a
  `HEAD`, `refs/` and the objects of the project as its alternates: Git takes the
  seed for a repository at its commit, so `git clean -fdx` and `git add -A` in
  the project do with it what they do with a worktree. The copy gets the `.git`
  file of a worktree in its place.
- It is made and brought to the default branch's commit 20 s after a worktree
  was made (`BOITE_SEED_PACE`, in milliseconds, for tests), one project at a
  time, by programs that run with `nice -n 19`. It is on the disk (`syncfs`)
  before it takes its place. The first subvolume that cannot be made in a folder
  ends the matter there until the core starts again.
- A seed that nothing can be made of goes, and the next worktree has another
  made: when a file of it is missing or not as Git wrote it (the times and the
  length in its index say so), when it is a plain folder since the project was
  copied from elsewhere, when Git no longer has its commit, and when a new one
  cannot be made. It gets another name first, so whoever copies it at that
  moment has all of it or none.
- A worktree takes a snapshot, `git read-tree -m -u` writes what its commit has
  otherwise, and every tracked file is dated one second ago: Cargo and other
  tools that compare times would take the older ones for built. The times in
  the index follow, so the first `git status` reads no file. Until then other
  worktrees of the project can be made or removed. Under the project's gate,
  `git worktree add --no-checkout --lock --reason initializing` then registers
  it, and `renameat2` puts the snapshot in the place of the empty folder. One
  that comes back with its branch is refused if that moved meanwhile. A core
  that ends before the lock goes leaves what Git would: a part of a worktree,
  which the next one takes away. A snapshot that got no place goes an hour
  later, when the seed is next looked at.
- Git makes the worktree itself when the project has a `post-checkout` hook
  (the wrapper that Husky writes for each hook counts only when
  `.husky/post-checkout` exists), with sparse checkouts, `core.worktree`,
  `extensions.worktreeConfig`, a partial clone or SHA-256 objects, and when a
  tracked file has a `filter` (LFS included). No seed is made then. It also does
  when the settings changed since the seed was made, or when the commit has
  another `.gitattributes` than the seed.
- Nothing that Git ignores is copied, packages (`node_modules`) included: whoever
  works there installs them, as in any new worktree.
- It goes with its project, and when no worktree was made of it for 14 days, as
  after the storage setting names another folder. The pass of the
  [cleanup](#settled-worktree-cleanup) sees to that once a day. It also goes with
  a worktree that is a project of its own, where it would count as a repository.

A subvolume has a device number of its own: a hard link into a worktree from
outside fails, and so does a `rename` of a file across its border.

Settings > General > Worktrees offers project storage or an absolute shared
folder. Phone owners open that card from a project's Manage project menu or
a settings link; it has no row in the phone's settings list.
`settings.worktreeStorage` stores `{ mode: 'project', directory: null }` or
`{ mode: 'shared', directory: '<absolute path on the core machine>' }`.
Shared storage uses `<project-name>-<project-id>/wt-<id>` to separate repositories
with matching names. A changed setting affects new worktrees only. Existing
threads and prepared workspaces retain their recorded path. Nested directories
are excluded through Git's local `info/exclude`, without changing `.gitignore`.
Archiving retains the worktree and branch; `worktrees.remove` and the
[settled worktree cleanup](#settled-worktree-cleanup) own removal.

The title operation can rename a temporary branch to `boite/<slug>`, adding
`-2`, `-3` when needed. It preserves the directory, commits and session.
Explicit names, already renamed branches and branches with upstream or remote
tracking remain unchanged. Naming failure leaves the temporary branch usable;
`threads.retitle` can retry. The pending naming flag survives restart.
See [titles](titles.md) for naming and title behavior.

`worktrees.list { projectId }` reads every linked worktree, including manual and
older storage locations, excluding the main checkout and project folder.
Its entries include:

| Field | Meaning |
| --- | --- |
| `dirty` | Git status contains changes, including non-ignored untracked files |
| `unmerged` | HEAD is on no other local branch or remote-tracking ref |
| `applied` | `unmerged`, and its committed changes match the default branch (below); reported only, it removes nothing |
| `missing` | Git lists a directory that no longer exists |
| `threadId`, `threadTitle`, `threadArchived` | A thread in that folder or below it; active threads take priority |

`worktrees.remove { projectId, path, force? }` is owner-only. It refuses paths
outside Git's list, the main checkout, a worktree held by an unarchived thread
and a worktree containing another worktree, git repository or initialized
submodule, even with `force`. One whose folder is gone does not count. Without
`force`, it also refuses dirty or unmerged worktrees.
Removal uses `git worktree remove` and branch deletion, never
`git worktree prune`, which would also drop the HEAD and index of any other
worktree that is only unavailable for now. A manual removal of a missing
directory drops its registration and then, like any manual removal, its
branch: `git branch -d` when git sees it merged, `-D` with `force`. The
automatic one refuses a missing directory.

By hand, a worktree that is a snapshot goes in one call, after the same checks
and if the subvolume's id is the one noted in `boite-snapshot`, in the folder
that Git has for that worktree. Without the mount option
`user_subvol_rm_allowed` it goes file by file. So does any that the cleanup
removes, where nobody waits and each file is looked at once more.
There, a file that was written since Git looked cannot be moved out of a
snapshot with whoever has it open: the worktree comes back, and a later pass
tries again.
`branchDeleted: false` records when Git keeps the branch.
Both RPCs trace Git under `worktrees:<projectId>`. The list describes four
worktrees at once and keeps git's order. Its reads go through the Changes
panel's reader (deadline, shared read slots, no index lock, no fsmonitor hook).
A thread counts as a holder only when it belongs to the project or its folder,
as written, lies in the project, its worktree folder or a listed worktree.

Settings > Worktrees and Manage project offer the same controls. Removing clean
worktrees requires no force; plain ignored dependencies and build output leave
with the directory, while nested worktrees or git repositories refuse removal,
with `force` too. So do two kinds of changes (`crates/core/src/worktrees/`): one
in a file marked assume-unchanged or skip-worktree, which `git status` does not
show (`emptied::hidden_change` asks a copy of the index without the marks), and
one that the commit under `refs/boite/kept/` cannot hold, a file over 16 MiB or
one a filter converts (`Snapshot::large`).
Dirty or unmerged removal asks first. Archive alone never removes
a branch or worktree. Restoring a thread whose worktree was removed retains its
`cwd`. A turn in a thread whose worktree folder is gone, from `turns.start` or
one the core starts itself (a subagent's result, a resume, a pull-request wake),
first checks the thread's branch out there again when the branch still exists
(`restoreThreadCwd` in `threads/cwd.ts`, `Worktrees.recover`), unless the
core's own cleanup removed it (`worktreeRemoved`, below). When another existing
folder has the branch checked out, the turn and `threads.recoverFolder` are refused
with `says: 'branch-elsewhere'`, and the turn leaves the choice of another folder (`folderGone`): `git worktree add --force`, needed for a
registration whose folder is gone, would open it twice. A deleted branch is
never made again from HEAD: `turns.start` then refuses the missing folder, and
an automatic turn fails with that sentence instead of the agent's own error
(Claude Code blames its native binary) and plans no resume.

### A thread whose folder is gone

When the silent restore above cannot bring the folder back, the thread waits
for a choice instead of failing every turn. `turns.start` refuses with
`reason: 'cwd-gone'` in the error data (`ThreadCwdGoneData`), the composer
holds the queued message with that refusal, and an automatic turn fails once
without a retry. Both record the folder in the journal setting
`folder-gone:<threadId>` (`threads/folder-gone-state.ts`): the path, the first
failure's date, the failed turn, the branch and whether a worktree can be made.
Every row carries it as `ThreadSummary.folderGone` while the thread still names
that folder and is not archived, and `thread.updated` goes out when it appears
or clears. A send or any turn that finds the folder again clears it, with the
cleanup's `worktree-removed` notice for that folder; the row then carries
`worktreeRemoved: null`, not an absent field, so a client patching its row
drops the notice. A delegated worker's own checkout its cleanup removed is
never recorded: the runner makes it again before the turn.

`threads.recoverFolder` (`threads/folder-recovery.ts`) offers three actions,
each refused by field before anything is made on disk:

- `check` runs the silent restore again. When the folder is back and the turn
  the record names is still the thread's resumable turn, it resumes it.
- `folder` with `projectId`: that project's folder exists. Its own project puts
  the thread back in the project folder (a new draft folder in the drafts);
  another project is a move into that project's folder, without the new
  worktree an ordinary move gives a thread that had a branch.
- `worktree` needs the project folder in a git repository. The thread's branch
  is checked out again from here, then from the remote (`Worktrees.fromRemote`
  fetches it and sets its upstream), else a new worktree starts from the
  remote's default branch.

The folder and worktree actions go through `ThreadMove.relocate`, which writes
the move note and resets the session as a move does, and clear the
`folder-gone` and `worktree-removed` records. A sub-thread, an archived or busy
thread, a thread with a busy sub-thread and a mochi's own thread are refused.
Each action checks the row again after its git and disk waits: a thread
archived, removed or moved meanwhile (another recovery included) is refused,
and a worktree made for it is removed, its branch with it only when the
recovery created that branch. Mochis reach the same actions with
`resident.act` and `action: 'recover'`, and the CLI with `boite thread recover`.

### Settled worktree cleanup

The core removes a worktree it created once its work is settled
(`worktree-cleanup.ts`). The first pass runs five minutes after startup, then
every ten minutes, with at most eight removals, eight merge proofs and two
minutes per pass; a subagent's retirement (`delegation/retirement.ts`) asks
for one 30 seconds later. It either **removes** a worktree (folder and branch)
or **retires** it (folder only, the branch keeps every commit and
`restoreThreadCwd` checks it out again on the next message, so no
`worktreeRemoved` record is written). A worktree qualifies when all of these hold:

- It lies under the project's `.boite/worktrees` or the project's folder in the
  current shared storage. Manual worktrees elsewhere are never touched.
- Every thread whose `cwd` is that folder or below it was archived, marked done
  or deleted at least an hour ago, and none has a live process or terminal. An
  archive written by an older core counts from `updatedAt`. A subagent
  (`parent_thread_id` set) that is archived and not deleted skips the hour: its
  result already reached its parent.
- Or, with `storageCleanup.worktreeIdleDays` above 0 (14 by default), every
  thread there is open but idle or errored, none ran a process there, and
  neither the threads' `updatedAt` nor git's last write to the worktree is
  newer than that many days. Such a worktree is only ever retired.
  A `storageCleanup` in the journal that this version cannot read counts as 0
  days, `any-local-files` and no scratch folder, and stays there as it is until
  the person chooses again (`in_force` in `crates/core/src/settings/mod.rs`).
- HEAD is on a branch. A detached HEAD stays: once its folder goes, the
  commit would hang on a witness ref that can move during the removal.
- With no thread standing there, the branch starts with `boite/`, no draft
  reservation names the folder, and git last wrote to it at least an hour ago:
  the newest of the `.git` file and the HEAD, index and HEAD log in its admin
  folder. PR lookups run git with `GIT_OPTIONAL_LOCKS=0`, so
  the cleanup's own reads do not move those dates.
- No live, non-archived thread linked an open pull request whose head is the
  worktree's branch. A delegated worker often runs from another folder and
  makes its worktree with `git worktree add`; its `boite pr link` keeps it.
- `git status` lists no tracked change and no untracked file. Ignored files
  keep it only with `storageCleanup.worktreeKeepWhen` set to
  `any-local-files`. Otherwise, once the checkout is staged in its private
  folder with no thread or process in it (below), and only when every status
  record is ignored, each ignored path git names is checked to resolve inside
  the staged folder and searched for a `.git` entry or bare repository, as are
  the folders around it; a nested repository keeps the whole worktree. Then
  each path is deleted with `fs.rm`, which unlinks a symbolic link without following it. The
  status check that follows still sees anything written meanwhile. Before
  the folder goes, commits only the worktree's HEAD reflog,
  `refs/worktree/` or `refs/bisect/` reach (none of the branches, tags and
  remotes has them) get a ref `refs/boite/kept/<folder>/<sha>`, at most 100.
  A tracked file git status was told
  to skip (assume-unchanged, or a skip-worktree entry present on disk) keeps
  it as well. During removal Boite records the move, checks the checkout in a
  private sibling directory and sets aside its tracked files. The directory
  must be empty
  when removed, so a process with an open directory handle can still leave a
  file that stops cleanup. Boite restores that checkout, or recovers the
  recorded move on the next open after a crash. Once Git has removed its
  registration, Boite moves each candidate to a private directory and hashes
  it: a file whose bytes are the blob the recorded commit holds at that path is
  safe. Git first reads every blob of that commit: a file whose blob is missing
  stays, and a damaged one keeps the whole copy. Any other file is compared byte
  for byte with the content Git checks out from that commit with Git's built-in
  conversions, including line endings, in a folder beside `saved`: a Git
  confined to its repository cannot write to the system's temporary folder.
  Paths with a filter attribute keep such bytes because external filters can
  produce different output at the original checkout path. Converted files also
  stay when the original Git config or attribute sources cannot be established
  in the comparison, such as with checkout-specific config, conditional
  includes or a custom attributes file. Boite discards a regular file only
  while the filesystem excludes writers and the file matches. A file
  that stays open for writing can still receive edits after cleanup returns.
  Files with differences, open writers or unverifiable contents remain in
  the sibling directory's `saved` folder. If the original name is already
  occupied, the captured file remains under a `.boite-compacting-*` directory
  in `saved`, with its original relative path. On macOS, regular files stay there
  because Boite has no file lease to check for open writers. An empty recovery
  is removed. Each retained recovery has a `recovery.json` manifest with the
  original checkout path and commit. Its `saved` folder has no Git pointer.
  The owner can list the durable inventory with `boite projects recoveries`.
  Listing publishes saved files from interrupted removals whose Git
  registrations are already gone, without compacting those files. It also
  removes inventory entries whose recovery paths are gone.
- HEAD is on another local branch or remote-tracking ref, or a merged,
  non-fork GitHub pull request has that exact commit as its head. The
  proof is the one [merged pull requests](#merged-pull-requests) use, so a
  squash or rebase merge counts. A worktree no thread stands in is asked for
  by branch name only. As on `main`, the containing-ref read honours grafts
  and turns replacements off (`--no-replace-objects`), while `git status`,
  `branch -d` and the removal commands use the ordinary git view.

A head on no other branch (squashed, rebased or cherry-picked by hand, or
not landed at all) is retired: its branch stays and keeps the commits. When a
merged pull request names its exact head, the branch goes too. A retire
never needs that proof, so the passes that only list (`storage.cleanup`
without `apply`) ask no forge. `worktrees.list` still reports `applied` for
the worktrees a person removes by hand.

A registration git still lists after its folder was deleted stays for a
person or `git worktree prune` to drop, and never stops the rest of the
project's pass. Every reason a worktree stays (a live thread, the grace hour,
a detached HEAD, a lock, uncommitted or untracked files, ignored files with
`any-local-files`, a nested repository, a refused removal, a folder gone) is logged as `worktrees.kept` when
a pass sees it change for that worktree, not on every pass. A retired or
removed one is logged as `worktrees.removed`. A worktree kept
after its checks is looked at again only an hour later or once its HEAD moves
(below), so a new reason can wait that long to be logged.

`WorktreeSweep.removeSettled` takes the worktree the cleanup checked by the
path git lists, its real path, branch, head and folder (device, inode and
change time, captured after the grace and occupancy checks and before the
checkout's contents and commit are checked; a replacement after that
snapshot is refused when it is seen), and goes on only while git lists that
same worktree in that same folder, read again before and under the
registration lock: a checkout made again at that path, even on the same
branch and commit, or a path that now resolves elsewhere, stays. It applies
the refusals of `worktrees.remove` without force, except that a proved
merged head passes. As it takes its reservation, with no await between, it
reads the linked pull requests again: one a live thread linked on the
branch meanwhile keeps the worktree. A folder that is gone by then keeps its
registration, because `git worktree remove` would drop a HEAD and an index
that no check has read. The removal moves the checkout as on `main`; once
staged, it reads that the staged folder is the one checked, on the proved
branch at the proved commit, and that no tracked file is marked
assume-unchanged or skip-worktree while present, before it removes anything.
It takes no git lock: a git that moves HEAD or stages work between those
reads and the removal is a race `main` already has. After emptying the
staged checkout with `rmdir`, it runs `git worktree remove` without `--force` to clear Git's registration. The
cleanup skips a path such a removal staged. With a merge proof, it runs
`git update-ref -d refs/heads/<branch> <sha>`, which deletes the branch
only while it still points at the merged commit and no other worktree has it
checked out. When cleanup relies on another local or remote-tracking ref,
one Git transaction verifies that ref and deletes the branch. If a fetch
or prune changes the containing ref first, the branch stays. Just before
any of these deletions, under that lock, the linked pull requests are read
again: one a live thread linked while git removed the worktree keeps the
branch. A native `git worktree add` of the branch in that moment does not
take this lock and can be left on a deleted branch. Remote branches
are left to the forge's own "delete head branch" setting. A worktree kept for
a reason is looked at again an hour later, or as soon as its HEAD moves.

Each thread that stood there gets `worktreeRemoved` on its summary: the path,
branch, whether the branch went, the reason (`pr-merged` or `clean`) and the
pull request. The done notice and, after Restore, the composer show it:
the thread can be read but a turn is refused because the folder is gone, and
the thread offers the recovery above. The field disappears once the thread
moves to another folder.

Owners turn this off per project through `projects.setAutoRemoveWorktrees`
(owner only), shown as Remove settled worktrees beside Ask to finish
after merge in the grouping menu and in Manage project. `Project.autoRemoveWorktrees`
is true unless turned off; a core older than this feature does not send it and
the clients hide the switch. Turning it off stops later removals only.

`storage.cleanup` (owner only, `storage-cleanup.ts`) runs this pass and the
scratch cleanup over everything at once: without `apply` it changes nothing
and lists each worktree and scratch folder as `remove`, `retire` or `keep`
with its reason; with `apply` it does the same with no per-pass limits.
`boite projects cleanup [apply]` prints it.

### Scratch cleanup

`ScratchCleanup` (`storage-cleanup.ts`) runs ten minutes after startup, then
every six hours, over each folder in `storageCleanup.scratchFolders` (none by
default; a disk root, the home folder or a git checkout is refused). Each
direct subfolder not starting with a dot and not named in `scratchKeep` is
deleted when nothing in it changed for `scratchAfterDays` (7 by default) and
none of these keeps it:

- a Boite project, or a conversation not archived, inside it;
- a process whose working directory is inside it (Linux, from `/proc`);
- more than 200,000 entries, or more than 50 repositories;
- a git repository (found by its `.git` entry, or bare by its `HEAD`,
  `objects` and `refs`; rebuilt folders not entered) with uncommitted changes,
  those in files `git status` skips included, or untracked files, commits
  `--all` has that no remote-tracking branch has (stashes included), or a
  worktree outside it;
  a linked worktree of a repository elsewhere only with changes or a
  detached head no branch, tag or remote has, and its registration is
  pruned once the folder is gone.

The age is the newest modification time the search reads, `.git` entries
excluded and git run with `--no-optional-locks`, so a listing never makes a
folder look new. A deletion checks for a project, conversation or process
once more, renames the folder to `.boite-trash-<uuid>` beside it, then deletes
it; a leftover trash folder is finished by the next pass that applies.

### Git on Windows

Every git process the core starts goes through `procs.spawn`, which on Windows
adds `core.longpaths=true` through `GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_<n>` and
`GIT_CONFIG_VALUE_<n>`, after any entries the environment already carries.
Without it git cannot create or delete a path over 260 characters, and a
worktree adds about 30 characters to every path in the repository. The user's
git config is not written. The same launcher replaces Git for Windows'
`cmd\git.exe` or `bin\git.exe` with the real binary under `ucrt64`,
`clangarm64`, `mingw64` or `mingw32`, which saves one process per git call. It
keeps the launcher when `MSYSTEM` is set, when the layout is absent and when
PATH finds a `git.cmd` wrapper (`git/command.ts`).

## Thread lifecycle

Manual archive stops the thread, pending questions and child work, hides it from
the sidebar and offers Undo. Settings, the project menu and the palette open
archived lists; restore keeps history without resuming work. Paired devices may
archive and restore. Project archive only hides the project; its existing turns
continue. New work in it restores the project. Drafts cannot be archived.
`Project.archivedThreads` counts archived top-level threads and updates clients;
`Project.doneThreads` is the share of them with a done date. The rest were
archived by hand to pick up later.
An archive or delete action on the open conversation returns to a draft in its project.
Removing a background conversation keeps the current conversation on screen.

Thread row and title menus share action groups and icons on desktop and phone:
open/pin, completion/archive, title/move, tools, then a separate Delete group.
Archive stays available beside Mark done in project and recent lists, including
while work is pending. Pull request refresh appears only for a named branch.

Chat text selection never activates a file, conversation or external link at
the end of the drag. The external opener runs after the selection guards.
Dropped text and URLs insert into writable fields; drops elsewhere cannot
navigate the app. File attachments and project moves retain their own handlers.
A later click or keyboard activation still opens the link. Delayed
cross-machine conversation links yield to a newer conversation or draft.

Recent keeps completed conversations in a collapsed Done section at the bottom,
and manual archives in an Archived section after it. Done holds only
conversations with a done date; a manual archive never lands there.
Mark done uses the persistent archive and its undo action; `threads.archive`
with `onlyIfIdle: true` refuses pending work in the conversation's
family before changing it, and its refusal names what is pending and in which
child. Unsent drafts and paused input queues never block Mark done or manual
deletion. Reported input and clients
that cannot read their drafts still protect automatic expiry and merged-PR questions.
A paused workflow run holds expiry but not Mark done,
which stops it as archiving does. Done reads archived summaries only on expansion,
respecting the project and machine filters. A completed conversation opens for
reading with a Restore button in place of the composer. Reopening keeps
history without restarting work. Mark done records its own date; `boite thread done`
and the merged-PR archives of older cores do the same. Settings > General > Archived threads controls the
delay before deletion, 3 days by default, or 0 to disable it. Restoring clears the
date, and marking done again starts a new delay. Manual and older archives without
a done date stay retained. Expiry runs at startup and once per minute, skips
families with pending work or input, and uses the recoverable deletion flow below.

Settings > General > Conversations offers Group working threads,
stored on this device. Phones reach the switch through the thread list's
Display options. The sidebar's Display options panel (`DisplayOptions.svelte`) offers the
view choice and this switch, each scope behind its "i". In Projects it adds the
project order choice, once there is a project to order, and the idle-projects switch.
It stays open while adjusting multiple options.
It moves running, queued and background work to a collapsed section above Done
in Recent and behind each project's working counter in Projects. Turning it
off keeps those conversations in the main list in both views.
Pins, unsent drafts, failures and requests for
the user's answer remain visible. Keyboard thread shortcuts follow the
expanded rows in their displayed order. Merged-PR archiving feeds Done through
the core check below; its PR link, `#428 merged`, appears under the completed title
and opens the pull request. A done or archived row reads like a thread row
(provider, title, time) without the project a project section already names; it
has no menu button: a right click, or a long press on a phone (`lib/long-press.ts`),
opens its menu, and restoring sits in the time's place under the pointer.

Projects lists projects in sections (`projectSections` in
`lib/project-threads.svelte.ts`), on desktop and phone. Working, on top, exists
only while working grouping is enabled (off by default) and holds the projects whose every conversation is at work with no pin or unsent text, in
a conversation or a new draft, so nothing there waits on the user; a project leaves it as soon as one conversation
needs the user, and the section goes with its last project. The open projects
follow: any other conversation or a draft. Each project header has separate
Working, Done and Archived counters. When working grouping is enabled, its counter toggles
that list; Done toggles completed history and Archived the manual archives. All lists start closed. Working
includes running, queued and background work. Pins and unsent
drafts stay visible while Working is folded and appear once when expanded;
questions and failures stay in the main list. Done and Archived read only that project's
archived summaries when expanded (`threads.archived`, which leaves out what the
sidebar holds already), with the same reading and restore actions as Recent. Inactive (section `paused`), below the open projects, holds the projects whose every
conversation rests: none at work, none with news, a question, a failure, a pin
or unsent text, and no new draft, so folding it hides nothing that waits on the
user. A project leaves it as soon as a conversation starts or needs the user.
Two folds below, on desktop and phone, hold the projects with no thread to show
(`ProjectShelf.svelte`, its rows in `ProjectShelfRows.svelte`, loaded at the
first opening or once the list has drawn): No threads, without a single
conversation (archived and done history aside), then Archived projects, a step
quieter. Their rows are the cards' headers, in one list by name whatever the
machine, its icon on the header once several are listed. Choosing an idle row starts a draft
there; choosing an archived row restores the project, then starts a draft. Under
the pointer a row archives (idle) or restores and removes (archived) without
opening anything; its full menu opens with a right click or a long press, and an
idle row takes a dragged thread. An idle project
with done or archived conversations shows each count on its row, which unfolds
that history under it. Creating or restoring a conversation or starting a draft
returns its project to the open cards. In the custom order a project moves among
the cards of its own section.
Every fold starts from one table, `PROJECT_FOLDS_OPEN`: Working and Inactive open,
No threads and Archived projects closed. A header folds its section for the
session; the next launch starts from the table again.
Group inactive projects, in settings and the Display options panel, can be disabled
to keep every project but the Working ones as open cards, in their normal order. Both grouping preferences persist on
the device. Expansion follows the owning project between desktop and phone for
the current session.
Recent project order uses the latest user message among live conversations,
including imported history. Removing or moving the newest conversation lowers
the project; empty projects follow those with conversations. A selected project
promoted to the top by a new prompt also scrolls the desktop sidebar to the top.
Custom project order remains fixed until the user changes it.

Visible desktop and phone rows read their PR every 15 seconds during a turn,
every minute at rest, on a status change and when the app becomes visible.
Polling continues after a merge so a reused branch can acquire another PR.
Folded rows and hidden windows skip background reads; errors keep the last
successful badge. Open, closed and merged PRs have distinct icons and colors.
Linked PR state events update both views immediately; an unlink waits out an
older pending lookup before reading again.

Explicit conversation links work without a branch or a surviving checkout. An
open link takes priority; when every link is terminal, a newly discovered open
PR can replace it. The core shares 15-second list and detail caches, pins GitHub
queries to the origin fetch repository, and ignores foreign forks sharing a
branch name. A private worktree's own HEAD follows an agent's branch rename.
Shared project-directory threads never inherit that directory's current branch.
Missing GitHub CLI or login retries after a minute; manual refresh retries at once.

Deletion is separate from archive. `threads.remove` stops the thread family and
waits for processes before hiding it behind persistent markers.
`threads.deleted` lists retained conversations and `threads.restore` restores
history and prior archive flags. A paired phone may delete and undo from its
thread menu; the deleted list and the retention period stay owner-only. Undo toasts last eight seconds.
The default retention is 30 days; 0 disables purge. Restart and disconnection do
not erase the markers. Files, branches and worktrees stay on disk; project
removal purges that project's pending deletions. A later purge can remove
unreferenced Claude transcripts from accounts Boite isolated itself; the
user's own CLI profiles and other providers' transcripts remain
([transcripts Boite removes](accounts.md#transcripts-boite-removes)).

Archiving a mochi in its Settings requires typing its existing
name exactly. Cancel, Escape and Back keep it active. Archiving stops its work
and removes it from the active list; its profile and history remain searchable.

Closing the desktop window, the native Quit menu and Ctrl+Q share a confirmation
when this PC's own core has queued, running or waiting turns. The check reads a
fresh thread list, including agent sessions and delegated children, and asks
too when that core cannot answer. Another machine's agents keep working after
the window closes, so its turns and its reachability never hold the app open
(`closingStores` in `lib/shell-quit.ts`). Until the boot lists the machines
(`workspace-boot.ts`), a frame drawn from the saved copy can already take a
close: the machine the window opens on stands for this PC then, and a window
that does not know it yet asks as if the core could not answer. Close to tray
still hides the window without quitting. The warning distinguishes resident
engines, which keep working, from engines configured to stop with the shell.

### Merged pull requests

Projects default to `autoArchiveMergedPr: true`; the owner changes it through
`projects.setAutoArchiveMergedPr`. The names stay for clients of other
versions, but the core no longer archives anything: once every pull request of
a root conversation is merged or closed, `MergedPrAsk` (`merged-pr-ask.ts`)
starts one turn that asks its agent whether the conversation is done. The
agent answers with `boite thread done` (`agent.done`, which applies when that
turn ends, or once the user read the answer when they have not yet) or keeps it
open. An agent often still has something to say after a
merge, so the decision stays with it.

The question needs a clean linked worktree and a uniquely identified, merged,
non-fork PR from the same repository with the exact branch tip. The proof takes
the checkout's current branch from `git status`, not the thread's recorded
starting branch. The repository's cached fetch remotes identify origin, then
explicitly linked URLs are read directly with `gh pr view`, even when they are
absent from the repository's page. Every linked PR is checked before accepting
a merge: another open linked PR holds the question, and so does a link to
another repository whose last read state is open. A linked merge needs the
exact tip but may have another head name, because agents often push
`HEAD:fix/...`. The same proof (`proveMerged`) lets the
[settled worktree cleanup](#settled-worktree-cleanup) remove a branch, so it
accepts no closed PR. A conversation whose linked PRs are all closed, none
merged, is asked from their stored states instead, without a checkout proof.

Without a linked proof, the repository's page, its 100 PRs updated last, is
shared with sidebar discovery; only that read counts as evidence, never what
earlier pages taught. Its branch needs exactly one local PR; unrelated fork
branches do not count. A full page requires a branch-specific query and a
complete result. `git status` runs only when a merged PR could match. A
negative proof retries after one minute even when the thread has not changed,
so an external merge is detected without further conversation activity. A
shared checkout, reused branch history, ambiguous root holder, dirty tree or
failed Git/GitHub read asks nothing.

The grouping menu in both views exposes this project policy as Ask to finish
after merge and names the project it affects. In Recent it follows the project
filter, or the current project when all projects are shown. Disabling stops
future questions and reveals the conversations older cores hid after a merge
(`archiveReason.type === 'pr-merged'`); manual archives stay.

When a badge read or linked-PR watch detects a merge, that conversation is
checked directly, without the startup grace, settling delay or periodic history
scan. Failed detected proofs suppress repeated reads for a minute,
independently of the scan. A thread update or changed PR links permit an
earlier retry. A merge seen while the conversation is busy, usually its agent
merging its own PR, is checked again `settleMs` (60 seconds) after that turn
ends, which leaves the user time to answer first. The question needs an idle
conversation whose last turn completed, viewed or unread, with no pin,
protected client input, waiting `agent.done`, terminals, queued turns, pending cards or
messages, unfinished goals or loops, or active, paused or undelivered
workflow. Completed workflow and delegated children can remain as history:
every retained child, including an archived child, must be idle with a
completed turn and be free of the same activity and input protections.
Undelivered or uncertain family results hold the question. A fallback history
scan catches merges no surface has read. It starts after a 90-second startup
grace and repeats at 60-second intervals after completion, scanning at most 128
rows and admitting eight idle candidates within a 30-second budget for proof and
validation.

A question costs a full turn, so it goes only while the provider's prompt cache
still holds the conversation for the thread's current model and account
(`thread.promptCache`, `warmForQuestion`), or
within an hour of the last turn when the provider reports no cache. A colder
conversation is left as it is: nobody pays to reread an old history for this.
Each PR URL is asked about once (`asked` in `merged-pr-archive:<id>`). Restore
of a conversation the agent put in Done dismisses its PRs, so it is not asked
again for the same work. A pull request watch whose wake reports a merge or a
close of the last open PR carries the same question (`WATCH_DONE_HINT`) in that
wake and marks those PRs asked, so the conversation gets one turn, not two:
while a watch holds a close it has not told, the sweep and detections wait for
that wake. The hint follows the same ask-once and restore rules. A
merge made by the agent's own account during one of its turns, to GitHub's
second (`closedAt`), wakes no watch: the agent did it,
and the sweep asks after that turn if it did not put itself in Done. The same
account while the agent rests is the user merging by hand with the login the
agent's `gh` shares, or an auto-merge the agent armed: that wake tells it like
anyone else's, whatever the cache, so the thread does not stay open unasked;
read while a later turn runs, that wake waits for the turn to end.
The question and the hint make Done the default (`DONE_RULE`): only something
new for the user or a part of the task beyond these PRs keeps a thread open.
The guide of a top-level conversation (not a subagent's or a mochi's, which
`agent.done` refuses) also tells its agent to run `boite thread done` in the
turn its last PR merged, which saves the question's turn, unless its reply
waits on the user (a build to try, a question, a choice or an offer): run in
the same turn, Done would hide a reply the user has not read yet.

`agent.done` (`threads/agent-done.ts`) puts only the caller's own top-level
conversation in Done; mochis' threads and sub-threads are refused. While a turn
runs the request waits in memory and the turn runner applies it after the turn
end is written, before any wake starts another turn. It goes through the same
`assertIdleFamily` guard as Mark done, and also refuses while a device reports
unsent input, since a client drops that input with the thread. A refusal at
turn end leaves a system line naming the reason; a core restart drops the
request and the thread stays open. Done stops the warm process and the
thread's background resources like any archive; the worktree and branch stay
until the [settled worktree cleanup](#settled-worktree-cleanup) removes them.

Connected clients publish protected drafts and pending input through
`threads.focus`. A focus caller that has never reported input protection blocks
the question and `agent.done` until it reports protection or disconnects. This
keeps older connected UIs from clearing parked input on an archive event;
disconnected clients cannot report their input. The current UI retains unsent
composer input, paused queues, preview undo and unsaved panel drafts when an
older core's merged-PR archive arrives. A manual archive, and a deletion that
can be undone (`thread.removed` with `undoable: true`), keep the unsent input
too; only a permanent deletion clears it on the core.

### Moving a thread

`threads.move { threadId, projectId, stopBackground? }` moves a root and its
children to another project on the same machine. Desktop drag and the desktop
or phone menu call the same RPC. The menus' "Move to project" opens the draft's
project search (`ProjectSearch.svelte`) over the thread's machine, with its own
project checked; a folder there keeps its root and last two folders
(`shortPath`). Sub-threads and mochi sessions cannot
move independently. Unknown, unchanged, archived or missing targets are refused.
A target project that was archived becomes visible again.

The working directory becomes the target folder. A thread with its own worktree
gets a new one when the target is a Git repository; Drafts gets a new dated
folder. The old folder, changes, branch and worktree stay untouched. Codex can
resume with a new `cwd`; other drivers start a fresh seeded session. Every warm
process key includes the folder, so none is reused across a move.

A durable note explains the move before the next normal prompt. It skips slash
commands and compaction, keeps the first origin across repeated moves and clears
when returning there. An agent's `boite thread move` uses the same operation
but skips that explanatory note.

A busy root stores an in-memory `pendingMove` until its turn ends, whether done,
failed or stopped. The following queued turn uses the new folder. A later request
replaces it; `threads.moveCancel`, archive or core restart drops it. A failure at
application time creates a system message. A busy child refuses the move with
`reason: 'turn-in-flight'` and `busyThreadId`.

Background work requires an explicit `stopBackground`: true stops it, false
leaves it in the old folder until the next agent launch. A choice for a pending
move applies when it runs. If none existed when the move was requested, work
that began meanwhile is retained. Paired devices may move by project ID and
cancel; the core chooses the path. [CLI](cli.md) documents agent moves.

## Pending prompts, goals and loops

[Context](context.md#pending-prompts-goals-and-loops) owns queued prompts,
steering, durable drafts, goals and loops. [Model switching](model-switching.md)
owns provider defaults, on-demand model catalogs, accepted execution targets and
context transfer.
These rules apply across navigation and are covered by the composer, Store and
context tests; live provider behavior stays opt-in.

## The echo provider

`BOITE_ECHO=1` enables a deterministic fixture provider. It streams its prompt,
can report fake tools, ask permissions and start a captured child process,
without network calls. Tests, E2E and benches enable it themselves. It supports
image markers, `/shout`, `/whisper` and `[compact]`; its context reading is
100 plus prompt characters on a 2,000-token window.

`BOITE_HOST_AGENTS=0` disables executable resolution and access to host agent
profiles, so version checks, quotas and probes cannot use developer logins.
Fixture harnesses set it. Only the host-agent opt-ins listed below enable
installed agents; `BOITE_E2E_PREBUILT_UI` and `BOITE_E2E_SKIP_SHELL` only select
browser fixtures and cannot enable host profiles or probes.

The side-question path is covered by
`bun test packages/core/test/side-questions.test.ts packages/core/test/claude.side-question.test.ts`
and the composer suite. `bun test tests/e2e/side-questions.test.ts` uses a real
temporary echo core to check desktop and paired-phone `/btw` answers during a
waiting main turn, dismissal and unchanged history. Its captures land in
`tests/e2e/.artifacts/btw-desktop.png` and `btw-phone.png`; no provider tokens
are spent. See [context](context.md#side-questions) for provider support.

Side questions run without tools against a conversation snapshot and stay
temporary. Pending requests and retained answers protect the root and retained
descendants from the merged-PR question; completed answers expire after 10
minutes and the core retains at most 64. Manual family archive cancels pending
requests and ignores late results. Pending inference also blocks idle updater
shutdown.

## Testing in Boite Dev

A change can be tried in a real Boite, with real accounts and projects, in one
command, `bun run dev:instance`. The dev channel (`--channel dev`, and the app
"Boite Dev" that `bun run build:shell:dev` builds) keeps its own data directory, `boite2-dev`
beside `boite2`, and nothing wipes it. Once the owner has set a Dev instance up
(an agent signed in or a gateway provider, a few projects), every later build of
any branch opens the same setup.

```sh
bun run dev:instance            # build what is stale, start, print the address
bun run dev:instance status
bun run dev:instance cli projects
bun run dev:instance capture shot.png --width 1280 --height 800
bun run dev:instance restart     # pass active work to the new core
bun run dev:instance stop
```

Run it from the root of any checkout or worktree; it serves that checkout
(`scripts/dev/instance.ts`). `start` rebuilds `packages/ui/dist` as the
stamped version when it is missing, older than its sources or a development
build (`ensureStampedUi` in `tests/e2e/lib/prod-ui.ts`). The core is the one that
builds pack, already built ([without compiling](#without-compiling)): after a
change of `crates/`, run `cargo build -p boite-cli` first. It starts in the
background with no window, on `--channel dev`, and the command returns once the
ready line is there:

```text
core    <checkout>/target/debug/boite, built 2026-12-23 23:04:51
boite-core ready http://127.0.0.1:7347
data    ~/.local/share/boite2-dev (the persistent Dev data, journal schema 1001, reused as it is)
process pid 1164, output in /tmp/boite-dev-instance-ab6e1b768883.log
```

It also prints how to open, drive and stop the instance:

- The page needs the owner token of `<dataDir>/core.json`. `bun run dev:instance url`
  prints the owner link, `<url>/?token=<token>`, the link `pairingUrlOf` in
  `tests/e2e/lib/core.ts` builds. Use it in a command substitution,
  `<browser> "$(bun run --silent dev:instance url)"`, and keep it out of files,
  commits and logs: nothing `start` prints carries the token.
- `capture <file.png>` opens that link in the muted headless browser of
  `tests/e2e/lib/cdp.ts` (`BOITE_E2E_BROWSER` names the executable; without it,
  the suite's candidates, then a `chrome-headless-shell` on the PATH) and
  writes a screenshot; `--width 390 --height 844` gives a phone.
- `bun run dev:instance cli projects` runs the `boite` CLI ([CLI](cli.md)) as
  the owner of this instance. Use it instead of a plain `boite`: inside a Boite
  thread, `BOITE_CORE_URL`, `BOITE_AGENT_TOKEN` and `BOITE_THREAD_ID` send
  `boite`, `--channel dev` included, to that thread's own core, so
  `projects add` would land there. The subcommand passes none of them on, names
  the instance's data directory and is the command of the core that runs.
- `restart` asks the live core holding the instance's data for
  `POST /shutdown-for-update` with its expected PID. It waits for that process
  to exit and starts the same program again on the same data, or the one that
  `BOITE_E2E_CORE` names. The agents stay at work in their host meanwhile. If the
  recorded core already exited, restart goes ahead without an acknowledgment.
  Pass any `--env` options needed by the next instance.
- `stop` asks the core to shut down over `POST /shutdown`, waits for the
  process captured at spawn and removes temporary data and the output
  file. The state keeps each
  PID with the start time the OS gives that run (`startKey` on Linux, the
  creation time on Windows, `ps -o lstart=` on macOS): a PID
  that is now another process is never signalled, and `stop` then only clears
  the stale state. A start whose process gives no start time is stopped at
  once and refused. One instance per checkout.

On the real Dev data the core keeps the port its last run bound, as the app
does. Inherited `BOITE_*` variables are not passed to the core, so a run from
inside a Boite thread does not hand its thread identity or data directory on;
`--env NAME=VALUE` passes one deliberately. The core is always given
`--data-dir` with the directory the command checked, and `--env` refuses
`BOITE_DATA_DIR`, `XDG_DATA_HOME`, `HOME`, `USERPROFILE` and `LOCALAPPDATA`,
so the lock and schema checks and the core never look at two directories.

| Case | What the command does |
| --- | --- |
| No Dev data yet | Starts on an empty `boite2-dev` and says so. The owner sets it up once, in the page or in the Boite Dev app: sign in an agent or add a gateway provider, add projects. |
| Dev data in use (`core.lock` held by the Boite Dev app or another Dev core) | Exits 3, names the holder (PID, version, address, command line on Linux) and leaves it alone. Use `--copy`, stop the other `dev:instance` from its own checkout, or ask the owner to quit Boite Dev. |
| The core is not built | Exits 5 and says both ways to get one ([without compiling](#without-compiling)). |
| The branch's journal schema is newer than the data's | Exits 4. The `journal.db` of the TypeScript core counts as older: the Rust core takes it over into `boite.db`, whose schemas count from 1000. Opening the data migrates it for good, and an older build, the installed Boite Dev included, may then refuse it. `--copy` is the safe way; `--migrate` migrates the real Dev data and is for when the owner agreed. |
| The data's journal schema is newer than the branch's | Exits 4: this branch's core would refuse the journal. Merge or rebase, or use `--scratch`. |

| Option | Meaning |
| --- | --- |
| `--copy` | Runs on a copy of the Dev data in a temporary directory, removed at `stop`. The journals are copied with `VACUUM INTO`, so it works while Boite Dev runs. Logs, the browser profile, `core.json` and `core.lock` are not copied. The copy carries the same sign-ins: an agent that renews one there may sign the original out. |
| `--migrate` | Lets the branch migrate the real Dev data. |
| `--scratch` | Empty temporary data, removed at `stop`. |
| `--echo` | Sets `BOITE_ECHO=1`: the [echo provider](#the-echo-provider) joins the model list, and its turns cost nothing. |
| `--shell` | Builds Boite Dev (`bun run build:shell:dev`, then the sidecar staging) and launches its window hidden with `BOITE_SHELL_HIDDEN=1`, instead of a bare core. It always opens the real Dev data: `--copy` and `--scratch` are refused with it. |
| `--no-build` | Serves `packages/ui/dist` as it is. |
| `--timeout <seconds>` | How long to wait for the ready line, 90 by default. |

The Dev data holds the owner's real accounts: a turn there spends real quota,
and `start` says so each time. Keep turns few and short, and use `--echo` with
the echo provider when the flow needs no real model. The command never opens
the stable `boite2` directory. Automated tests and benches do not use it: they
keep a fresh temporary `BOITE_DATA_DIR`.

| Need | Use |
| --- | --- |
| A component or a state of the UI, no core | `?fake=1` fixtures ([the UI](#the-ui)) |
| Repeatable behaviour to assert, in CI | The E2E suite on temporary echo cores ([checks and tests](#checks-and-tests)) |
| A change of the core on real conversations and accounts | [A trial core](#a-trial-core-beside-the-real-one) |
| A change in a real Boite: real providers, accounts, the owner's projects, existing history | `bun run dev:instance` |

`scripts/dev/instance.test.ts` runs each case on a home directory of its own.
`--shell` was written against the Windows and macOS layout and has not been run:
on Linux it stops when the WebKitGTK headers are missing
([rebuilding the shell executable](#rebuilding-the-shell-executable)).

## Checks and tests

### The tests of the core

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test                                      # everything
cargo it                                        # the whole program at work
cargo it todos::                                # one file of those
cargo it -- todos::an_agent_claims_a_card_and_a_person_confirms_it --exact
bun scripts/port/wire.ts                        # what those tests heard, against the contract
```

`cargo it` is an alias of `.cargo/config.toml`, and takes what `cargo test` does
(`--release`, `--locked`, `--no-run`). It builds `boite`, then the tests that play
it. Those are a package of their own, `crates/it`, which never depends on `core` or
on `boite-cli`: an edit in the core would then build them again too. Cargo does not
build the program for a command that names that package alone, such as the button of
an editor. When a source is newer than the program, such a run stops and says which
(`it/core/built.rs`). One saved while cargo compiles is older than both, and only the
next `cargo it` sees it. The program is looked for beside the build of its tests, so
`build.build-dir` has to stay unset.

A behaviour is tested through the program, on the wire, in
`crates/cli/tests/it`: a real core on a port of its own, its host, the echo agent
and a client. `it/core` has all that a test asks for:

- `Folder::new()` is a folder that goes with the test: `data()` for the core,
  `home()` for the person, a `project`, and a `bin` first on the `PATH`, where a
  test puts programs of its own (`script`). The agents of the machine are not
  on it.
- `Core::start(&folder)` starts the program and connects as the owner.
  `start_with` adds variables, `start_as` options.
- `core.thread(&folder)` makes a conversation, `core.turn(id, prompt)` runs a
  turn to its end, `core.ask::<Method>(json)` and `core.call::<Method>(params)`
  ask for a method, `core.hear::<Event>(|event| ...)` waits for an event. Nothing
  waits for a delay.
- `core.stop()` ends the core, its host and its agents. `core.crash()` ends the
  core alone, for a test of what the next one finds.

The echo agent does what a prompt says, a line each: `/run <command>` runs one,
`/ask <text>` asks, `/pause <ms>` waits (`DIRECTIVES` in
`crates/agents/src/echo/prompt.rs`). A codec, a parser or a calculation has unit
tests beside it, in `crates/<crate>/src/**/tests.rs`.

The tests of a real agent (`it/stage`) start the installed Claude Code, Codex or
OpenCode against a model of their own, with no account and no network. They pass
over an agent that is not there and say so. Some tests of the
[taking over](rust.md#taking-over) do the same with a compiled TypeScript core, the
one that `BOITE_SHIPPED_CORE` names. A few run only when somebody asks, with
`-- --ignored`: a real emulator, a real simulator, the real `agent-desktop`.
[The rules](rust.md#house-rules) say what a test is for, and
[the tests of the TypeScript core](rust.md#the-tests-of-the-typescript-core)
how those judge this core.

### The rest

```sh
bun run lint                # oxlint, fails on any warning
bun run check               # lint, architecture and all declared TypeScript/Svelte checks
bun run test                # the TypeScript core's files, each in a process, then UI Vitest
bun tests/e2e/lib/prod-ui.ts # production assets for core-backed browser tests
bun run e2e                 # builds UI, then runs tests/e2e on target/debug/boite
bun scripts/check-docs.ts    # local documentation link targets
```

`bun run lint` runs oxlint with `.oxlintrc.json` (correctness rules, the
scripts of Svelte components included) and fails on any warning. Disable a rule
on one line only, with the reason after `--`.

Run the checks relevant to the change. The files of the TypeScript core run in fresh
Bun processes, four at once by default; `BOITE_TEST_WORKERS` accepts 1 to 8, and
`bun run --cwd packages/core test:serial` uses one. The runner preserves full
output and does not retry or skip failures. Its default case deadline is
60 seconds; pass `--timeout` to override. Use `bun test <file> -t <name>` for
a focused regression. In core tests, `waitFor` and `client.next` count at most
one second of a pause of the event loop: a hosted Mac can stand still for
several, longer than the wait lasts. On an Intel Mac they allow
[up to twice their limit](ci.md#the-intel-mac). UI Vitest allows 15 seconds per test; the app's `waitFor`
uses eight seconds so failures include page text.

Owner CLI fixtures remove `AGENT_ENV` from their child environment: an agent's
inherited thread identity must not override the fixture's explicit `--thread`.

jsdom 30.1.0 fired a window-targeted blur when a focused element was removed,
closing menus in the same tick ([jsdom#4347](https://github.com/jsdom/jsdom/issues/4347)).
30.1.1 fixed it; the context menu tests catch a return of that ordering.
Since 30.1.2 `focus()` refuses an element hidden by `display`, and jsdom never
matches `:popover-open`, so its own sheet hides every `[popover]`. `test-setup.ts`
shows them again; the app mounts a popover only while it is open.
Since 31.1 `setPointerCapture` throws for any pointer but jsdom's mouse, so
`test-setup.ts` ignores that refusal for dispatched touch and pen events. 31.3
no longer ships `lib/generated/idl/utils.js`, which Vitest 5.1.2 reads for a
Blob's bytes, so the UI stays on jsdom 31.2 and `.github/dependabot.yml` skips
31.3 and later. Move both once a stable Vitest reads them another way.

`test-setup.ts` also loads the parts the app fetches at idle (`lib/deferred-parts.ts`,
`lib/nested-parts.ts`, the phone's navigation and the composer's idle cards) before a file's first
test, as a user's first open finds them, but only for a file whose imports ran
one of those registries. The other files, about three in four, draw none of
them and skip it, which was about half the CPU time of a small file. A test
that imports a registry inside its body fails with a message to import it at
the top of the file instead.

The UI keeps `typescript` 6 beside `@typescript/native` 7.0.2, exactly:
svelte-check refuses `--tsgo` unless both are installed. With a TypeScript 7.1
under either name, svelte-check 4.8.2 takes another path that checks no Svelte
file until `tsconfig.json` names `@sveltejs/ts-content-mapper` in
`contentMappers`, and fails without it. Moving the UI to 7.1 means adopting
that mapper, in a pull request of its own. The check already runs on
TypeScript 7.

`bun run e2e` exercises real-core RPC with echo, browser UI and the Windows
WebView2 shell when available. Its cores are the one that builds pack
([without compiling](#without-compiling)), and the shell cases run the staged
sidecar. Shell automation sets `BOITE_SHELL_HIDDEN=1`.
The native shell cases require their executable and adjacent files;
`BOITE_E2E_SKIP_SHELL=1` explicitly selects a partial core/browser run.
It does not establish native macOS or Linux WebView coverage.

`bun test tests/e2e/shared-cores.test.ts` starts three real cores on loopback
with independent temporary journals and Git repositories: two Contact owners
and one group member. It exercises both association directions, signed/sealed
relays, role and route refusals, host compute,
member restart, scoped cancellation, policy revocation and actual Git result
fetch/object verification/cherry-pick. It runs echo only and performs no paid
inference or real account action. `shared-collaboration.test.ts` separately
checks desktop/phone presentation through two in-memory clients. Neither
fixture proves selective external-provider isolation or native Windows behavior.

Windows process usage reaches the registry through a completion-port event,
or a one-second fallback after the child exits (`procs.ts`). Cleanup assertions
must wait for both the expected PID set and install leases before checking them;
the child exit callback alone does not establish that the trace row was removed.

### Promise matchers under bun test

Files run by `bun test` never use `expect(promise).rejects` or `.resolves`;
`bun run check:architecture` refuses them. In Bun 1.4.3 those matchers run a
nested event loop tick on a pending promise. On macOS the nested `kevent64`
reuses the loop's `ready_polls`, and the outer tick drops the events it had not
processed yet: a socket's one-shot write event is lost and the core closes the
socket with 1013 after 10 seconds. On macos-15, `todos.test.ts` failed 23
times in 7,308 runs with `.rejects` and 0 in 14,214 with an awaited
`.catch()`. Await first, then match, with the helpers of
`packages/core/test/settle.ts`: `expect(await thrown(promise)).toThrow(message)`,
`expect((await rejection(promise)).reason).toMatchObject(shape)` for other
matchers (boxed, so a thenable reason is not adopted),
and `expect(await promise)` in place of `.resolves`. UI Vitest awaits its
matchers and keeps them.

### Contract scenarios

`tests/contract/scenarios.ts` drives RPC results and events through the same
behavioral scenarios on a temporary TypeScript core and the in-memory client, and
on the Rust core with `bun scripts/port/tests.ts contract`.
`packages/core/test/contract.test.ts` and
`packages/ui/src/lib/fake-client.contract.test.ts` check error codes and data
keys, not message wording. `KNOWN_DIVERGENCES` contains explicit exceptions;
an exception that starts passing fails the runner until removed.

`composer.ts` exercises queue batching, replay, private records/assets and
agent access against both clients. `contract-coverage.test.ts` inventories
literal fake handlers and requires a shared scenario for new methods.
`tests/contract/fake-coverage-baseline.json` lists existing gaps: remove a
method when its scenario lands; do not add new methods to this baseline.

Shared refusals live in `lib/fake-client/checks.ts`, and settings validation
uses contract `checkSettingsPatch`. Side-specific lifecycle and access cases
live in `fake-client.parity.test.ts`. A fake path below a directory named
`missing` represents an absent folder.

### Adding an RPC method

1. Add the method's `params` and `result` to its domain's `<Domain>RpcMethods`
   in `packages/contracts/src/<domain>.ts` (`threads.*` in `ThreadsRpcMethods`
   of `threads.ts`), and its types beside them: this is the contract of the UI
   and the phones, and it decides. `index.ts` re-exports every
   domain file and composes `RpcMethods` and `RpcEvents` from them; a new
   domain is a file there, an `export *` and one line in each `extends`. A rule
   for its params in `RPC_PARAMS` (`packages/contracts/src/rpc-params.ts`) runs
   in the in-memory client, and the Rust core has to refuse the same with
   `InvalidParams` and `{ field }`.
2. Declare it in `crates/api/src/<domain>.rs`, never in the folder beside it,
   which the test of the contract does not read. One line has its name, what it
   takes, what it gives and who may call it; its records are structs in
   `camelCase`:

   ```rust
   methods! {
       List = "todos.list" (ThreadParams) -> Vec<Todo>, DEVICE | AGENT;
   }
   ```

   An event is a line of `events!`, with who hears it.
3. Without `DEVICE` or `AGENT` it is the owner's alone. Keep it out of
   `DEVICE_METHODS` and `AGENT_METHODS` in `packages/contracts/src/access.ts`, or
   put it in the same ones there with the reason beside it: the in-memory client
   applies that list, and `crates/api/tests/contract.rs` fails when the two differ.
4. Write its function in `crates/core/src/<domain>.rs` and register it in the
   `routes` of that file, in [one of four kinds](rust.md#one-request): `read` for
   the journal at one moment, `write` for one change, `write_after` for a change
   after long work, `call` for a process, the network or a large file. What the
   person has to read when it refuses is a `refuse!`.
5. Add the fake handler in `packages/ui/src/lib/fake-client/<domain>.ts`.
   `FakeMethods` in `fake-client/context.ts` types the complete handler map
   assembled in `fake-client.ts`; agent, plugin and workflow classes handle
   their own methods. A missing map entry fails `bun run check`.
   `packages/ui/src/lib/client.ts` already has a generic `call` method.
6. A new fake handler needs a scenario in `tests/contract/`. The TypeScript core
   gets no handler: name the scenario in `KNOWN_DIVERGENCES` with `side: 'core'`
   and that reason.
7. Test the result, and who is refused, in `crates/cli/tests/it/<domain>.rs`
   ([the tests of the core](#the-tests-of-the-core)). `scripts/port/wire.ts` holds
   what that test heard against the contract. The UI client's `RpcFailure`
   exposes `error.code`.

Run what the change touches:

```sh
cargo test -p boite-api
cargo it <domain>::
bun scripts/port/wire.ts
bun run --cwd packages/ui test src/lib/fake-client.contract.test.ts src/lib/fake-client.parity.test.ts
bun run check
```

## Rebuilding the shell executable

```sh
bun run test:shell
bun run build:shell
bun run apps/shell/scripts/stage-sidecar.ts
bun run e2e
```

[Build from source](building.md) lists the system packages these need (on
Linux, without the WebKitGTK headers `glib-sys` stops at `pkg-config` and no
test runs), where the executable and bundles land and the no-bundle build. A
plain Cargo build is useful for compile errors but does not establish the
shell's packaged UI/IPC behavior. See [releasing](releasing.md) for bundle
configurations and installed layouts.

The Windows suite defaults to
`apps/shell/src-tauri/target/release/boite-shell.exe`, or
`BOITE_E2E_SHELL_EXE` when set (a `build:shell:dev` leaves
`boite-dev-shell.exe` instead, which the default never names). It checks the
shell's embedded build marker against this checkout's shell and UI sources,
target and channel. The Tauri build driver captures the executable beside this
checkout's staged core and CLI, even when Cargo uses a shared target. An
explicit `BOITE_E2E_SHELL_EXE` still needs a matching build marker. The suite
also checks the core and workers before running interactions.

A hidden shell whose page never reaches the debugging port fails with "the
browser never exposed a page", followed by every distinct answer the port gave
and when, a last TCP and `/json/list` probe, the end of the shell's own
`logs/shell.0.ndjson` and its process tree (`tests/e2e/lib/shell-diagnosis.ts`).
Any other failure of a shell attach (the page socket, `Page.enable`) carries
the same shell details. The whole text lands in
`tests/e2e/.artifacts/shell-<pid>-diagnosis.txt`, which the
`desktop-failure-captures` artifact keeps. The diagnosis gets 20 s at most. The
process tree is read in the test process (`tests/e2e/lib/process-tree.ts`, a
Toolhelp snapshot and each command line), in milliseconds: the PowerShell and
WMI listing it replaced gave nothing within 10 s on a loaded runner. A
missing `main-window` startup phase means the main webview was never built; a
phase with no `shell.webview.page-load` means the page never started loading.
The shell logs each main-page navigation as `shell.webview.navigation`: the URL
the page was on when the watch began, each navigation's start and URL, when its
document request reached the host (`requested`) and when the asset protocol
answered it (`answered`), whether its content is an error page, and how it
ended (WebView2's `WebErrorStatus` and the HTTP status). A test shell also
writes WebView2's Chromium net log to `logs/webview-net.json`; a failed attach
or bridge wait copies it to `tests/e2e/.artifacts/shell-<pid>-webview-net.json`.
Between `starting` and `requested`, look for `COOKIE_PERSISTENT_STORE_LOAD`
(the profile's cookie database, which holds the first request until it has
opened) and `PAC_FILE_DECIDER` (proxy auto-detection).
A page that is exposed but never gets its IPC bridge fails in
`waitForShellPage` with its frame tree, its navigation history and each
main-frame navigation event and document request devtools saw since the
attach, with how the request ended, in `shell-<pid>-not-ready.txt`.

## Staging the sidecar

`bun run stage:core` builds the core and stages it: one program named
`boite-core` (`boite-core.exe` on Windows), the release build of `crates/cli`, with
the two CLI shims `boite` and `boite.cmd`. Staging copies them into the bundler's
resources and beside a release shell. On Windows it also builds `boite.exe` from
`apps/shell/launcher`. Run it after the shell build. A shell finds the program
beside its own ([how](releasing.md#how-the-shell-finds-a-core)): without one, a
development shell starts the `target/debug/boite` of the repository, or the
`target/release/boite` when only that one is there.

With `"core": "ts"` in the root `package.json`, the same command stages the
[TypeScript core](releasing.md#which-core-is-packed) instead, with its runtime on
Windows, its `core/` directory and its Workers. Windows then requires
`jobs-worker.js`, `guard-worker.js` and `artifact-retention-worker.js` beside the
core, `stage:core` runs `build:core` there and compiles no `boite-core.exe`, and
the first staging downloads Bun's baseline runtime for the pinned version, checks
its SHA-256 and signature and caches it under `node_modules/.cache`.

## Captures

`tests/e2e/lib/cdp.ts` starts a muted headless browser with a disposable profile.
The browser override is `BOITE_E2E_BROWSER`. Local Windows uses native ANGLE;
CI uses CPU compositing with software GL disabled. `BOITE_E2E_ANGLE` names
another ANGLE backend (`vulkan`) on a machine whose default one draws no WebGL. Browser launch failure
reports early exit or the CDP deadline and saves the last 16 KiB of stderr.
Screenshots go to the ignored `tests/e2e/.artifacts/`. Open desktop and phone
captures before claiming a visual change is verified.

Run capture scripts and browser suites sequentially in one checkout. Concurrent
Vite development servers can invalidate their shared optimized dependencies
and return HTTP 504 for a module that another page is loading.

An unfiltered `BrowserPage.attach` waits past startup `about:blank` targets
before choosing a navigated page. Pass `about:blank` explicitly when that is
the intended target. `cdp.test.ts` checks both discovery and explicit selection.

Condition waits pass their remaining deadline to each CDP evaluation. Timeout
diagnostics get at most 250 ms. A wait after `page.close()` fails immediately.
`browser-deadlines.test.ts` covers unfulfilled promises and busy renderers.

`page.close()` requests CDP shutdown; POSIX also sends SIGTERM. A stalled browser
falls back to its captured PID, waits for exit and retries profile removal.
Removal and the core harness's tree kill are asynchronous: a synchronous delete
of a Windows profile held the test process, its Vite server and in-process core
for 2 to 3 s. Closing a browser there took up to 7 s, so every E2E `afterAll`
names a deadline of at least 30 s instead of Bun's 5 s default
(`scripts/ci/e2e-harness.test.ts`).
Cleanup reports retained directories and the test preload removes interrupted
`boite-e2e-*` directories older than an hour. `cleanup.test.ts` checks teardown.
Never terminate processes by executable name or a path pattern.

| Scenario | Focused browser test |
| --- | --- |
| Header, sidebar, prompt navigation | `tests/e2e/header.test.ts` |
| Import list naming each session's agent, desktop and phone | `tests/e2e/import-agents.test.ts` |
| Scroll following and virtualized history | `tests/e2e/chat-scroll.test.ts` |
| A selection, a link and a fold in an answer being written | `tests/e2e/answer-hold.test.ts` |
| Context, compaction and turn receipts | `tests/e2e/chat-context.test.ts` |
| Reasoning preview loaded on open, desktop and phone | `tests/e2e/reasoning-preview.test.ts` |
| Readability, tools, answered questions, high contrast | `tests/e2e/readability.test.ts` |
| Chatbar alerts and subagent answer routing | `tests/e2e/subagent-questions.test.ts` |
| Draft durability, overlays and reduced motion | `tests/e2e/drafts-overlays.test.ts` |
| Provider transfer over fixture ACP | `tests/e2e/model-switch.test.ts` |
| Model change line, pending and recorded | `tests/e2e/switch-marker.test.ts` |
| Folder picker and absent project | `tests/e2e/project-picker.test.ts`, `folder-gone.test.ts` |
| Appearance controls | `tests/e2e/theme-colors.test.ts` |
| Composer image references and uploads | `tests/e2e/composer-images.test.ts`, `attachments.test.ts` |
| Local file opening and remote fallback | `tests/e2e/local-files.test.ts` |

These use fixtures or temporary core data, not paid accounts.

## Desktop updater tests

Rust updater unit tests use a local HTTP fixture and a signed inert payload;
they launch no installer. Windows test executables include the Common Controls
v6 manifest needed by the native dialog dependency.
`tests/e2e/app-updates.test.ts` checks update states and phone restrictions.
Development queries `?fake=1&appUpdate=available`, `ready`, `downloading`,
`error`, `current` or `blocked`, with `appUpdateChannel` and
`appUpdateCurrentChannel`, preview those states; `appUpdateMoved=1` adds the
unseen move to Release and `appUpdateConsent=1` a recorded consent to Nightly
([consent to Nightly](updates.md#consent-to-nightly)). `tests/e2e/update-everything.test.ts` opens the foot's update card with
`updates=1&machines=1&appUpdate=available&serverUpdate=available`, checks that
nothing downloads before the click, Remind me later, Update the app alone, the
one request per machine, rows landing one at a time, and the card ending on
Restart or Everything is up to date, and captures desktop and phone. Its fake
core finishes a server update started that way (waiting, restarting, current)
in about three seconds; a plain install stays waiting for the cancel test.
`?fake=1&announcements=seed` seeds the news button with three invented
messages, `announcements=failed` adds a failed last fetch
([announcements](announcements.md#the-app)).
`packages/core/test/updates.test.ts` holds the core side: a registry read after
an agent's updater, when none of its processes runs, keeps Boite's own
installation waiting.

`packages/core/test/server-update.test.ts` checks signatures, archive paths,
wait/cancel, installation and rollback of SQLite and pairing state using an
isolated service adapter. `tests/e2e/server-updates.test.ts` checks machine
ownership and desktop/phone controls. Its `serverUpdate=available`, `downloading`,
`waiting` and `error` fixtures never update the real installation.

After `bun run build:core:linux`, a host with a systemd user manager can opt into
`BOITE_E2E_SERVER_UPDATE=1 bun test packages/core/test/server-update-systemd.test.ts`.
It creates and removes test units, runs an inert replacement through the
compiled worker, and uses fresh data without provider calls.

## The opt-in live tests

`tests/e2e/opencode2-steering.test.ts` checks the queued bubbles, Send now and
compact tools on desktop and phone against a scripted native server, without an
installed provider.

Real-provider tests use CLI logins and spend tokens. Run selected cases from
`packages/core`, one at a time; never enable them for an ordinary fixture run.

| Variable | Test and boundary |
| --- | --- |
| `BOITE_E2E_CLAUDE=1` | `test/claude.live.test.ts`: turn, resume, native import and warm process |
| `BOITE_E2E_CLAUDE_MOCHI=1` | `test/claude.mochi-brain.live.test.ts`: the CLI the SDK ships against a local stand-in for the API, so no login and no token; the user's CLAUDE.md files, hook, skill and output style reach a thread and not a [mochi](mochis.md#its-brain-and-nothing-else), and a deny rule holds for both |
| `BOITE_E2E_OPENCODE=1` | `test/opencode.live.test.ts`: ACP turn and cold resume |
| `BOITE_E2E_OPENCODE2=1` | `test/opencode2.live.test.ts`: OpenCode 2 native API turn, cold resume and plan mode; `BOITE_E2E_OPENCODE2_MODEL` names the model |
| `BOITE_E2E_GROK=1` | `test/grok.live.test.ts`: default login, model/effort and cold resume; empty isolated homes can open sign-in |
| `BOITE_E2E_GROK_QUOTA=1` | `test/grok-quota.live.test.ts`: quota for the existing default login |
| `BOITE_E2E_GROK_PROXY=1` | `test/grok-proxy.live.test.ts`: Grok behind a Douane gateway, on an isolated account that never signed in; `BOITE_E2E_GROK_PROXY_URL` is the gateway's API URL, `BOITE_E2E_GROK_PROXY_KEY` its key |
| `BOITE_E2E_COUNCIL=1` | `test/council.live.test.ts`: one [council](council.md) round with real models behind a Douane gateway, in a folder without git; `BOITE_E2E_COUNCIL_PROXY_URL` is the gateway's API URL, `BOITE_E2E_COUNCIL_PROXY_KEY` its key, `BOITE_E2E_COUNCIL_MODELS` the members |
| `BOITE_E2E_COLD_WAKE=1` | `test/cold-wake.live.test.ts`: one [cold wake of a mochi](context.md#a-mochis-cold-wake) on Claude behind a Douane gateway, more than an hour long; `BOITE_E2E_COLD_WAKE_PROXY_URL` and `BOITE_E2E_COLD_WAKE_PROXY_KEY` as for the council, `BOITE_E2E_COLD_WAKE_VARIANT` `plain` or `compact`, one process each, run together |
| `BOITE_E2E_CODEX=1` | `test/codex.live.test.ts`: app-server turn and resume |
| `BOITE_E2E_CODEX_CU=1` | `test/codex-computer-use.live.test.ts`, Windows and macOS: the ChatGPT app's [Codex Computer Use](desktop.md#codex-computer-use) lists apps, opens Calculator (Notepad on Windows), reads its state, clicks one button and stops; it acts on the real screen |
| `BOITE_E2E_PI=1` | `test/pi.live.test.ts`: turn and resume |
| `BOITE_E2E_INSTALLS=1` | `test/shipped-installs.live.test.ts`: pinned Codex/OpenCode downloads and versions |
| `BOITE_E2E_PLUGIN_INSTALL=1` | `test/plugins.install.live.test.ts`: native plugin install/version/uninstall |
| `BOITE_E2E_ANTIGRAVITY_INSTALL=1` | `test/antigravity.install.live.test.ts`: managed archive integrity and ACP initialization, without login |
| `BOITE_E2E_ANTIGRAVITY=1` | `test/antigravity.live.test.ts`: interactive sign-in and turn; requires a person |
| `BOITE_BENCH_CLAUDE=1` | Real Claude turn in `bun run bench` |
| `BOITE_BENCH_HOST_AGENTS=1` | Host agent update checks in `bench/idle-rss.ts` |

The focus guard tests use fake Win32 calls. Voice and local Whisper opt-ins are listed in [voice](voice.md#verification).

## Phone checks

`tests/e2e/mobile.test.ts` covers navigation, portrait/landscape, model sheets,
Back, retained drafts and visible messages in a headless fixture browser.
`tests/e2e/ui.test.ts` exercises a paired device on a temporary core, including
revocation, reconnect and offline shell. `packages/core/test/push.test.ts`
uses a substituted sender and does not prove external push delivery.

For a connected Android device, use an isolated echo core and
`adb -s SERIAL reverse tcp:7337 tcp:7337`, then its temporary pairing link at
`http://localhost:7337`. Localhost permits the service worker without a public
certificate. Remove the mapping with
`adb -s SERIAL reverse --remove tcp:7337`. Keyboard resizing, installation,
suspension and push delivery require device checks. External connections need
the trusted HTTPS origin described in [phone](phone.md).

## Benches

```sh
bun run bench               # comparison report in bench/results/<date>.md
bun run bench/idle-rss.ts    # bare Bun and core idle readings at 4.5 s and 75 s
bun run bench/agent-startup.ts --offline --runs 7 --delay-ms 150 --output /tmp/agent-startup.json
bun bench/heavy-journal.ts target/release/boite /tmp/heavy  # the data folder of a heavy user: 14,500 conversations, 10 GB, in a minute
bun bench/answers.ts /tmp/heavy target/release/boite        # what a person waits on it: every question, every write, 16 agents at work
bun bench/first-word.ts <boite> [<boite>]   # Enter to the first word, with the agents installed here and a scripted model
bun bench/send.ts <boite>[,<ui folder>]     # what the page shows from Enter to the end of an answer, frame by frame
bun bench/waits.ts <boite> [<boite>]        # what could go on without waiting: a remote, a letter, a crash, the copy of the files
```

A bench that starts a core measures the one that packages hold. When that is the
Rust core, `bun run stage:core` builds it first.

`first-word.ts` takes one core or two, which then take turns, and times each
step of a turn for a new conversation, the next message, a queued one, a stop
and eight at once. `--files 30000` has a large folder and `--busy 2` a machine
with no rest. `--data <folder>` starts from a copy of that data and `--skills 300`
gives the person that many, which is what a full year leaves behind.

`send.ts` has a real page and the test agent of the core, at a desk and on a
phone. It says when the person's own words are on screen, whether they move
after that, what the line under them says, and how long the page was held.
`--cpu 4` slows the page, `--rtt 150` puts it behind a slow link, `--shots` and
`--profile` keep what was on the screen and what the page's thread did.

All use fresh data. The agent-startup benchmark drives the TypeScript core, requires `--offline`, uses a
scripted native process and checks cleanup and attachment preservation. Its
directory and sparse-worktree samples measure synthetic startup, not provider
inference. See [performance](performance.md#preparing-the-first-prompt).
`--fresh-only` selects the first idle reading. Rerun before
quoting a performance figure and include its command and date.

## Architecture checks

`bun run check` includes `bun run check:architecture`; it reads imports with
Bun's transpiler and the `<script>` blocks of Svelte components with the UI's
own `svelte/compiler`, so a component's imports are edges of the graph and a
cycle through a component fails. `bun test scripts/architecture` covers
cycle detection, resolution, boundaries and source sizes. The roots it reads
are `ROOTS` in `scripts/architecture/inventory.ts`; a missing root fails rather
than narrowing the check. Runtime-import scope
and exclusions are documented in
[architecture](architecture.md#module-boundaries-and-complexity).

Production TypeScript, JavaScript, Svelte, Rust, Kotlin and Java files have a
900-line ceiling; tests, declarations and a Rust module's `tests.rs` do not
count. One file above it has an allowance in
`scripts/architecture/size-budget.json` that may only shrink:
`apps/android-server/termux/boite-server.ts`, the Termux controller. The package
and `install.sh` build one file of it and of the files beside it that it imports,
so it can split. For `crates/` the size is all this check
holds: clippy and the [house rules](rust.md#house-rules) hold the rest, a lower
number of lines included.

`--write-size-budget` lowers or removes allowances; it never raises them.
`--rebaseline-size-budget` can raise them for a reviewed integration of branches
written before the limits existed. Nothing is exempt.

`bun run audit:complexity --json` produces an advisory comparison for TypeScript,
JavaScript and Svelte scripts, excluding Rust. A high score requires review of
ownership and duplication, not an automatic split.

## UI spacing and motion

Pinned model quotas put a pin on Account limits and the Limits page. The card follows the open conversation's model provider,
including every matching Douane account, and offers four conversation corners
or a dock below the thread or mochi list. Drag the card from outside its buttons
to a corner or the sidebar; arrow keys move a focused card and Home docks it.
When the reading column leaves too little margin for the card, it docks
automatically without changing the saved corner. The dock reserves space above
the sidebar controls; the list keeps its own scroll. Where the sidebar is
unavailable, a narrow conversation reserves space below the messages instead
of covering them. Empty drafts keep a floating card so pinning does not shift
the welcome or composer. Pin and placement are device preferences under
`boite.pinned-quotas.v1`. Reads share the other quota views'
cache and events; only an owner refresh forces the providers to read again.

Use `app.css` tokens for colour, radii, spacing and motion, and mirror every
English string in all translations. Floating menus use `lib/floating.ts` and
the browser's top layer; phone controls use the shared sheets. Reduced motion
applies to panels, drawers, terminals and disclosures. Collapsed task controls
are inert. Settings pages use `--settings-width`, `--settings-padding` and
`settings-stack`; explanatory text belongs in `InfoTip`, with visible hints
reserved for current errors, counts or missing steps.

The terminal, the right panel and the sidebar make their room as they arrive,
on `--motion-duration` and `--motion-curve`: the terminal grows its slot, the panel and
the sidebar slide in from their window edge behind a negative margin that
shrinks to zero. The chat gives way over the whole movement instead of jumping
in one frame. The panel and the sidebar keep their final size while they
slide, so nothing inside them rewraps. Over the chat (under 981 px, or with too little room beside the list), the panel moves by a transform; floating,
it only fades out. A panel tab opened or picked after the panel is in fades
its surface in. Captures and pointer aims wait on `page.settleAnimations()`
from `tests/e2e/lib/cdp.ts`, which leaves out animations inside a folded
`content-visibility` section: Chrome never updates those, so their `finished`
promise stays pending. It also leaves out scroll-linked animations
(`animation-timeline: scroll()`), which never finish: a test that waits on
`document.getAnimations()` itself keeps only `a.timeline === document.timeline`.
A launched page that reads `hidden`, before the wait or during it, is brought
to front and the wait resumes within the same deadline: Chrome on the Windows
runner hides one after drag events at phone width, and a hidden page draws no
frame.

For text beside icons, put `ui-label` on the text leaf inside the flex or grid
row. The shared rule in `app.css` centres the font's cap height and alphabetic
baseline with `text-box`; it keeps padding for accents and descenders when a
label truncates. Use `ui-label-box` on padded badges or inline icon rows to
preserve their original line-height and centre the label. Trimming on the row
itself does not reach its flex items.
The existing line-height remains the fallback when a browser lacks `text-box`.
`bun test tests/e2e/text-alignment.test.ts` measures this alignment across the
eight reading fonts, desktop menus and phone controls.

A folded list opens on `FoldHeader`: chevron, optional glyph, label, then its
count at the end of the row through `fold-count`, never in parentheses inside
the label. Rows inside a fold start at `--fold-indent` so they line up under the
label. Other folds turn the shared `fold-caret` chevron, and a native
`<details>` uses `details.disclosure`.

### Window material

Windows offers acrylic from build 22523, mica from 22000 and solid on every
build. The control is hidden when solid is the only choice. An unsupported
stored choice becomes solid; the shell refuses unsupported material requests
by name. Browsers and other platforms keep an opaque document.

`apps/shell/src-tauri/src/material.rs` applies each material through the DWM
backdrop attribute, using the older mica attribute on early Windows 11 builds.
It reads back the system backdrop on builds that support it. `lib/glass.ts`
serializes native changes and applies transparency only after the latest
successful request. A refusal leaves the document opaque. The shell avoids
Tauri's material-clear path so changing to solid does not leave an accent
policy that prevents a later backdrop from drawing.

## Chat readability

Conversation text uses `--text-reading` and `--leading-reading`: 15 px with
24 px line spacing on desktop, 16 px on phones. Answers, sent prompts,
the composer, plans and delegated transcripts share these tokens. Headings
scale from 1.3 em to body size; code, tables and tool cards retain their
own sizes. `tests/e2e/readability.test.ts` checks both viewport widths.

Sending a prompt leaves 12% of the timeline height above it, bounded to
48-96 px. The response replaces the reserved space below it; resizing updates
both. `tests/e2e/chat-scroll.test.ts` checks desktop and phone.

Tool cards retain full input/output on expansion. Consecutive calls fold into a
count-based summary in first-seen kind order, including failures and denials with
a muted count. Failed edits do not count as successful changes. Expanding a
failed call shows its diagnostic above the full input and output. File changes
fold into the activity by default. One collapsed file summary collects successful
changes while the turn runs, deduplicates paths and opens their diffs on demand.
Appearance independently controls grouping and automatic change previews, per
device. Deferred inputs and diffs load only when a preview is opened; file summaries
reuse their arrays across text deltas. Codex exit codes determine command status;
output text and stderr do not. Answered questions expand read-only. Turn receipts
mean core acceptance and first assistant activity, not a protocol read receipt.
A prompt is drawn the moment it is sent, with both receipts off, and its box
empties at once: the store stages it until the core's own copy takes its place
in the same frame. A draft shows it while its thread is still being created. A
second prompt typed meanwhile waits in the queue and leaves by itself. A
refused prompt returns to an empty box, or to the head of a held queue when the
box already holds the next one. A sidebar card restores the last pull request
for its checkout after a reload or reconnect and rechecks it when due.
`tests/e2e/chat-delivery.test.ts` holds the core's answer back and captures the
pending prompt at desktop and phone widths.
Animations pause when hidden and respect reduced motion.

Replies use a neutral bubble, with sent prompts aligned to the right. Timestamps
stay visible; message actions appear on hover or keyboard focus and stay
available on touch screens. Phone bubbles use more of the conversation width.

Silent running phases show the work status without an empty reply bubble.
Streaming answers show completed Markdown blocks and the unfinished one as text,
preserving completed blocks across deltas. In the unfinished one, a block of code
is code from its first line, and a `code` span, bold or italics show as such once
their line closes them, so the words do not move when the paragraph ends
(`lib/draft-parts.ts`). Marks still open, and those only the whole block can tell,
stay as typed. Dots accompany actual answer text; active reasoning and tools show their own activity. Queued turns, disconnected
clients, blocking questions and finished turns do not show typing. The dots
pause on hidden pages and become static under reduced motion.
`tests/e2e/chat-context.test.ts` checks these transitions and phone layout.

Inline Markdown uses markdown-it with raw HTML disabled. Emphasis can wrap
links and code, nest, and use underscores. Link labels retain inline formatting;
balanced destinations, titles, escapes, entities and hard line breaks follow
CommonMark. Boite adds file and thread links after parsing that structure,
keeps formulas opaque, and turns remote images into links without fetching them.
Automatic paths keep underscores literal. Windows destinations identified by a
root or an unescaped separator preserve backslashes; other destinations retain
CommonMark escapes and entity decoding.
Block parsing and streaming boundaries remain in Boite's renderer.
`tests/e2e/markdown.test.ts` covers these formats at desktop and phone widths;
`tests/e2e/diagrams.test.ts` checks diagrams and formulas.

Received agent mail appears on the right with the user accent; sent agent mail
appears on the left with a neutral surface. Owner prompts keep the user style.
The letter's creation time shows its age in the app's language, updates every
minute while visible and exposes the exact date and time on hover.
`tests/e2e/collaboration-ui.test.ts` checks desktop and phone in both themes.

A turn reads as its answer. The calls, the reasoning, the compactions and the
short sentences between them wait behind "Worked for 51s" on the line under it
(`TurnFolds` in `lib/agent-turns.ts`), which opens them in place. A text of 400
characters or more, or one that lays something out, stays, and so do cards.
Outside a mochi's own thread, so do a call that made a page or a picture and,
with `groupChanges` off, each edit. A mochi's own thread shows of a running turn
the sentence it is on alone, and nothing of one it began by itself until it
ends. While the agent waits for
an answer, compacts or runs on a machine that is away, the line has no time to
say and reads "Show the steps". A drawn message then holds fewer parts than the core's: `wholePart`
and `drawnPart` map the indexes, and `revealPart` opens the fold for a search
or a link.

Anywhere else a turn at work leaves nothing out (`ShapedTimeline.work`). Each
run of steps between two sentences is one counted line, a lone step too, and the
turn's line lays every step flat (`shows` in `ToolGroup.svelte`). Under the last
sentence, `LiveWork.svelte` draws what `lib/live-work.ts` reads from the steps
since: the last thought on two lines, then the call that runs, or "Thinking"
while a thought is written. The step that ended last keeps that place until the
next begins, so the lines under it do not move. A word more of a thought changes
that thought's line alone, and nothing once its two lines are full. When the turn
ends it folds, unless the reader had scrolled up and has an answer of it on
screen (`keepOpen`): folded, the text they read would leave the page. Its steps
then show as they did while it worked, until its line is pressed (`stepsShown`).
A call on a row of its own is no step of the live lines: while it is the last
thing the turn did, only the thought stands under it.

Once open, calls and reasoning with no text between them fold into one line,
"Ran 6 commands" with the run's duration, that opens on its steps in order.
When every call of the run carries the agent's own `summary` (Claude's
`tool_use_summary`), the line reads those instead: "Read rules.md and data.txt
· Found N=2 with a prime search". While a step runs the line names it and its
clock ticks: a command reads as what the agent said it is for (the first line
of the call's `description`, Claude's Bash), else as its program and up to two
subcommand words ("Running gh repo create", `commandOf`), never the program
alone; a thought reads as the thought being written. A reasoning step reads
as its last bold heading (Codex) or the first sentence of its last paragraph
(Claude's summary, a raw chain of thought), and as "Thinking" while it has no
words (`thoughtTitle` in `lib/tool-groups.ts`; a live step keeps a
`ThoughtTitleScan` that reads only the lines each delta adds). Reasoning with no words that
took under a second is not drawn. The core
records each block's first appearance and the next part or message completion
for every driver, so durations survive a reload. Older and imported blocks
without timing metadata show no guessed duration.
`tests/e2e/readability.test.ts` and `tests/e2e/chat-delivery.test.ts` check
these lines and durations at both widths.

### Theme colours

Appearance stores light and dark palettes separately under
`boite.theme-colors.v1`. Presets, OLED and custom colours use the same validation
and prepaint script. Editing a main colour updates dependent colours; low
contrast offers a correction, while window transparency can affect the result.
Undo restores the preceding edit; Reset restores the active palette. Community
palette notices ship in `packages/ui/public/theme-licenses.txt`.

### Faces and zoom

Text and code faces are device preferences. Bundled variable fonts carry OFL
licences under `public/fonts`; only selected Unicode ranges load, and the
service worker precaches default faces. `lib/fonts.ts` and the boot script apply
both preferences before the first paint and preload the selected text face; the
code face loads when mono text first draws. System choices use installed
fonts. In the shell, `Ctrl+=`, `Ctrl+-` and `Ctrl+0` control WebView zoom from
50% to 200%, restored before the window appears. The wheel is the bindable
`zoom-wheel` command, off by default ([keybindings.md](keybindings.md)): with
no chord no listener is installed. Bound, say to `mod+wheel`, it walks the same
steps: the first delta of a turn steps at once, then one step per 100 px
or 3 lines, so a pinch's small deltas cannot run away. A window listener takes
the wheel before the terminal or a list scrolls, on the chord's exact
modifiers, cancellable only while they are down so that plain scrolling never
waits on the main thread; `App.svelte` reinstalls it whenever the chord
changes. A pinch is a Ctrl wheel with no key down, so it zooms only on a Ctrl
chord. A view marked `data-wheel-zoom` (the image viewer, a picture in the
file panel) keeps every wheel whatever the chord, and the edge scrollbars
leave alone a wheel the zoom takes. The panel browser has separate zoom; plain
browsers keep their native shortcut behavior.

The native window (`crates/app`) shows the same text at the same size. It
lays letters out as Blink does: advances to a fraction of a pixel, the optical
size, and `tnum` for a text that is only an amount (`theme/letters.rs`, called
by `Setter`). On Windows DirectWrite draws each letter in grey, to a quarter of
a pixel, and Skia's table for its colour sets its weight
(`theme/letters/directwrite.rs`, `curve.rs`); elsewhere egui draws it. That,
`tnum` and exact line distances are not in egui: `vendor/epaint` is its text
crate with these changes, marked "Boite", and a new version of egui needs them
again. `theme/own.rs` holds the font stacks of `tokens.css` for the System
choice and the terminal. `zoom.rs` is the zoom: the same steps, keys and wheel
chord, taken before anything else in the window sees them and kept as
`look.zoom` in `window.json`. A picture and the bar of a web page keep the
wheel or the keys for themselves (`zoom::Own`).

### Slow computers

There is no motion setting. `watchPace` (`lib/pace.ts`, started by
`App.svelte`) times the frames of the 2 seconds that follow an
`animationstart`. A measure whose median frame took more than 50 ms, under 20
frames a second, is slow; two slow measures in a row stamp
`<html data-motion='reduced'>` and end the watch. A measure that kept up
rests the watch for 10 seconds. A measure that crosses a hidden page, a
window at rest or a gap of more than a second is thrown away, and a driven
browser (`navigator.webdriver`) is never judged. Nothing is stored: the next
start measures afresh.

`styles/motion.css` gives the attribute the cuts of
`prefers-reduced-motion`: zero durations, no transitions and
`--loops: paused` for every endless animation (`render-cost.test.ts`).
`glides()` reads both, so scripted motion follows: the new conversation
background (`lib/backdrop/engine.ts`) draws one still frame. Unlike the
system setting, the stamp also stills the tour's scenes on their last frame
([onboarding](onboarding.md#the-screens)).

### File attachments

Desktop and paired devices can pick, paste or drop files. With
`features.chunkedUploads`, large files use `attachments.begin` and ordered
`attachments.append` calls over the same authenticated connection. Each
acknowledged slice holds at most 1 MiB. The receiving core reserves space
against other pending uploads and keeps 64 MiB free. Disconnect, timeout,
shutdown and `attachments.cancel` discard partial files. A final append
publishes the copy on that machine and returns an opaque `upload:<uuid>:<bytes>`
body, which the draft and journal retain. Only the core resolves it to a
path, checking the original name, MIME type and size. Completed copies stay
local when a thread moves. History falls back to a file-unavailable line.
Cancel can also remove an unreferenced completed file. The cleanup timer
reclaims copies older than ten minutes unless a message, answer, draft or
queue still references them. Triggers on `messages` keep the ids of messages
naming an upload in `message_uploads`, so that check reads a few rows. An
index on `messages` served it first: building it read every message at the
first start of the release, 199 s on a 25 GB journal, and each server update
rolled back at its 30 s health check. There is no cross-connection resume.

A turn accepts fifty attachments. Inline files weigh at most 5 MB each and
10 MB together. Incognito drafts and shared workers stay inline. Existing
threads pass their ID at the start of a transfer, and admission checks the
thread again before allowing a reference. On a core advertising
`features.attachmentUploads`, selected files upload before Send through
`attachments.upload`. Finished uploads replace the corresponding
`turns.start` attachment bytes with empty data and an `attachmentIds` entry;
the core resolves those connection-owned leases before validation and
journalling (`attachment-uploads.ts`). Send waits for one that is on its way:
the same bytes sent again would only come behind it. One that was refused
travels inline, as on older cores. Expired upload IDs retry with the original
bytes and the same input receipt. These uploads do not raise the per-file or
per-turn caps, and the client still rejects a frame above the 16 MB RPC limit
before send. The journal retains the original attachments; message reads
remain subject to their page budget.
PNG, JPEG, GIF and WebP use native image input. Other
files, including PDFs and archives, use `kind: 'file'` and host paths in the
prompt, and so does an image the provider's agent takes no block of: a GIF for
Antigravity, whose server reads PNG, JPEG and WebP only. Provider tools decide which formats they can read. Boite neither
extracts archives nor executes uploads.

Before those caps, the client brings an image to 2000 px on its long edge
(`IMAGE_MAX_EDGE`, `lib/image-prepare.ts`): JPEG at 0.85, or PNG when that is
lighter or the picture uses transparency. Claude's API refuses an image over
2000 px on either side once a request carries more than 20 images, which a
long thread of screenshots reaches. An image already within 2000 px and 512 KB
goes as it is, and a GIF or an SVG is never redrawn. HEIC and HEIF become JPEG where the
browser decodes them (Safari does); elsewhere they travel as a plain file. A
source over 50 MB is refused before decoding, since a phone's canvas would not
hold it. So twenty iPhone screenshots, 2 to 4 MB each as PNG, fit one turn at
around 400 KB each.

Fifty of them weigh about 26 MB prepared, and the 10 MB total cannot grow: the
user message travels in one `turns.start` frame and stays inline in the
journal, and Claude refuses a request body over 32 MB, history included. So
the composer fits the turn instead of refusing it (`lib/turn-fit.ts`). While
the turn is under budget nothing moves. Past it, the budget is shared out: an
image lighter than its share stays as it is, and each heavier one is encoded
again from the copy it arrived with, at the least loss that fits its share,
down a ladder of JPEG quality (0.75 to 0.35) and long edge (2000 to 1280 px).
It never goes under 1280 px, where a screenshot's text stops being readable;
past that floor the files that still do not fit are refused, by name, with the
usual total message. A GIF keeps its frames, a transparent picture tries PNG
first, and files count at their weight. Every way in goes through it: the
paperclip, pasted and dropped files and a question's answer files, pictures
pasted from another composer, and queued prompts taken back into the box. A
message brought back for editing or after a failed retry already fitted one
turn. Measured on 2026-10-28 with Bun's encoders
(`packages/ui/src/lib/turn-fit.test.ts`): 50 generated screenshots, 1170x2532
and 2560x1440 PNGs of 3.0 to 4.9 MB, went in as one 9.0 MB turn of 154 to
204 KB JPEGs, 1440 to 1600 px on their long edge.

A pasted text of more than 50,000 characters is a file too, `Pasted text.txt`
(`takeLongText`), as [a field that holds it](performance.md#a-long-prompt) answers
each key late.

None of this holds the box. A pasted, dropped or picked file shows at once as
a loading tile, a picture with its `[Image N]` at the caret, and the box keeps
taking keys while the file is read (`receiveFiles`, `lib/composer-attachments.ts`).
The reduction runs in a worker (`lib/image-prepare.worker.ts`, `OffscreenCanvas`)
and falls back to the page where a browser has neither. Files of one composer
settle in the order they came, each into its placeholder's place, its undo
steps included. Files settle as they are read while the turn stays under its
total; from the first that passes it, that file and the rest of its batch stay
loading until the turn is fitted once with them, and the pictures already in
take their lighter copies under the same tiles, in their undo steps too. A
placeholder is never saved, synced or uploaded; when a sync conflict moves the
words to a new draft, the file lands in that draft instead (`followRead`,
`lib/draft-attachments.ts`). Send pressed meanwhile waits on a spinner and goes
once every file is ready, in the box it was pressed in; typing on, or a sync
that swaps the box, cancels it. Send pressed while pictures pasted from
another composer are fitted waits for that fit too (`readyToSend`). A refused
file drops its tile and its reference, in the box and in its undo steps, and
says why. A file past the fifty, from the same drop or a later one, waits for
one of them to be refused, and is refused itself only once they are all read.

The Claude driver fits every prompt image to the same edge again before it
goes in (`drivers/claude/images.ts`, Bun's image codec, same format), because
an image can reach a prompt without passing the composer: a client that sends
it unreduced, a browser that could not decode it, or a message written under
the earlier 2048 px cap and replayed by a retry or a carried-over history.
The CLI forwards a prompt's images unchanged, while the images its own tools
read are fitted by the CLI to the model's limit. A GIF, or anything Bun cannot
decode, goes as it is. Tool images shown in the timeline
(`drivers/documents.ts`) never go back to the agent. An image block of a Claude
tool result is one of them (`toolResultOf` in `drivers/claude/mapping.ts`): the
card's output keeps only the result's text blocks, in order, so a history
carried into a new session, a handoff or a background compaction quotes no
base64.

An answer to a question with a free field takes the composer's files the same
way (`questions.answer` `attachments`); see [Providers](providers.md).

The core validates bytes and writes sanitized, content-addressed copies under
`<dataDir>/attachments/`. Copies survive resume and are currently not removed
by archive or project removal. A copy the core wrote or compared is not read
again while its size, mtime and inode stay the same; an agent's edit changes
them, and the next reference gets a fresh copy. A different size rejects the
old copy without reading its contents. Timeline cards download those copies. Composer
`[Image N]` references follow attachment order, preview inline and renumber after
removal. A tile opens its picture large above the box; a second click on the
tile, or a click on the large picture, puts it away. Copying or cutting a reference carries its picture
(`lib/composer-clipboard.ts`): pasted where those numbers name other pictures, on
any machine, the pictures join that prompt and the references take their numbers
there; pasted where every number still names the same picture, only the text goes in. A new image accepted during send
belongs to the next draft. Refused sends retain input, attachments and edits made
while sending.

Ctrl+Enter sends without leaving an existing thread, including when replacing
an edited message. From a new thread's draft, it sends and opens the next draft
in the same project with the same provider, account, model, effort and mode.

Undo in the composer is the app's, never the textarea's (`lib/composer-history.ts`):
Ctrl+Z, Ctrl+Y, Ctrl+Shift+Z and the context menu walk one history per draft or
thread, up to 200 steps, holding the text, its pictures, its page references and
the selection. Typing groups by word, pause and direction; deleting a selection,
paste, cut, a picture added or removed and every text the app writes are steps
of their own, so deleting everything and typing by mistake comes back in two
undos, pictures included. A sent prompt clears that history.

ArrowUp on an idle thread loads the recalled prompt's deferred attachments
before entering edit mode, like the message's Edit button. A late load cannot
replace a new draft, another recall or another visit. Submitting an edit
validates its current attachments and page references before rewinding history;
attachments deliberately removed from the recalled prompt stay removed.

Original file links in the local desktop thread may open through the system
application. A program link first shows its preview; only the preview's Open
button launches it, not its name.
The shell resolves symlinks, checks thread containment and rejects browsed-webview
callers. Remote cores, browsers and phones retain preview/download behavior.
Published snapshots from `boite attach` use the separate safe download/open rules
in [CLI](cli.md); they do not authorize executing an uploaded file.

File tickets and compressed view copies open without waiting for a FIFO writer
on POSIX, then check the opened handle's type. A ticket body truncated after its
size was checked errors instead of completing with fewer bytes than advertised.
Download names use RFC 8187 encoding for both file and byte tickets.

Inline text previews use the conversation's vertical scroll, including when
the pointer is over the file contents. Long lines scroll horizontally inside
the preview; Preview folds it again. `bun test tests/e2e/artifacts.test.ts`
checks wheel scrolling in both directions at desktop and phone widths and
writes `text-preview-scroll-desktop.png` and `text-preview-scroll-phone.png`
under `tests/e2e/.artifacts/`.

### File mentions

The composer's `@` menu ranks project-relative paths from `projects.files`.
`packages/core/src/files.ts` caches a walk for five seconds and caps it at
20,000 files. It always skips `.git`, `.boite` and `node_modules`, and reads
plain names from the root `.gitignore`. Globs, negations and nested patterns
are not interpreted, so some Git-ignored files can appear. Responses contain
at most 200 paths, defaulting to 50, and report whether the walk was capped.

The Rust core (`crates/core/src/find.rs`) has the list from git, up to 200,000
files, and walks only a folder that is in no repository. Before the first
letter it gives a project's last answer, and makes the next one meanwhile with
the list the letters are looked for in. In a repository of 50,000 files, on a
shared Linux runner, 4 processors, 2026-12-24, seven openings of each core in
turn, median (worst): the menu opens after 1 (1) ms, 67 (69) before, and the
first name typed is answered after 81 (90) ms, 36 (36) before, when the opening
had already waited for that list.

## README presentation

The README opens with the app logo, a one-line description and a nine-second
film shown by default: a `<picture>` element serves `boite-light.gif` or
`boite-dark.gif` after the reader's GitHub theme. Both films follow the same
actions: open the panel on its surfaces, show the two reviewer subagents, then
open the launch-page diff they checked. They keep the real timing of the clicks
and hold the diff for reading. Sample project data and recording controls never
enter a production build; no live providers run.

`scripts/readme/record.ts` starts an isolated Vite fixture, injects
`scripts/readme/fixture.ts` through a recording-only plugin and fills the frame
with `scripts/readme/stage.html`. The browser runs headless, muted and sandboxed.
The recorder refuses software rendering, checks page errors and fullscreen
bounds, captures desktop and 390-pixel phone views, and closes its own browser
and server on success or failure.

Install Playwright Core 1.63.0 in a separate tools directory and its recording
encoder with `playwright-core install ffmpeg`. Supply a Chrome executable and a
full FFmpeg build with H.264, VP8 decoding and GIF palette filters. `--angle`
picks Chrome's ANGLE backend: `gl-egl` by default, `vulkan` on a machine
without EGL:

```sh
bun scripts/readme/record.ts \
  --playwright /path/to/tools/node_modules/playwright-core/index.mjs \
  --browser /path/to/chrome \
  --ffmpeg /path/to/ffmpeg \
  --scratch /tmp/boite-readme-recording
```

The default output is `docs/media`: one 960-pixel GIF per theme, at 15 fps and
128 colors, each capped at 5 MiB. Each theme is one continuous browser
recording, with no scene acceleration or blending of separate captures. The
1280 by 800 H.264 MP4 each GIF is encoded from stays in the scratch directory.

`--inspect` runs the same flow in both themes without recording or encoding;
`--output` changes the delivery directory. Raw video, the MP4s, desktop and
phone captures, encoder logs and verification JSON stay in the scratch
directory. `--encode-only` reuses each theme's `capture-<theme>.json` and its
raw recording to regenerate the GIFs without a browser.

Check both GitHub themes and the phone README layout after changing the text or
media. Inspect the film and every capture before replacing committed media;
sample data must contain no personal information.
