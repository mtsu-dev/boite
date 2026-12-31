# Linux and macOS readiness

The CI matrix builds Linux x64/ARM64 and macOS Intel/Apple Silicon. Intel
macOS is cross-built on Apple Silicon and smoke-tested under Rosetta; the core
suite still runs on an Intel runner. Passing it proves installation startup and
a local agent turn. It does not
prove every desktop interaction or real provider login.

## Installing a release

[Desktop downloads](https://github.com/mtsu-dev/boite/releases) include Windows
x64, macOS Intel and Apple Silicon, and Linux x64 and ARM64.

On macOS 13 or newer, drag Boite to Applications. Developer ID releases are
notarized. For an ad hoc build, allow the app in System Settings, Privacy &
Security, or clear its quarantine attribute once:

```sh
xattr -cr /Applications/Boite.app
```

Linux packages need glibc 2.35 or newer and WebKitGTK 4.1. AppImages also need
FUSE 3 (`fusermount3`; the runtime is static, so no `libfuse2`) and must be made executable. The Debian package declares
its system dependencies.

## Installation and agent execution

`scripts/ci/desktop-smoke.ts` starts the installed Debian package, extracted
AppImage and macOS application bundle from outside the checkout. It uses a
temporary home and data directory, a system-only PATH and no separately
installed Bun runtime. It checks the bundled UI over HTTP, authenticated RPC,
discovery of a CLI in `~/.local/bin`, and an echo turn running `boite where`.
The project and filename contain spaces, apostrophes and accented characters.
The smoke also edits that file, checks the CLI's process trace, and runs a
pseudo-terminal in the project's directory. It prints when each step of the
terminal came. A terminal that does not exit within its 15 s gets the evidence
printed before it is closed (`scripts/ci/desktop-smoke-evidence.ts`): what it
printed, the processes of the app and of the keeper with their state and
terminal, that terminal's settings, a stack sample of each on macOS, and the
end of every log. To tell a machine that stalls every launch from a stall of
the keeper's shell alone, it also lists the busiest processes of the machine
and times a native `/bin/sh` the smoke starts itself during the stall, plus an
Intel one under Rosetta on macOS, where Rosetta's log follows.
On Linux it leaves `BOITE_DATA_DIR` unset and puts `XDG_DATA_HOME` in an
absolute directory with spaces and accents, checking the shell and core agree.
An idle child also survives several memory-guard samples under the default
limits, including on small Linux desktops.

Three portability regressions have dedicated coverage:

- Linux and macOS package resources live apart from executables. The shell
  supplies the CLI resource directory and the core executable path; the POSIX
  shim preserves spaces and arguments. `scripts/ci/installed-cli.test.ts` and
  the installed smoke test cover this path.
- A directory or a non-executable POSIX file cannot mask a working provider
  candidate. `packages/core/test/providers.test.ts` checks fallback selection.
- POSIX environment names are case-sensitive. A variable named `Path` must
  not divert the CLI entry from `PATH`. `packages/core/test/agent.test.ts`
  checks this while preserving Windows behavior.

`cargo test --manifest-path apps/shell/src-tauri/Cargo.toml --test macos-window`
checks real AppKit buttons on a hidden window at three sizes. They stay centered
in the 44-point toolbar, keep their native order, and leave the navigation clear.
The native layout also runs after resize, scale and focus changes; macOS owns the
sliding title bar in fullscreen. The multi-webview runtime does not apply the
webview builder's traffic-light position, so the shell sets their AppKit frames.

## WebKitGTK renderer on Linux

Before the first webview, `before_webview` in
`apps/shell/src-tauri/src/platform/posix.rs` sets what `renderer` chooses:

| Where Boite runs | What the shell sets |
|---|---|
| NVIDIA proprietary driver 620 or later (`/proc/driver/nvidia/version`), on Wayland | `WEBKIT_FORCE_DMABUF_RENDERER=1`, `__NV_DISABLE_EXPLICIT_SYNC=1`: the card draws |
| That driver on X11, or an older one | `WEBKIT_DISABLE_DMABUF_RENDERER=1`: the processor draws |
| An AppImage (`APPIMAGE` or `APPDIR` is set) on another card | `WEBKIT_DISABLE_DMABUF_RENDERER=1` |
| Anywhere else | nothing |

A `WEBKIT_DISABLE_DMABUF_RENDERER` or `WEBKIT_FORCE_DMABUF_RENDERER` the user
exported, `0` included, is left alone and the shell sets nothing. None of what
the shell set reaches the core or an agent.

WebKitGTK turns its DMA-BUF renderer off by itself on the NVIDIA driver, whose
older versions paint an empty window with it: hence the variable that forces it.
Measured on one machine (Arch, Hyprland, an RTX 3070, driver 620.85, the bundled
WebKitGTK 2.50.4, a page of 2560x1600 that scrolls): 5 images a second and 96 %
of a core drawn by the processor, 31 and 26 % with the two variables, 32 in
Chrome. Without the second one the window closes with `Error 71`. No other card,
driver or desktop was tried, so an older driver and X11 keep the processor.

The AppImage rule comes from a measurement on 2026-12-15: Debian 13, software
GL driver, nightly 2.1.0-nightly.20261214.1, 1920x1080 window, the first-run tour
open with its scene looping. Each figure is the `top` average over 20 s of the
`WebKitWebProcess` (plus Xorg where given), in percent of one core. This
nightly predates the AppImage change. It left DMA-BUF enabled unless overridden.

| Build and environment | Web process | Xorg |
|---|---|---|
| AppImage, nightly default (DMA-BUF enabled) | 148 to 149 | 35 |
| .deb, defaults | 25.5 | 32 |
| AppImage, tour closed | 3.9 | |
| .deb, tour closed | 1.6 | |
| AppImage, `WEBKIT_DISABLE_DMABUF_RENDERER=1` (current default) | 12.0 | |
| AppImage, `WEBKIT_DISABLE_COMPOSITING_MODE=1` | 11.2 | |
| AppImage, `WEBKIT_SKIA_ENABLE_CPU_RENDERING=1` | 163.6 | |
| .deb, `WEBKIT_DISABLE_COMPOSITING_MODE=1` | 34 | 20 |

Turning compositing off helps the AppImage about as much but costs the .deb
and drops accelerated CSS. The shell leaves compositing alone and disables
DMA-BUF by default in AppImages.
The page also stills its animations by itself when frames come too slowly
([development](development.md#slow-computers)) and loops the tour only while
visible ([onboarding](onboarding.md#the-screens)).

The native window draws itself with the card through wgpu and has none of this. Its pages come
from `boite-page`, a window that is on no screen: WebKitGTK's own way to the card ends that
program there (`GDK is not able to create a GL context`), so it is given
`WEBKIT_FORCE_DMABUF_RENDERER=1` and `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1` where the card draws,
`WEBKIT_DISABLE_DMABUF_RENDERER=1` elsewhere. A person's variables say which of the two and are
never passed as they are. On X11 the card gives no picture in that mode, so the processor draws.

## Remaining gaps

| Area | Current behavior and consequence |
|---|---|
| Process ownership | On Linux and macOS a process that left its group and lost its parent goes on after its conversation, as a server started with `nohup` in a terminal does, and after Boite where no service holds both. On Windows everything ends with the job of its conversation or terminal, or with Boite. A hard shell exit can leave its core running. |
| Resource protection | The CPU cap, focus protection and audio muting are Windows-only. The memory guard runs everywhere and stops the heaviest child tree of a thread past its share ([trace](trace.md)). |
| Browser panel on Linux | Tauri packs a child webview into the window's GTK box, where it cannot be placed, so the Linux app shows no built-in browser; the panel offers the system browser instead. Windows and macOS are unaffected. |
| Dictation on Linux | WebKitGTK ships with media capture off and Tauri answers no permission request, so the Linux app says dictation is unavailable. A browser client on the same core can dictate. |
| macOS window | The window keeps the native frame and traffic lights over the title bar, and a menu bar with Edit items for copy and paste. In the Tauri app Cmd+W and Cmd+Q belong to the page (`close-surface`, the held quit); Quit in the menu is a click. The native window holds Cmd+Q too, except while a web page has the keyboard: Quit in the menu then has the key and quits at once ([the native window](rust.md)). |
| Linux window | The window manager draws the native title bar and chooses the window buttons, their order, resizing and title-bar actions. The app's toolbar contains navigation and thread actions without duplicate caption buttons. |
| Environment | A desktop launch may have no locale: the core fills in a UTF-8 `LANG` when none of `LANG`, `LC_ALL` and `LC_CTYPE` is set. The macOS terminal starts a login shell, as Terminal.app does, so `~/.zprofile` (Homebrew) is read. The shell adds to the core's `PATH` the usual folders of programs that only a terminal would have: `~/.local/bin`, Homebrew, MacPorts, and those of nvm (its newest Node), fnm, Volta, mise, asdf and pnpm when they exist. On a Mac without Apple's developer tools the core sets `DEVELOPER_DIR` for its children, so that `/usr/bin/git` and its like fail at once instead of opening Apple's install window (`crates/host/src/os/macos/tools.rs`); a terminal of the app does not get it. An AppImage's runtime, GTK and Python variables are removed from the core's environment, and so are the entries `AppRun` adds from its mount to `PATH`, `LD_LIBRARY_PATH`, `PYTHONPATH`, `PERLLIB`, `XDG_DATA_DIRS` and the Qt and GStreamer plugin paths; what the user had set there stays. Agents therefore run the system's programs on the system's libraries (`apps/shell/src-tauri/src/platform/posix.rs`): with the bundle's, a distribution's `node` and `python3` do not start. The same clean-up applies to the system's programs the shell starts itself (`notify-send`, `zenity`, `kdialog`). On the NVIDIA proprietary driver and inside an AppImage the Linux shell chooses what draws its window, unless the user did ([WebKitGTK renderer](#webkitgtk-renderer-on-linux)). |
| Notifications | Linux runs `notify-send --app-name=Boite` with the title and body as arguments, and waits for it: one that fails is in the shell's log with what it said (`shell.notify.failed`). On macOS, the installed app sends through `UNUserNotificationCenter` under its bundle identity, with banners also available when Boite is focused. macOS asks for authorization on the first send and respects the system setting. A bare development executable skips delivery. A click on either platform does not open the thread. `notify_supported` is false on Linux without a `notify-send` that starts: the UI then turns the switch off and says so once. |
| CLI discovery | Desktop startup adds common installation directories. It does not source shell configuration, and of the version managers it knows only the folders named under Environment. A CLI available only in an interactive shell may remain unavailable. |
| Provider installation | Install and login capabilities depend on each descriptor's OS profile. The bundled echo fixture does not prove a real provider's authentication or update command. See [providers](providers.md). |
| Linux data directory | Both shell and core use `$XDG_DATA_HOME/boite2` when the variable names an absolute directory, otherwise `~/.local/share/boite2`. Empty and relative values are ignored. If the old location has a journal and the XDG location has none, both keep the old location so an upgrade preserves conversations. Data is not moved automatically. The directory remains mode 0700. `BOITE_DATA_DIR` overrides either default. |
| macOS distribution | Releases are signed with a Developer ID and notarized once the Apple secrets exist; until then they are signed ad hoc, and Gatekeeper refuses the first start until the user clears the quarantine attribute or allows it in System Settings. See [installation notes](#installing-a-release) and [releasing](releasing.md#signed-update-artifacts). |
| Native webviews | Portable smoke tests fetch the UI over HTTP. They do not drive WebKitGTK or WKWebView interactions, clipboard, native dialogs, browser-panel navigation or tray behavior. |
| Older systems | Linux packages are built and smoke-tested on Ubuntu 22.04, so glibc 2.35 is their floor; older distributions cannot start them. No runner tests macOS 13, the declared minimum. |

These gaps remain separate from Windows' WebView2 end-to-end coverage. The
cross-platform core tests use fixtures and fresh data directories; live-provider
checks remain opt-in as described in [development](development.md).
