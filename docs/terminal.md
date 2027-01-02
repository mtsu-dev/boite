# Terminal

Open a terminal to run your own commands while the agent works. The shell
starts in the conversation's working folder on the machine that runs it.
Check the folder before you run a command, especially if you use several
worktrees.

## Open and close the terminal

The shortcuts on this page use Ctrl. On macOS, press Cmd instead.

1. Press `Ctrl+J`, or open the panel menu in the conversation header and pick
   Terminal in its menu. On a computer, the menu lists Terminal once Settings,
   Appearance, Buttons shows it; on a phone it is always there. The shell
   takes the keyboard at once: what you type while it starts is sent to it.
   Press `Ctrl+J` again to hide the drawer and go back to the message box.
   With no conversation open, `Ctrl+J` says to open one first.
2. Drag the drawer's top edge to set its height. Each device keeps its own.
3. Hiding the drawer stops nothing. The cross ends the shell that has the
   keyboard, and a tab's cross ends every shell of that tab.

In a mochi chat, `Ctrl+J` keeps you in that conversation.

The shell keeps running when you switch conversations, reload the app, open a
second window or quit the app: the screen comes back with its recent output.
It also keeps running through an update or a restart of Boite, with what it
printed meanwhile, except for [the one update](updates.md#during-an-app-update)
that brings your conversations into another form. To end the shells and the
agents with Boite instead, set `BOITE_KEEPER=0` in the environment Boite starts
with. Archiving the conversation closes its shells. Stopping a turn ends what the
agent started, never your shell.

![A terminal drawer below the conversation](images/terminal.png)

## Tabs and splits

- New terminal opens a shell in a new tab. Split right and Split down put a
  shell beside or under the active one. A tab splits in one direction only:
  Split down in a tab split right stacks all of its shells, and the reverse
  sets them all side by side. Drag the line between two panes to
  resize them. Shells stacked by Split down keep a few rows each: while
  their tab shows, the drawer does not get shorter than they need.
- A tab holds up to four shells, and a conversation runs at most 16. At a
  limit, New terminal or the split buttons are greyed out with the limit in
  their tooltip, and their keys say it instead of reaching the shell.
- Tabs are named Terminal 1, Terminal 2 and so on; a split tab takes the name
  of its first shell, and its tooltip names each. A lone shell shows its
  folder after its name, except on a phone-width screen. With several tabs, each shows its folder only when
  they are not all in the same one, and a narrow drawer leaves the folders to
  the tooltips. When the tabs do not fit, arrows at both ends scroll them, and
  the tab you open or pick always scrolls into view.
- On a phone-width screen each shell is its own tab, in a row under the
  drawer's buttons. The split comes back on a wider screen.

## Which shell runs

| System | Shell |
| --- | --- |
| Windows | PowerShell 7 if installed, else Windows PowerShell, else `cmd.exe` |
| macOS and Linux | Your `$SHELL`, else `/bin/bash`, else `/bin/sh` |

To pick another one, set `BOITE_TERMINAL_SHELL` in the environment Boite
starts with. In bash and PowerShell, Boite adds a few lines at start to mark
each prompt; nothing is written into your own files.

## Work in the shell

- With bash or PowerShell, each command gets a dot left of its prompt: green
  when it succeeded, red when it failed (the tooltip gives the exit code), and
  pulsing while it runs.
- Find in the terminal (`Ctrl+Shift+F`) highlights matches, the current one
  in the accent colour. Enter goes up the scrollback, Shift+Enter down. Past
  2000 matches the counter reads 2000+.
- Recent commands (`Ctrl+Shift+H`) lists the shell's history with a search.
  Enter runs it, Shift+Enter puts it at the prompt.
- `Ctrl+Up` and `Ctrl+Down` jump to the previous and next prompt. When the
  previous prompt has left the scrollback, `Ctrl+Up` goes to the oldest line
  kept.
- A right click copies the selection, or pastes when nothing is selected.
  Shift and right click shows the browser's menu. Alt and click moves the
  cursor to the pointer.
- What you type or paste while a program reads nothing waits for it, up to 32 MB.
  Past that Boite drops it, and all you type after it, and says so in the
  terminal: press `Ctrl+C` to end the program, then paste again. As in any
  terminal, `Ctrl+C` also drops what the program had not read.
- Links in the output open in your browser on a click.
- The `boite` command is on the shell's PATH, as it is for the conversation's
  agent, and works on this conversation: `boite help` lists what it does, such
  as `boite workflow list`. Typed here, it acts as you, not as the agent.

## Keys

While a shell has the keyboard, these act on the drawer instead of reaching
the shell:

| Key | Action |
| --- | --- |
| `Ctrl+N` | New terminal in a new tab |
| `Ctrl+D` | Split right |
| `Ctrl+Shift+D` | Split down |
| `Ctrl+W` | Close the shell |
| `Ctrl+PageDown`, `Ctrl+PageUp` | Next or previous tab |

Because `Ctrl+D` splits on Windows and Linux, type `exit` there to end a
shell. Other Ctrl-letter keys
such as `Ctrl+K`, `Ctrl+S` and `Ctrl+F` reach the shell, and the up arrow and
`Ctrl+R` stay the shell's own history. On Windows and Linux, `Ctrl+C` copies
a selection or interrupts when nothing is selected, and `Ctrl+V` pastes.
Settings, Keyboard, Terminal changes these keys.

## Run one command from the message box

To run a single command and keep what it printed in the conversation, type it
after a `!` at the start of the message box, then press Enter. For example,
`!git status` or `!npm test`. Typing `/` and picking the `!` row writes the
`!` for you.

- The command runs in the conversation's folder with the same shell as the
  drawer. The agent does not see it and no turn starts, so it costs nothing,
  even while the agent is working.
- While it runs, a Running line above the message box shows the command. Its
  cross stops the command.
- When it ends, a You ran line appears in the conversation with the command,
  how it ended and its output. The line opens and closes like a tool step.
- ArrowUp in an empty box brings the command back, with its `!`, to run it
  again.
- To send a message that starts with `!` to the agent, put a space before the
  `!`.

The command needs a conversation that has a first message, and it takes text
only: no attachments. It stops after 10 minutes, and only the last 64 KB of
its output are kept. Four commands can run at once in one conversation. Use the
drawer for a program that asks questions or draws a full screen.

## Settings

For this device:

- Settings, System, Terminal and scrollbars, Terminal cursor: Bar (the
  default), Block or Underline.
- Settings, General, App, Draw terminals on the GPU: on by default. Turn it
  off if a terminal draws badly; it applies to terminals opened next.

## Sign in from a terminal

Some agents sign in through a menu in a terminal rather than a web page. Boite
opens that sign-in in the same kind of shell.

1. Press Sign in for that agent in Settings, Providers.
2. Answer its questions in the terminal.
3. Press Close the terminal once you are signed in.

[Accounts](accounts.md) explains the sign-in of each agent.

## Limits

- A paired phone has no terminal and cannot run a `!` command: a shell on
  the machine gives more access than a phone holds.
- On Windows, mouse clicks do not reach full-screen programs such as vim or
  htop. Their screen and colors work.
- After five minutes hidden, a screen is rebuilt from about the last
  260,000 characters of output when it shows again, so older scrollback is gone.
- zsh, fish, cmd, sh and the macOS login bash run without the prompt dots.

## Going further

- [Shortcuts](shortcuts.md): every key of the app.
- [Accounts](accounts.md): signing in to each agent.
- [The right panel](panel.md): files, changes and tools beside the chat.
- [Phone](phone.md): what a paired phone can and cannot do.
- See the technical reference on [terminal](internals/terminal.md)
