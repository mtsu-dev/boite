# Experiments

Open Settings, Experiments in a Nightly or Dev build. These features can
change or disappear. The page groups the switches by who sees the change.
Look at the machine name before changing a setting for its agents.

![Experiments grouped by device and by machine](images/settings-experiments.png)

| On this device | On the selected machine |
| --- | --- |
| [New conversation background](#new-conversation-background) changes the empty chat. | [Contacts](contacts.md) connects you with another owner. |
| [Teams](mochis.md#teams) gives several mochis a shared chat. | [Automatic goals](goals.md#automatic-goals) can start a reviewed goal from a long request. |
| [Session import](conversations.md#import-a-claude-code-or-codex-session) opens an existing Claude Code or Codex session. | [Background compaction](context.md#automatic-compaction) can summarize a copy while you work. |
| [Work details](conversations.md#follow-work-as-it-happens) shows progress in the conversation list. | [Live device stream](devices.md#live-device-stream) shows video from a connected Android device. |
| [Design canvas](design.md) opens artboards in the panel. | [Codex Computer Use](#codex-computer-use) lets an agent operate desktop apps. |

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

An animated scene plays behind the empty new conversation screen, drawn in thin
dark lines around the heading and the message box: a wire tunnel, a tunnel of
characters, contour lines or a belt of wire crates. It follows your theme and
accent colour, and stays dim around the heading so the words remain easy to
read.

1. In Settings, Experiments, turn on New conversation background.
2. In Settings, Appearance, pick it under New conversation background: Off,
   Random or one of the four scenes. Random draws a scene each time the
   screen opens, and may draw the same one again.

The pick belongs to the device. A device that asks for reduced motion gets a
still picture. On a device whose browser cannot draw it, the screen stays as
it was.

## Codex Computer Use

On a Windows or macOS machine with the ChatGPT desktop app, agents drive your
apps through its Codex Computer Use instead of a virtual desktop. Turn on
Computer Use in the ChatGPT app first, then Codex Computer Use here. Each app
an agent uses asks you on a card first. On Windows the agent takes the mouse
and keyboard while it acts. Details: [devices](devices.md#codex-computer-use).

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
