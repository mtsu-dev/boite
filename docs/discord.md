# Discord rich presence

Your Discord profile can show "Playing Boite" while the desktop app is open,
with what your agents do: how many agents (mochis included) and sub agents
work, the tokens your machines burned today, and for how long, in English
whatever language Boite speaks, since every friend reads it. A Release shows
"Boite" with its icon, a Nightly "boite (de nuit)" with its night icon, and Boite Dev its
own name and icon. Friends who open your profile also see a Get Boite button.
Discord never shows you your own buttons: check from a friend's account.

It is off until you turn it on, in every build.

1. In Settings, General, turn on Show in Discord in the Discord rich presence
   card. Searching Settings for "Discord" finds it too.
2. Open Discord. The status appears within 15 seconds.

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
- Technical reference: [Discord rich presence](internals/presence.md).
