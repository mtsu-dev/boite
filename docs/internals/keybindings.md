# Keybindings

The UI defines default shortcuts; `<dataDir>/keybindings.json` stores overrides.
The core reads the file at startup and watches for changes, publishing them
through `keybindings.get` and `keybindings.updated`. Clients update keyboard
handling, palette hints, tooltips and the Keyboard settings page together.

## From Settings

The Keyboard page groups the commands (General, Side panel, Thread and
composer, Terminal, Theme) under a search field that matches a label, an id or a chord.
Clicking a chord starts recording: hold the modifiers, press the key, and the
row saves on the key press. Escape alone cancels, as does leaving the window.
Saved or cancelled, the keyboard goes back to the chord of that row.
A live region in the page's bar, there from the start, says that it was cancelled.
A chord with no modifier is refused on the row. A chord another command
already has asks first, and "Move it here" takes it from that command. The row's
reset button returns one command to its default; each key's clear button takes
that key away, the last one leaving the command with no key; Reset all removes
every known entry. The add button records one more key after the others. Each
key of a command outside the Terminal section and the wheel's carries a "Where
it works" choice (everywhere, `terminal`, `outside-terminal`); a choice that
puts the key where another command answers to it asks first, as a recorded
chord does, and "Move it here" takes only that key from the other command.
The page writes the command's whole list in its shortest form.

The `zoom-wheel` row records the wheel instead of a key: hold the modifiers and
turn the wheel, and the row saves on the first turn, without the page
scrolling. A key pressed there is refused on the row, and so is a wheel turned
with no modifier or with Shift alone. While that row records, the old chord
zooms nothing.

Every change goes through the core: `keybindings.set` writes one entry (a
chord, a list, or `null`) and
`keybindings.reset` removes one entry, or every known one. The file is deleted
only when nothing is left in it, so a file holding an unknown key survives a
Reset all. Other entries stay as written, unknown ones included, so the page and a text
editor edit the same file. The core writes a temporary file and renames it
over, reads it back at once, and announces the table like any other change. A
file that is not JSON is refused rather than overwritten, with its path, and
the page shows that message on the row.

## The file

`<dataDir>/keybindings.json`, beside `journal.db` ([development.md](development.md)
says where the data directory is). A JSON object of command ids to chords,
to a list of keys, or to `null` to take a key away:

```json
{
  "new-thread": "mod+shift+n",
  "palette": ["mod+p", { "key": "mod+shift+p", "when": "terminal" }],
  "sidebar": null
}
```

A list item is a chord, or `{ "key": chord, "when": context }` with `when`
`terminal` (only while a terminal screen has the keyboard) or
`outside-terminal` (everywhere else, so the terminal's program gets the key).
`parseKeybindingEntry` in `packages/contracts/src/keybindings.ts` reads an
entry for the core, the fake client and the page alike, and hands it back in
its shortest form: one key that works everywhere is a plain chord, an empty
list is `null`, so a client older than lists still reads every entry the page
did not give a second key or a place. Such a core refuses a list on
`keybindings.set`; settings sync to it then fails its keybindings stage and
puts back every entry it had already changed there.

The core watches the directory and reads the file 120 milliseconds after the
last write, including saves that rename a temporary file. It publishes the
whole table without a restart or reload.

## The chords

A chord is modifiers, then one key, joined with `+`, case and spaces ignored.

- Modifiers: `mod`, `ctrl`, `alt`, `shift`, `meta`. `mod` is Ctrl on Windows
  and Linux and Cmd on macOS, and is what the defaults use. `cmd`, `command`,
  `option`, `control` and `win` are read as their platform name.
- Keys: a single character (`k`, `,`, `/`), or a name: `enter`, `escape`,
  `tab`, `space`, `backspace`, `delete`, `insert`, `home`, `end`, `pageup`,
  `pagedown`, `up`, `down`, `left`, `right`, `f1` to `f24`. `comma`, `period`,
  `slash`, `minus`, `equal` and `plus` name their character; `mod++` is Mod
  and the plus key.
- `wheel` ends a chord turned rather than pressed: `mod+wheel`, `alt+wheel`,
  `mod+shift+wheel`. Only `zoom-wheel` takes it, and `zoom-wheel` takes nothing
  else. A wheel chord never fires on a key, nor a key's on the wheel.
- A chord needs `mod`, `ctrl`, `alt` or `meta` unless its key is a function
  key. A bare letter, or Shift alone, is typing and is refused; a bare wheel,
  or Shift alone with it, is scrolling and is refused too.
- A chord matches its exact modifiers: `mod+b` does not fire on Ctrl+Alt+B.
  A file entry on a chord another command answers to in the same place is
  refused by the client and listed under "Refused"; the command keeps its
  other keys, or its default when none is left.

## The commands

| Id | Default | What it does |
|---|---|---|
| `new-thread` | `mod+n` | A draft in the open project |
| `palette` | `mod+k` | The command palette, also the search button over the thread list |
| `sidebar` | `mod+s` | Fold or unfold the thread sidebar |
| `panel` | `mod+alt+b` | The right panel, on an open thread |
| `browser` | `mod+shift+j` | The conversation's browser, on every client |
| `changes` | `mod+shift+c` | The changes surface, the working tree of the thread |
| `files` | `mod+shift+f` | The files surface, the tree of the working directory |
| `tasks` | `mod+shift+k` | The tasks surface, the agent's list and the project's |
| `terminal` | `mod+j` | The thread's shells under the chat ([terminal.md](terminal.md)) |
| `terminal-new` | `mod+n` | In a terminal: a shell in a new tab |
| `terminal-split` | `mod+d` | In a terminal: a shell beside the active one |
| `terminal-split-vertical` | `mod+shift+d` | In a terminal: a shell under the active one |
| `terminal-close` | `mod+w` | In a terminal: end the active shell |
| `terminal-find` | `mod+shift+f` | In a terminal: find in its output |
| `terminal-history` | `mod+shift+h` | In a terminal: the shell's recent commands |
| `terminal-previous-command` | `mod+up` | In a terminal: scroll to the previous command |
| `terminal-next-command` | `mod+down` | In a terminal: scroll to the next command |
| `terminal-next-tab` | `mod+pagedown` | In a terminal: the next tab, after the last the first |
| `terminal-previous-tab` | `mod+pageup` | In a terminal: the previous tab, before the first the last |
| `close-surface` | `mod+w` | The active surface of the panel, never the window |
| `settings` | `mod+,` | Settings |
| `stash` | `mod+shift+s` | Put the composer text aside, or take it back |
| `send-and-draft` | `mod+enter` | Send; from a draft, open a fresh draft on the same choice; in an existing conversation, stay in it |
| `add-project` | none | The folder dialog in the shell, General in a browser |
| `pin` | none | Pin or unpin the open thread |
| `rename` | none | Rename the open thread |
| `retitle` | none | Ask the agent for the open thread's title again ([titles.md](titles.md)) |
| `import-session` | none | Import a Claude Code or Codex session into the open thread's project ([imports.md](imports.md)) |
| `zoom-wheel` | none | In the desktop app, the interface size from the wheel: up enlarges, down shrinks, one step of the Zoom ladder per notch. A wheel chord such as `mod+wheel` ([development.md](development.md#faces-and-zoom)) |
| `trace` | none | The trace surface |
| `appearance` | none | The Appearance tab |
| `providers` | none | The Providers tab |
| `pair` | none | General, where a phone pairs |
| `theme-dark`, `theme-light`, `theme-system` | none | The theme |
| `archive` | none | Archive the open thread |
| `reopen-thread` | `mod+shift+t` | Restore the thread archived last and open it, by the core's archive time: one put away from another computer, the phone or an agent counts too, an automatic archive after a merged PR does not |
| `copy-answer` | `mod+alt+c` | Copy the open thread's last answer |
| `find` | `mod+f` | Search the open thread; Enter and Shift+Enter walk the matches, Escape closes |
| `focus-composer` | `mod+l`, outside a terminal | The message box, from anywhere; a terminal keeps Ctrl+L, its clear screen |
| `region-next`, `region-previous` | `f6`, `shift+f6`, outside a terminal | The next or previous area on screen, round the list in `lib/regions.ts`: sidebar, conversation, message box, panel, tour card. Each root carries `data-region`; the keyboard lands on the open row, the last message, the box, the active tab, the tour's Next |
| `thread-previous`, `thread-next` | `alt+up`, `alt+down`, outside a terminal | The previous or next conversation row the sidebar draws (`drawnRows` in `lib/sidebar-rows.svelte.ts`), round the list, then the message box |
| `waiting-previous`, `waiting-next` | `alt+shift+up`, `alt+shift+down`, outside a terminal | The previous or next conversation marked waiting (a permission or a question, its own or a sub-agent's), in the sidebar's order then the rest; the open one waiting first takes the keyboard to its card |
| `project-previous`, `project-next` | `mod+alt+pageup`, `mod+alt+pagedown`, outside a terminal | The previous or next project the sidebar draws (`drawnProjects`): its newest conversation on screen, else its own row |
| `thread-1` to `thread-9` | `alt+1` to `alt+9` | Open the thread in that row of the sidebar, counted from the top of what it shows |

The conversation moves take Alt alone, since GNOME keeps Ctrl+Alt with Up or
Down for its workspaces; on macOS the message box gives up Option+Up and
Option+Down, its paragraph start and end. The six list moves stand aside while
the palette, an open menu, listbox or picker, the message box's slash or
mention list, or a text field other than the message box has the keys (`arrowsTaken` in `lib/app-keys.ts`). All eight
moves and `focus-composer` are `outside-terminal`, so a terminal's program keeps
F6 and Alt with an arrow; `terminal` (`mod+j`) is the way out first.
None of them acts from inside an open modal dialog (`inModal`), which keeps
the keyboard until it closes. One key per
command on every platform: the table has no per-platform default.

A digit chord matches the physical key too, so `alt+3` fires on a layout
where the top row types another character without Shift. In a plain browser
tab, the browser keeps `Ctrl+Shift+T` for itself; the shell and the palette
always reach it.

The eight `terminal-` commands act only while a terminal screen has the
keyboard. There they come before every other command, so `mod+n` opens a shell
rather than a draft, `mod+w` closes the shell rather than the panel's surface
and `mod+shift+f` finds in the terminal rather than opening the file tree;
anywhere else those chords keep their app meaning. `mod+up` and `mod+down`
reach the shell when it does not mark its commands.
On the Keyboard page they conflict only with each other, with a key limited to
`terminal`, and with `terminal`, which also works from a terminal.

A key limited to `terminal` is reached the way those eight are: in a terminal
only, ahead of every key that works everywhere. A key limited to
`outside-terminal` is never matched in a terminal. Two keys on one chord are
refused only when one press can reach both (`keysMeet` in
`packages/ui/src/lib/keybindings.ts`): an everywhere key meets an everywhere
or `outside-terminal` one, a terminal key a terminal key, and `terminal`'s own
keys meet both, so the way out of a terminal is never shadowed there. A
tooltip and the palette show a command's first key that works outside a
terminal. A
full-screen program, in the terminal's alternate screen, still receives its
Ctrl-letter keys ([terminal.md](terminal.md#keys)).

While a writable file editor has focus, `mod+s` saves its file. Elsewhere it toggles
the thread sidebar and keeps the browser's save dialog closed. The panel button's
tooltip shows its current chord, including any custom binding.

`Ctrl+Q` in the shell, the quit hold, is not in the table and cannot move.
Neither can the shell's zoom keys, `Ctrl+=`, `Ctrl+-` and `Ctrl+0` (`+` and `-`
of the keypad and of any layout included), which follow the browser's own keys
([development.md](development.md#faces-and-zoom)). Its wheel is `zoom-wheel`,
off until bound.

## What is refused

Invalid entries appear in `errors`, on the Keyboard page under "Refused", and
in `core.log` at `warn`. Valid entries still apply. The core refuses:

- an id that is not in the table above;
- a value that is neither a string, a list nor `null`;
- a list item that is neither a chord nor `{ "key", "when" }`, a field other
  than those two, a `when` other than `terminal` and `outside-terminal`, a
  `when` on a `terminal-` command or on `zoom-wheel`, the same key twice, or
  more than one chord on `zoom-wheel`, each naming the item (`key 2`);
- a chord the grammar refuses, with the reason (`"b" has no modifier`,
  `"mod+" names no key`, `"mod+banana" has an unknown key`, `"shift+wheel" has no modifier`);
- a chord that does not fit its command: a key on `zoom-wheel`
  (`"mod+k" is a key, and zoom-wheel runs on the wheel`) or the wheel on any
  other (`"mod+wheel" is the wheel, which only zoom-wheel takes`).

A file that is not JSON, or is JSON but not an object, is one error and no
binding at all: the defaults stand until it is fixed. A file that does not
exist is no binding and no error.
