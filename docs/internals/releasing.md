# Releasing

This guide owns release channels, artifact layout and signing. Run build
commands from the repository root. [Build from source](building.md) owns the
prerequisites of a build and where its files land; [development](development.md)
owns test commands; [portability](portability.md) records platform limits.

[CI and publication](ci.md) covers automated checks, draft releases, Docker
images and the daily nightly schedule.

## The order

Run the [development checks](development.md#checks-and-tests) and
`bun run check:translations` before packaging. Then:

```bash
bun run build:shell
bun run apps/shell/scripts/stage-sidecar.ts
bun run e2e
```

`build:shell` builds the UI, and the core through `stage:core`. The staging
command after it copies that existing core beside the newly built shell; it does
not compile again. The end-to-end suite refuses missing or stale artifacts.

## Which core is packed

`boite.core` in the root `package.json` names the core of every build. It says
`rust`, the program of `crates/` ([the Rust core](rust.md)): that is what the
desktop app, the server archives, the server image and Boite Server on Android
hold. The other word is `ts`, the core of `packages/core`, kept as the way back.
Going back is writing `ts` there, and taking the jobs `update` and `updated` out of
`release-candidate.yml`, which expect the Rust core. The scripts ask
`scripts/ci/core-kind.ts`; `apps/shell/src-tauri/build.rs` and the `core` stage
of the `Dockerfile` read the same word. The shell and the installers ask nobody:
they look at what lies beside them, so one shell starts either core.

What a build with the Rust core holds:

- The core is one program on every system, `boite-core`, with nothing beside it
  that it needs to run. `apps/shell/scripts/build-core.ts` builds `crates/cli`
  and puts it in `packages/core/dist`, and `tauri.bundle.rust.conf.json` takes
  the workers and the `core` directory of the TypeScript core out of the
  packages. The Windows installer removes those that an older Boite left.
- CI links the Linux programs in the `manylinux_2_28` images, with the runner's
  Rust, so that they start wherever glibc is 2.28 or newer. A build on your
  machine starts on a glibc like yours or newer. `androidCore()` links the
  phone's with the NDK that `ANDROID_NDK_HOME` names, for Android 7 and later.
- A release counts its journals from 1000 on (`journal_schema` in `latest.json`):
  1000 and the number of steps in `crates/core/src/store/steps.rs`. A Rust core is
  offered to every installed Boite, and a TypeScript one never to the data of a
  Rust one. So going back is for the next build, not for a machine that has the
  Rust core already.
- `server-release.json` in a server archive has the number of the host protocol
  (`host`): agents outlive an update to a release with the same one.
- `crate-licenses.txt`, among the files of the interface, has the licence of every
  crate in the program. `apps/shell/scripts/crate-licenses.ts` writes it, and
  stops the build at a licence that is not in its list.
- On Windows the program has the Visual C++ runtime in it, as a clean Windows has
  none. `build-core.ts` builds it so, and stops at a program that asks for one.
- The program carries no publisher's signature on Windows, so each new one pays
  the inspection at its first start that Bun's signed runtime does not. The
  process that holds the agents runs from a copy in the data folder, so that an
  installer can replace the program while they work.

[The build of the TypeScript core](#the-build-of-the-typescript-core) says what
`ts` changes.

## Which window is packed

The `window` input of `desktop.yml` names it. `web` is the shell of
`apps/shell`, which shows `packages/ui` in the web view of the system: a pull
request and a Release have it. `native` is `crates/app`, drawn without a page: the
nightly asks for it. Going back is `web` in `nightly.yml`.

`crates/app/package/bundle.ts` takes the arguments of `apps/shell/scripts/tauri.ts`
and hands them on as they are unless `BOITE_WINDOW` is `native`. Then it builds the
window with the release profile of the workspace and puts it where the bundler looks
for the shell, under the name `boite-shell`. The installer, the menu entry, the
icons, the identity and the data directory are therefore the same, and an update goes
from one window to the other and back.

- Windows: the installer brings no WebView2.
- Linux: the AppImage is made by the script itself, and the Debian package names the
  libraries of the window in the place of those of a web view.
- The core still serves `packages/ui`, to phones, to browsers and to other machines.
- The core of a nightly serves the native window too, as a page at `/window.html`
  ([the window as a page](rust.md#the-window-as-a-page)). Nothing leads there, and
  a Release has none.

## What each step produces

Linux CI also writes a signed `boite-server_<version>_<arch>.zip` for x64 and
ARM64, containing the core, the CLI shim, the UI and the release version.
`scripts/ci/server-bundle.ts` creates it and Tauri's signer signs the payload
with the desktop updater key and release version. Both stable and nightly
publication require those signatures, include the archives in the checksums,
and add separate server targets to `latest.json`. Docker images remain separate.
The same x64 job writes `boite-server_<version>_android.zip` for phones: the
core built for Android, the UI and the Termux controller, which runs on Bun's
Android build. It is signed and listed the same way, under the `android-aarch64-server`
target ([Android server](android-server.md#releases-and-updates)).

The nightly also attaches the signed native Android app
([Android app](android-native.md)), [the window on Android](rust.md#the-window-on-android),
which is on trial and may be missing, and Boite Server, the app that runs a core
on a phone, as `boite-server-android-<MAJOR.MINOR.PATCH>.apk`. That version
belongs to Boite Server, not to the release: `apps/android-server/VERSION`
holds `MAJOR.MINOR`, raised by hand, and the patch grows by one only when the
APK is rebuilt. A release with no change to it attaches the previous APK under
its original name ([Android server](android-server.md#publishing-the-app)).

- `build:ui` writes `packages/ui/dist`. That directory is what the core serves at
  `/`, with a `.br` and a `.gz` copy beside each text asset. The Tauri config
  runs it as its own before-build command, so a shell build never ships a UI
  older than the sources, then `apps/shell/scripts/stage-frontend.ts` copies it
  to `apps/shell/dist` without those compressed copies. That copy is the
  shell's `frontendDist`, embedded in the executable: the window never asks for
  the `.br` and `.gz` files, which took 2 MB of it. The installed `ui/`
  directory, which the core serves to phones, stays the complete dist.
- `stage:core` builds the core with `apps/shell/scripts/build-core.ts`, which
  writes `packages/core/dist/boite-core`, with `.exe` on Windows, then stages it:
  `apps/shell/scripts/stage-sidecar.ts` puts it and the two `boite` shims
  (`packages/core/shims`, see [cli.md](cli.md)) where the two things that run them
  look. The bundler wants `apps/shell/src-tauri/binaries/boite-core-<target triple>`,
  with `.exe` on Windows, for `bundle.externalBin`, and the shims in that same
  directory for the resource entries that land them beside the installed core. The
  end to end suite wants the same files beside
  `apps/shell/src-tauri/target/release/boite-shell`, with `.exe` on Windows, so the
  script copies there whenever that executable exists. On Windows it also builds
  `boite.exe` from `apps/shell/launcher`.
- `build:shell` runs the Tauri build with the bundle overlay and produces the
  NSIS installer on Windows, Debian and AppImage packages on Linux, or an
  application bundle and DMG on macOS. Build on the target OS and architecture;
  staging supports Windows x64 and Linux/macOS x64 and ARM64. On Apple Silicon,
  `BOITE_TARGET=x86_64-apple-darwin` builds the Intel core and bundle
  instead, as CI does.

A published shell is built with fat LTO over one codegen unit:
`desktop.yml` sets `CARGO_PROFILE_RELEASE_LTO=fat` and
`CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1` when `sign-updates` is on, and
neither otherwise. The core has the release profile of the root `Cargo.toml`
instead (fat LTO over two units, its own code for size), which `build-core.ts`
keeps these variables away from. `BOITE_CORE_PROFILE=quick` builds it in less
than half the time, for a package that nobody installs
([CI](ci.md#the-rust-core)). Local builds and pull requests of the shell keep
Cargo's release defaults, since that final step is serial
([CI](ci.md#build-cost)). Published
builds restore a Rust cache of their own, so only the shell crate pays for
LTO; thin LTO was measured again on 2026-12-04 and kept out for its size. `panic` stays `unwind`, which the update
commands' `catch_unwind` needs, and nothing is stripped: the Windows symbols
stay in the PDB beside the build, which a hang dump needs to name the frames.
To reproduce the shipped executable locally:

```powershell
$env:CARGO_PROFILE_RELEASE_LTO = 'fat'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
bun run --cwd apps/shell tauri build --no-bundle
```

Measured on 2026-10-17 with `bun run --cwd apps/shell tauri build --no-bundle`
on the same base:

| build | `boite-shell.exe` bytes | embedded `.br`/`.gz` names |
| --- | ---: | ---: |
| Cargo defaults, full `packages/ui/dist` | 20,631,552 | 246 |
| thin LTO, filtered UI | 17,369,088 | 0 |
| fat LTO, filtered UI | 16,665,088 | 0 |

The thin and fat rows were built with those variables (`thin` for the first).

The shell passes Tauri's resource directory to the core through `BOITE_UI_DIR`,
so the installed core can serve the phone UI from the macOS application bundle
and Linux package. An installed Boite needs no Bun: the core brings its own, once,
for a plugin that needs it ([network flows](network.md)).
[Build from source](building.md#linux) lists the Linux build packages. The
Debian package declares `xdg-utils` for opening links. The shell build wrapper
selects `patchelf` from PATH for linuxdeploy. On ARM64 it leaves the core as it
was linked, since an RPATH rewrite breaks the ELF load segments of the TypeScript
one (`patchelf-sidecar.sh`). It expects a core that needs glibc alone, and the Rust
one needs `libgcc_s.so.1` too: linuxdeploy then prints `unexpected dependency` and
goes on, with the program untouched. CI compares the packaged core with the original.
The AppImage bundler downloads AppRun and linuxdeploy from GitHub releases on
every run. CI retries the bundle up to three times when that download answers a
5xx (a 500 failed the 2026-10-14 nightly); any other bundling error fails at once.

Portable CI runs `scripts/ci/desktop-smoke.ts` against the Debian package,
mounted AppImage and macOS application bundle. The AppImage smoke closes the
shell, checks the PWA, CLI and journal search, then reopens it and checks that
the shell adopted the original core. The AppImage deploys the core, the
CLI and the PWA to a versioned directory under its data directory so those files
survive the end of the mount. Signing, notarization and testing
on older operating systems remain release prerequisites; a local unsigned
bundle is not a notarized download. Native notifications and Windows process
guards are not implemented on Linux or macOS.
The [architecture](architecture.md#closing-and-restart) describes resident-core
shutdown. Installed smoke tests use a temporary home, run outside the checkout
without Bun on PATH, and verify an echo turn executing `boite where`.
[Platform readiness](portability.md) separates that coverage from native webview,
notification, provider-login and older-OS checks.

`scripts/ci/desktop-upgrade.ts` takes two packages of one kind, the last release
and a new one, on a machine of a workflow. It installs the first, has a life in it
(conversations, a mochi, a paired device, a secret, a turn at work), updates it to
the second as the shell's updater does, updates that one over itself and goes back,
unless the second gave the journal a form that the first refuses.
After each step everything is there and works, and no process of the old core is
left. Every [release candidate](#the-release-candidate) runs it on the seven packages
that update themselves. It does not check the signature of the update.

Three more do this for a server, from the last release to a new one, to a newer one
and back, each on a machine of a workflow and by the words of its page:
`scripts/ci/server-upgrade.ts` for the systemd service (by the button, by
`boite server update` and by hand, with a restart of the machine, a power cut at
several moments, updates that fail, a disk that is full, two machines of one group),
`server-upgrade-docker.ts` for `compose.yaml` and `server-upgrade-termux.ts` for a
phone's Termux, in the container its makers publish. The first and the last answer in
the name of GitHub with releases they sign themselves: before their archives are
built, `bun scripts/ci/server-upgrade-feed.ts key <file>...` puts that key in the
files that name the one of Boite. No workflow runs them yet.

`scripts/ci/desktop-doors.ts --from <package> --to <package>` runs two versions of
the app side by side on such a machine, each with folders of its own, and opens
every door between the window, its core and its agents: the app is closed with an
agent at work, its core is killed three times or stops answering, a script of the
core before stays there, the disk is full, files are saved, an agent opens the
browser. It prints what each app did and marks each thing they do not do alike,
which somebody reads: some are meant. `--only quit,killed` takes some of the doors
(`scripts/ci/desktop-doors-list.ts`), `--older <package>` adds an app of the version
before, whose core is at work when the other opens, and `--pictures <folder>` keeps
the window. It drives the page on Windows and Linux; on macOS nothing drives the
page of a release, so the doors that need it say so. No workflow runs it.

macOS requires 13.0 or newer. The bundle still has the JIT entitlements of the
[compiled Bun runtime](https://bun.sh/docs/bundler/executables), for a build with
the TypeScript core. CI starts an ad-hoc signed bundle when Developer ID/notarization credentials are absent.

A shell executable with no installer, for a quick look at the window:
[the build](building.md#the-build).

## The bundle overlay

`apps/shell/src-tauri/tauri.conf.json` is the base config without a sidecar.
`tauri.bundle.conf.json` adds `bundle.externalBin` and the resource map for the
core, CLI shims and built UI. The base can build before the core;
distributable builds use the overlay. It lists the workers of the TypeScript core
too: `apps/shell/scripts/tauri.ts` adds `tauri.bundle.rust.conf.json` last, which
takes them out when the Rust core is packed. In between it adds, on Linux,
`tauri.bundle.linux.conf.json`, whose `externalBin` lists the `boite-launch` of the
TypeScript core, and on Windows `tauri.bundle.windows.conf.json`, with `boite.exe`
and that core's `core/` directory.

```json
{
  "bundle": {
    "externalBin": ["binaries/boite-core"],
    "resources": {
      "binaries/jobs-worker.js": "jobs-worker.js",
      "binaries/guard-worker.js": "guard-worker.js",
      "binaries/artifact-retention-worker.js": "artifact-retention-worker.js",
      "binaries/boite": "boite",
      "binaries/boite.cmd": "boite.cmd",
      "../../../packages/ui/dist": "ui"
    }
  }
}
```

CLI `--config` paths resolve from `apps/shell`, while paths inside the configs
resolve from `src-tauri`. A directory resource preserves its tree under the
mapped name, giving `ui/index.html`; a glob would flatten it.

## The build of the TypeScript core

`bun run core`, the core suite and a build with `ts` in `boite.core` use it
([the TypeScript core](development.md#the-typescript-core)).

- `build:core` cleans and writes `packages/core/dist`: `main.js`, `jobs-worker.js`,
  `guard-worker.js`, `artifact-retention-worker.js`, and hashed chunks for the main module and lazy drivers.
  Keep every emitted file together when distributing this bundle. Lazy imports
  keep the SDKs off the start path. `bun run core` and the shell both prefer this
  bundle over the sources when it is there.
  `packages/core/bin/build.ts` runs it and passes the build's kind and its
  features as `--define` flags, read from the version in the core's
  `package.json`, as `vite.config.ts` does for the UI and `bin/compile.ts` for
  the compiled core: a Release bundle holds no code of a feature tagged
  `nightly` or `dev`, the Contacts' core side aside
  ([out of the build](experiments.md#out-of-the-build)).
- `build:core:exe` compiles `packages/core/dist/boite-core`, with `.exe` on Windows. On x64 it embeds
  Bun's baseline runtime, which needs no AVX2. That runtime, and the other
  architecture's in a cross build, is not the running Bun, and `bun build
  --target` would fetch it from npm with no deadline. `packages/core/bin/bun-runtime.ts`
  fetches it instead from the release of the running Bun, failing after 30 s
  without data or 300 s in all, checks it against `SHASUMS256.txt`, keeps it under
  `node_modules/.cache/boite-bun-runtime/<target>-v<version>` with the SHA-256
  of the unpacked runtime, rechecked at each use (a copy that differs is fetched
  again), and `compile.ts` passes it with `--compile-executable-path`; the compile itself
  stops after 10 minutes. The jobs and guard workers remain
  JavaScript files beside the core. `artifact-retention-worker.ts` is also a
  compile entry point, so standalone signed server archives embed it and need
  no separate retention worker file. Shell staging still ships all three
  emitted worker files beside the sidecar.
- On Windows the installed sidecar is not that executable. It is Bun's baseline
  runtime of the version the build ran under, copied as `boite-core.exe`, with every file of the bundle
  but the workers in a `core` directory beside it, and the shell starts it as
  `boite-core.exe core/main.js`. The baseline build runs on x64 CPUs without
  AVX2, where the default one stops at its first instruction. `stage-sidecar.ts`
  downloads it once from the Bun release, checks the archive against the
  release's `SHASUMS256.txt` and keeps it under `node_modules/.cache`, so the
  first staging needs the network. The runtime carries its publisher's signature;
  the [2026-09-19 Windows comparison](../../bench/results/2026-09-29-resources.md#runtime-and-bundle-measurements-2026-09-19-to-2026-09-29)
  recorded about 650 ms of additional startup inspection for an unsigned core.
  Because the checksum comes from the same release, staging also verifies the
  signature: `stage-sidecar.ts` refuses a
  runtime whose signature is not valid or whose signer is not Bun's publisher
  (`O=Codeblog CORP`, `apps/shell/scripts/runtime-signature.ts`). It checks the
  cached copy again at every staging and downloads it again when that copy
  fails. It also refuses a Bun other than the `packageManager` pin, as do
  `packages/core/bin/compile.ts` and `build:core:linux`, since each ships the
  Bun it runs under. `BOITE_ALLOW_BUN_MISMATCH=1` allows another one for a build
  that is not shipped. `apps/shell/scripts/tauri.ts` adds
  `tauri.bundle.windows.conf.json`, which names the `core` directory as a
  resource, to any Windows build that passes the bundle overlay.
- With `ts`, `stage:core` runs `build:core` alone on Windows, where the sidecar is
  the runtime, and `build:core:exe` elsewhere. It stages the workers beside the
  sidecar, and on Linux `boite-launch`, which `compile.ts` builds beside the core,
  as `binaries/boite-launch-<target triple>` and beside the shell, mode 755: that
  core looks for its launcher only beside its own executable. The Windows shell
  refuses a sidecar of that core that misses a worker, and names the file.
- Installed on Windows, that core has `core/` beside it (`main.js` and its lazy
  chunks), `jobs-worker.js`, without which the trace reports `poll` instead of
  `events`, `guard-worker.js`, the focus guard and the audio mute, and
  `artifact-retention-worker.js`, the journal's reader. `boite-core.exe` is then
  Bun: a subcommand goes after the bundle, as in
  `boite-core.exe core\main.js pair --owner`.

## Channels

Boite and Boite Nightly are update tracks of the same installed application.
They share `com.boite.two`, the Boite installer name and the `boite2` data
directory. Nightly uses `icons-nightly/`, the white mark on violet and magenta, and
displays boite (de nuit) in the window title and tray. The in-app channel selector downloads the selected
track, including an older stable version when leaving nightly.
[Desktop updates](updates.md) covers restart behavior and data compatibility.

A Release carries a plain version (`2.0.0`); a Nightly and a build from source
carry a prerelease one (`2.0.0-nightly.20261111.1`, `2.0.0-beta.1`). That is
what separates them at run time: [experiments](experiments.md) do not exist in
a Release, in the app or in the core, and nothing else has to be set when a
version is cut.

For each new commit, `scripts/ci/nightly.ts` takes the higher of the version
in the root manifest without its prerelease suffix and the minor after the
highest published stable release. For example, publishing 2.1.0 moves new
nightlies to 2.2.0. Patches on `release/2.1` leave them there. A retry keeps
the tag already reserved for its commit. Local builds keep the manifest
version until the next development version bump.

A nightly that GitHub fails to run has its failed jobs rerun automatically,
twice at most, when every one of them either got no hosted runner or failed on
a dependency download a registry refused with 429. A failing build or test
step, an ordinary cancel and a dry run are never rerun
([boite (de nuit)](ci.md#boite-de-nuit)). A nightly still failed after that is
not published, and the next night builds its commit again.

Boite Dev remains a separate development install. It uses `com.boite.two.dev`,
the product name Boite Dev and `boite2-dev`, with no automatic app updates.

The build commands:

```bash
bun run build:shell         # Boite, com.boite.two, boite2
bun run build:shell:nightly # nightly overlay; CI stamps the nightly version
bun run build:shell:dev     # Boite Dev, com.boite.two.dev, boite2-dev
```

The dev build passes a second overlay, `apps/shell/src-tauri/tauri.dev.conf.json`,
after the bundle one. The Tauri CLI takes `--config` more than once and merges
in the order given, so the dev overlay carries only what differs: the product
name, the identifier, the main binary name and `bundle.icon` pointing at
`icons/`, the black mark on white. The release uses `icons-dev/`, the white
mark on black. These asset directory names are historical. Two identifiers
mean two NSIS product codes, so the second installer installs beside the first
instead of over it.

Boite Dev's window is `boite-dev-shell.exe` (`mainBinaryName`), Boite's stays
`boite-shell.exe`. Tauri renames the executable Cargo built (`boite-shell`)
before bundling, so after `build:shell:dev` the Cargo target holds
`boite-dev-shell.exe` and no `boite-shell.exe`: the end to end suite and
`stage:core` never pick up a Dev shell. The installers close only the shell
running from their own directory (see [Desktop updates](updates.md)), and a Boite Dev
installed before the rename is updated in place: its `boite-shell.exe` is
closed and deleted, and its links and login entry move to the new file.

The shell derives its channel from the identifier's `.dev` suffix and passes
`--channel dev` to its core. Shell and core must select the same directory:
otherwise a development shell can adopt a stable core and journal. Stable and
nightly share the regular WebView2 profile; Boite Dev has its own. Core adoption
and version/hash checks belong to the [architecture](architecture.md).

### Nightly retention

Once a nightly is published and the feed names it, the workflow deletes every
published nightly release past the newest 30 (`scripts/ci/prune-nightlies.ts`).
Stable releases, drafts and every tag stay. A v2.0.0 server looks for its
update on GitHub's first page of 100 releases and refuses an answer past 4 MB.
A nightly lists 26 assets, about 60 KB, so on 2026-12-14 that page reached
5.5 MB and those servers could no longer check. With 30 nightlies it stays
near 2 MB. Later cores, the desktop and the changelog read the channel feed or
page through the listing, and need no older nightly release.

## The release candidate

A stable release runs in two workflows, so that starting it costs no build.
Every push to a `release/<x.y>` branch starts `release-candidate.yml` on its
commit at once:

- `version` checks the version files (`scripts/ci/release-version.ts`) and
  requires every UI sentence in every language.
- `verify` runs the whole of `ci.yml` on that exact tree, every suite on every
  platform with `sign-updates` on: the Release feature cut of
  `scripts/ci/feature-cut.ts` on what was packaged, and the desktop packages
  built with the shipped profile, signed and notarized.
- `update` installs the Release below this one as it is published, on a machine
  for each package that updates itself, and updates it to this candidate with
  `scripts/ci/desktop-upgrade.ts`: conversations, mochis, secrets and paired
  devices stay, and a turn at work is taken up. One that fails, or does not run,
  holds the Release back. No nightly runs it. A final version starts from the last
  final one, never from its own betas. The updater's own download is not tried:
  `version` checks that the apps of that Release trust the key of this one, and only
  Linux, where the window shows, asks the new app whether its updater works.
- `image` tests the two server images and pushes them by digest only.

Its packages and digests stay 30 days. A newer push to the branch cancels the
candidate still running: only the branch head is a candidate.

`release.yml`, dispatched on the branch or started by the `v<version>` tag,
then drafts from that run in one job. `scripts/ci/commit-ci.ts`, with
`COMMIT_CI_SCOPE=release`, accepts a `release-candidate.yml` run of the exact
commit that is not a dry run, was pushed to a `release/` branch or
dispatched, and started less than 29 days ago, so its files are still kept.
It waits for one still running, reruns a failed one's failed jobs once, and
fails when that rerun fails, when the candidate was cancelled, or when none
exists after ten minutes. The job then downloads that run's packages and
digests, checks the run is still the attempt the gate passed (a rerun started
meanwhile could have replaced some files), generates the notes, `latest.json`
and `SHA256SUMS.txt`, records the candidate run in `server-images.json` and creates the draft, which
stays a draft until the owner publishes it. Nothing is built or tested again:
the files drafted are the files the candidate tested.

A release started 29 days or more after its candidate finds no candidate:
push the branch again or dispatch `release-candidate.yml` on it. A
commit that was never pushed to a release branch has no candidate either; the
same dispatch makes one. A nightly is never one: its version, icons and
Nightly features differ ([experiments](experiments.md)).

Dispatching `release.yml` with `dry-run` does everything but the draft, prints
the checksums and notes in the job summary, and accepts a candidate's dry run
too, which builds with throwaway keys and pushes no image. Both are how to
test or time a release without publishing anything.

## Signed update artifacts

Release and nightly callers enable `BOITE_SIGN_UPDATES=1` and provide
`TAURI_SIGNING_PRIVATE_KEY` through the CI secret. The Tauri wrapper adds
`tauri.updater.conf.json`, which enables `createUpdaterArtifacts`, and refuses
signing without a key. Normal local builds and the Windows PR build remain
unsigned. The Linux and macOS CI builds always sign: a PR or main push uses a
throwaway key generated on the runner, so every run proves the payloads and
signatures a release will need; only release callers use the real key.

The public verification key is in `tauri.conf.json`. Keep the matching private
key backed up outside the repository: replacing the public key strands clients
that only trust the old one. No private key belongs in an artifact or Git.

The Windows build uploads the installer and its `.sig`. Each Linux and macOS
runner collects its packages with `scripts/ci/desktop-bundles.ts` into a
`desktop-bundle-<platform>` artifact, such as `desktop-bundle-macos-x64`: the
.deb and AppImage with their `.sig` on Linux, the DMG and the updater archive
`Boite.app.tar.gz` with its `.sig` on macOS. That archive has the same name on both Mac architectures, so the script
renames it after the DMG beside it (`Boite_<version>_aarch64.app.tar.gz`). It
fails the runner when a payload or a signature is missing or when a file of
another architecture is present. Each runner that signs, Windows and the servers
included, refuses a signature that is not of the file beside it
or not of the key that the apps trust (`scripts/ci/updater-signature.ts`), before
anything is uploaded; an unpublished build checks with its throwaway key.
Publication gathers every artifact, and
`scripts/ci/updater-manifest.ts` creates `latest.json` with the exact version,
publication date, release notes, and one signature and immutable release
download URL per updater target. It requires all nine targets: Windows x64,
two macOS architectures, Linux .deb/AppImage on both architectures, and two
standalone Linux server archives. Unknown release files are refused. DMGs are
manual downloads. `SHA256SUMS.txt` covers desktop/server payloads; stable
publication also includes tested-image provenance metadata. Stable releases
remain drafts until reviewed; nightlies publish automatically. The desktop
updater excludes drafts and unsigned older releases.
A nightly dispatched with `draft` is built and signed like any other but stays
a draft: the nightly feed and the `nightly` image tag do not move, so no app or
server is offered it. Dispatching the nightly again on the same commit without
`draft` publishes that draft.
After publication, `scripts/ci/desktop-feed.ts` advances the appropriate
`desktop-feed-stable` or `desktop-feed-nightly` branch. Each branch serves a
small `latest.json` index with the release tag. The workflow requires a
published release with a manifest and leaves the index at the newer version
when an earlier release job finishes later.

Docker publication reuses the tested image digests. Their builds read the
dependency layers main cached and write no cache themselves
([build cost](ci.md#build-cost)). Version tags identify the
release; the shared `sha-<full commit>` alias can change between stable and
nightly builds of the same source. Use a version tag or digest to pin a build.
Stable `latest` promotion runs separately under a repository-wide concurrency
group and rechecks GitHub's current stable release before writing the alias.

These are Tauri updater signatures, not Windows Authenticode signatures or
Apple Developer ID signatures.

A release or nightly signs the macOS application with a Developer ID and
notarizes it when six repository secrets are set: `APPLE_CERTIFICATE` (the
Developer ID Application `.p12`, base64), `APPLE_CERTIFICATE_PASSWORD`,
`APPLE_SIGNING_IDENTITY`, and the App Store Connect API key used for
notarization, `APPLE_API_ISSUER`, `APPLE_API_KEY_ID` and
`APPLE_API_PRIVATE_KEY` (the `.p8` contents). The CI then checks the stapled
ticket and Gatekeeper's verdict on the bundle. Without all six, and on every
pull request, the bundle is signed ad hoc and Gatekeeper asks once before the
first start ([installation notes](portability.md#installing-a-release)). Developer ID signing and notarization need the Apple
Developer Program. Linux
packages are built on Ubuntu 22.04, whose glibc 2.35 is the oldest a user can
run them on.

## What the installer holds

The bundle target is NSIS, the identifier is `com.boite.two` and the product
name is `Boite`. The install is per user and asks for no elevation.
`%LOCALAPPDATA%\Boite` ends up holding:

- `boite-shell.exe`, the window and the tray icon (`boite-dev-shell.exe` in
  `%LOCALAPPDATA%\Boite Dev`).
- `boite-core.exe`, the core. It takes the subcommands of `boite` too, as in
  `boite-core.exe pair --owner`.
- `boite` and `boite.cmd`, the CLI shims the core puts on an agent's PATH; each
  invokes the adjacent core's CLI entry ([cli.md](cli.md)).
- `boite.exe`, the same CLI without cmd.exe, which Windows finds first; built
  from `apps/shell/launcher` by `stage-sidecar.ts`. Once the core has stopped,
  the installer moves aside a copy an agent's command still holds.
- `ui/`, the same build a phone gets over the pairing link.

`ui/` holds only the current build, and so does the `core/` of a TypeScript core.
Their file names carry a hash, and the template only copies files and deletes the
ones a build lists, so each update used to leave the previous build's chunks beside the new ones and an
uninstall left them all: an install updated since 2026-09-28 held 3,614 files
and 243 MB, about 108 MB of them stale. Once the core of that install has
stopped, the installer hook moves both directories aside to `core.previous` and
`ui.previous` before the copy, deletes them when the install completes and puts
them back when it fails (a full disk halfway through), so the previous core
still finds its files (`windows/hooks.nsh`). An install of the Rust core over a
TypeScript one leaves no `core/` and deletes its workers. The uninstall hook
removes both directories, once before the template's deletions and once after, since
`RMDir /r` skips a file still held open without failing; what is still held
then goes at the next restart where Windows allows it. Nothing else in the
install directory is touched.

The installer packs with zlib, not Tauri's default LZMA. Measured with the
TypeScript core, it is 70 MB rather than 55 MB, and it writes the files in 2.3
seconds rather than 5.2, which is time an in-app update spends with no window
([app update restart](performance.md#app-update-restart)).

The identifier is fresh, so Boite installs beside Boite Legacy rather than over
it. To see the exact file list a build produced, read
`apps/shell/src-tauri/target/release/nsis/x64/installer.nsi` before installing
anything: it names every file and where it goes.

## How the shell finds a core

[Architecture](architecture.md#the-core-is-the-host-the-shell-is-a-client)
owns core adoption and residency; [portability](portability.md) records shutdown
limits. [Desktop updates](updates.md#download-and-restart) owns installer
admission, running-core replacement and shortcut preservation.

Core lookup order:

1. `BOITE_CORE_COMMAND`, split on whitespace. This is the override the tests and
   the bench use.
2. `boite-core`, `boite-core.exe` on Windows, beside the shell executable. This is
   the installed case, and it is also what the end to end suite drives, which is why
   a stale staged core is refused rather than tolerated. When `core/main.js` is
   beside it too, the program is Bun and that file is its script: the TypeScript
   core on Windows. A shell that packs the Rust core passes over such a file: an
   update could not delete it because something held it open.
3. `target/debug/boite`, then `target/release/boite`, when a repository root is
   found above the executable. A shell built with `ts` in `boite.core` takes
   `packages/core/dist/main.js` through bun instead, then
   `packages/core/src/main.ts`.

## Installed-shell diagnostics

Close exits the shell by default; General settings can keep it in the tray.
`<dataDir>/shell-settings.json` stores that choice. `<dataDir>/app-choices.json`
is a copy of what the person chose in the interface and of the texts not sent
yet, for a window that cannot read the web view's storage
(`packages/ui/src/lib/choices-file.ts` lists the keys). On Linux the tray icon
counts only when something draws it: a StatusNotifier host registered with the
session bus's watcher, or an XEmbed system tray (`src/platform/tray_host.rs`).
With neither, Close quits and a login start shows the window. Tray Quit always exits; Show
restores the main window. Hover/click opens a quota popup that polls only while
visible and is destroyed 45 seconds after hiding. Hidden/minimized Windows
pages and browser panels stop painting and see `document.hidden`.

General settings can also start the shell at login with `--autostart`: a
quoted `Run` value named after the product under
`HKCU\Software\Microsoft\Windows\CurrentVersion\Run`, an XDG
`<identifier>.desktop` (the `$APPIMAGE` file for an AppImage) or a LaunchAgent
`<identifier>.plist`. That start runs the core and keeps the window in the tray,
and the program in front keeps the keys: a window built with the focus takes
them on Windows even while it is not shown, so this one is built without and its
page gets them the first time it shows (`bench/shown-windows.ts` watches both).
With no tray, or after an update restart, the window shows. On Windows the
installer restarts the shell with its old arguments, `--autostart` included,
and adds `--after-update`, which shows the window. The switch reads
off when the entry names another executable or Task Manager disabled it, and
switching it on rewrites both. The NSIS uninstaller deletes the `Run` value;
updates keep it. Hidden test shells refuse to change it
(`src/autostart.rs`, `src/platform/login.rs`).

`shell.lock` permits one shell per data directory. A second launch uses the
loopback port/token in `shell-wake` to show the existing window. Hidden test
shells never request it. Setup failures and panics go to `shell-error.log`;
visible setup failures name that file in a dialog. Missing WebView2 uses Tauri's
dialog. A tray-creation failure leaves a usable window that exits on Close.

The shell also writes `logs/shell.0.ndjson` to `shell.3.ndjson` under the data
directory, 1 MiB each, in the core's record format with `origin: "shell"`
(`src/shell_log.rs`). A background thread does the writing from a queue of 1024
records; a full queue drops records and the next line counts them. Records
cover startup phases with their duration, the OS build and WebView version,
core attach, spawn, readiness, exits and restarts, window and tray actions,
updater steps, panics and, on Windows, WebView2 `ProcessFailed` events. A
command that holds the main thread over 250 ms is a `debug` line, over 2 s a
`warn`. A watchdog posts a no-op to the main thread every second while the window
is in front or a hang episode is open, and every 10 s while it is behind another
program, minimized or hidden in the tray (`src/watchdog.rs`). When 5 s pass without an answer it writes one
`shell.main-thread.blocked` error naming the running command or the last
window event, plus `IsHungAppWindow` on Windows and the main thread's id. While
the thread stays blocked it writes `shell.main-thread.still-blocked` errors at
30 s, 2 min, 10 min and then every 30 min, with `blockedMs` counted from the
episode's start and the same fields, so a shell Windows kills at shutdown still
leaves how long it hung. On Windows each of these lines also lists the
processes that own windows inside the main window (WebView2's browser process
hosts the page there) and whether each one is hung: `foreignProcesses`,
`foreignWindows`, `foreignHungWindows`. The first still-blocked line with the
window reported hung starts a minidump of the shell, written from a thread of
its own as `logs/shell-hang-<UTC time>.dmp` (thread info, handles, unloaded
modules); the line names it in `dumpPath`, and `shell.main-thread.dumped` or
`shell.main-thread.dump-failed` follows. One dump per run, and the two newest
are kept. The stack of `mainThreadId` needs the PDB of the same build to show names.
When the thread answers, one `shell.main-thread.recovered` warning gives the
total blocked time.

Resident cores append to `core-output.log`, truncated at startup above 8 MiB.
`BOITE_CORE_RESIDENT=0` makes a Windows shell own its core through a
`KILL_ON_JOB_CLOSE` Job Object. POSIX gives its owned core three seconds for
SIGTERM before forcing exit. [Updates](updates.md) owns the installer hooks
that close the shell before replacing its running core.

## Icons

The app icon source is `packages/ui/public/icons/icon.svg`. The light shell
icon set and the two PWA pngs are rendered from it, the first through the Tauri CLI's
own icon command from `apps/shell`. The UI's own
copy of the mark is a Svelte component using `currentColor`.

The native window takes its icon and its name from the same folders, by the version
it was built with: `crates/app/build.rs` for the file Windows shows,
`crates/app/src/desk/brand.rs` for the window and the icon beside the clock.

The release uses the inverted `packages/ui/public/icons/icon-dev.svg`, rendered
into its own directory. Remove the Android/iOS outputs of the icon command,
as for the light set:

```bash
bun run --cwd apps/shell tauri icon ../../packages/ui/public/icons/icon-dev.svg -o src-tauri/icons-dev
```

Nightly keeps the white mark on a ground lit from below, near-black violet at
the top fading to magenta, with a faint halo around the mark.
`packages/ui/public/icons/icon-nightly.svg` renders into `src-tauri/icons-nightly`
with the same command and the same cleanup.

## Version numbers

The version lives in the root `package.json`, each workspace package,
`apps/shell/src-tauri/Cargo.toml` and `apps/shell/src-tauri/tauri.conf.json`.
Update them together and refresh the package entry in
`apps/shell/src-tauri/Cargo.lock` in the same release commit.

The core says the version of the root `package.json`: `build-core.ts` hands it to
Cargo as `BOITE_VERSION`. The one in the root `Cargo.toml` is that of a core built
with `cargo` alone, and no release reads it.

## Before handing a build to anyone

Run `bun run e2e` with the staged build in place, not on the bare core alone: it
is the only thing that drives the real shell executable over its debugging port,
hidden.
Then run `bun run bench` and `bun run bench/idle-rss.ts` fresh, so the resource
figures in the release notes come from the build being released and carry its
date. The idle bench reports two points for each process: `fresh`, 4.5 s after
the spawn, and `steady`, 75 s after it, once the first automatic update check
has run. Quote both, with the working set, private bytes and thread count it
prints. The bench starts its cores with `BOITE_HOST_AGENTS=0`, so by default
the check finds no provider and the steady point measures an empty check. For
the notes, a person runs it with `BOITE_BENCH_HOST_AGENTS=1`, so the update
check reads the providers installed on the machine as a user's core would, and
says which providers those were. An agent never sets it: the check runs each
agent's `--version`, and an agent's own updater can open a console window.

## Release notes

Set the repository Actions secret `ANTHROPIC_API_KEY` to enable English
notes. The optional variable `BOITE_NOTES_MODEL` selects the Messages API
model. The default is `claude-opus-5-5` with high effort. Other models use
their own effort defaults. A changed Nightly on main and a candidate on a
release branch each prepare the note once before packaging. Dry runs send
nothing. Only that step receives the key. The tag selects the audience.
Release notes exclude experiments. Nightly notes can describe experiments
available in that build, but exclude Dev-only work. The script checks
subjects, headings and individual changes against the feature stages and
English names in that checkout. The model also gets the channel and the
features to omit, since subjects can describe a change without naming the
feature. The commit list and contributor credits remain complete.

The step skips internal changes and duplicates, then sends up to 1,000 commit subjects (240 characters each),
newest first. The JSON list is limited to 16 KiB, the response to 8,192
tokens including reasoning. The step uses no tools and makes no retries.
The step waits up to five minutes. The commit history remains available on GitHub.
Installed apps never receive this key. Translating a note in Activity uses
the [title model](titles.md#which-model-writes-it) instead.

`scripts/ci/version-note.ts` checks section sizes and plain
text before writing the `version-note` artifact. The desktop packages and
server images embed it. The publishing job takes the same file from the
build run and puts its English summary above a collapsed list of commits
and contributors on GitHub and in the updater manifest. Release drafts use
the candidate's build date. A missing key, an API failure, an invalid reply
or no user-visible changes leaves the original changelog and no new card.
The [history on the core](announcements.md#installed-versions) stays available.

The release and nightly workflows pass their downloaded artifact directories to
`scripts/ci/changelog.ts`. The generated notes start with direct download links
grouped by platform: Windows x64, macOS Apple Silicon/Intel, Linux x64/ARM64,
and Android when its APKs are attached. Linux rows offer Debian/Ubuntu packages
and AppImages. A separate headless-server table links the Linux and Termux
archives. Signatures, the updater's macOS archives and `latest.json` stay out
of these tables.

Links use the exact attached filenames and the release tag, so a reused Android
APK keeps its independent app version. An absent artifact never gets a link.
Nightly notes open with an instability warning and a reminder to back up data.
The tables precede the optional announcement and automatic changelog.

Release notes come from Git commits, including commits without a pull request.
Each subject links to its commit, and a comparison link opens the complete diff.
Each line ends with its author and its `Co-authored-by` trailers: a GitHub
noreply address becomes `@login`, which GitHub links and lists among the
release's contributors; any other address shows the commit's name.
Merge commits are excluded because the commits they merge are already listed.
Subjects starting with `feat`, `fix` and `perf` get their own sections; every
other subject goes under "Other changes". A list with no typed subject has no
headings.
Each section lists its 8 latest entries (`SECTION_ENTRIES`); one line then
counts the rest and links the commit history.

For a stable release, the range starts at the highest published stable version
below it. A prerelease may start at a previous prerelease. A release commit sits
on its own release branch, never an ancestor of the next version, and
`v2.0.0..HEAD` still leaves out every commit that release shipped. Nightlies
compare with the newest published nightly their commit descends from. Drafts and
later versions never become the baseline. The first release includes the
repository's history.

The manual release and nightly forms accept an optional `announcement`. It
appears below the downloads and above the generated changelog. Leave it empty
for fully automatic notes. Retrying an existing draft refreshes its artifacts
and generated notes, including download links; put an announcement in the input
to retain it on retries. The workflow refuses to replace a published release
or a tag pointing at another commit. Publishing the draft creates its tag, whose
push starts the workflow again: it finds the release published and ends without
drafting.
