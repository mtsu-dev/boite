# Virtual desktop

`boite desktop` gives a conversation a desktop of its own for GUI apps. An
agent starts apps there and drives them through their accessibility tree with
[agent-desktop](https://www.npmjs.com/package/agent-desktop): it reads the tree
as a snapshot of `@ref` elements, then clicks, fills and reads them.

- Linux: a private display in memory. Nothing reaches the user's screen,
  keyboard, session bus or speakers, so it also runs on a headless server.
- Windows: a hidden desktop of the user's session, which no screen shows and no
  keyboard or mouse reaches.
- macOS: the apps run in the background among the user's own, and
  agent-desktop reaches only them.

On [Windows and macOS](#windows-and-macos), agent-desktop uses only
accessibility actions for input.

On Windows and macOS the owner can turn on a second backend instead, the
official [Codex Computer Use](#codex-computer-use) of the ChatGPT desktop app.
On Linux a Dev experiment adds [`boite desktop point`](#dexter-pointer): a
Dexter-1 server the owner runs moves the mouse for a plain instruction.

[`boite window`](windows.md) is the other way to see an app: it captures windows
of the user's real session and never sends them input.

The files named below are those of the TypeScript core. Where each part is in the
Rust core, and what differs, is in [windows and the
desktop](rust.md#windows-and-the-desktop), [Dexter pointer](rust.md#dexter-pointer)
and [Codex Computer Use](rust.md#codex-computer-use).

## Commands

```sh
boite desktop status
boite desktop run gnome-calculator
boite desktop snapshot --app gnome-calculator -i --compact
boite desktop click @e12
boite desktop type @e3 "hello"
boite desktop screenshot --app gnome-calculator shot.png
(eval "$(boite desktop env)"; bun run test:gui)
boite desktop stop
```

- `status` shows the desktop, its apps with their exit codes and log files,
  and what the machine lacks to start one.
- `start [--size WxH]` starts the desktop, 1280x800 by default, from 320 to
  3840 pixels a side. `run` starts it too when needed.
- `run <program> [args...]` starts a program on the desktop in the current
  folder. It outlives the turn. Its output goes to a log file, capped at 1 MB.
  `run` waits a second, so a program that exits at once reports its code and
  log. A desktop remembers its last 32 apps.
- `env` (Linux) prints `export` and `unset` lines for the agent's own tools,
  such as a test runner that opens a window. Use them in a subshell: they also
  move `HOME` and the XDG folders, where tools such as `git` and `gh` keep
  their settings and logins.
- `stop` stops every app, then the desktop.
- Any other word runs agent-desktop on the desktop with the words as given:
  `snapshot`, `click`, `type`, `press`, `find`, `wait`, `screenshot`,
  `list-windows` and the rest. `boite desktop skills get desktop` prints
  agent-desktop's own guide. Its output and exit code come back unchanged;
  `--json` wraps them. The guides and `--help` pages name their commands
  `boite desktop <command>`, the form that reaches this desktop; an app's own
  text in a snapshot stays as the app wrote it. `--stdin` (`type`,
  `set-value`) passes the text piped to `boite desktop` on to agent-desktop,
  which keeps it off the command line and out of its output, up to its own
  bound of 128 KiB; a terminal is no pipe and is refused. `mcp`, a stdio
  server, and `sandbox`, a machine of its own, are refused everywhere, and the
  guide keeps naming them `agent-desktop`.

On Linux, agent-desktop's `--headed` sends real keys and clicks through the X
server instead of accessibility actions. It is safe there, since nobody else
uses the display: a web page's text field, for one, takes `type` only with it.
Windows and macOS refuse it. Refs come
from the last snapshot. A command that needs the desktop before one
exists fails with `no desktop yet` and runs nothing.

## agent-desktop

Nobody installs agent-desktop by hand. The first desktop of a core, or the
first command that needs the tool, has the core fetch one pinned release
(`AGENT_DESKTOP_RELEASE` in `packages/core/src/desktop/agent-desktop.ts`) from
the npm registry. The core checks the archive's SHA-256, unpacks the binary
for the machine's system and CPU (Linux, Windows or macOS, x64 or arm64) and
its helper (the clipboard owner on Linux, the macOS helper) with `tar`,
Windows' own `System32\tar.exe` there, checks each file's SHA-256 and moves
them together into a folder of
their own, `<data dir>/tools/agent-desktop-<version>/<install id>/`. An archive
or a file that does not match installs nothing. Concurrent commands share one
download, and a later core checks the installed files and reuses them. An
install folder is never changed once in place, so cores sharing a data dir need
no lock: two that download at once each keep their own, and a core removes only
a folder whose files no longer match, then installs a fresh one.

The CLI asks the core for that path (`desktop.tool`) and runs it from the
agent's shell with the desktop's environment, on Windows through the launcher
onto the hidden desktop. When the core could not install
it (offline, the registry down) or predates `desktop.tool`, an agent-desktop on
the agent's `PATH` runs instead; with neither, the command fails with the
reason. A refusal is final: under the `agentDesktop` policy, or on a machine
without the desktop's programs, no agent-desktop runs, and a desktop that was
already running when the policy came takes only `status` and `stop`.

## The Linux desktop

The core starts four programs per desktop, each in its own process group:

1. `Xvfb -displayfd 1 -nolisten tcp -auth <dir>/Xauthority` picks a free
   display and draws in memory.
2. `dbus-daemon` on a socket in the desktop's folder, with the standard
   session policy and no service directory: nothing starts on demand, so no
   keyring password prompt, portal or notifier opens over an app.
3. `at-spi-bus-launcher`, the accessibility bus on that session bus. The core
   waits for `org.a11y.Bus` through `dbus-send` before it goes on.
4. `openbox`, the window manager. Without one, agent-desktop finds no window.

The folder is a fresh `boite-desktop-*` under the system temporary folder. It
holds the X cookie, the bus socket, the app logs, the apps' XDG folders and
agent-desktop's own state.

Apps on the desktop get this environment, which `env` prints:

- `DISPLAY`, `XAUTHORITY` and `DBUS_SESSION_BUS_ADDRESS` of the desktop.
- X11 forced for GTK and Qt (`GDK_BACKEND`, `QT_QPA_PLATFORM`,
  `XDG_SESSION_TYPE`), and the accessibility switches of Qt and Chrome
  (`QT_ACCESSIBILITY`, `QT_LINUX_ACCESSIBILITY_ALWAYS_ON`,
  `ACCESSIBILITY_ENABLED`). Chrome exposes its page without
  `--force-renderer-accessibility`.
- No sound: PulseAudio and PipeWire point to a socket that does not exist,
  and SDL uses its dummy driver.
- `HOME`, `XDG_CONFIG_HOME`, `XDG_CACHE_HOME`, `XDG_DATA_HOME`,
  `XDG_STATE_HOME` and `XDG_RUNTIME_DIR` in the desktop's folder. A
  single-instance app (Chrome, Firefox, Electron, VS Code) keeps its profile,
  lock and socket there, so it never hands its window to the same app on
  another desktop or in the user's session. Apps start with a fresh profile;
  copy in what one needs.
- `AGENT_DESKTOP_HOME` in the desktop's folder.
- `WAYLAND_DISPLAY`, `WAYLAND_SOCKET`, `AT_SPI_BUS_ADDRESS`,
  `SESSION_MANAGER`, `DESKTOP_STARTUP_ID` and `NO_AT_BRIDGE` removed, so no app
  reaches the user's own session.
- `BOITE_DESKTOP_ID`, the mark the stop looks for. `env` leaves it out: a
  shell that exported it would have its own commands killed by the stop. What
  the agent starts with `env` belongs to its own shell: a GUI program there
  loses its display and exits when the desktop stops, and the rest ends with
  the agent's process tree.

## Windows and macOS

Both share the user's session. With agent-desktop, `boite desktop` limits
input to accessibility actions on the conversation's own apps.

- Passed: `snapshot`, `find`, `get`, `is`, `screenshot`, `click`,
  `right-click`, `set-value`, `clear`, `select`, `toggle`, `check`,
  `uncheck`, `expand`, `collapse`, `scroll`, `scroll-to`, `wait`, the
  `list-*` commands, the window commands and agent-desktop's own `status`,
  `permissions`, `skills` and `help`.
- Refused, with the command to use instead: `--headed`, `type`, `press`,
  `key-*`, `focus`, the mouse commands, `double-click`, `triple-click`,
  `hover`, `drag`, the clipboard, the notifications, `open-system-surface`,
  `cursor-overlay`, `launch` (use `run`) and `batch`. A `--surface` other than
  an app's own window, menu, sheet, popover or alert is refused. The keyboard,
  mouse, clipboard, notifications, taskbar and Dock are the user's.
- Refused because they reach past the app's window: `--screen` (a whole
  display), `--screenshot` and `--debug` (an HTML capture), `wait --event` and
  `wait --notification`. `permissions` only reads: `--request` and `--guide`
  open prompts and settings that are the user's to answer.
- `close-app` finds the app by its name, which may be the user's copy:
  Windows refuses it, macOS refuses `--force` and checks the name as `--app`.
  `boite desktop stop` ends the conversation's apps.
- Type text with `set-value @ref "text"`, press a button or menu item with
  `click @ref`.
- `env` is refused: an environment puts no window on these desktops.
- `start` takes no size: the desktop has the size of the screen.
- The folder is a fresh `boite-desktop-*` under the temporary folder with the
  app logs and `AGENT_DESKTOP_HOME`. Apps keep the user's `HOME`.
- An app that keeps one copy per user would hand a new launch to the user's
  running copy, which opens the window on the user's screen. Chromium
  browsers (Chrome, Edge, Brave, Vivaldi, Opera) and the Electron editors (VS
  Code, Cursor, Windsurf) get `--user-data-dir=<folder>/profiles/<app>`,
  Firefox `-no-remote -profile <folder>/profiles/firefox`, unless the command
  gives a profile; Firefox keeps `-no-remote` even then. They start with a
  fresh profile; copy in what one needs. macOS `open` is refused: the app it
  starts is one Boite does not track. Explorer is refused, and so are Notepad, Calculator, Paint, Office, Teams,
  Discord, Slack, Spotify, Steam, Obsidian and Windows Terminal while the user
  runs them.

### Windows

The core creates a desktop named `boite-<id>` in the interactive window
station `WinSta0` with `CreateDesktopW`. No screen shows it and no keyboard or
mouse reaches it. A process lives on the desktop that its
`STARTUPINFO.lpDesktop` names, and its children inherit it. The core starts
each app, and the CLI each agent-desktop command, through a launcher:
`boite-core --desktop-exec WinSta0\boite-<id> <program> [args...]` starts the
program there, waits for it and returns its exit code. The launcher is a
normal child of the core, so the app stays in the conversation's job, its
trace and its log, and stopping the launcher's tree stops the app. A `.cmd` or
`.bat` runs through `cmd.exe`, each argument escaped so that `&`, `|` or
`%NAME%` stays text.

UI Automation, `PrintWindow` and Windows Graphics Capture work on a hidden
desktop: snapshots, accessibility actions and screenshots behave as on screen.
Input made with `SendInput` only reaches the desktop on screen, which is why
`press` and `--headed` are refused rather than sent to the user's front app.

The folder's DACL grants only the user's account, set before anything is
created in it: agent-desktop refuses a state folder another principal may
open, and a temporary folder often lets in more.

Limits:

- A core running in session 0, as a service, or outside `WinSta0` gets no
  desktop, and `status` says why.
- A single-instance app missing from the list above hands its window to the
  user's copy the same way; the window then shows on the user's screen.
- The clipboard is shared with the user's desktop; agent-desktop's clipboard
  commands are refused, and an app's own Copy button still writes it.

### macOS

macOS has no hidden desktop that accessibility reaches, so the apps run in the
user's session, behind the user's windows. `run TextEdit`, or the path of a
`.app`, opens the bundle with `open -n -g -W -a <bundle> [--args ...]`:

- macOS kills an Apple app's executable that a parent other than launchd
  starts, so the bundle goes through LaunchServices.
- `-n` makes a new copy beside any the user runs, `-g` leaves the user's front
  app in front, and `-W` keeps `open` the core's child until the app quits.
- The core finds the copy's pid among the new processes running the bundle's
  executable (`Contents/MacOS/<its CFBundleExecutable>`), so a copy the user
  opens at the same moment is never taken for it. A third-party app carries
  the mark `--env BOITE_DESKTOP_LAUNCH=<random>` gave it, which `ps -E`
  shows. SIP hides an Apple app's environment even from its own account, so
  for it the core reads `lsappinfo info -only LSParentASN <pid>`, where
  LaunchServices names the pid of the `open` that asked for the app.
- A stop sends `SIGTERM`, then `SIGKILL` after 3 s, to each such app that
  still passes that check, so a reused pid is never signalled. An app found
  after a stop began is stopped as soon as it is found.
- The app gets the user's environment from LaunchServices, not the core's.

A program that is no bundle runs as the core's child.

Every agent-desktop command must aim at an app the conversation started, the
running apps and the processes under them:

- `--window-id` must name one of their windows.
- `--app` must name one of their apps. When the user runs the same app too,
  the command is refused and names the conversation's window to use with
  `--window-id`.
- A ref from a snapshot is accepted right after the command, as
  `snapshot --root` and as `wait --element`: snapshots only reach those apps.
- `wait --window`, `--text`, `--surface`, `--menu` and `--menu-closed` need
  `--app`: agent-desktop ignores `--window-id` there and watches the front app.
- A command with no target, which would read the user's front app, is
  refused.
- `list-apps` and `list-windows` show only those apps.

agent-desktop needs the Accessibility permission, and Screen Recording for
screenshots, granted in System Settings > Privacy & Security to the app that
launches it: Boite, or the terminal running the core.
`boite desktop permissions` says what is missing. The user grants it, or runs
`agent-desktop permissions --guide` from a terminal of their own.

## Codex Computer Use

OpenAI's Codex Computer Use is the broker the ChatGPT desktop app ships to
drive apps on Windows and macOS. With the `codexComputerUse` setting on
(Settings > Experiments, Nightly and Dev builds, off by default, see
[experiments.md](experiments.md#codex-computer-use)) and the broker installed,
`boite desktop` uses it instead of agent-desktop. Off, or with no broker, the
desktop is exactly the agent-desktop one above; Linux always is. The broker
runs no model: each `boite desktop` command is one of its tools, chosen by the
calling agent.

The port follows the reference MCP server
[jellyfish-p/codex-computer-use-mcp](https://github.com/jellyfish-p/codex-computer-use-mcp)
(a fork of tmustier/codex-computer-use-mcp, MIT), without its zod schemas and
without its MCP server; its notice is in `THIRD_PARTY_NOTICES.md`. The code is
in `packages/core/src/desktop/codex-computer-use/`, the arguments of each tool
in `packages/contracts/src/codex-computer-use.ts`.

### Commands

`boite desktop help` lists the active backend's commands and names it, and
`boite desktop status` (`--json` too) prints `backend:`. While the setting is
on but the broker cannot run, status keeps agent-desktop and adds
`Codex Computer Use unavailable: <reason>`.

| Command | macOS tool | Windows tool |
| --- | --- | --- |
| `list-apps` | `list_apps` | `list_apps` |
| `list-windows`, `window --window <id>` | refused | `list_windows`, `get_window` |
| `app-state --app <app>` | `get_app_state` | refused, use `window-state` |
| `window-state --app <app> --window <id> [--text] [--no-screenshot]` | refused, use `app-state` | `get_window_state` |
| `click [@N] [--x X --y Y] [--button] [--count]` | `click` | `click` |
| `type "text"`, `key <key>` | `type_text`, `press_key` | `type_text`, `press_key` |
| `set-value @N "value"`, `secondary-action @N <action>` | `set_value`, `perform_secondary_action` | the same |
| `scroll` | `@N --direction --pages` | `--x --y --dx --dy` |
| `drag --from X,Y --to X,Y` | `drag` | `drag` |
| `select-text @N "text"` | `select_text` | refused |
| `launch <app>`, `activate` | refused, use `run` | `launch_app`, `activate_window` |

macOS commands take `--app`, Windows ones `--app` and `--window`. `@N` is an
element index from the last state. `--json-args '<json>'` gives the tool's own
arguments, over the flags. `--json` prints the whole answer. `status`, `stop`
and `run` stay: `run` starts an app on the user's own session (on Windows no
hidden desktop is made, on macOS `open -n -g` as before). An agent-desktop word
(`snapshot`, `screenshot`, `press`, `find`, `wait`, `focus`) is refused with the
command to use instead.

Arguments are checked in the core before the broker sees them; a bad one is
refused naming the field and what it expects. Screenshots and other images
are written as files (0600) to `<tmp>/boite-computer-use/<thread>/`, and the
command prints their paths; base64 never reaches the agent's output. The
folder goes when the conversation is archived.

### Detection

`desktop/codex-computer-use/detect.ts` answers `{available: true, platform,
version}` or `{available: false, reason}` in words for the owner. The answer
is cached and checked again when a watched file or one of the found broker's
files changes (a few stats) or after ten minutes. The signature checks sit behind `ProcessPlatform.codeSignature`
(`platform/code-signature.ts`).

- macOS: the codex bundled in `/Applications/ChatGPT.app`, and the
  `SkyComputerUseClient` of `~/.codex/computer-use/Codex Computer Use.app`
  (or the older location inside ChatGPT.app). Both must be signed for Team ID
  `2DC432GLL2` (`codesign --verify --strict`, then `codesign -dv`), reached
  through no link, and the codex must report a `codex-cli` version.
- Windows: two sources, and the one with the higher `@oai/sky` version
  wins (the Store package on a tie). The Microsoft Store (MSIX) package
  `OpenAI.Codex`, whose install folder Windows PowerShell's
  `Get-AppxPackage` reports, holds
  `app\resources\cua_node\bin\node_modules\@oai\sky` and
  `app\resources\codex.exe`. The per-user install holds the newest runtime
  under
  `%LOCALAPPDATA%\OpenAI\Codex\runtimes\cua_node\<version>\bin\node_modules\@oai\sky`
  and the newest `OpenAI\Codex\bin\<dir>\codex.exe`; the Store app can
  leave an old one there. The chosen `@oai/sky` needs its `package.json`, its
  two Windows modules and the helper for the processor
  (`codex-computer-use.exe` or `codex-computer-use-arm64.exe`). The helper and
  codex.exe must pass Authenticode (`Valid`) with `O="OpenAI OpCo, LLC"` in
  the signer.

The home folder comes from the account (`os.userInfo()`), never from `HOME`
or `USERPROFILE`, which an agent could set.

### Broker

The broker runs in the core's process tree, never in the agent's shell, one
per conversation, started by its first command and registered with the
process registry (`procs.spawnPiped`).

- macOS: the ChatGPT app's `codex app-server --stdio`, with a temporary
  `CODEX_HOME` that holds no credential and a private `config.toml` whose only
  MCP server is `SkyComputerUseClient mcp`; model, shell, plugins, memories,
  history and analytics are off. The core sends `initialize`, `initialized`, an
  ephemeral `thread/start`, then one `mcpServer/tool/call` with
  `server: "computer-use"` per command. Any `turn/` or `item/` message means
  a model turn and ends the broker.
- Windows: the core starts itself as a child,
  `boite-core --codex-computer-use-host <package> <helper> <codex>`
  (`sky-host.ts`), which loads the official `computer_use_client.js` and
  `helper_transport.js` and serves the core over JSON lines. The official
  modules never load in the core. It installs the `nodeRepl` host the modules
  expect, and sends `x-oai-cua-approved-app` for an app approved in this
  session.

### Approvals

The broker asks before it uses an app (an MCP elicitation on macOS, the
`nodeRepl` elicitation on Windows). Boite shows each request as a permission
card on the conversation (`mcp:computer-use`). Allowed, the broker gets the
shortest approval it offers (`session` before `once`); declined, unanswered
within five minutes, or asked while no turn of the conversation runs, the
command fails and says why. Nothing is accepted without the card. Approvals
last until the conversation's broker stops.

### Input on Windows

The Windows helper sends real input to the user's own desktop: while a
command runs, it holds the mouse and keyboard. Boite ends the helper's turn,
which gives them back, 15 seconds after the agent's last command, when the
agent's turn finishes, and when the broker stops. On both Windows and macOS,
the broker refuses a second command while one runs in the same conversation.
On macOS the broker's turn ends the same way, through the client's own
`turn-ended` command, with the component's CODEX_HOME; for an app inside an
older ChatGPT bundle, a private CODEX_HOME in the broker's temporary folder
whose `computer-use/` links to the verified app.

While Codex Computer Use is the backend on Windows, `boite desktop run`
starts apps on the user's own desktop (session kind `session`). A desktop
made for the other backend goes before `status`, `start` or `run` use it:
turned off, the user's desktop is dropped before agent-desktop could act on
it without an approval card; turned on, a hidden desktop the broker cannot
see is dropped. A stop, the setting turned off or the core stopping while
detection runs closes the conversation's broker entry, and the command fails
before any broker starts.

### Limits

- Windows and macOS only, with the ChatGPT desktop app and its Computer Use
  turned on; Boite never installs or starts ChatGPT.
- The broker sees and acts on the user's real apps, not a private desktop:
  the macOS [target checks](#macos) of agent-desktop do not apply, the
  approval card does.
- A command waits at most ten minutes, its approval card five.
- A conversation under an execution policy is refused, and the admin policy
  key `agentDesktop: false` refuses it and stops running brokers.
- `desktop.computerUse` is an agent method for the agent's own conversation;
  a paired device cannot call it.

### Lifetime and tests

The broker stops, ending its turn and its processes (registry tree stop only,
never by name), on `boite desktop stop`, when the conversation is archived,
when the setting is turned off, when the policy turns the desktop off, and when
the core stops.

`packages/core/test/codex-computer-use.test.ts` runs on any machine with
fakes: detection per platform on a fake disk and fake signatures, the cache,
the argument checks, the CLI words and help per backend, images written as
files with no base64 on stdout, backend selection (off, on and available, on
and unavailable, the policy), the app-server protocol against a fake
`codex app-server` (initialize, thread, tool call, an approval allowed and one
declined on the card, a model turn refused, stop), and the Windows host
against a fake `@oai/sky` package (approval, session memory, end of turn,
archive). The live test drives the real broker on Windows or macOS:

```sh
cd packages/core && BOITE_E2E_CODEX_CU=1 bun test test/codex-computer-use.live.test.ts --timeout 600000
```

It lists apps, opens Calculator (Notepad on Windows), reads its state, clicks
one button and stops; the test answers the approval cards. Elsewhere it is
skipped.

## Dexter pointer

`boite desktop point "<instruction>"` asks a Dexter-1
server the owner runs to move the mouse of the conversation's private Linux
desktop until a plain instruction is done: "Click the Save button", "Drag the
Apple card to the Basket box". It is for a target agent-desktop does not reach:
no `@ref` in the snapshot, or a ref action that did nothing. It sits behind the Dev
experiment `dexter-pointer` (setting `dexterPointer`, off), and reads its
server address from the machine setting `dexterPointerUrl`.

```sh
boite desktop point "Click the Close button"
boite desktop point "Drag the slider to 75" --timeout 60
boite desktop point "Click OK" --until release
```

It prints how it ended, the time, the model steps and the frames sent, such as
`complete in 1.12 s, 3 model steps, 34 frames (dexter-1)`. It exits 1 unless
the end is `complete` or `released`: `impossible` (the model found no way),
`timed out` (`--timeout`, 30 s by default, 120 at most) or `stopped`.
`--until release` ends at the first button release, as Dexter's own bench does
for a click, a drag or a menu; the default `done` waits for the server's step
status, needed for a double-click. Scrolling stays with `agent-desktop scroll`
and `scroll-to`: the model scrolls in macOS line units and the wheel of an X
display does not match them.

Linux only for now: on Windows and macOS the status and the refusal say so and
point to agent-desktop's `@ref` actions. `boite browser` runs a headless
Chrome with no X display, so it is not reachable this way; its frames and input
would go through the DevTools protocol instead, which is not built.

### How it plays

Three files in `packages/core/src/desktop/pointer/` port parts of Dexter's
`vla_protocol` and `vla_client` to TypeScript and carry its Apache 2.0 notice.
`protocol.ts` checks message fields in protocol 106 and names them in errors.
`player.ts` handles the steps, mouse policy and cursor deadzone. `client.ts`
runs the session. Boite's `msgpack.ts` provides the MessagePack codec.

The first `point` command loads these files. Each instruction uses one
WebSocket connection:

1. `config` (protocol 106, platform `linux`, no features), then
   `server_config`: control rate, request stride, play thresholds. The client
   plays step models that see an image of every capture and refuses another.
2. `view` with the whole desktop, `view_set` with the rectangle to capture.
3. `warmup` with one frame, `warmup_done`.
4. `session_begin`, `session_ready`, then `instruction`.
5. At the control rate (30 Hz): the rows due play on the desktop, then an
   `obs` goes with a JPEG of the capture (quality 50, the cursor drawn in),
   the pointer state and whether it asks for the next step. The server answers
   `actions`: rows of x, y, left, right and scroll, and a step status.
6. On any end: every button the play pressed goes up, then `session_end`.

The core holds the connection, so the key never reaches the agent's process.
The core reaches the desktop as an X11 client of its own
(`platform/x11-pointer.ts`): it speaks the X11 wire protocol on the display's
Unix socket with the desktop's MIT-MAGIC-COOKIE-1, takes frames with
`GetImage`, draws the cursor from XFIXES `GetCursorImage`, and moves the
pointer, presses buttons and turns the wheel with XTEST `FakeInput`. No helper
process and no library: Xvfb has both extensions. Bun encodes the JPEG.

A play stops, its buttons released, when the instruction is done, at the
timeout, when the agent's turn ends, on `boite desktop stop`, when the
conversation is archived, when the setting goes off, when the policy turns the
desktop off, and when the core stops. A stop that comes while a frame is
being captured sends no frame: neither the warmup nor the observation goes
out. One play runs per conversation at a time.
The model failing to answer for 10 s fails the play.

### Key and refusals

The key is the server's `DEXTER_SERVER_KEY`. The owner saves it in Settings >
Experiments under the Dexter pointer switch (`desktop.pointerKey`, owner only,
over loopback, Tailscale or HTTPS). It goes to `dexter-pointer-key.json` in the
data folder, an owner-only file (mode 0600 on Unix) outside the settings and
the journal; a file others can read is refused, never used. It is sent as a
bearer header and nowhere else: not in the settings, the status, a log or an
error. A server refusing it (HTTP 401 or 403, or close code 4401) fails the
play naming the field `key`; no server at the address names `dexterPointerUrl`.
A Release or Nightly build, where this Dev experiment does not run, refuses to
save a key (field `key`); it still answers whether one is saved and removes it.

With no virtual desktop on the machine, `desktop.status` gives the pointer as
unavailable with the reason the desktop gives, the same words `desktop.point`
is refused with.

`desktop.point` is an agent method for the agent's own conversation. It is
refused with the setting off, off Linux, under an execution policy (as the rest
of the desktop) and by the admin policy key `agentDesktop: false`. It is
outbound connection 54 of [network flows](network.md).

### Running the server

The server is upstream's, run by the owner on a machine with an NVIDIA GPU
(about 2.7 GB of memory for the model), never by Boite:

```sh
export DEXTER_SERVER_KEY="$(openssl rand -hex 32)"
dexter-server serve --host <address of the GPU machine> --port 8765 --device cuda:0
```

Bind it to the LAN or tailnet address the client reaches, not `0.0.0.0` on a
public interface, and open its port only to the address of the machine running
the Boite core, for instance with ufw:

```sh
sudo ufw allow from <address of the Boite machine> to any port 8765 proto tcp
```

Then set the address (`ws://<address of the GPU machine>:8765/ws`, or `wss://`
behind a TLS proxy) and the key in Settings > Experiments > Dexter pointer.
Frames of the desktop travel in clear over `ws://`: use it on a tailnet or a
trusted LAN, `wss://` elsewhere.

### Tests

`packages/core/test/dexter-pointer.test.ts` runs on any machine with fakes: the
msgpack codec and the message checks, a fake Dexter WebSocket server and a fake
desktop for the handshake and the key header, the frames sent, the rows played
in order, the `release` and `done` ends, every button released on a timeout and
on a stop, a wrong key named `key` and no server named `dexterPointerUrl`, the
address setting, the key file, the service refusals and the policy. The live
test plays on a real server and a real Xvfb desktop:

```sh
cd packages/core && BOITE_E2E_DEXTER=1 BOITE_DEXTER_URL=ws://<server>:8765/ws BOITE_DEXTER_KEY=<key> \
  bun test test/dexter-pointer.live.test.ts --timeout 300000
```

It opens an xmessage window, asks the server to click its Close button and
checks the window went away.

## Security

- Linux: the display takes only clients that hold its cookie, a random
  MIT-MAGIC-COOKIE-1 in a 0600 file. Another account on the machine cannot
  open it, read its apps or type into them. Xvfb listens on no TCP port.
- Linux: the session bus listens on a socket in the desktop's 0700 folder.
- On [Windows and macOS](#windows-and-macos), agent-desktop limits input to
  accessibility actions. On macOS it targets only the conversation's apps.
- [Codex Computer Use](#codex-computer-use) acts on the user's own apps.
  On Windows it sends mouse and keyboard input to the user's desktop.
  Boite shows the broker's app access requests on [permission cards](#approvals).
- A conversation under an execution policy is refused: what its desktop starts
  would run outside that policy. A desktop already open when the policy comes
  is stopped first, its apps with it.
- The `desktop.*` methods are agent methods for the agent's own conversation.
  A paired device cannot call them. A session must subscribe to the
  conversation first.
- An archived conversation can read its status and stop its desktop, but not
  start one or run a program.
- The [admin policy](enterprise.md) key `agentDesktop: false` blocks desktop
  starts, program launches, the agent-desktop download and Codex Computer Use
  commands. It also stops running brokers. `status` reports the restriction,
  and `stop` can still close an existing desktop.

## Lifetime

A desktop has no idle timeout. It stops when:

- the agent runs `boite desktop stop`;
- its conversation is archived or removed;
- its conversation comes under an execution policy;
- on Linux, Xvfb, the bus, the accessibility bus or openbox exits;
- the core stops.

A Windows or macOS desktop runs nothing of its own: it opens empty and lasts
until one of the other stops.

Stops that overlap share one teardown. A desktop still starting when its
conversation is archived or the core stops has its programs stopped at once
and never opens.
On Linux a stop ends the apps, then the stack from openbox down, then sends
`SIGKILL` to any process left whose environment carries the desktop's
`BOITE_DESKTOP_ID`, then deletes the folder. An app that daemonized out of its
process group is caught by that mark. On Windows it ends the apps, kills any
process that still owns a window on the hidden desktop, closes the desktop and
deletes the folder.

## Platforms

Linux, Windows and macOS, x64 and arm64. A Linux machine needs `xvfb`,
`dbus-daemon`, `at-spi2-core` and `openbox`; `dbus-send` is optional. On Debian
and Ubuntu:

```sh
sudo apt install xvfb dbus-daemon at-spi2-core openbox
```

`status` names the missing packages. Windows and macOS need nothing installed.

Chrome, Electron, Qt and GTK apps expose their tree. An app that draws
everything itself, such as a game, has none: use `screenshot` and coordinates.

## Tests

`packages/core/test/desktop.test.ts` covers the Xauthority layout, the
environment, tool detection, the validators and the argument parsing. A
release archive built in the test covers the agent-desktop install: one
download for concurrent calls, executable files, reuse by the next core, and
nothing installed from an archive or a file whose digest differs. With the
four tools installed, it also starts a real desktop. It checks that an app sees
the desktop's display and no Wayland, and that the display refuses a client
without the cookie. A fake stack covers a stop or an archive that comes while
a desktop starts or stops. It then checks that archiving leaves no marked process and
no folder. The CI's Linux core jobs install the tools and run it.

`packages/core/test/desktop-shared.test.ts` covers Windows and macOS: the
commands passed and refused, the macOS target checks and list filtering, the
app bundle executable, the Windows command line quoting, and the service with
fake hidden desktops. On Windows it starts a real hidden desktop, runs
`charmap` on it, checks that its window is on that desktop and that `stop`
ends it. A batch file run on a hidden desktop gets back arguments holding
`&`, `%PATH%`, quotes and carets unchanged, and runs none of them. On macOS,
in a GUI session that granted the terminal Accessibility and Screen Recording,
`BOITE_E2E_DESKTOP=1` opens Calculator, clicks 7, captures its window and
checks that the front app did not change; `BOITE_E2E_DESKTOP_SHOT=<file.png>`
keeps the capture.

`BOITE_E2E_DESKTOP=1` with agent-desktop and `google-chrome` on `PATH` adds a
live test: Chrome opens a page, agent-desktop finds its button in a snapshot,
clicks it, and the window title changes. A second conversation's Chrome then
opens on its own desktop, not in the first one's window.
