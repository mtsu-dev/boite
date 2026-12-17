# Experiments

Experiments are features that are not finished yet. They can change or
disappear, so each one has a switch in Settings, Experiments.

The eleven experiments include [Codex Computer Use](#codex-computer-use), the [Dexter pointer](#dexter-pointer) (Boite Dev only), [Work details](conversations.md#follow-work-as-it-happens),
the [new conversation background](#new-conversation-background),
[Design canvas](design.md),
[Contacts](contacts.md), [Teams](mochis.md#teams),
[automatic goals](goals.md#automatic-goals), session import,
[background compaction](context.md) and the
[live device stream](devices.md#live-device-stream). With session import on,
Import a session, in the command palette and a project's menu, opens a Claude
Code or Codex session started outside Boite as a conversation.

## Where they exist

Experiments exist in Nightly builds only. A Release has no Experiments page
and runs none of them, whatever was switched on before.

A few are still being built and exist only in Boite Dev, the build made from
the source code. There, each switch says whether it is in Nightly too or in
Dev only.

- To try them, switch the machine to Nightly: in Settings, Machines and
  updates, change the Release channel to Nightly
  ([updates](updates.md#switch-between-release-and-nightly)). Nightly may
  contain unfinished changes.
- Going back to Release turns every experiment off. Your switches are kept:
  they are as you left them the next time the machine runs a Nightly.
- The machine your window is connected to decides. A phone or a browser
  paired with a machine on a Release has no Experiments page either.
- When an experiment is finished, it leaves this page and is on for everyone,
  in a Release too. A finished feature you may want off gets its own switch
  on the Settings page it belongs to.

## How the switches work

- Contacts, automatic goals, background compaction, the live device stream,
  Codex Computer Use and the Dexter pointer run on a machine, not in a window: their switch belongs to the
  machine picked at the top of the page, like the settings in System, and
  every window connected to it sees the same state.
- The other switches belong to the device you flip them on. They start off
  and do not change another computer or phone.
- For the switches of the device, a phone or a browser starts with those of
  the desktop app on its computer, and follows it when they change. Settings
  on a phone has its own Experiments row. Flipping one of them there keeps the
  phone's own set. From followed by a machine name means the device follows
  that machine. Local marks a value that differs. Choose Use next to it to
  restore that one value. Restoring the last difference turns following
  back on. Same as the computer, or Same as followed by the machine name,
  restores them all. A machine switch affects every window connected to it.

## New conversation background

Choose a scene for the empty conversation screen on this device. The
background uses your theme and accent colour. Move your pointer or tap the
scene to interact with it. For example, tap the lake to make ripples or
brush the leaves aside in Park.

1. In Settings > Experiments, turn on New conversation background.
2. In Settings > Appearance, find New conversation background. Pick a
   thumbnail from Neon, Lake, Park, Silk, Dial, Swell, Chrome, MiniDisc,
   Aqua, Memory, Riviera and Echoes.
3. Choose Random to draw a scene each time the screen opens, or Off to
   leave the background empty. Random can pick the same scene twice.

The scene disappears when you send a message. If your device asks for
reduced motion, Boite shows a still picture.

## Codex Computer Use

On a Windows or macOS machine with the ChatGPT desktop app, agents drive your
apps through its Codex Computer Use instead of a virtual desktop. Turn on
Computer Use in the ChatGPT app first, then Codex Computer Use here. Each app
an agent uses asks you on a card first. On Windows the agent takes the mouse
and keyboard while it acts. Details: [devices](devices.md#codex-computer-use).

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
- Technical reference: [experiments](internals/experiments.md).
