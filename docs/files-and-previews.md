# Files and previews

Attach files to give the agent examples or source material. When a reply
includes a file, check whether you want the copy the agent sent or the
current file in the project. Open a project link to see the current version.

## Attach files to a message

1. Press + under the message box, then Attach files, or drop files on the
   conversation. On a computer, Attach a folder in the same menu adds every
   file of the folder you pick; the Linux app does not offer it yet, so drop
   or pick the files themselves there.
2. If the files fill the row, press the + count to see the rest. On a
   small screen, scroll the thumbnails separately from your message.
   Remove any file you added by mistake before you send.
3. Send the message.

A picture you sent shows as a thumbnail alone in the message: hover it to read
its file name. A new conversation you start with pictures alone is first titled
after the first one.

You can attach up to 50 files. Large files, including files over 1 GB, go
straight to the computer running the conversation. The progress bar shows
how much has arrived. Remove a file to cancel its transfer. If the connection
drops, attach the file again. The receiving computer needs enough free space
for the whole file. The agent gets the file's path. Boite cleans up unused
uploads after a day and keeps files used by a message, draft or queue.

Moving a conversation leaves large files on the original computer. The
history still shows their names and sizes. Attach a file again on the new
computer if you need it there.

Boite shrinks photos before sending them. Files sent inside the message
are limited to 5 MB each and 10 MB together. Pictures that are over that
together are made lighter until they fit. A GIF stays as it is. When the
files still do not fit, the message is not sent: it stays in the box, and
Boite says how much they weigh. These limits also apply on older hosts, in
incognito conversations where drafts stay in memory, and in shared jobs where
Boite checks file contents for secrets.
A PDF you attached shows its preview in the message, as one the agent sends:
click its name or Preview. Some agents take no images: the
composer says so, and [supported agents](supported-agents.md) lists them.

Sounds and videos reach every agent as files it can open with its tools. A
model that hears sound, GPT 6.3 Astra in Codex for instance, also receives an
attached sound directly and can answer about what it hears without converting
it first, for WAV, MP3, M4A, WebM and Ogg recordings. This works for a message
sent while the agent is working too.

## Files the agent sends

Ask the agent to attach a file, a report or a video for instance, and it
appears in its answer with a download button. A file the agent sends weighs at
most 512 MB.

- Images, videos and sounds show in the conversation. A video never plays on
  its own and has seek and full screen controls.
- Images, including those over 5 MB, load a small preview as you scroll.
  A placeholder keeps the space for the picture. When a blurred preview is
  available, you can see the outline before the details arrive.
  Click the preview to load the original. Animated images play in the viewer.
  If a preview is unavailable, open the image from its card.
- Roll the wheel over a detail to zoom in or out, then drag to move around.
  Double-click or double-tap to zoom in and back out. On a phone you can also
  pinch. Click the percentage or press 0 to fit the picture again.
- In the viewer, Space or K plays and pauses a video, the left and right
  arrows move by 5 seconds, J and L by 10, M mutes and F fills the screen. When
  the viewer holds several pictures and videos, the arrows go from one to the
  next until you click the video.
- Right-click a picture or video, press and hold a picture, or open **Media
  actions** to download the original or copy the file name. **Copy image** copies the
  whole picture, even when zoomed in, on devices that support it. Use Ctrl+C
  to copy the picture and Ctrl+S to download it (Command on Mac).
- A PDF has an inline preview while Chat files and previews is on (below):
  click its name or Preview. Other files are a download.
- In the desktop app, the card shows the progress of a large download. Click
  the folder icon to find the saved copy. Click a program's name to choose
  Launch, Show in folder or Cancel. The download arrow only saves the file.
- The file is a copy taken when the agent sent it. It stays downloadable after
  the agent edits or deletes the original, and after a restart.
- A paired phone downloads it too.

When the agent names a picture, a video or a sound in a reply, Boite copies
it as soon as that line is written and draws it there, or under the
paragraph, the list entry or the table that speaks of it. The copy stays on
your phone and in the conversation even if the original changes. The file can
be in the thread's folder or anywhere else on a disk of the machine the agent
works on, such as a screenshot in `/tmp`. Boite checks that it is what its name
says, and never reads a network share for this. One turn can copy 40 files and
256 MB.

In the desktop app, a picture that cannot be shown has a small card with its
name and the reason, never a bare link. Press the card to look for the file.
Examples in code stay as code. Boite makes no copy in incognito conversations,
councils and subagent replies, and none from outside the folder in work done
for a contact.

Relative paths start at the thread's folder. If the agent works in a
subfolder, include that folder in the path or use an absolute path.

The agent can place a file inside its answer, under the paragraph it
illustrates, with a short caption under the file. Its other files show where
the agent sent them while the turn runs, and move under the last thing the
agent wrote once the turn ends.

Ask the agent to show a check it ran. It can publish the recorded command,
the line that shows its result, what still needs checking and a capture.
That evidence appears under the answer when the turn ends. Check the
command's final status beside the selected line. Expand Output to read the
recorded output. Older checks without a recorded status show it as unknown.

An image the agent only opens to look at, a screenshot it checks for
instance, stays in the line that sums up its steps. Click that line to see the
step and its image.

![An image and a video in a reply](images/chat-media-desktop.png)

[See the attachments on a phone](images/chat-media-phone.png).

## Links in answers

Open a Markdown link to read the rendered page in the [panel](panel.md#changes-and-files).
A link to a particular line shows the source and the page together.

![The Files tab with its filter field and a project README](images/panel-files-desktop.png)

Settings, General, Chat files and previews is on by default. Each device keeps
its own choice. With it on, a file path in an answer becomes a link. The path
stays as the agent wrote it, folders included, and is underlined. A path whose
file is not there loses its underline.

- Markdown links, bare web addresses, absolute paths, `file:///` links and
  paths written in inline code become links.
- A Steam link that starts a game or opens its store page, such as
  `steam://run/480`, opens Steam, with the setting on or off. Other app links,
  and Steam links that pass launch options, stay text.
- A click on a file of the conversation's folder opens it in the side panel,
  at its line. A picture or a video opens in the viewer.
- A path on your computer, such as a mapped drive `N:\dev\game.exe` named by
  an agent on a Linux machine, opens on your computer in the desktop app.
- A program (`.exe`, `.msi`, a script, a shortcut) never starts on a click:
  Boite asks first, with Launch, Show in folder and Cancel.
- A file that is not found shows a notice with where Boite looked and a Copy
  path button.
- Right-click a file link, or press and hold it on a phone, for Open and Copy
  path. Copy relative path appears for a file of the conversation's project,
  and Show in folder in the desktop app on the owner's computer.
- Right-click a web link for Open and Copy link. In the desktop app, a right
  click where Boite has no menu opens nothing, except in a text field or on
  selected text, which keep Cut, Copy and Paste.
- A relative path that is not found as written is looked up by its end, so
  `core.md` can open `.local/core.md`. When two files match, Boite names both
  instead of guessing.
- Copying a selection keeps paths as the agent wrote them. A Markdown link
  with its own label keeps that label. To get its path, use Copy path.
- An image hosted on the web is never loaded by itself, so reading an answer
  contacts no site. The desktop app shows a card that opens it when you press
  it; a browser shows a link.

Turned off, file links stay plain text and PDFs lose their preview. Files the
agent sent stay downloadable.

### Open links in their own apps

Settings, General, Open chat links in their apps is off by default and exists
only in the desktop app. On, a click on a document or folder of a conversation
on this computer opens it in its default app instead of the side panel. A
program still asks first.

## Pages drawn in an answer

An agent can draw a small page inside its answer: a chart, an animated
diagram, a simulator with sliders. Ask for one when a picture explains better
than text. The page takes the app's theme and colors, and nothing turns it off.

![A pendulum with sliders for length and starting angle inside a reply](images/inline-view-placed-desktop.png)

[See the same controls on a phone](images/inline-view-placed-phone.png).

- A page written in the answer has the bar of a diagram: Code shows its HTML
  and Copy copies it.
- A page the agent keeps as a file (`boite view`) shows Play again, View full
  size and Download over its corner when you point at it. On a phone the same
  actions sit in a row under it. Escape or the close button leaves full size,
  even after a click inside the page, unless the page uses Escape itself.
  Pages published before this change keep the close button only.
- You can open Settings and return to the same conversation without losing
  your answers or slider positions. The page starts over if you select
  Play again or restart Boite.
- The page runs offline in a sandbox. It cannot reach websites or access
  the app's data. A link in it opens in your system browser.
- A page that fails to load shows as a plain file card.

## Diagrams and formulas

Answers, plans and Markdown previews draw these blocks:

| The agent writes | You see |
| --- | --- |
| A `mermaid` fenced block | A diagram |
| `$$x^2$$`, `\[x^2\]` or a `math` block | A formula on its own line |
| `\(x^2\)` | A formula in the line |
| A `view` fenced block | A small page, as above |
| A `steps` fenced block | Numbered steps joined by a line |
| An `options` fenced block | Choice cards that wrap across the column |
| A `bars` fenced block | Horizontal bars measured against each other |
| A `stats` fenced block | A grid of figures |
| A `decisions` fenced block | The choices the agent made that you did not ask for, as a note under its answer |
| `$x$` | Text, so a price or `$PATH` stays as written |

- A diagram has a bar with a copy button, a switch between Diagram and Code,
  and Enlarge. On a touch screen the bar sits above the diagram. Enlarge
  opens it fitted to the screen, over a plain background.
- A diagram wider than the column shrinks to fit, then scrolls. A wide formula
  scrolls sideways.
- Copying a selection that holds a diagram or a formula copies its source.
  A `steps`, `options`, `bars` or `stats` block copies its source only when
  the whole block is selected; a part of it copies the text you selected.
- While the experiment [Choices you didn't ask for](experiments.md#choices-you-didnt-ask-for)
  is on, an agent ends its answer with a `decisions` block only when it made a
  choice you did not ask for that changes what you get: a scope cut, one
  reading of an ambiguous request, a behaviour it added, a step it skipped.
  Once the answer is complete the block leaves the text and becomes a small
  pill under the whole answer that counts the choices. Pressing it opens one
  row per choice, three at most, the choice beside the other reading. A row's
  other reading is a button that writes "Take the other reading: ..." in the
  message box, unsent, for you to send or change; in a thread with no message
  box (archived, locked, a team's, moving to another machine) it is plain
  text. An empty block, or one with no line in the grammar, shows nothing.
  Copying the answer and its notification leave the block out. A note already drawn stays after the experiment
  goes off.
- A diagram that cannot be read shows its code and the reason. A formula that
  cannot be read stays as written under a red wavy line, with the reason as a
  tooltip.
- `steps`, `options`, `bars` and `stats` are built from one line per item in
  answers, plans and Markdown previews (in reasoning they stay code):
  `title | detail`, or `label | value | note` for bars and figures. A line that
  starts with `* ` stands out in your accent color. Their bar switches between
  Block and Code. Bars only draw when every value is a number in units that
  compare, such as `800 ms` and `4.2 s` or `120 €` and `€80`; otherwise, like a
  block with more than 30 items, it stays code.

## Limits

- Links and images inside a diagram are never drawn.
- Mermaid features the renderer does not support show as an error with the
  code.
- The side panel shows only files inside the conversation's folder. A file
  elsewhere on another machine shows a notice instead: ask its agent to attach
  it.
- A paired phone opens the conversation's files in the panel, but cannot open
  a path of your computer or show a file in its folder.
- A network share (`\\server\share`) never opens from a link. A drive
  mapped to a letter does.
- An experimental kit of ready-made controls exists for agents that write
  pages. It is a prototype and is not loaded into pages by default.

## Going further

- [The right panel](panel.md): edit and view project files beside the chat.
- [Conversations](conversations.md): messages, turns and their history.
- [Phone](phone.md): what a paired phone shows and downloads.
- See the technical reference on [chat files](internals/chat-files.md),
  [diagrams and formulas](internals/diagrams-and-formulas.md),
  [view kit](internals/view-kit.md)
