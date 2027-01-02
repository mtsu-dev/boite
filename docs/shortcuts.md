# Keyboard shortcuts

Press Ctrl+K to find a command or conversation. Press F6 to move between
areas of the window and Shift+F6 to go back. In this guide, use Cmd on macOS
wherever a shortcut says Ctrl.

## Default shortcuts

| Shortcut | What it does |
| --- | --- |
| Ctrl+K | Search conversations, messages, projects and commands |
| Ctrl+N | Start a new conversation in the open project |
| Ctrl+Enter | Send the message. In an existing conversation, stay in it. From a new draft, open a fresh draft with the same choices; Open conversation on the toast goes to the message |
| Ctrl+Shift+S | Stash the composer text, or take it back |
| Ctrl+F | Find in this conversation, from its first message to its last, with or without the accents, in the words as they are shown. Enter and Shift+Enter move through matches. Click the count or press Down for the first 200 by day and author. Escape closes the list, then returns to where you were reading unless you picked a match |
| Ctrl+Alt+C | Copy the last answer |
| Ctrl+Shift+M | Open the model menu of the message box |
| Ctrl+Shift+T | Reopen the conversation archived last |
| F2 | Rename the open conversation (on a row of the sidebar, that row's conversation; on a project's card, that project) |
| Alt+1 to Alt+9 | Go to the conversation in that row of the sidebar |
| Alt+Enter | On a row of the sidebar that shows a pull request, open the pull request |
| Alt+Up, Alt+Down | Previous or next conversation in the list, round to the other end |
| Alt+Shift+Up, Alt+Shift+Down | Previous or next conversation waiting for you; on one that waits, first its request |
| Ctrl+Alt+PageUp, Ctrl+Alt+PageDown | Previous or next project: its newest conversation in the list, or the project's own row |
| Ctrl+L | Go to the message box (not in a terminal, where it clears the screen) |
| F6, Shift+F6 | Next or previous area of the window: sidebar, conversation, message box, side panel, tour |
| Ctrl+S | Fold or unfold the sidebar; in a file editor, save the file |
| Ctrl+, | Settings (pressed in Settings, the page stays) |
| Escape | Leave Settings for the conversations; words in its search are cleared first |
| Ctrl+Alt+B | Show or hide the side panel |
| Ctrl+Shift+J | Open the browser surface |
| Ctrl+Shift+C | Open the changes surface |
| Ctrl+Shift+F | Open the file tree |
| Ctrl+Shift+K | Open the tasks surface |
| Ctrl+W | Close the active surface of the panel, never the window |
| Ctrl+J | In Conversations, open or hide the terminal under the chat |

## Without a mouse

1. Alt+Down opens the next conversation in the list, and the keyboard lands
   in its message box. Alt+Up goes back. Both follow the list in order, even
   when the next row is off screen. While a menu or the search is open,
   its arrows stay its own, and so do a text field's other than the message
   box. On a Mac, Option+Up and Option+Down in the message box switch
   conversations instead of moving by paragraph unless you reassign the
   shortcuts in [Settings, Keyboard](#change-a-shortcut).
2. Alt+Shift+Down opens the next conversation waiting for you. Press it
   again to reach its request, then Tab to its buttons and Enter. In an empty
   message box, Enter allows and Escape denies; 1 to 9 pick a choice of a
   question, with or without Shift.
3. F6 moves to the next area: the sidebar on the open row, the conversation on
   the last message, the message box, then the side panel on its active tab.
   Left and Right move between the panel's tabs.
   Hiding the panel, or closing its last tab, moves the keyboard to the
   button that opens it.
4. Ctrl+L brings the keyboard back to the message box from anywhere else.
5. In a terminal, its program keeps all of these keys. Ctrl+J hides the
   terminal and gives the keyboard back to the message box, where they work
   again.

While a terminal has the keyboard, its own shortcuts come first:

| Shortcut | What it does |
| --- | --- |
| Ctrl+N | New terminal |
| Ctrl+D | Split the terminal right |
| Ctrl+Shift+D | Split the terminal down |
| Ctrl+W | Close the terminal |
| Ctrl+Shift+F | Find in the terminal |
| Ctrl+Shift+H | Recent commands of the shell |
| Ctrl+Up, Ctrl+Down | Scroll to the previous or next prompt, where a command was typed |
| Ctrl+PageDown, Ctrl+PageUp | Next or previous terminal tab |

Pin, archive, Regenerate title, the theme, a few Settings tabs and the
effort, permissions and Attach files of the message box have no default
shortcut; you can give them one. The + menu and the / menu of the message box
print a shortcut at the end of each row that has one. Alt+1 to Alt+9 follow the
physical key, so they work on keyboard layouts where the top row types other
characters. Hold Alt to see numbers on the first nine rows. Each number stays
with its conversation until you release Alt, even when a new conversation
appears above it. If a row disappears, its number does nothing until you
release Alt. In a plain browser tab, the browser keeps Ctrl+W, Ctrl+Shift+T,
Ctrl+Shift+J and Ctrl+Shift+C for itself: give those commands other keys there,
or use the desktop app.

Ctrl+K lists the commands too, each with its shortcut. Keyboard shortcuts
opens Settings, Keyboard, and while the chat shows a message box, its model,
effort, permissions and Attach files are there. The commands that act on a
conversation, such as Rename and Find, are listed once one is open: a new draft
does not have them. On a phone showing the conversation
list, the commands of the conversation left open behind it are not offered. The
Keyboard page is the computer owner's: a paired device does not show it.

Tab moves through the buttons. When Tab or an arrow key lands on a button
drawn as an icon alone, such as Send or the context meter, its name shows
beside it, as its tooltip does under the mouse. An
"i" beside a setting opens its explanation on Enter, not as Tab passes it.

## Change a shortcut

![Keyboard settings with Filter commands, shortcut scopes and Reset all](images/settings-keyboard.png)

1. Open Settings, Keyboard. Filter commands finds a command by its name, its
   id or its keys.
2. Click a shortcut, hold the modifiers and press the key. It applies at once
   on this machine.
3. If another command already has those keys, Boite asks first; Move it here
   takes them from that command.

- Hold Ctrl, Alt or Win (Cmd on a Mac) with the key. A key alone, or with
  Shift only, is typing and is refused. Function keys work alone.
- Escape cancels the recording, and the row says the shortcut did not change.
- Ctrl+Q and the zoom keys are refused, see below.
- Back to the default resets one command, Remove the shortcut takes that key
  away, and Reset all resets everything once you confirm.

### Several shortcuts, and where each works

A command can have more than one shortcut. Click Add another shortcut at the
end of its row and press the new keys; each shortcut gets its own line, with
its own Remove the shortcut.

Beside each shortcut, Where it works sets where it applies:

- Everywhere, the default. In a terminal, the terminal's own shortcuts come
  first.
- In a terminal: only while a terminal has the keyboard, and there ahead of
  the shortcuts that work everywhere, the way the terminal's own do.
- Outside a terminal: everywhere else, so a terminal gets those keys and the
  program in it receives them.

Two shortcuts may share keys when they never work in the same place, such as
one in a terminal and one outside it. Ctrl+J, the way out of the terminal,
always works there. The Terminal section's commands work in a terminal only and
the wheel's takes one shortcut, so their rows offer no Where it works.

### Resize the interface with the wheel

Interface size with the wheel, in General, has no shortcut until you give it
one. Click it, hold Ctrl (or Alt, or several keys) and turn the mouse wheel:
the wheel itself is the key. From then on, in the desktop app, turning the
wheel up with those keys held enlarges the interface and turning it down
shrinks it, one step of the Interface size row of Settings, Appearance per
notch.

- The keys must be exactly those: Ctrl and the wheel leaves Ctrl, Alt and the
  wheel alone.
- With Ctrl and the wheel on Windows or Linux, a trackpad pinch resizes the
  interface too.
- A picture you are viewing keeps its own wheel and zooms itself.
- The wheel alone, or with Shift only, scrolls and is refused.

### Edit the shortcuts file

The Keyboard page shows the Shortcuts file, with Open the file, or Copy the
path when this device cannot open it. It maps command ids to keys, or to `null` to take a key away:

```json
{
  "new-thread": "mod+shift+n",
  "palette": ["mod+p", { "key": "mod+shift+p", "when": "terminal" }],
  "sidebar": null
}
```

A list gives a command several shortcuts. A shortcut written as
`{ "key": "mod+shift+p", "when": "terminal" }` works in a terminal only, and
`"when": "outside-terminal"` everywhere but there; a plain string works
everywhere.

`mod` is Ctrl on Windows and Linux and Cmd on macOS. Each command's id shows
on the Keyboard page. Boite applies a save at once, without a restart. Lines
it cannot read appear under Shortcuts not applied. Each entry explains what
went wrong. An entry on keys another command already has where it would work
appears there too: that command keeps the keys, and the refused one keeps its
other shortcuts, or its default when it has none left. For a known command,
choose Record another shortcut to try a different combination. Opening the
page leaves the file alone. Other valid lines still apply. If the file
contains invalid JSON, fix that first.

## What you cannot change

- Ctrl+Q, which quits the desktop app when held.
- The zoom keys of the desktop app: Ctrl+=, Ctrl+- and Ctrl+0. Its wheel is
  yours to set, above.

The Keyboard page and the shortcuts file both refuse these keys.
- A full-screen program in the terminal still receives its Ctrl-letter keys.

## Pointer behaviours worth knowing

- Edge scrollbars: scrollbars take no room. Each one fades in as the pointer
  nears the edge of its area and can still be dragged. It is on by default on
  a desktop, for mouse and pen only, and you can turn it off in Settings,
  Appearance. Phones keep their own scrollbars, and high contrast mode keeps
  the native ones.
- A conversation starts loading when you press its row, before you release the
  button, so it opens faster, most of all on a remote machine. A drag or a
  press you cancel loads nothing. On a slow or data-saving connection, a tap
  waits for its release.
- The marks at the left of a conversation are the messages you sent, from the
  first to the last. They stay where they are: point at one to read its message,
  or hold the button and move along them to read each, and release it to go
  there. Tab reaches them too: the arrows, Home and End choose a message and
  Enter goes to it. A phone has no room for them.

## Going further

- [Conversations](conversations.md): conversations, archiving and titles.
- [Context](context.md): queued messages and stopping a turn.
- [Terminal](terminal.md): the terminal under the chat.
- [Panel](panel.md): the surfaces beside the chat.
- See the technical reference on [keybindings](internals/keybindings.md),
  [interactions](internals/interactions.md).
