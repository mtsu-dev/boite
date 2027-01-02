# The right panel

The Panel button or [surface shortcuts](keybindings.md) open a thread's tabs
beside the chat. Tabs are stored per machine/thread; width is shared on this device.
Opening it never folds the thread list. Under 981 px, or when the list and the
contacts column would leave the chat under its 360 px minimum beside a 300 px
panel, it lies over the chat (`panelOverChat`). A surface's head in the strip gives up its words
as the strip narrows (`PanelTools.room`): under 320 px the diff layout control
keeps its icon alone, under 245 px the file count loses its word ("7, +16 −7"),
under 205 px the lines stand alone. Changes sheds the same words, Review's too, at any
width its figures do not fit (`lib/head-squeeze.ts`); a docked panel of 300 to 360 px leaves the
head 148 to 208 px. The files head ends its folder name in an ellipsis, then drops
it, and its filter keeps its glyph alone; it never goes under its filter and
refresh, so the tabs scroll first (`FilesSurface.svelte`). At 720 px and below it covers the chat; **Chat** or Back hides it without
closing the agent's browser tabs. The phone header's **Browser** button opens
the agent browser directly. New agent pages leave the phone on its chosen
view. A mobile reload keeps tabs but starts with the panel closed, without
changing the stored desktop layout.
`lib/right-panel.svelte.ts` owns layout and `RightPanel.svelte` renders it;
`lib/surface-labels.ts` defines labels and availability.

Captures: [phone chat](../images/agent-browser-chat-phone.png),
[phone browser](../images/agent-browser-return-phone.png),
[desktop browser](../images/agent-browser-live-desktop.png).

The panel's left edge, the thread list's right edge, the terminal drawer's top
edge and the line between two terminal panes share `ResizeHandle.svelte`. It is
invisible at rest; after 160 ms of hover it draws a 2 px line with a grip, and a
drag turns both to the accent. During a drag `html[data-resizing]` keeps the
resize cursor on the whole page, turns off text selection and stops iframes
from taking the pointer. Arrow keys step 16 px, Home and a double click restore
the default, Escape cancels a drag. The size is saved once, when the drag ends.

## Panel apps

`panel-apps` is a Nightly machine experiment, off by default. A tab stores
an app id and project id in the machine and conversation layout. The
conversation of a mochi is in no project, and neither are its apps: they open
there alone, cannot be pinned, and read files in the folder it works in. The owning
Store asks for summaries and loads code only for the selected app. The core
emits `panelApps.changed` with ids and a change kind. An open targets the
viewing conversation. Pinned apps share state within a project. Agent tokens
reach only apps of the conversation on their token, including after pinning.
Paired devices can open, read and save state. Only owners approve sources.

The [CLI](cli.md#panel-apps) and UI use the same journal. The `panel-apps`
index has names, missions and version numbers. Each HTML revision, the latest
JSON state and the list of sources with snapshots occupy separate rows.
HTML is limited to 1,048,576 characters and state to 512 KiB. State writes
check both versions. App deletion and permanent conversation erasure delete
those rows. The guide receipt covers names, ids and missions. A resume,
compaction or new session brings back the reminder and a read command.

`PanelAppFrame.svelte` loads a fixed wrapper through a temporary view ticket.
The wrapper receives the app document over a one-use port and starts it in
a second opaque sandbox. The ticket contains no app code, state or data.
The enclosing policy blocks child navigation to network URLs. The app has
inline script and style, embedded media and the theme tokens of a view.
It receives a dedicated message port. Only a JSON state save for that app
and code revision can cross back to the Store. Inline chat views have no port.

```html
<button id="next">Next chapter</button>
<output id="chapter"></output>
<script>
  const app = window.boiteApp;
  const draw = () => document.querySelector('#chapter').textContent = app.state.chapter;
  draw();
  app.subscribe(draw);
  document.querySelector('#next').onclick = async () => {
    await app.save({ chapter: app.state.chapter + 1 });
  };
</script>
```

Await each save and handle a rejection before retrying. `app.sources` maps
approved source ids to their current values. Subscribe to redraw on changes.
An app can have twelve sources, including pending requests. Only approved
sources refresh without a model or open client. Data events skip the launcher.
A read with a matching `knownVersion` reuses the client's HTML and returns
an empty HTML field. A file of the project is read when the system says that it changed, and every
minute; where the system cannot tell, every five seconds. It comes as JSON for a
.json file and as text otherwise. The thread source follows
status and timestamps. Public HTTPS JSON uses a fresh connection to a checked
public address every minute, subject to [admin policy](enterprise.md).
File and HTTPS responses are limited to 128 KiB. Revoke removes a grant and
its snapshot. Switching off or shutting down cancels outstanding reads.

## Browser tools

On Windows, the browser's screen menu selects phone, tablet and desktop
viewport sizes, portrait or landscape orientation, and the page's light or
dark appearance. It also opens diagnostics with console messages, exceptions,
failed requests and recent automation actions. These tools remain inside
Boite. The recording button captures the page at 30 frames per second, or 60,
in H.264, HEVC or AV1, chosen in the same menu; a codec the desktop cannot
encode is greyed out there. Stopping opens a video player with download and
discard actions, or says the view cannot play the codec and keeps the download. The [CLI](cli.md) exposes the same tools
to agents, including recording and attaching the result to chat.

## Floating panel and browser overlays

In the shell, the browser toolbar can detach the panel into a floating card
inside the app. Drag its top bar, including tab labels, to move it; controls keep
their actions. Resize from any edge or corner. The card stays within the app
content area. Moving, resizing, maximizing and docking keep the same page
mounted, preserving forms and history. The Dock panel control restores the side
panel from any tab, including after the last browser closes or the conversation
changes. Maximizing fills the app content area, over a chat that keeps its
column so that neither its text nor its terminal is laid out again
(`lib/panel-maximize.ts`); restoring returns to the previous
size. At phone width the floating panel fills the screen.

In the shell, the native browser view paints above HTML menus. While a menu or
dialog overlaps its page, the UI parks the view and displays a screenshot
underneath the overlay. Closing it restores the same view without reloading the
page.

## Thread and tab lifetime

Switching conversations or machines and hiding the panel parks browser pages
without destroying them. Their forms, navigation history and recordings remain
in memory. The agent's own tabs are not panel pages: they live in the browser
of the machine that runs the conversation ([the agent's browser](browser.md))
and keep working whichever client is open. A page the shell creates in the
background never takes the keyboard or brings the window forward; it gets the
focus when the user clicks it. Closing tabs, archiving the
conversation or quitting the shell releases their pages. Reloading the UI
recreates pages from their stored addresses, without preserving live DOM state.

Manual archive here or project removal clears the thread's panel and destroys
its browser views. After the layout has been cleared, restoring the thread starts
with a fresh panel. If another client archives the open thread, it stays on
screen with its tabs and unsaved file edits, reconnects included, until this
client opens another thread or a draft. Leaving a manually archived thread drops
its layout.
A merged-PR archive from an older core preserves unsent composer input and
unsaved file drafts for restoration. On reconnect, this machine's `threads.list` prunes
layouts for threads it no longer lists, except the open thread and layouts with
unsaved file drafts. A machine that has not connected keeps its own layouts.
Only a whole list prunes: a list that left a thread's row to a newer read of
that thread, such as one opening while the page loads, waits for that read
to land the row before it judges the layouts.
[Merged PR conversations](machines.md#merged-pr-conversations) documents
what happens after a merge now.

A panel with no tab yet opens on the surface the device starts with, Files or
Changes, or on its launcher. The tour's first question sets it and Settings,
Appearance, Workspace changes it ([onboarding.md](onboarding.md)). Settings,
Appearance, Buttons, or a card's right click, takes a kind off the launcher and
the new-surface menu; the palette, its keyboard shortcut and an agent still open
it, and the menu's last row, Choose the buttons, leads back to the switches.

## Surfaces

| Surface  | Tab      | What it shows                                                                 |
| -------- | -------- | ----------------------------------------------------------------------------- |
| Desk     | one      | a mochi's panel, beside its own thread only, one tab at a time: Activity (now, today, work), Screen (its browser, live) and Info (routines, triggers, memory); see [mochis.md](mochis.md#the-page) |
| Browser  | one      | the conversation's browser, the one its agent drives: a webview of the Windows desktop app on its own core, frames from the thread's machine elsewhere, covered until Show except a tab the owner opens there; see [browser.md](browser.md) |
| Preview  | many     | a `boite preview` page, in a shell child webview with persistent cookies, where preview comments pick elements; test fixtures use an iframe |
| Changes  | one      | `git.status` of the working directory, a file's diff on click; outside Git, `files.changes` |
| Files    | one      | the working directory as a tree, with directory lists cached per connection   |
| File     | per path | a text editor with save, an image viewer with zoom and pan, a video or audio player |
| Tasks    | one      | goal and loop, pull request watches, the agent's tasks, the project's todo list |
| Discussions | one   | agent exchanges grouped by discussion, then one discussion's back and forth; a chat row opens it on its burst |
| Subagents | one     | the thread's workflow runs and subagents in one list, a run's graph, a subagent's conversation, see [delegation.md](delegation.md) and [workflows.md](workflows.md) |
| Trace    | one      | the thread's processes, see [trace.md](trace.md)                              |
| Device   | one      | the simulators and emulators open in the thread, covered until Show, see [devices.md](devices.md) |
| Window   | one      | the desktop window an agent watches with `boite window watch`, read-only and covered until Show, see [windows.md](windows.md) |

A subagent started on another machine of the group (`delegate spawn
--machine`, [delegation.md](delegation.md#on-another-machine-of-the-group))
has a chip with that machine's icon and name beside its model, and shows the
status, model and result that machine last reported. A click opens it on that
machine's own connection in this window, never on the parent's machine, since
thread ids are per machine. When this window is not connected to that machine,
the row stays readable and opens nothing: a tooltip says why, and a phone,
which has no hover, writes the reason under the row. The in-memory client draws
both cases with `?fake=1&machines=1&team=1&remote=1&thread=t-trace&panel=agents`,
and `remote=away` closes that machine's connection after the start.

The launcher and the new-surface menu offer one Browser card, and `boite
browse <url>` opens its page as a new tab of that same browser. Only `boite
preview`, and `boite browse` of a local HTML file, which calls it, open a
Preview tab, in the shell's child webview. A card says nothing
below its name, and a kind this client cannot open has no card; the
new-surface menu still lists it, greyed, with the reason.

The iframe bridge belongs to browser test fixtures; ordinary web clients have
no native Preview surface. [Portability](portability.md#remaining-gaps) records
the Linux shell's system-browser fallback.

The address field accepts public hosts, local development addresses such as
`localhost:5173` or a private IPv4 server, and search terms. Loopback, private
and link-local IPv4 addresses use HTTP when no scheme is given; public hosts
use HTTPS. Loading and navigation failures appear in the toolbar. A page zoom
other than 100% has a reset button.
`lib/browser-bounds.ts` observes layout changes and follows finite layout
animations, rather than measuring the page slot on every idle frame. A native
page paints above every menu, so while an open menu or dialog overlaps the
slot the page is parked and a still capture shows in its place. A layer marked
`aria-hidden`, such as the edge scrollbars' full-window popover, does not count.

The slot is measured in CSS pixels and the shell places a page in the window's
logical pixels, so `lib/browser-bridge-tauri.ts` converts it. One CSS pixel is
as many logical ones as the interface zoom, while the webview draws at the
window's scale. On Windows that holds only while WebView2 agrees: it draws the
interface at the screen's scale times the text size times its zoom
(`devicePixelRatio`), the window has the screen's scale alone, and a page
converted by the zoom then shrinks or grows from the window's corner. So there
the ratio of the two converts the slot whenever it differs from the zoom, a new
pixel ratio measures the slot again even if the layout did not move, and a new
window scale places every page again. macOS keeps the zoom alone.

On Windows a hidden page also sleeps: hiding a WebView2 stops its painting,
not its timers and animations, so the shell calls `TrySuspend` right after it
hides a page the user browses (`platform::suspend`). WebView2 wakes the page
by itself when it is shown again or navigated, and every other call still
reaches it asleep. A page WebView2 will not suspend, one playing audio for
instance, keeps running and is logged at debug level. The Boite UI itself is
never suspended, and neither is an agent's page: those wait off screen, shown,
and sleep through the core ([the agent's browser](browser.md#a-tab-nobody-uses-sleeps)).
The Linux and macOS shells have no such call.

### Browser profiles

A browser tab opens in a profile and keeps it. Each profile has its own cookies,
storage and logins, kept across restarts. **Default** is the profile every tab
used before there were others, so earlier logins stay there. Settings > General >
Browser profiles adds, renames and deletes the others, and chooses the one new
tabs open in. The profile button in the address bar names the tab's profile
(only its icon on a narrow bar). Its menu, like the panel's **+** menu, opens a
new tab in another profile, or a private tab. A private tab is chosen per tab,
never as the default. Private tabs share one session that keeps nothing once
the last of them closes. On Windows that session is InPrivate in a WebView2
profile of its own, `boite_private`, rather than InPrivate on the default
profile, so it shares none of the default profile's sign-ins.

These native webview profiles belong to the desktop that shows the browser:
they are stored in the settings of the core its shell started. A phone watches
the conversation machine's agent browser instead
([processes and profiles](browser.md#processes-and-profiles)).
Deleting a profile closes its tabs in every conversation and
erases what it kept. On Windows each profile is a WebView2 profile of the
shell's single browser process (`src/platform/webview_profiles.rs`): the
debugging port is unchanged, and WebView2 removes a deleted profile's folder
when that process exits, which is why an id is never reused. macOS keeps each
profile in a WebKit data store, which needs macOS 14. The Linux shell has no
built-in browser. No test checks separate cookies, their survival across a
restart or deletion in the real shell.

The agent's browser runs on the machine of its conversation and keeps its own
copy of each profile there. **Copy sign-ins to agents**, on a profile's row in
the Windows desktop app, sends that profile's cookies to a machine's agent
browser ([the agent's browser](browser.md#copying-a-desktop-profiles-sign-ins)).
The agent's `boite browser profiles`, `open <url> --profile <name>` and the rest
of its agent-browser commands are described in the [CLI](cli.md).

### Sign-in popups and new windows

A page that calls `window.open` with a size or a position, as "Sign in with
Google" and most sign-in buttons do, gets a real popup window
(`apps/shell/src-tauri/src/browser/popups.rs`). The popup opens in the tab's
profile, or in the private session, and keeps `window.opener`: the sign-in
answers the page through it and closes itself. Its title starts with the
host it shows, since it has no address bar. Closing the tab closes its
popups. A popup from the tab on screen comes to the front; one from a user's
tab off screen opens behind without the focus. A `target="_blank"` link, or
`window.open` without a size, opens a tab in the same panel and profile
instead, and that tab has no opener. So does a sized `window.open` while the
tab already holds three popups: WebView2 has no popup blocker. Popups are
desktop windows: the phone's remote view sees the tab, not its popups.

On Windows a page of an agent tab gets neither: every window it opens, sized
or not, by a click or a script, becomes another agent tab of the conversation
(`apps/shell/src-tauri/src/browser/adopted.rs`). The shell hands WebView2 a
webview in the opener's environment and session, so the page keeps
`window.opener`, then moves it into the main window off screen beside the
other agent tabs and tells the core, which attaches to it like any tab. Its
page calling `window.close()` closes the tab. Before this, a sized popup of an
agent tab opened as a hidden desktop window the agent never saw: Gmail's
"Send mail as" editor could not be reached (2026-10-26).

Surfaces and popups show other sites without the app's bridge. On Windows
`src/platform/browser_page.rs` turns off WebView2's `chrome.webview`, and removes
the scripts Tauri and its plugins added to the webview (`__TAURI_INTERNALS__`,
`ipc`, the opener plugin's link handler) before the first page loads. That
handler used to swallow every `target="_blank"` link. macOS still injects
Tauri's scripts into a surface.

The browser keeps WebView2's own user agent. On Google's sign-in pages the
runtime already reports Chrome there, in the header and in
`navigator.userAgentData`. Edge's user agent would double the "Microsoft Edge"
brand. A DevTools override changes the headers of cross-site frames but not
their `navigator.userAgentData`, and that mismatch is the kind bot checks such as
Turnstile reject. No test checks the popup's opener, profile and missing
bridge, or the `_blank` tab, in the real shell.

### Local HTML artifacts

`boite preview reports/index.html` opens a generated page in the integrated
browser, including relative CSS, JavaScript, images and other public web assets
under that HTML file's directory. `boite browse reports/index.html` does the
same. The agent guide includes the command for every provider.

Each entry point has its own HTTP origin and an unguessable URL. Preview scripts
cannot read the core UI's storage or connect to its authenticated WebSocket.
Paths outside the artifact directory, dotfiles, non-web file types and escaping
symlinks are refused. Files are read live, so reload reflects edits.

A single page meant to be read in the conversation is an
[inline view](chat-files.md#inline-views) instead, published with `boite view`.

`boite preview-close reports/index.html` stops its server. Archiving or removing
the thread and shutting down the core also close previews. Up to 16 can be open
at once. Opening another evicts the least recently used preview; reopening a
preview or fetching one of its assets updates its recency. Run `preview` again
after eviction or a core restart to obtain a new URL. Remote
desktop clients need a direct connection to the preview's additional HTTP port;
a proxy that forwards only the core port does not forward artifact previews.

### Browsing and editing files

The Files tree loads directories on expansion. When opened at a known path,
it requests any missing ancestors together. Recent listings for the same
thread and working directory are reused when the tab remounts, then refreshed
when idle. Each turn of the thread that finishes refreshes the directories on
screen the same way, at idle. The cache holds at most 32 directories and four full directory
listings' worth of entries per connection.

A text file is edited in place and saved with the Save button or the platform's
save chord through `files.write`.

A Markdown file (language `markdown` or a `.md`, `.markdown`, `.mdx` name)
opens as its page, drawn by `Prose` from the draft, so unsaved edits show.
The head's toggle switches between the page and the source; its split button
shows both, in columns, stacked under a 560 px panel. Beside the editor the
page redraws 150 ms after the last key and follows the source's scroll by
share of height. The editor stays mounted between the source and the split,
so its scroll and undo carry over. The pick lives for the session per
conversation's panel and tab (`lib/markdown-view.svelte.ts`); a tab opened at
a line starts split, and a line asked for on the page alone splits it.

An edit not saved yet stays with its tab
while another tab, another thread or a hidden panel unmounts the editor, and
closing that tab asks first. Each change of the edit is also written to
`localStorage`, one `boite:file-draft:v1:` line per thread key and path, as the
composer's drafts are: a restart or a reload puts it back over its file while
the stored layout still holds that tab, and drops the other lines. A save the
disk confirmed, a discard, a closed tab or a forgotten thread removes the line.

`lib/file-documents.svelte.ts` holds one document per thread and path, shared
by every editor mounted on the file. A core may finish two writes in either
order, so at most one write of a file is out: a save asked meanwhile waits and
leaves with the last text saved. A read's answer replaces the confirmed disk
text only when no newer read or write already set it and no write was out
during the read. An edit stays until no write is out and the disk confirmed
its text. A write reads the file first and leaves only over the text the edit
began from: what somebody else wrote there meanwhile is held beside the edit,
which `FileSurface` asks about, and so is what a read finds under an edit. The
look and the write are two calls, so a change in the moment between them is not
seen; neither is one made while the app was closed, for an edit is stored without
the text it began from. The text box holds LF only: a file whose lines all end
with CRLF gets them back when it is written. A tab closed while a read or write is out drops its edit, and the
document stays until that answer lands, so the reopened tab knows the new disk.
Archiving the thread drops its edits the same way and keeps such a document, which
the restored thread takes back.

An image opens fitted to the panel; the wheel zooms
around the pointer, a drag pans, the bar has fit, 100% and the zoom steps, and
the checkerboard behind it tells transparency from white. A video or a sound
uses the native player over the ticketed file route below. A PDF up to
`FILE_PDF_PREVIEW_BYTES` whose bytes start with `%PDF-` also comes with them,
base64, in `files.read`'s `data`: the ticket only downloads, so the panel draws
the pages from a blob URL in the webview's own viewer, as the chat does.
Anything else is a size and a download link. A text file downloads too, as the editor shows it,
unsaved edits included.

Text files and diffs choose syntax highlighting from the file extension or
the file's reported language. Highlight.js loads its core and each requested
grammar on demand. Unknown languages and texts over 200,000 characters remain
plain text. A text from 20,000 characters (`WORKER_FROM`) goes through its
grammar in a worker (`lib/code-highlight.worker.ts`, 112 KB before
compression, fetched with the first such text), which carries the grammars in
its own file and sets up only those a text needs; a shorter one stays on the
page, where posting it would
cost more than the run. A worker that cannot start leaves every text to the
page. The editor keeps its selection, caret and scroll in a textarea
over the colored text. Diffs render additions in green and deletions in red,
including the text, line numbers and signs; unchanged context keeps syntax
colors. Multiline tokens retain their color across folded context. A diff
draws plain rows first and highlights once the page is idle, the old side only
when a line was removed; a text highlighted once is not highlighted again.

Run `bun test tests/e2e/panel.test.ts` to check the panel at desktop and phone
widths. Captures and `browser-idle.json`, which counts geometry reads across
60 idle frames, are written under `tests/e2e/.artifacts/`.

## Mentions from the panel and the thread list

`lib/composer-mention.svelte.ts` turns a file or a conversation into the plain
text the composer's own flows write, inserted at the caret by
`insertComposerMention` as one undo step, with a space on each side where a
word touches it. A file is `@<path>`, its path relative to the thread's folder,
as the `@` menu picks it; it is offered only on its own machine's Store. A
conversation is `@thr_x` on the same Store and `@<core-id>/thr_x` for another
machine's thread or a subagent that runs elsewhere, the address
`boite threads read` takes; the CLI drops the leading `@`. Nothing of the file
or the transcript is inlined, so every driver gets the same text and reads it
through its own tools. A conversation is never offered to its own composer.
Only a composer on screen with an unlocked field takes a mention: each one
registers its Store and draft key through `mentionDropTarget`, so the Mochis
page's box counts, while a finished conversation, a stopped thread
or one whose account is gone offers nothing. On a phone the box stays mounted
under the thread list and the panel, so both still give to it.

Drags use pointer events (`lib/pointer-drag.ts`), mouse only: the composer
wears `data-mention-drop` and a drop is found with `elementFromPoint`. A thread
row's drag keeps moving the thread when it lands on another project's section;
a row the move rule keeps still drags to the composer. A touch never drags:
its long press opens the menu with Add to message, as do a right click and the
menu key. The phone's panel hides after the pick, and the phone's thread list
returns to the conversation. A desktop pick focuses the composer; a phone's
does not, so its keyboard stays shut.

Run `bun run --cwd packages/ui test src/app/context-mentions.test.ts` for the
menus, the drags, the keyboard and the phone path.

## Files from an answer

A finished turn that wrote files ends with a card listing them: new, changed
or deleted, read from the diff documents Claude and ACP agents attach, from a
Codex patch's `changes`, or from a write or edit call's path. A call that
failed or was denied lists nothing. `lib/turn-files.ts` does the reading.

A row opens its file in a File tab, which is how a phone gets at the file and
its download. In the shell on its own core, `Show in folder` hands the path to
the system file manager through the opener plugin's `reveal_item_in_dir`,
selected and never opened: a program an agent wrote is not run from here. A
file outside the thread's directory shows without the open action, since
`files.read` stays inside it.

Captures: [changes](../images/panel-changes-desktop.png) · [files](../images/panel-files-desktop.png) · [editor](../images/panel-file-text-desktop.png) · [picture, zoomed](../images/panel-file-image-zoomed.png) · [video](../images/panel-cli-video.png) · [tasks](../images/panel-tasks-desktop.png) · [changes at phone width](../images/panel-changes-phone.png) · [editor at phone width](../images/panel-file-text-phone.png) · [floating panel](../images/browser-floating-desktop.png) · [floating browser menu](../images/browser-floating-menu.png) · [floating panel at phone width](../images/browser-floating-phone.png)

## What the core provides

Every surface reads the thread's working directory through the core, never the
browser's file system: `git.status`, `git.diff`, `files.list`, `files.read`,
`files.write`, `todos.*`, `threads.tasks.*` in `packages/contracts/src/` (`git.ts`, `files.ts`, `todos.ts`, `threads.ts`).
Paths are relative to the thread's cwd, or absolute inside it, and a path that
resolves outside (a symlink out, a `..`) is refused by name. `git.status` names
its changes the same way, though git gives them from the repository's root: a
thread in a subfolder gets `b.md` for its own file and `../top.md` for one
above it. The path the list shows is the one `git.diff` takes, and a `../`
one is refused there like any path outside the directory (`says:
'diff-outside'`): the list shows that change, but its diff is not read. `files.write` also refuses a link to nothing,
since the write would create its target.

Git names a folder it knows nothing of once, and not its files
(`--untracked-files=normal`), so `git.status` asks `git ls-files --others` for
those of each such folder (`crates/core/src/git/status.rs`): 1,000 new files at
most in one answer, and 3 seconds. Past that time the folders stay one entry each
for 10 minutes, so that no later answer waits for them. A folder that does not fit, and a repository
inside this one, stay one entry that ends with `/`, or `./` for the thread's own
folder. `git.diff` refuses these two with `diff-folder` and `diff-repository`. A
submodule that stands at another commit compares two `Subproject commit` lines,
as git prints them; one where only files changed is refused with
`diff-repository`. When the right to run a file changed, the answer carries
`executable`, unless `core.fileMode` is false.

A name that is not UTF-8 is shown with U+FFFD for each odd byte. The reads find
it again by how it is shown, on disk (`files/place.rs`) and in the commit, as
long as one file of its folder is shown like that.

A text in UTF-16, with its mark or without, is read and compared as text, and
`files.write` keeps its encoding (`Letters` in `files/sides.rs`).

Outside a repository `git.status` is refused with `reason: 'not-a-repository'`.
So is a subfolder that the repository around it ignores, since git would call it
clean whatever changes there. On that refusal
the Changes tab asks `files.changes` instead (`packages/core/src/agent-changes.ts`):
the files the thread's own finished calls changed inside its directory, read
from the journal (diff documents, Codex patch lists, write and edit inputs).
`files.changeDiff` undoes those edits, newest first, on the file as it is now,
which gives back what it held before the thread's first change, and diffs the
whole file against that. A call that wrote the file whole first makes it new.
When an edit's text is no longer in the file, or a call did not say what it
did, the answer is `partial`: the calls' own edits, before and after, and the
tab says so above the diff. Changes made by a shell command and no edit call
are not seen. A core without `files.changes` leaves the tab on the line saying
the folder is outside Git.

The Changes tab reads the same checkout the agent writes in, so its git runs
with `GIT_OPTIONAL_LOCKS=0` and counts lines with `git diff-index`, neither of
which writes the index back: an agent's own `git add` or `git commit` never
meets an `index.lock` the panel took. Each of those reads has 30 seconds. A git
that has not answered by then is stopped by its own process id and the read
fails with the command and the directory; the thread's other processes are
left alone. A core runs at most eight such reads at once; the others wait for
a slot before their git starts, and the wait does not count against the 30
seconds.

`git.diff` reads the side at the ref with one `git cat-file --batch -z`, which
gives the object's size before its bytes, so a side over 16 MB is refused
without being read; a git older than 2.36 reads it in three steps instead. The
Changes tab sends `oldPath`, the rename origin its list gave (null for none),
and the core then skips a status walk of its own. When a refreshed list moves
that origin, the tab reads the diff once more.

`files.read` answers text inline, cut at `FILE_MAX_BYTES`. A picture, a video,
a sound or another binary comes as a url on the core's HTTP server,
`GET /file/<ticket>`, where the ticket is a random value bound to one path and
good for `FILE_TICKET_TTL_MS`. The route answers range requests, which is what
lets a video seek, and is never cached. It answers `nosniff` and
`content-disposition: attachment`, so a ticket opened as a page downloads
instead of rendering. The answer carries the path only, and the UI resolves it
against the origin it reached the core by.

A ticket also records the file's real path, identity, size and modification
times. Replacing or modifying the file invalidates it, including replacing an
ancestor with a junction. An expired or invalidated ticket returns the same 404.

The shell's content security policy lets pictures and media load from the
local core and HTTP or HTTPS `/file/` routes on remote cores. A shell driving
another machine can preview its images, videos and audio through the same
short-lived tickets. Other remote image paths stay blocked.

To copy a picture, the chat viewer loads the original as an anonymous CORS
image and draws it at its natural size. Direct and relayed file tickets return
`Access-Control-Allow-Origin` only for images and only to a specific origin
already allowed to open a socket. Responses vary by `Origin` so a cached
preview without that header cannot block the copy.

The reads (`git.*`, `files.list`, `files.read`, `todos.list`, the tasks) are
the owner's and the thread's own agent's. A paired phone also reads `git.status`,
`git.diff` against `HEAD` only, `files.list` and `files.read`, on a thread whose
real working directory is inside its project or the core's worktree folder
([phone.md](phone.md#what-a-paired-device-may-call)). `files.write` is the
owner's alone. A paired phone can manage the project's todos.
`todos.remove` and a todo's `done` are the user's, never
an agent's, and `todos.updated` goes to the owner, to paired devices and to the
agents of that project. A paired phone has the
Panel button too, and its menu offers Changes, Files (read-only, no Save),
Subagents and Discussions; Tasks and the trace stay the owner's. The
Discussions tab uses the same coordination and delegation reads as the chat and
fills the screen on a phone.

## What the agent can ask

The `boite` CLI ([cli.md](cli.md)) calls `panel.open` with a surface: a file
at a line, the changes, one file's diff, a url, the tree, the trace, the tasks,
a workflow run.
The core validates it and emits `panel.requested` on every client subscribed
to the thread, except for a url: that one opens as a new tab of the
conversation's browser, and each client's browser watcher brings the Browser
surface forward. Only `artifacts.preview` sends a `browser` surface, with its
artifact, to the panel itself. The store opens that surface on that thread's panel, and opens
the panel itself when the thread is the one on screen. A thread nobody is
watching keeps the request on its panel for the next open.

While the person types in a field of the panel, a surface the agent asks for
takes nobody's place (`lib/panel-offer.ts`): its tab is added, or its new
version held back, and a dot marks it until it is looked at. The same holds
when a closed panel would open over a message being written, on a phone or
maximized. A phone lists the marked tabs first in the panel's menu.

## Keys

`panel` toggles the panel, `browser`, `changes`, `files`, `tasks` and `trace`
open their surface, `close-surface` closes the active tab. The defaults are in
[keybindings.md](keybindings.md). With the launcher showing, a single letter
opens a surface: A, B, C, D, F, K, M, T. M opens Discussions, D the Device
surface and B the Browser, the conversation's.

## Preview comments

Settings, General, **Preview comments** is on by default. Open a Browser tab in the integrated panel and choose Reference an element.
Clicking an element inserts an `@element` mention at the cursor in the
existing composer. Write around it and send normally. Draft text,
attachments and queued messages stay intact. On a phone-sized window, selection
returns to the composer. There is no separate comment form.

References stay inline with the text, in the accent color, in drafts and sent
messages. Editing a mention removes its element association. Click
one to reopen its thread's browser and highlight the element. A closed tab is
reopened at the captured URL; a surviving tab that changed pages is refused.
Missing elements and inaccessible pages report errors. Open shadow roots are
supported, including sibling elements within them. The highlight follows scroll
and resize for three seconds. Existing references remain clickable with the
switch off.

Each message carries up to eight typed references. The core validates the URL,
mention positions, selector, shadow-root path, selected text and viewport bounds, then supplies
them as labeled untrusted context to every agent. The visible message keeps
only the user's prose and inline mentions. References survive queued sends,
failed sends, idempotent retries and prompt recall. Stashing a referenced draft
or sending it with `/goal` or `/loop` is refused explicitly, preserving the draft.

Escape cancels selection. Switching it off or leaving the surface
cancels the picker. Desktop child webviews support selection across origins.
The iframe test bridge only inspects accessible same-origin documents and
reports inaccessible pages explicitly. Selected page content is untrusted data;
it never grants the page access to host commands. This version does not attach
a screenshot to the reference.

`preview-comments.test.ts` (end to end) covers the desktop and phone-sized
interfaces. Preview unit tests cover owning-machine boundaries and selection
validation. No live provider login is required.

## Experimental PR review

Settings, Experiments, **PR review** adds **Read in Boite** to each PR linked
to the conversation. The review shows the description, changed files and their
diffs, discussion and inline comments, reviews, and GitHub check results. The
same dialog works at phone width; diffs scroll horizontally and long filenames
wrap without covering their change counts.

Reads use the desktop core's existing `gh` login. A paired phone can read only
PRs already linked to that conversation; it cannot add links or make arbitrary
GitHub queries. The feature does not post comments, approve, merge, or archive
the conversation. The external GitHub link remains available for those actions.

Files load 30 at a time. Binary files without a patch are named explicitly.
Large patches and discussions show a truncation notice, and GitHub remains the
source for omitted content. Results are cached for ten seconds. Descriptions
and comments use the existing escaped Markdown renderer; remote images are
not fetched.

## Recording indicators

A browser recording includes fading click rings and navigation-key labels in
the saved video by default, in every build. The collector
keeps at most twelve recent marks, omits printable key labels, and ignores
navigation keys in password and payment fields. Page contents are still part
of the recording. Stopping or closing the browser removes the collector.

The encoder receives each completed canvas frame after both the page capture
and its indicators have been drawn. `tests/e2e/browser-remote.test.ts` decodes
the saved recording and checks that a navigation-key badge is present; a
collector receiving an event alone does not verify the exported video.
