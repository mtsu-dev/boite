# First steps

To try Boite on a project, [connect an agent](#connect-an-agent), [open a
folder](#open-a-project) and [send a message](#send-your-first-message). You
can do all three while the tour is open.

## The tour

On a computer, the tour opens beside the message box. Each choice takes
effect immediately. You can change it later in Settings.

![The welcome screen with language and theme choices beside a conversation](images/tour.png)

[See the welcome screen on a phone](images/phone/tour.png).

| Screen | What it shows | What you choose |
| --- | --- | --- |
| Welcome | One conversation per task, agents working in the background; on a computer, Ctrl+K and where the shortcuts are | Language and theme |
| First, which one are you? | Two plain answers | A preset of settings (below) |
| Conversation | One short demo of switching agents, dictating and reviewing changes. Under it, On this computer lists the agents Boite found. Ready means the agent can run free models without signing in. | Optional local dictation download (unavailable in the Linux app, which has no microphone access). Click an agent marked Not signed in to open Settings, Providers. |
| Usage | A subscription limit and when it resets | Nothing |
| Reach | Following a conversation from your phone | Nothing |
| Quiet | Agents that do not take over the screen or speakers | Notifications, close to tray, focus guard, mute |

- One click on the cross closes the tour; Escape does too while the tour has
  the keyboard. Leaving early counts as seen, and nothing you already chose is
  lost.
- A paired computer sees the same six screens. A phone sees two, Welcome and
  Reach, turned sideways too; upright, they sit in a card at the top of the
  screen with the message box free below.
- The tour opens once per device. To see it again, use Settings, General,
  Getting started, Replay the tour, or Show the tour again in the command
  palette. Asked for this way, the tour takes the keyboard on Next, so Return
  moves on.
- A double click on Next or Back moves one screen, never two.
- Keep Boite running when the window closes hides the window to the Boite
  icon in the notification area. On a Linux desktop with no notification
  area, closing the window quits Boite instead, since no icon could bring the
  window back.

### Usage analytics

The tour does not ask about analytics. Later, once an agent has answered your
first message and the conversation has been quiet for a few seconds, a card in
the corner asks "Help improve Boite?" with three answers: Counters only,
Counters and models, or No analytics. Its cross puts the question away on this
device and sends nothing; the choice stays in Settings, General, Privacy and
analytics. Only the owner's devices are asked, never a paired one.
[Privacy](privacy.md) explains each choice.

### The preset question

The second screen asks whether you are a developer. Your answer sets a few
existing settings; each one can be changed later on its own.

| | "I'm not a developer!" | "I'm a developer, give me the works." |
| --- | --- | --- |
| The app opens on | Drafts, in `Documents/Boite` | The last project |
| The side panel opens on | Files | Changes |
| Buttons | Essentials hides the terminal and process trace buttons | Every button |
| Permission mode | Ask first, set once | Left as it is |

Settings, General, Workspace holds where the app opens and the panel's
first surface. Settings, Appearance, Buttons picks a set at the top,
Essentials or Every button, and shows or hides each optional button under it;
a mix that matches neither set reads My picks. On a computer, right-click a
button for Hide this button.

## Language and appearance

![Settings home with a search field and shortcuts grouped by subject](images/settings.png)

1. Open Settings, Appearance.
2. At the top, pick the language: System, English or Français. System follows
   your operating system, and any other language falls back to English.
3. Under it, pick the time format: System, 12-hour or 24-hour. System follows
   your machine's region.
4. Under Theme, choose System, Dark, Light or Grain. You can also adjust
   Text font, Code font, Interface size and Chat width here.
5. Point at a color palette or focus it to see a conversation in those
   colors. Click to apply it. On a touchscreen, tap once to preview it,
   then choose Use to apply it or Back to keep your current colors.

The Settings header keeps the page name and its scope in view as you scroll.
It shows whether a change affects this device or a machine.

Each row of choices is a single Tab stop. Use the arrow keys to move to
the next choice and pick it.

The language and the time format are saved on this device only, and changes everywhere at once,
with no reload. Other windows of the same browser follow the language at
once; the desktop app and a browser each keep their own. Dates and numbers follow the language, in your machine's
region. App update errors that Boite knows are shown in your language.
Any other reason the desktop app gives stays in English.

Boite supplies missing archive and computer symbols automatically, including
in messages you already sent.

### Animations on a slow computer

Boite follows the reduced motion setting of your system, which stills
everything but the Getting started pictures. There is no setting for it in
Boite. On a computer that cannot keep up, Boite also stills its animations by
itself: after a few seconds under 20 frames a second, spinners and pulses
stand still, panels open without sliding, the background scene of a new
conversation shows a still picture and the Getting started pictures show
their last frame. This lasts until you start Boite again, when it measures
afresh.

### The whip

The Whip is off until you turn on Whip in Settings, Appearance. Its button
then sits with the buttons at the foot of the sidebar; a phone does not show
it. Press it and an animated whip follows your pointer or
finger: flick to crack it, click or tap to drop it. With reduced motion
turned on in your system settings, the button is greyed and does nothing.

To hide the button again, turn the switch off. The switch belongs to this
device.

Every crack is counted, for the conversation open at that moment. Settings,
Usage, Whip shows the cracks per day, conversation and model
([usage](usage.md#the-whip)), and your Discord status can show today's count
([Discord rich presence](discord.md)).

![Appearance settings with language, time format, theme and color palettes](images/settings-appearance.png)

## Connect an agent

If you already signed in to a supported agent in a terminal on this
computer, check Settings, Providers first. You may already see it there.

1. With nothing connected, the model chip under the message box reads Connect
   an agent. Press it.
2. Pick your agent. Claude and Codex come first; the rest are under Other
   agents.
3. When Boite can download the agent, press Install followed by its name. It
   says the download size first. Otherwise, press Open the installer page,
   run the installer and press Check again.
4. Sign in on the page your browser opens. If Boite shows a code, enter it on
   that page. If the page gives you a code, paste it in Boite. Some agents
   open a terminal in Boite instead: answer its questions there, and for pi
   type `/login` and choose your sign-in method.
5. Press Use followed by the agent's name. The text you were typing stays.

OpenCode skips the sign-in: once installed it reads ready on its free models,
and a new conversation opens on it. Sign in for more models lets you add your
own plan or key later.

A device not connected as the owner shows No agent connected instead: connect
the agent from the computer that runs Boite. [Supported agents](supported-agents.md) lists every
agent and [accounts](accounts.md) covers several accounts.

## Open a project

A project is the folder an agent works in.

- On a computer, press Add a project in the sidebar, or open the project menu
  at the top of a new conversation and choose Open a folder.
- Under the message box, Work in a folder of mine opens the same folder
  dialog.
- On a phone, add a project from the project picker.
- In the folder dialog, type a path and the list below follows it once you
  pause; Return goes there and says why if it cannot.

## Send your first message

1. Start a new conversation. It opens in the project on screen. With no
   project open, it opens in your last project or in Drafts, depending on
   your preset.
2. Pick the agent and model under the message box.
3. Check the [permission mode](permissions.md) below the box. For a first
   task, try "Find the instructions for running this project and tell me
   which command starts it." Press Send.
4. Read the reply. If it links to a file, open the link to check the
   instructions in the [panel](panel.md).

A conversation started in Drafts gets its own folder in `Documents/Boite`,
named after the day and the first words of its title, for example
`2026-09-23 Plan the trip to Lisbon`. What the agent writes stays there. The
folder keeps its name when the title changes later. Drafts is not a Git
repository, so the worktree switch does not show there.

On Windows, Boite follows your Documents folder when OneDrive or you moved it.
On Linux it uses the documents folder your desktop configured.

### Incognito

To discard a draft when you leave it, turn on Incognito at the right of a draft's header
before the first send. Leaving the conversation erases it and its folder. What
the agent's own program writes outside that folder, such as its session files
in your home folder, stays.

## Going further

- [Install](install.md): downloads and system requirements.
- [Accounts](accounts.md): sign-ins and several accounts per agent.
- [Conversations](conversations.md), [models](models.md) and
  [permissions](permissions.md): working in a conversation.
- [Voice](voice.md): dictation.
- [Phone](phone.md): pairing a phone.
- See the technical reference on [the tour](internals/onboarding.md),
  [language](internals/language.md), [drafts](internals/drafts.md).
