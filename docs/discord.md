# Discord rich presence

Let friends see how many agents and subagents are working, how many tokens
your machines used today and how long you have been active. Boite leaves
this off by default. The status appears in English and includes mochis.
The name and icon match the build you run.

1. Open Settings, General and find Discord rich presence.
2. Turn on Show in Discord. Leave Show project names off to keep names private.
3. Open Discord. The status appears within 15 seconds. Friends can see
   a Get Boite button on your profile. Discord hides that button from you.

![Discord preview with project names and the daily whip count turned off](images/discord.png)

Under the switch, a preview shows what your friends see, in English like the
status itself: in another language, its caption says so. A line says
which apps show it now. Project names stay hidden unless you turn on Show
project names. Private conversations are never counted. When you turn the
switch off or close the app, the status goes away.

Turn on Show whips cracked today to add how many times you cracked the Whip
today, on every machine, after the tokens: `4.2M tokens today - 12 whips`.
The count starts again at midnight. Every crack is still kept: Usage, Whip
shows them per day, conversation and model ([usage](usage.md#the-whip)).
Like project names, the choice is kept by the app you set it in. The switch
shows while the Whip is on in Settings, Appearance, or while the switch
itself is on.

The switch belongs to the computer the desktop app runs on: only the desktop
app sets the status, on that computer, and another machine of your group
keeps its own. A phone lists the card under General when it is paired as the
owner, and its switch changes that computer's choice. Show project names is
kept by the app you set it in: turn it on in the desktop app itself.
A computer that had the Discord rich presence experiment on keeps the status
on.

It works with the Discord app and its Canary and PTB builds, and with
Vesktop, Legcord, Equibop, WebCord and other clients that show a Discord
status. Root and Fluxer have no way to show one yet: a Fluxer user can run a
community bridge that copies it, and Boite shows it there and in Discord at
the same time.

## Going further

- [Privacy and network](privacy.md): what leaves your machine.
- See the technical reference on [Discord rich presence](internals/presence.md).
