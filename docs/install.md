# Install Boite

Boite is in beta. For everyday use, choose the [latest stable release](https://github.com/mtsu-dev/boite/releases/latest).
Choose [Nightly](https://github.com/mtsu-dev/boite/releases) if you need an
[experiment](experiments.md) or want to test upcoming changes. Nightly builds
can contain unfinished work. Back up your data before switching channels.

## Install with one command

Linux and macOS, in a terminal:

```sh
curl -fsSL https://raw.githubusercontent.com/mtsu-dev/boite/main/scripts/install/install.sh | sh
```

Windows, in PowerShell:

```powershell
irm https://raw.githubusercontent.com/mtsu-dev/boite/main/scripts/install/install.ps1 | iex
```

What the command does:

1. Finds the latest stable release, or the newest nightly when you ask for it.
2. Picks the file for your system and processor, downloads it and checks it
   against the release's `SHA256SUMS.txt`; a mismatch stops before anything runs.
3. Debian and Ubuntu: installs the `.deb` with apt, asking for your password
   through `sudo`. Other Linux: puts the AppImage in `~/.local/bin` with a menu
   entry. macOS: copies Boite to Applications. Windows: runs the installer.
4. Prints each step before it runs it.

Read the scripts first if you like: [install.sh](../scripts/install/install.sh)
and [install.ps1](../scripts/install/install.ps1).

Options go after `sh -s --` on Linux and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/mtsu-dev/boite/main/scripts/install/install.sh | sh -s -- --nightly --dry-run
```

| Option | Effect |
| --- | --- |
| `--nightly`, `-Nightly` | The newest nightly instead of the latest stable release |
| `--appimage` | Linux: the AppImage in your home folder even where apt could install the `.deb` |
| `--dry-run`, `-DryRun` | Downloads and checks the file, prints the steps and installs nothing |
| `-Silent` | Windows: runs the installer without its pages |

On Windows, options need this form:

```powershell
iex "& { $(irm https://raw.githubusercontent.com/mtsu-dev/boite/main/scripts/install/install.ps1) } -Nightly"
```

On Linux the command stops when the system's glibc is older than 2.35 and
warns when the AppImage would lack FUSE 3 (see
[system requirements](#system-requirements)).

## Download

Find your operating system and processor in the release notes. The desktop
app runs agents on your computer. The Android app connects to a computer or
[server](server.md) that runs them for you.

| System | File |
| --- | --- |
| Windows | The x64 installer |
| macOS | The DMG for Apple Silicon or the DMG for Intel |
| Debian or Ubuntu | The `.deb` package, x64 or ARM64 |
| Other Linux distributions | The AppImage, x64 or ARM64 |
| Android phone, preview | The `boite-mobile_<version>_android.apk` file, in nightly releases, ARM64 |

## System requirements

- Windows: x64.
- macOS: 13 or newer, on Apple Silicon or Intel.
- Linux: x64 or ARM64, glibc 2.35 or newer and WebKitGTK 4.1. The packages are
  built on Ubuntu 22.04, so older distributions cannot start them.
- AppImage only: FUSE 3 (the `fuse3` package), which desktop distributions
  install by default. The `libfuse2` package is not needed.
- Android app: Android 7.0 or newer, on ARM64.

## Install on Windows

Run the x64 installer as your usual Windows user. It installs Boite in
`%LOCALAPPDATA%\Boite` for your account without asking for administrator
rights. On a work computer, your organization can still restrict which apps
you may install or run. If Windows blocks Boite, ask your IT team to approve it.

Running the installer again for an update or a reinstall replaces the
existing installation in place and keeps your Start menu and desktop
shortcuts. If Boite is open, the installer asks you to close it first.

## Install on macOS

1. Open the DMG and drag Boite to Applications.
2. Start Boite from Applications, not from the mounted DMG: a copy that runs
   from the DMG cannot update itself.

Releases signed with a Developer ID are notarized and open normally. A build
signed ad hoc is refused on its first start. Allow it in System Settings,
Privacy & Security, or clear its quarantine attribute once in a terminal:

```sh
xattr -cr /Applications/Boite.app
```

## Install on Linux

- `.deb`: install it with your package manager. The package declares its
  system dependencies.
- AppImage: make the file executable, then start it. Keep the file writable,
  because an update replaces it in place.

Boite keeps its data in `$XDG_DATA_HOME/boite2` when that variable names an
absolute folder, otherwise in `~/.local/share/boite2`.

## When the desktop window stops responding

On Windows, Boite tries to reload the window after a rendering failure. If
the window still stays blank, choose Quit from the Boite icon in the
notification area, then open Boite again. Quitting the window leaves your
local engine running.

## Stable and nightly channels

Open Settings, Machines and updates. Choose the Updates tab to check
your channel or switch to another one.

| Channel | What you get |
| --- | --- |
| Release | Stable versions. Choose this channel for everyday work. |
| Nightly | Preview builds with the latest changes. Boite asks before switching to Nightly. |

Both channels share one installation, your conversations and your settings.
A nightly build calls itself boite (de nuit) in the window title and the tray
tooltip, and uses a violet and magenta icon. [Updates](updates.md) explains
how to switch and what to back up first.

## The Android app

The Android app shows Boite on your phone. It connects to a computer or a
server that already runs Boite; the agents run there, not on the phone.

1. Download the `boite-mobile` APK on the phone from a nightly release page.
2. Allow your browser to install unknown apps when Android asks.
3. Open Boite and pair it with your computer ([phone](phone.md)).

The app offers each newer build itself. The older Android app, which opened
Boite in Chrome, does not update to this one: install the new app beside it,
pair the phone again, then uninstall the old app.

## After installing

[See the first-run tour](images/tour.png).

1. Open Settings, Providers to install or connect a [supported agent](supported-agents.md).
2. Open a project, choose a model and start a conversation
   ([first steps](first-steps.md)).

## Going further

- [First steps](first-steps.md): the tour, connecting an agent and a first message.
- [Updates](updates.md): how Boite and its agents stay up to date.
- [Troubleshooting](troubleshooting.md): problems specific to macOS and Linux.
- [Phone](phone.md) and [server](server.md): Boite on a phone or a machine
  without a screen.
- [Build from source](internals/building.md): build Boite yourself on Linux,
  macOS or Windows.
- See the technical reference on [desktop updates](internals/updates.md),
  [platform readiness](internals/portability.md),
  [Android app](internals/android-native.md).
