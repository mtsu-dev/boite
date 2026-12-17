# The tour

Boite opens a six-screen tour on a new computer, owner or paired guest, and
two on a phone ([below](#on-a-phone)). It is a card beside the workspace, not
a modal ([below](#beside-the-workspace)), and asks nothing about analytics:
that question comes later, on its own ([analytics.md](analytics.md)).
It waits for a connected core. Animated miniatures with SVG controls explain the features without
calling live providers, reading quotas or navigating away from the tour. The
scenes never show real data; the one real block is kept apart from them
([below](#on-this-computer)).

Tour controls use the same settings functions as the Settings page. Choices
persist immediately and remain editable there.

## The screens

| Screen | What it says | What it carries |
|---|---|---|
| Welcome | One conversation per task, and agents keep working meanwhile; for the owner on a computer, the palette key and Settings, Keyboard | Language and theme |
| Profile | Developer or not, asked plainly | Two answers, each writing a preset of existing settings |
| Conversation | The same history follows a change of agent | One demonstration in three parts (agent switch, dictation, diff) played in a row; inline local voice installation |
| Usage | A named provider, a five-hour limit, used percentage and reset time | An illustrated taskbar hover, no live account list |
| Reach | The host keeps working while the phone shows the same conversation | An animated desktop-to-phone illustration |
| Quiet | Agents work without taking over the screen or speakers | Notifications, close to tray, focus guard, mute |

Localized miniatures use real provider marks and theme tokens. Scenes play
within four seconds, conversation demos within five, then rest 2.4 s on their
last frame and play again, like a GIF, while seen (owner's verdict of
2026-10-16). A scene and its loop run only while the scene is on screen
(`IntersectionObserver`), the page is visible and the window is not at rest:
`<html data-at-rest>` (`lib/at-rest.ts`) marks a window behind another
application, as the shell reports it, or left alone for two minutes. One
scrolled out of view, behind a hidden or unfocused window, or left alone holds
its frame, schedules no `REST_MS` or `CHAPTER_REST_MS` timer and starts where
it stopped once seen again (`OnboardingScene.test.ts`, with fake timers). The
system's reduced motion setting does not stop the scenes, which are the tour's
pictures; their timing comes from `--dur-demo-step` and `--dur-demo-word`,
which reduced motion leaves alone. A page that stilled itself on a slow
computer (`lib/pace.ts`, `data-motion='reduced'`) does stop them: each scene shows its last
frame, offers no pause or replay, and runs no timer, so a chained demo stays on
its part until a segment is picked. The conversation screen chains three parts,
agent switching, dictation and diffs, as one demonstration: under the scene a
segment per part fills while it plays, the part's sentence replaces the one
under the title, and 1.4 s after a part ends the next one starts, the last
leading back to the first. The segments are buttons that jump to a part; they
read as progress, not as answers, and stay in view. The scene holds the height
of the tallest part seen at its width, so the segments do not move between
parts. A local voice download in progress keeps the demonstration on dictation.
Dictation ends with a draft to review; switching shows the next provider's
answer. While playing, a scene has a still inner accent ring around the
picture alone, not the playback row under it (a pulse over the whole picture
repainted it every frame and held WebKit near a core) and
hover/focus pause/replay controls; touch always shows controls. Pause holds the
scene and its loop until resumed. Step dots provide progress.

The last screen's button, "Let's Boite", closes the tour.

## On this computer

Under the Conversation screen's scene, `OnboardingFound.svelte` lists what the
connected core found, from the `providers.list` and `accounts.list` the Store
already holds: no call of its own. One row per turned-on agent that is
installed or has an account, signed-in agents first, at most four, then "+N".
A row is signed in when an account reads `ok`. It shows the account's identity
through `PrivateText` (blurred until pointed at), the agent's own login before
an isolated one, else "Signed in". Next come installed agents that can run free
models without a login (`freeOnly`). They show "Ready" without an address or a
button. The remaining rows read "Not signed in". For the owner each is a button to
Settings, Providers. An absent agent has no row. With none found, one line says
so and opens the same page. A paired device reads the rows without buttons.
The core reads a missing identity in the background once a client lists the
accounts ([accounts](accounts.md#what-the-core-checks)), so the address
arrives on its own. `?fake=1&uninstalled=1&found=1` shows one signed-in and one
signed-out agent.

In the shell the card starts under the title bar, so the window can be dragged,
minimized or closed during the tour.

## On a phone

A browser opened below 720 px shows two screens for owners and paired devices:
Welcome selects language and theme; Reach explains execution on the computer
and links notifications and installation to Settings. It does not change the
host's profile, permissions, resource limits, focus, audio or analytics consent.

`onPhone()` in `lib/onboarding.ts` selects the layout when the tour opens.
Resizing keeps that choice. The desktop shell always shows its full tour.

## Beside the workspace

On a computer (wider than 720 px) the tour is a card docked at the window's
right edge, from under the title bar to the bottom, `--tour-width` wide
(`clamp(340px, 32vw, 440px)` in `styles/tokens.css`). While it is up,
`App.svelte` reserves that room on the right of the workspace (`.body.touring`),
so the conversation and its message box reflow beside the card instead of
under it, and the notification corner moves out to its left
(`lib/notify-corner.css`, keyed on `data-tour-docked`). Every screen fits the
card in English and French at a 1100 px window, the conversation
demonstrations included, and the end-to-end suite fails a screen that scrolls
on a computer. Every screen takes the card's height, so Next stays in one
place from screen to screen. A shorter window lets the screen scroll inside
the card.

On a phone the card drops from the top, at most `min(560px, 58dvh)` tall, and
its screen scrolls inside it; the message box stays free below.

It is not a dialog: no scrim, no `aria-modal`, no focus trap. At first launch
it takes no focus, so the message box keeps the keyboard and the app's keys,
the palette included, keep working. One click on the cross closes it. Escape
closes it only from inside the card, so an Escape in the message box or a menu
stays theirs, and Tab moves out of it like any other part of the page. Asked
for again from the palette or Settings, the card takes the keyboard, and
closing it from its own buttons gives the keyboard back where it was. The dots
at the bottom walk the screens and read as steps to a screen reader. Leaving at
the first screen counts as much as finishing the last one: the tour is not
asked twice.

The shell opens its main window at 70% of the primary monitor's work area in
width and 80% in height, kept between 1200 x 720 and 1600 x 1000 and centred
(`centred` in `apps/shell/src-tauri/src/window.rs`). A 1920 x 1080 screen gets
1344 x 826 and a 2560 x 1440 one 1600 x 1000. On a screen too small for the
floor the window takes 92% of the work area.

## The question

The second screen asks who is at the keyboard, in the user's words rather than
a feature list: "I'm not a developer! Don't confuse me with code and
commands!" or "I'm a developer, give me the works." The answer is a preset,
not a mode. It writes settings that already exist, and no component reads the
answer itself:

| | Not a developer | Developer |
|---|---|---|
| The app opens on | the drafts, `Documents/Boite` | the last project |
| An empty side panel opens on | Files | Changes |
| Buttons | Essentials: no terminal button, no Trace card | Everything |
| Permission mode | Ask, set once | left as it is |

`lib/work-prefs.svelte.ts` holds these per device, in `boite.work`. Picking an
answer writes it at once, so skipping the rest of the tour keeps it, and picking
the other one rewrites the whole preset. A draft still empty on screen moves
to where the answer starts.

Both presets create new threads in the selected project. A draft's menu still
includes every project and Open a folder. [Drafts](drafts.md) owns the default
Documents directory and conversation-folder rules.

Each piece changes on its own afterwards. Settings, Appearance, Workspace holds
the starting point and the panel's first surface.

Settings, Appearance, Buttons lists every optional button by where it sits:
the thread header (project name, branch, context gauge, terminal), the
sidebar (limits, Add a project) and the side panel's cards, including
Subagents. Each has a switch,
and the Essentials and Everything presets set them all at once; a device whose
buttons match neither lights neither. A button's right click offers Hide this
button and Choose the buttons, which opens that card. Hiding a button takes it
off the screen and nothing else: the palette and the chords still reach what it
opens, an open tab stays, and a hidden context gauge comes back by itself once
the context is 90 percent full. The list is `hidden` in `boite.work`, so a
button added later shows until someone hides it, and a record from before it
had one reads its old developer switch: off hides the terminal and the Trace
card. A paired device has no terminal to hide, and Add a project only once its
core lets it add projects (`deviceProjects`); a phone adds one from its project
picker.

Composer chips remain visible: on a computer the reasoning, the permission mode and, on a draft
in a git project, the worktree are always in the bar, and the model's fast mode
sits at the top left of the reasoning slider.

A device with no record gets one the first time a core answers. A core that
already holds conversations, or a device that has already seen the tour, is an
install from before the question: the app keeps opening on the last project,
and the panel keeps its launcher. Anything else starts with the drafts, the
not-a-developer preset without its permission change.

## Once per device

Closing it writes `boite.onboarding` in `localStorage`:

```json
{ "version": 8, "at": 1789660000000 }
```

A browser that refuses storage shows the tour on every launch.

`version` is the shape of the tour that was seen. Nothing re-opens on an
upgrade today; the number is what a later build would read to decide otherwise,
and a version it does not know still counts as seen.

Settings, General, Getting started brings it back, and so does "Replay the
tour" in the command palette. Neither forgets anything that was set.

`App.svelte` loads the component the first time the tour is due, the way it
loads the palette and the dialogs, so a device that has seen it never downloads
it again. Until it has loaded nothing is reserved for it: offline with a cold cache
the app stays usable and asks again on the next launch.

## In the end-to-end suite

Every browser profile the suite drives is new, so the tour would open over the
page each test clicks through. `tests/e2e/lib/cdp.ts` writes the record before
the page's first script runs, and reloads a WebView2 page it attaches to once
for the same reason. `BrowserPage.launch({ showTour: true })` leaves a profile
unseen; `tests/e2e/onboarding.test.ts` is the one test that asks for it.

The same file launches the browser with `--lang=en-US`, and the shell test
passes it to WebView2: the language setting defaults to `system`, and the
assertions are written in English whatever the machine speaks.

## The screens that read the core

Voice polls `speech.status` only while its part of the demonstration plays. The owner can
start or cancel the local engine download there; no download starts without a
click. Moving to another part, leaving the step or closing the tour stops
polling, but a requested download continues in the core. The tour never requests
microphone access or sends a prompt. The quiet switches use the same host
settings and shell command as Settings.

## Adding a screen

1. A key in `ORDER` and in `OnboardingStep`, in `lib/onboarding.ts`.
2. A block under `onboarding` in `lib/strings/en/onboarding.ts`, with a `title` and at
   most one sentence, then the same block in `lib/strings/fr/onboarding.ts`.
3. A branch in `Onboarding.svelte`, between the two it sits between.
4. `ONBOARDING_VERSION` up, since the tour changed shape.

The dots, the Back and Next buttons and the keyboard follow
from `steps()`. A screen that reads the core guards on `store.owner`: a paired
phone is refused those calls ([phone.md](phone.md)), and owner-only controls must be hidden.
