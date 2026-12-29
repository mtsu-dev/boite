# The agent's browser

Ask the agent to open a page. Its browser runs on the machine that hosts the
conversation. Open Browser in the [panel](panel.md) to watch the same tab,
click a control or finish a sign-in.

![The agent browser showing an example page beside a conversation](images/agent-browser-live-desktop.png)

[See the browser on a phone](images/agent-browser-return-phone.png).

## What the agent can do

- Open pages, read them, click, type, fill forms and pick options in lists.
  It reads a page as a list of numbered elements. An element keeps its
  number while it stays on the page, and reading the same page again shows
  the agent mostly what changed, so a long page costs it less each time. A
  page that changed a lot comes back whole. Each
  click or keystroke shows it the page that results, so it needs no extra
  step to look.
- Close a cookie banner or a dialog that covers a button before clicking the
  button, the way a person would.
- Pick options in the menus sites draw themselves, not only in plain lists.
- Tell you why a button cannot be clicked: hidden, greyed out, off the screen
  or covered, instead of clicking something else.
- Get past a site's bot check, such as Cloudflare's "Just a moment" page,
  the way you would: it waits for the check and ticks its box once. It
  solves no puzzle and pays no service; when a check stays, the agent tells
  you, and you can take over the page in the panel.
- Work in frames from other sites, such as a payment form or an embedded
  sign-in.
- Record a tab as a silent video. A recording still running when the turn
  ends is thrown away.
- List the calls a page makes to its servers, from the agent's first look at
  the list on. Passwords, tokens, cookies and keys in them are hidden before
  the agent sees them.
- Keep a script that worked on a site under a name, so the next agent with
  the same task runs it in one step. These scripts belong to the machine.
- Download files. They go to a quarantine folder, never into your project,
  until the agent saves one there. An agent is told never to run a downloaded
  program you did not ask for.

The agent drives the browser with its own commands; nothing needs to be
turned on.

## Which browser it uses

Boite uses a Chromium-based browser already installed on that machine: Chrome,
Edge, Chromium or Brave. Edge ships with Windows 10 and 11, so a Windows
machine always has one. Boite installs nothing. A machine without any says so
in the panel. Google Chrome comes first when it is installed: sites that check
for bots trust a regular Chrome release more than Chromium or Chrome for
Testing, the build Playwright installs, and some refuse those two outright.
When a site refuses the page and the browser is one of them, the agent is told
which browser it was and to install Google Chrome instead; to see which
browser a machine uses, ask the agent. On a server, see
[The agent's browser](server.md#the-agents-browser). The browser draws on the
machine's graphics card when it can, as Chrome with a window does.

To use a specific browser, set `BOITE_BROWSER` to its executable in the
environment Boite starts with. On Windows it applies to the profiles whose
Engine is Chrome.

### On BoiteOS

Each agent there has its own network, so a server it starts is not on the
machine's own `localhost`. When the agent opens `http://localhost:5173/`,
Boite opens that server for it, and the address bar shows a longer address
ending in `.localhost:8070`. An address you type in the same conversation's
browser follows once the agent has used the browser or the panel there, and
after Boite restarts, once it has used them again. From then on, `localhost`
in that browser means the agent's servers, not the machine's own. A link you
click in the chat opens outside Boite and is left as it is.

## Watch the agent's pages

While the agent has tabs open, its name and the active site's hostname
appear above the message box in that conversation. Select **Open page**
to see the active tab. The agent can also show a tab when it has something
to share or needs you to act on the page.

You can also open the panel's Browser surface and press Show. Press Hide to
cover a remote page again. On the agent's own desktop app, the page appears
as soon as you open the Browser surface. On a phone, Back returns to the
conversation and leaves the tabs open.

## Take over the page

- On a computer, click the page, then type. Drag to select, double-click a
  word, scroll with the wheel. Copy, cut and paste use your own clipboard. A selection
  too long to copy whole is not removed by a cut, and a note says so.
  A ring around the page shows it has your keyboard. Press Escape twice, or
  click elsewhere, to give the keyboard back to the app; Tab then moves on.
- While you use a page, the agent keeps its hands off it: for 15 seconds
  after your last click, key or scroll there, it can read the page but not
  click, type or scroll in it. The panel stays on your tab while the agent
  works in another one, even when the agent asks to show its own.
- On a touch screen, tap to click and drag to scroll. Use the keyboard button
  to show or hide the typing controls. Double-tap a word, then press Copy.
- A list opens on your screen, and your pick reaches the page.
- Press + to open a tab of your own, then enter an address. The agent sees
  it and can use it. A link that you click and that opens in another tab
  brings that tab to the front. While the browser starts, the new tab says
  the page is loading; if the page goes at once, its address stays to try
  again. A tab's close button closes it, the agent's tabs included. A page
  that cannot be reached shows the browser's error page, and the address bar
  keeps the address you entered to correct it.
- Tabs narrow to share the bar; past that, the tabs scroll with the wheel
  while + and the cookies pill stay in place. The left and right arrows,
  Home and End move between tabs.
- The page takes the size of the panel that shows it and follows it when you
  resize the panel or the app window. Opening or closing a tab in another
  conversation leaves the page at its current size.
  Use Display to give the shared page a size of its own:
  Phone, Tablet, PC or your own dimensions, from 240 to 3840 pixels on each
  side. That size stays until you press Fit this screen. The agent sees that
  page size too. Escape or a click outside closes Display. While the view is
  paused, resume it to change the size.
- Preview zoom enlarges the preview on your device only, around the middle
  of what you were looking at. Drag it, with the mouse or a finger, to see
  another part; the page itself does not move.
- Escape in the address bar drops what you typed and shows the page's
  address again. Pause keeps the address in the bar and says Paused over the
  page.
- On a machine without a graphics card, such as most servers, the agent's
  browser draws each page at its own size to stay light. On a dense screen,
  text can look a little softer than on a computer with a graphics card.

Some sites still show a captcha. Solve it in the panel: clicks and drags reach
the page as you make them. The panel reports when the page is still loading,
the server returns an HTTP error or a script fails to load.

## Sign-ins and profiles

![Browser profiles and the choice of where to open new tabs](images/settings-browser.png)

The agent's sign-ins live on the machine that runs the agent, not on the
device you watch from. Each browser profile keeps its own cookies and
sign-ins after a restart. A private tab keeps nothing once the last private
tab closes.

The cookies pill in the tab bar names the active profile. From an owner
client, choose another profile in that pill to reload the address in the
same tab with that profile's cookies. Paired devices can see the profile
used by the tab.

To sign the agent in to a site:

1. Show the agent's browser.
2. Open the site in a new tab and sign in there.

When an agent meets a sign-in page, it may ask you in the chat. The question
card's Open the page button shows the agent's tab already on that page, or
opens the page in a new tab of the conversation's browser when there is none.

The agent's browser shows no passkey dialog. When a site asks for a passkey,
its page waits and the panel shows a card over the agent's tab, such as
"example.com asks to sign in with a passkey" or "example.com wants to make a
passkey", with the seconds left; a key marks that tab in the tab bar. The
agent can ask you, then sign in with a passkey you keep in your password
manager, or let the site make one and keep it there. Cancel refuses the
request as closing the browser's dialog would: the site then offers its other
ways to sign in, a password or a code. A request nobody answers is refused
after 2 minutes, or sooner when the site gives it less time. A request from a frame inside the page, or a sign-in field
that only suggests passkeys, is refused at once. Tabs that run in the desktop
app's own browser (the App window engine on Windows) are not changed.

Settings, Browser, Browser profiles lists the profiles:

- Add profile creates one, named in at most 40 characters; a longer name
  says so under the field. Default and Private, in any language the app
  shows them in, stay the built-in profiles' names. Open new tabs here picks
  the profile new tabs use.
- Rename edits a profile's name in its row; Cancel or Escape keeps the old
  one.
- Engine, on every profile, Default included, picks the browser the agents
  use in it: App window or Chrome. See [On Windows](#on-windows). On a
  machine whose agent browser is always Chrome, the row reads Engine: Chrome
  with no choice.
- User-Agent, on a profile you created that runs in Chrome, appends a marker
  to the browser's identity or replaces it. It applies the next time that
  profile's browser starts. Default and Private keep the browser's own
  identity. App window keeps a saved User-Agent but does not apply it.
- Copy sign-ins to agents, in the Windows desktop app, sends a profile's
  cookies to the agent browser of a machine you pick. It is a copy at that
  moment: a later sign-in needs a new copy, and a site may still ask again.
- Deleting a profile closes its tabs and erases its data. On a Linux
  machine any app deletes it; elsewhere, delete it in the desktop app on the
  computer that holds it.
- Engine opens a menu of the two engines. While a profile's User-Agent form
  is open, its Engine waits until you save or close the form.

### On Windows

The desktop app hosts the agent's tabs in its own browser, with the same
profiles as your own Browser tabs. A site you signed in to there is signed in
for the agent too. Agent tabs are muted.

A profile's Engine decides where its agent tabs run:

- App window, the default, runs them in the desktop app's own browser. The
  panel shows them smoothly.
- Chrome runs them in the browser described in
  [Which browser it uses](#which-browser-it-uses). More sites that check for
  bots let it through, and the panel shows it as a series of pictures.

Sign-ins follow the profile from one engine to the other. Only you choose the
engine, in Settings: an agent can neither change it nor get around it.

The macOS and Linux apps, and a machine without the desktop app, do not host
tabs: the agent uses the browser described in
[Which browser it uses](#which-browser-it-uses) there.

## Limits

- A conversation has at most 8 tabs and a machine 24. A window a page opens
  past that is closed.
- A tab sleeps after 30 seconds unused, once no running turn has used it for
  5 minutes. The agent's next command or your next look wakes it.
- A paired phone can act in pages as you would, signed-in sites included, but
  cannot open or close tabs. Pair only devices you would trust with that.
- A download weighs at most 1 GiB, and a machine holds at most 2 GiB of
  downloads. A conversation lists its last 20. One the agent does not save is
  deleted an hour after it ends.
- Except for App window tabs watched in the desktop app that hosts them, the
  live view is a series of pictures, about twenty per second while the page
  moves on a good connection, not a video stream, and it has no sound.
- On a machine without a usable graphics card, such as a Linux server or a
  macOS virtual machine, pages get no 3D graphics.

## Going further

- [The right panel](panel.md): the other surfaces beside the chat.
- [Devices](devices.md): simulators, emulators and desktop windows.
- [Phone](phone.md): the agent's browser on a paired phone.
- [Accounts](accounts.md): signing in to the agents themselves.
- See the technical reference on [the agent's browser](internals/browser.md)
