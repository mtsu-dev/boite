# Build from source

This page takes a fresh machine to a running Boite built from this repository.
Copy the commands from top to bottom for your system. Run every build command
from the repository root. [Development](development.md) covers tests, fixtures
and captures; [releasing](releasing.md) covers channels, signing and what each
build step writes in detail.

## What every platform needs

- Git.
- Rust through [rustup](https://rustup.rs), on the stable toolchain. The shell
  needs Rust 1.95 or newer (`rust-version` in `apps/shell/src-tauri/Cargo.toml`);
  CI builds with the current stable. Distribution packages of `rustc` are often
  older: Debian 13 ships 1.85, which cannot build the shell.
- Bun 1.4.5, exactly the version `packageManager` names in `package.json`. CI
  and the Docker image install that version too. The install command takes the
  version: `curl -fsSL https://bun.sh/install | bash -s "bun-v1.4.5"` on Linux
  and macOS, `iex "& {$(irm https://bun.sh/install.ps1)} -Version 1.4.5"` on
  Windows. The sequences below read the version from `package.json`, so they
  stay right when it changes.
- A network connection during the build: it downloads Bun's baseline runtime
  for the core and, on Linux, the AppImage tools.

With another Bun, `bun install` may work, but building the core stops:

```text
the compiled core would carry Bun 1.4.4, and package.json pins bun@1.4.5. Install Bun 1.4.5, or set BOITE_ALLOW_BUN_MISMATCH=1 for a build that is not shipped.
```

The compiled core embeds the Bun that built it, so the pin decides what ships.
`BOITE_ALLOW_BUN_MISMATCH=1` lets a local experiment through.

## Linux

The packages are built and tested in CI on Ubuntu 22.04, x64 and ARM64. The
sequence below also suits Debian 13 and newer Ubuntu releases. It starts from a
minimal install with `sudo` working; on Debian, a system installed with a root
password has no `sudo` until root runs `apt-get install sudo` and
`adduser <you> sudo`, then you log in again.

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config curl ca-certificates git unzip file \
  patchelf xdg-utils squashfs-tools \
  libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev
# The AppImage bundler runs linuxdeploy, itself an AppImage that needs FUSE 2.
fuse=libfuse2
if apt-cache show libfuse2t64 >/dev/null 2>&1; then fuse=libfuse2t64; fi
sudo apt-get install -y "$fuse"

curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
. "$HOME/.cargo/env"

git clone https://github.com/mtsu-dev/boite.git
cd boite
bun_version=$(sed -n 's/.*"packageManager": "bun@\([0-9.]*\)".*/\1/p' package.json)
curl -fsSL https://bun.sh/install | bash -s "bun-v$bun_version"
export PATH="$HOME/.bun/bin:$PATH"

bun install --frozen-lockfile
bun run build:shell
```

What each package is for:

| Package | Why |
| --- | --- |
| `build-essential`, `pkg-config` | The C compiler and linker Rust needs, `pkg-config` to find the GTK libraries, and the static C library for the agent launcher (`packages/core/bin/build-launcher.ts`) |
| `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev` | The window, the tray icon and icons; CI installs the same list in `.github/workflows/desktop.yml` |
| `patchelf` | The build wrapper `apps/shell/scripts/tauri.ts` refuses to package without it |
| `xdg-utils`, `file`, `squashfs-tools`, `libfuse2t64` or `libfuse2` | The AppImage bundler and the `.deb`'s declared dependency |
| `curl`, `ca-certificates`, `unzip`, `git` | rustup, the Bun installer (it unpacks a zip) and the clone |

Other distributions are not built in CI. These lists name the same libraries;
report what else they needed.

Fedora:

```sh
sudo dnf install -y gcc gcc-c++ make glibc-static pkgconf-pkg-config curl git unzip file \
  patchelf xdg-utils squashfs-tools fuse-libs \
  webkit2gtk4.1-devel libappindicator-gtk3-devel librsvg2-devel
```

Arch Linux:

```sh
sudo pacman -S --needed base-devel git curl unzip file patchelf xdg-utils squashfs-tools fuse2 \
  webkit2gtk-4.1 libappindicator-gtk3 librsvg
```

Then follow the rustup, clone, Bun and build lines of the Debian sequence.

## macOS

macOS 13 or newer, on Apple Silicon or Intel. The Xcode Command Line Tools
bring the compiler and Git.

```sh
xcode-select --install
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable
. "$HOME/.cargo/env"

git clone https://github.com/mtsu-dev/boite.git
cd boite
bun_version=$(sed -n 's/.*"packageManager": "bun@\([0-9.]*\)".*/\1/p' package.json)
curl -fsSL https://bun.sh/install | bash -s "bun-v$bun_version"
export PATH="$HOME/.bun/bin:$PATH"

bun install --frozen-lockfile
APPLE_SIGNING_IDENTITY=- bun run build:shell
```

`xcode-select --install` opens a dialog; run the rest once it has finished.
`APPLE_SIGNING_IDENTITY=-` signs the app ad hoc with its entitlements, as CI
does without a Developer ID.

## Windows

Windows 10 or 11 on x64, in PowerShell. The shell needs the MSVC compiler from
the Visual Studio Build Tools and the WebView2 runtime, which Windows 10 and 11
already include.

```powershell
winget install --id Git.Git -e
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --id Rustlang.Rustup -e
```

Open a new PowerShell window so the new `PATH` applies, then:

```powershell
git clone https://github.com/mtsu-dev/boite.git
cd boite
$bunVersion = (Get-Content package.json -Raw | ConvertFrom-Json).packageManager -replace '^bun@', ''
iex "& {$(irm https://bun.sh/install.ps1)} -Version $bunVersion"
$env:Path = "$env:USERPROFILE\.bun\bin;$env:Path"

bun install --frozen-lockfile
bun run build:shell
```

The first build on Windows downloads Bun's baseline runtime, checks its
checksum and signature and caches it under `node_modules/.cache`
([releasing](releasing.md#what-each-step-produces)).

## The build

```sh
bun install --frozen-lockfile   # installs the workspace exactly as bun.lock pins it
bun run build:shell             # builds the core, stages it, builds the UI and the shell, then the bundles
```

`build:shell` runs `stage:core` first: `apps/shell/scripts/build-core.ts`
bundles the core (and compiles it into one executable outside Windows), and
`apps/shell/scripts/stage-sidecar.ts` copies it into
`apps/shell/src-tauri/binaries`. Then `apps/shell/scripts/tauri.ts build`
builds the UI into `packages/ui/dist`, compiles the Rust shell in release mode
and packs the bundles. A first build compiles about 500 crates, and 250 more
when the core is [the Rust one](releasing.md#which-core-is-packed), which takes
the place of the bundle.

Everything lands under `apps/shell/src-tauri/target/release/`:

| System | Executable | Bundles in `bundle/` |
| --- | --- | --- |
| Linux | `boite-shell` | `deb/Boite_<version>_amd64.deb` and `appimage/Boite_<version>_amd64.AppImage` (`arm64` and `aarch64` on ARM64) |
| macOS | inside `bundle/macos/Boite.app` | `macos/Boite.app` and `dmg/Boite_<version>_aarch64.dmg` (`x64` on Intel) |
| Windows | `boite-shell.exe` | `nsis/Boite_<version>_x64-setup.exe` |

`<version>` is the `version` in `apps/shell/src-tauri/tauri.conf.json`. With
`CARGO_TARGET_DIR` set, Cargo writes the bundles there; the build still copies
the executable to the path above.

To build the executable without bundles, faster for a look at the window,
build the core first, since only `build:shell` does it for you, then copy it
beside the new executable:

```sh
bun run stage:core                                  # builds the core and stages it
bun run --cwd apps/shell tauri build --no-bundle    # builds the UI and the shell, no bundles
bun run apps/shell/scripts/stage-sidecar.ts         # copies the core beside the executable
```

### Starting what you built

- Debian or Ubuntu: `sudo apt-get install -y ./apps/shell/src-tauri/target/release/bundle/deb/*.deb`,
  then start Boite from the applications menu or run `boite-shell`.
- Any Linux: `./apps/shell/src-tauri/target/release/bundle/appimage/*.AppImage`.
- macOS: `open apps/shell/src-tauri/target/release/bundle/macos/Boite.app`, or
  open the DMG and drag Boite to Applications.
- Windows: run `apps\shell\src-tauri\target\release\bundle\nsis\Boite_<version>_x64-setup.exe`.
- Without installing: after `build:shell`, `bun run apps/shell/scripts/stage-sidecar.ts`
  copies the core beside the executable (the no-bundle sequence above already
  ends with it), then run
  `apps/shell/src-tauri/target/release/boite-shell` (`boite-shell.exe` on Windows).
  The executable also finds the core through the repository it sits in
  ([how the shell finds a core](releasing.md#how-the-shell-finds-a-core)).

A source build of `build:shell` is the stable app, `com.boite.two`: it uses the
same data directory, `boite2`, as an installed Boite. Back that data up first,
or build Boite Dev.

### Boite Dev and Nightly

```sh
bun run build:shell:dev       # Boite Dev: com.boite.two.dev, data in boite2-dev, executable boite-dev-shell
bun run build:shell:nightly   # the nightly icons; CI also stamps a nightly version (scripts/ci/nightly-build.ts)
```

Boite Dev installs beside Boite, keeps its own data and never updates itself
([channels](releasing.md#channels)).

### ARM64

- Linux ARM64: run the same sequence on an ARM64 machine, as CI does on
  `ubuntu-22.04-arm`. The core's agent launcher must be built on the
  architecture it runs on, so an x64 machine cannot build the ARM64 packages.
- Intel macOS from Apple Silicon:

  ```sh
  rustup target add x86_64-apple-darwin
  BOITE_TARGET=x86_64-apple-darwin APPLE_SIGNING_IDENTITY=- bun run build:shell
  ```

  The bundles land under `apps/shell/src-tauri/target/x86_64-apple-darwin/release/bundle/`.
- Windows on ARM64 is not a build target (`apps/shell/scripts/targets.ts`).

## When it fails

- ``The system library `glib-2.0` required by crate `glib-sys` was not found``, or
  another `*-sys` crate failing at `pkg-config`: the GTK and WebKitGTK
  development packages are missing. Install the Linux list above.
- `boite-shell@<version> requires rustc 1.95`: the active Rust comes from the distribution.
  Install rustup, or run `rustup update stable`.
- `the compiled core would carry Bun ...`: the wrong Bun is first on `PATH`.
  Check `bun --version`, then install the pinned version as above.
- `bun: command not found` right after installing Bun: the installer edits your
  shell profile for new terminals only; run `export PATH="$HOME/.bun/bin:$PATH"`.
- `Linux packaging requires patchelf on PATH`: install `patchelf`.
- `cc could not build boite-launch`: no C compiler or no static C library.
  Install `build-essential` (Debian, Ubuntu) or `glibc-static` (Fedora).
- The AppImage step fails while it downloads or runs linuxdeploy: the download
  comes from GitHub on every build, and a server error there is worth one more
  try; otherwise install FUSE 2 (`libfuse2t64` or `libfuse2`).
- `link.exe` not found on Windows: the Visual Studio Build Tools lack the C++
  workload. Run the Build Tools line again.
- The machine runs out of memory or stays saturated: `.cargo/config.toml`
  caps Cargo at 8 jobs; lower it for one build with `CARGO_BUILD_JOBS=2 bun run build:shell`.
