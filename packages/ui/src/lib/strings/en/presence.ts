export const strings = {

  /** The rich presence a chat app shows of this desktop app (`lib/presence/`), and its card in Settings, General. */
  presence: {
    title: 'Discord rich presence',
    hint: 'Shows Playing Boite in your Discord profile, with what your agents are doing: how many agents and sub agents work, the tokens burned today and how long they have been working. Works with Discord, Vesktop, Legcord and the other clients that read rich presence, and with any app that reads the same socket, such as the bridges to Fluxer. Desktop app only',
    show: 'Show in Discord',
    effect: 'Your Discord profile shows what your agents are doing while the desktop app is open',
    showProjects: 'Show project names',
    showProjectsHint: 'Your friends see which project the agents work on. Off: only how many agents and sub agents work',
    showWhips: 'Show whips cracked today',
    showWhipsHint: 'Your friends see how many times you cracked the Whip today, on every machine. The count starts again at midnight; Usage, Whip keeps every day',
    preview: 'What your friends see',
    playing: 'Playing',
    elapsed: '{time} elapsed',
    none: 'No chat app is listening on this computer. Open Discord, Vesktop or another client with rich presence: it shows up within 15 seconds.',
    shownIn: 'Shown in {apps}',
    unnamed: 'a client without an account name',
    elsewhere: 'Shows only from the desktop app, connected to the Boite on this computer'
  }
} as const;
