# Experiments

Open Settings, Experiments in a Nightly or Dev build. These features can
change or disappear. The page groups the switches by who sees the change.
Look at the machine name before changing a setting for its agents.

![Experiments grouped by device and by machine](images/settings-experiments.png)

| On this device | On the selected machine |
| --- | --- |
| [New conversation background](#new-conversation-background) changes the empty chat. | [Contacts](contacts.md) connects you with another owner. |
| [Session import](conversations.md#import-a-claude-code-or-codex-session) opens an existing Claude Code or Codex session. | [Live device stream](devices.md#live-device-stream) shows video from a connected Android device. |
| [Work details](conversations.md#follow-work-as-it-happens) shows progress in the conversation list. | [Codex Computer Use](#codex-computer-use) lets an agent operate desktop apps. |
| [Design canvas](design.md) opens artboards in the panel. | [Choices you didn't ask for](#choices-you-didnt-ask-for) puts a note under an answer when the agent picked something for you. |
| [Raw audio](voice.md) sends a voice note to a model that accepts audio. | [Incidents](panel.md#incidents) shows problems across projects and the reports each agent created or resolved. |
| [Project categories](#project-categories) sorts your projects into folds you name, in the custom order. | [Dexter pointer](#dexter-pointer), in Boite Dev on Linux, moves the mouse of an agent's desktop through a Dexter-1 server. |
| | [Panel apps](panel.md#panel-apps) lets you ask for a custom app in its own tab. |
| | [Remote access](mochis.md#remote-access) lets an outside agent talk to one mochi and hear back by webhook. |

## Where they exist

Release builds hide the page and turn off experiments. Dev builds label
each switch to show whether Nightly also includes it.

To try an experiment, open Settings, Machines and updates. Select Updates,
choose Nightly and confirm the [channel switch](updates.md#switch-between-release-and-nightly).
The machine you connect to determines which experiments you can use.
A browser connected to a Release build has no Experiments page. If you
switch back to Release, Boite keeps your choices for the next Nightly.

## How the switches work

The settings under For agents on apply to the selected machine. Every
window connected to it sees the same choices.

The other switches apply to the device in front of you. A phone or browser
initially follows the desktop app. Look for From and the machine name.
Changing a switch on the phone gives it a local override.

- Local marks a value you changed. Choose Use beside it to restore the
  desktop value. Restoring the last difference resumes automatic following.
- Same as the computer, or Same as followed by the machine name, restores
  all the desktop values at once.

## New conversation background

Choose a scene for the empty conversation screen on this device. The
background uses your theme and accent colour. Move your pointer or tap the
scene to interact with it. For example, tap the lake to make ripples or
brush the leaves aside in Park.

1. In Settings > Experiments, turn on New conversation background.
2. In Settings > Appearance, find New conversation background. Pick a
   thumbnail from Neon, Lake, Park, Silk, Dial, Swell, Chrome, Aqua,
   Memory, Riviera and Echoes.
3. Choose Random to draw a scene each time the screen opens, or Off to
   leave the background empty. Random can pick the same scene twice.

The scene disappears when you send a message. If your device asks for
reduced motion, Boite shows a still picture.

## Project categories

Sort your projects into categories you name, then fold the ones you are not
working on. Categories replace Working, Inactive and No conversations in the
custom order. The recent order does not change.

1. In Settings > Experiments, turn on Project categories.
2. In the Projects view, choose Custom order in the display options.
3. Open a project's menu, then Category > New category, and type a name.

- **Place a project:** open its menu and pick a category under Category, or
  No category to take it out. On a computer you can also drag the project
  onto a category's name, or into an open category, its empty space included.
- **Fold a category:** click its name. A folded category shows how many
  projects it holds and, in a tag of its own, how many of its conversations
  need you, or else how many are working. Each device remembers its own folds.
- **Rename, move or delete a category:** use the button beside its name, or
  right-click the name. Move up and Move down change the order. On a computer
  you can also drag the name. Deleting a category keeps its projects and puts
  them back under the categories.

Projects in no category sit under the categories, in a No category fold you
can close like the others. Archived projects keep
their shelf at the bottom. Group working conversations still folds the
working conversations inside each project. Group inactive projects is hidden
while categories are shown.

Categories are saved on the machine that holds the projects, so your phone
and your other computers see the same ones. On the phone, use the menus:
dragging is not available there. With several machines in the list, two
categories with the same name, ignoring case, show as one. The projects of a
machine that is offline stay in their categories.

Agents can manage categories too, for example:

```sh
boite projects categories
boite projects category add Focus
boite projects category set <project> Focus
boite projects category clear <project>
```

## Codex Computer Use

On a Windows or macOS machine with the ChatGPT desktop app, agents drive your
apps through its Codex Computer Use instead of a virtual desktop. Turn on
Computer Use in the ChatGPT app first, then Codex Computer Use here. Each app
an agent uses asks you on a card first. On Windows the agent takes the mouse
and keyboard while it acts. Details: [devices](devices.md#codex-computer-use).

## Choices you didn't ask for

An agent sometimes settles something you left open: it reads an ambiguous
request one way, leaves part of the work out, adds a behaviour or skips a
step. With this switch on, the machine's agents end such an answer with a short
list of those choices, three at most, and only the ones that change what you
get. Under the answer a small pill counts them, such as 2 choices you didn't
ask for. Press it to see each choice beside the other reading the agent
turned down. Pressing an other reading writes "Take the other reading: ..."
in the message box without sending it, so you can send it or change it first.
An answer where the agent chose nothing unasked shows no pill.

1. In Settings, Experiments, under For agents, turn on Choices you didn't ask
   for.
2. New conversations get the instruction, open ones when their agent next
   starts a fresh session. You can reword it in Settings, Boite instructions.

Turning the switch off stops the instruction. Notes already written stay
under their answers. Searching a conversation also finds the words of a closed
note and opens it.

## Dexter pointer

In Boite Dev on Linux, agents can ask a Dexter-1 server you run to move the
mouse of their private desktop, for a button or a drag their usual tools do not
reach. The server needs a computer with an NVIDIA graphics card. Frames of the
agent's desktop go to that server while it works, never your own screen.

1. Start the server on the graphics card computer and let only this machine
   reach its port ([how](internals/desktop.md#running-the-server)).
2. In Settings, Experiments, turn on Dexter pointer.
3. Under it, type the Server address, such as `ws://192.0.2.10:8765/ws`.
4. Type the Server key and choose Save key. It stays on this machine and no
   agent can read it. Remove key deletes it.

Scrolling stays with the agents' usual tools. On Windows and macOS the agents
are told it is Linux only for now.

## Finished experiments

| Feature | Where it is now |
| --- | --- |
| Mochis, the Grain theme, the prompt cache timer, pinned model quotas, actions shown in recordings | On, with no switch |
| Whip | Off by default, with a switch in Settings, Appearance ([first steps](first-steps.md#the-whip)) |
| Council | On ([council](council.md)) |
| Keep the prompt cache warm | Off by default, in Settings, System ([usage](usage.md)) |
| Discord rich presence | Off by default, in every build, in Settings, General ([Discord rich presence](discord.md)) |

## Going further

- [Updates](updates.md): Release and Nightly.
- See the technical reference on [experiments](internals/experiments.md).
