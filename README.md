<p align="center">
  <img src="apps/shell/src-tauri/icons-dev/128x128@2x.png" alt="boite logo" width="80" height="80" />
</p>
<h1 align="center">boite <sub>[bwat]</sub></h1>
<p align="center">
  Run coding agents on your computers and review their work from a desktop or phone.
</p>
<p align="center">
  <a href="https://github.com/mtsu-dev/boite/releases">Downloads</a> ·
  <a href="docs/README.md">Documentation</a> ·
  <a href="docs/server.md">Self-host</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/media/boite-dark.gif" />
  <img src="docs/media/boite-light.gif" alt="A finished conversation in Boite: the panel opens on its surfaces, shows the two reviewer subagents, then the code changes" width="100%" />
</picture>

## Get started

Boite is open source and in beta. Install the latest stable release with one
command, or download it as in step 1:

```sh
# Linux and macOS
curl -fsSL https://raw.githubusercontent.com/mtsu-dev/boite/main/scripts/install/install.sh | sh
```

```powershell
# Windows
irm https://raw.githubusercontent.com/mtsu-dev/boite/main/scripts/install/install.ps1 | iex
```

> [!WARNING]
> Nightly prereleases are unstable and may contain bugs or unfinished changes.
> Back up your Boite data before installing or switching channels.

1. [Download the latest stable release](https://github.com/mtsu-dev/boite/releases/latest)
   for Windows, macOS or Linux. The [install guide](docs/install.md) lists
   the packages by processor and explains when to choose Nightly.
2. Open Settings, Providers. Choose a [supported agent](docs/supported-agents.md)
   such as Claude Code or Codex. Boite installs it when it can. Use an
   existing command-line login or [sign in](docs/accounts.md) from Boite.
3. Choose Work in a folder of mine to open a project, or start in Drafts.
   Pick a model and a [permission mode](docs/permissions.md) below the
   message box. Send a task.
4. Open the [right panel](docs/panel.md) and choose Changes to review the
   diff. Open Files to read or edit a file. You can also follow the
   [agent's browser](docs/browser.md) while it tests a page.

The agent works on the machine that holds the folder. You can close the
conversation and come back to it from a [paired phone](docs/phone.md).
Keep the host running. To work across computers, [connect your machines](docs/machines.md)
or [run a server](docs/server.md).

## Work on a project

- Give each task a [conversation](docs/conversations.md). Use a separate
  Git worktree when two tasks need to edit the same project independently.
- Ask [subagents](docs/subagents.md) to review different parts of a change.
  For work that must happen in order, use a [workflow](docs/workflows.md).
- Put recurring work on a [mochi's schedule](docs/mochis.md). Follow its
  results in Activity and check [account limits and usage](docs/usage.md).
- Ask a [council](docs/council.md) for independent opinions. To keep an
  agent working until a reviewer accepts the result, set a [reviewed goal](docs/goals.md).

The [user guide](docs/README.md) covers the current source tree. Some
features may reach [Nightly](docs/updates.md) before the next stable release.

## Development

Boite has a Bun core, a Svelte 5 UI and a Tauri 2 desktop shell. Install the
Bun version named in `package.json`, then try the UI with sample data:

```sh
bun install --frozen-lockfile
bun run dev:ui
```

Open the local URL with `?fake=1` to use it without any agent. To build the
desktop app, with Rust and the system packages in place:

```sh
bun run build:shell
```

[Build from source](docs/internals/building.md) gives the full sequence for
each system and where the installers land.
[Contributing](CONTRIBUTING.md) covers contributions and checks. The
[development guide](docs/internals/development.md) covers the real core, desktop
builds and the sample project. See the [technical reference](docs/internals/README.md) for details.

## Thanks

Thanks to [T3 Code](https://github.com/pingdotgg/t3code) for inspiring Boite.

This project also follows
[Boite Legacy](https://github.com/beboite/boite-legacy), the earlier terminal-based app.

## License

[MIT](LICENSE). Copyright © 2026 boite contributors.

<a href="https://mtsu.dev"><img src="https://mtsu.dev/press/mtsu-icon-1024.png" width="32" alt="MTSU" align="left" /></a>
Made by [MTSU](https://mtsu.dev).
