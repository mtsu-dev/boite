# Plugins

Open Settings, Plugins to add commands, skills or background services.
Plugins can also add buttons and tabs to Boite or launch a desktop app.

Install plugins only from publishers you trust. A plugin runs on the host
machine without a sandbox. Boite checks the download against the checksum
the publisher supplies. That check cannot tell you whether the code is safe.

## Install a plugin

![Plugins with a search field, status filters and From a URL](images/settings-plugins.png)

Settings, Plugins is a grid of cards: your installed plugins first, then the
recommended ones. Search plugins finds one by name or author, and Show narrows
the grid to All, On or Off.

To install a recommended plugin, press Install on its card.

To install one from a repository, the machine hosting your core needs Git, and
the repository must be readable without signing in: Boite does not use your
Git credentials.

1. Press From a URL and paste the Repository URL: its https URL, `owner/repo`
   for GitHub, or a page of it such as a branch, tag or commit page.
2. Optionally fill Branch, tag or commit. Left blank, Boite uses the ref the
   pasted page names, or the default branch.
3. Press Preview. Boite fetches the repository, reads the manifest and shows
   the source commit, the download URL, its SHA-256, and what the plugin adds
   and reaches. The plugin's download is not fetched or run yet. When Boite
   cannot read the repository (a wrong address, a private repository, no
   network) or Git is missing on the machine, one line under the field says
   so. A repository with no `boite-plugin.json` at its root is not a plugin,
   and one of the recommended plugins installs from its own card; the preview
   says so in a sentence. Changing the address or the ref clears the preview,
   and Escape closes the form.
4. Press Install. Boite installs exactly what the preview showed, even if the
   repository changed in between. A preview is valid for ten minutes.

You can also ask an agent: "add this plugin" with its link. The agent puts a
card in the conversation that opens the same preview, and you decide.
If the agent asks you to open Plugins, press Open settings on its card. Owners
can open the page from the card on a computer or phone.

## Permissions a plugin asks for

Before an install, and before an update that asks for more, Boite shows
"<name> wants to access your Boite" with one line per permission. Untick what
the plugin should not get, then press Allow.

| Permission | What it lets the plugin do |
| --- | --- |
| Read your conversations | Titles, messages, state, and the projects they sit in |
| Manage your conversations | Create, archive, rename, start a turn. It spends your agents' quota |
| See your projects | Icons, file lists and the skill menu |
| Manage your projects | Add, rename or archive a project |
| Read your todos | The todos of every project |
| Change your todos | Add, edit and remove project todos |
| See your agents | Mochis, delegated work and workflows |
| Direct your agents | Wake a mochi, write to a child, stop their work |
| Read your files | Any file of your projects, their changes and this machine's folders |
| Answer for you | Approves the tools and answers the questions agents ask you. Shown in red |
| See your screens | What an agent's browser, an emulator or a window shows |
| Use your screens | Taps, types and opens there |
| Read this machine's state | Load, usage, quotas, agents and settings |
| Show a conversation | Brings a conversation or a mochi to the front in the app |
| Change Boite's interface | Its code runs in the app: it can do anything you do. Shown in red |

- A plugin with a program also shows Runs a program on this machine, which
  you cannot untick.
- Permissions limit what the plugin asks Boite. They do not limit what its
  program reads or runs on the machine, Boite's own files included.
- No permission reaches your accounts and sign-ins, your secrets, other
  plugins, Boite's updates, pairing or your contacts. A plugin granted Change
  Boite's interface, or one that Reaches all of Boite, is not held to this.
- To change its grants later, press the gear on its card, then Edit under
  Authorizations. A running service or app restarts with the new ones.
- A message sent by a plugin names it under "By plugin". A conversation
  resumed by a plugin shows its name where work resumed. An archived conversation
  also records which plugin archived it.
- An older plugin shows Reaches all of Boite: its program gets your full
  access to Boite, not a list of permissions.

## Update a plugin

- A recommended plugin shows Update to and the version when a newer one is
  out. Boite checks a minute after it starts, then every six hours. Check for
  updates, behind the card's gear, asks now.
- When a check finds a release, the conversation view shows a notice with
  Update and Later, once per version.
- A plugin from a URL updates when you preview the same URL again at a newer
  branch, tag or commit. The preview names the version it replaces.
- A failed update keeps the version that worked.

## Turn off, run and stop

The switch on a card turns a plugin off without uninstalling it. Nothing of it
runs and agents no longer see what it adds; its files, data and settings stay.

The gear on a card opens the plugin's own settings, when it declares some,
with its Authorizations, source and updates.

A plugin with a service or a desktop app has Start, Stop and Restart behind
its gear, and a Start with Boite switch that decides whether it starts with
the app. After a crash Boite starts it again after 2, 10 and 30 seconds; a fourth
crash within five minutes leaves it Crashed until you start it.

On Linux without a display, a desktop app does not start, and its card says so.
A service runs anywhere, a headless server included.

## Plugins that change the interface

A plugin granted Change Boite's interface can add:

- buttons in a conversation's header, in the message box toolbar and at the
  foot of the sidebar;
- entries in a message's plugin menu, the puzzle button beside copy;
- tabs in the right panel, offered in its "+" menu;
- rows in the command palette.

They appear in every window of that core, the desktop app and your phones
included. That code runs as you: grant it only to a publisher you trust, as
you would a browser extension.

- When a plugin's interface fails, only that plugin's additions leave. Its
  card shows "Its interface stopped" with the error; Reload interface, behind
  its gear, tries again.
- Safe mode opens a window with no plugin interface: add `?safe=1` to the
  address. Boite also starts in Safe mode by itself when it closed while
  plugin interfaces were loading the time before. A notice says so, with a
  Load them button.
- A recommended plugin cannot bring an interface.

## Account pools

Some plugins keep several logins of an agent's command-line tool, under
Account pools behind their gear. Save current CLI login stores the login the tool
uses now, Use this account makes a saved one its default again, and Forget
account removes it. This changes the tool's default login, outside Boite too.
Boite's own accounts in Settings, Providers keep their own login.

## Remove a plugin

Press the gear on its card, then Uninstall, and confirm. Boite deletes the
plugin's folder in its data directory. Boite keeps the plugin's own data
folder, with any sign-ins it saved, and what the program saved elsewhere stays
where it is.

## Limits

- Each machine has its own plugins. With several machines connected, the
  Machine menu beside the heading switches between them.
- Only the owner installs, updates or removes plugins. A phone connected as
  the owner has the same page, with the gear opening as a sheet; a paired
  device has none.
- The download is limited to 64 MB, over https only.
- A plugin that is a script runs with Bun. Boite downloads Bun from GitHub
  once, about 50 MB, when the first such plugin is installed or runs.
- Plugins detected in your [brain](brain.md) folder are agent plugins, not
  these: install them through their agent.

## Write your own

A plugin is a Git repository with a `boite-plugin.json` at its root. The
[technical page](internals/plugins.md) walks through a complete example in five
minutes, the manifest fields, the permissions, the SDK, dev mode for testing
from a folder, and how to get a plugin recommended.

## Going further

- [Brain](brain.md): shared instructions and skills, with no program to run.
- [Secrets](secrets.md): what agents can and cannot read.
- [Accounts](accounts.md): Boite's own accounts per agent.
- See the technical reference on [plugins](internals/plugins.md).
