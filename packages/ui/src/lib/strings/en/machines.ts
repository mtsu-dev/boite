export const strings = {
  machines: {
    /** Where a page's settings apply: a machine page under its title, the windows cards at the foot of Machines. */
    scopeOn: 'On {machine}',
    heading: 'Machines', local: 'This computer', projects: 'Projects', recent: 'Recent',
    intro: 'Each machine runs its own agents on its own files.',
    details: 'Details', address: 'Address', updateFailed: 'Update failed',
    updatePhaseFailed: { check: 'Version check failed', install: 'Installation failed' },
    updateSource: { app: 'Boite desktop app', server: 'Boite server' },
    label: 'Machine name', icon: 'Machine icon', icons: { desktop: 'Desktop', laptop: 'Laptop', phone: 'Phone', tablet: 'Tablet', apple: 'Mac', server: 'Server', rack: 'Server rack', nas: 'NAS', database: 'Database', cloud: 'Cloud', cpu: 'Processor', router: 'Router', terminal: 'Terminal', bot: 'Bot', gamepad: 'Game console', tv: 'TV', house: 'Home' }, link: 'Link from another machine', add: 'Add machine', adding: 'Connecting', connect: 'Connect',
    addHint: 'On a machine of your group, open Settings, Machines and updates, Add a device, copy the link and paste it here.',
    scan: 'Scan the code', pasteLink: 'Paste the link', scanTitle: 'Scan the code',
    scanHint: 'On any of your machines, open Settings, Machines and updates, Add a device and point the camera at its QR code.',
    scanStarting: 'Starting the camera', scanClose: 'Close the camera',
    scanErrors: {
      insecure: 'The camera needs an HTTPS address. Open Boite through its HTTPS address, or paste the link.',
      denied: 'Camera access was refused. Allow it for this site in the browser settings, or paste the link.',
      missing: 'No camera was found on this device. Paste the link instead.',
      failed: 'The camera could not start. Paste the link instead.'
    },
    /** `scanErrors.denied` in the Android app, which has no site settings: Android's own page holds the camera switch. */
    scanDeniedApp: 'Camera access was refused. Allow the camera for Boite in Android settings, or paste the link.',
    linkReaches: 'This link connects to {host}.', linkReplaces: 'This link connects to {host}, listed here as {machine}. It replaces the key held for it.', linkConnected: 'This link is for {host}, already connected here as {machine}.',
    remove: 'Remove machine', removeTitle: 'Remove {machine}?',
    removeBody: 'Boite forgets this machine on this device.',
    open: 'Open machine', invalidUrl: 'Machine URL must be an HTTP or HTTPS URL without credentials, query or fragment.',
    duplicate: 'This machine is already connected.', refreshPr: 'Refresh pull request',
    manual: 'Connect with URL and token',
    filter: 'Filter machines', all: 'All machines',
    /** The rail's machine card, after its title (`heading`): what a click on the button does. */
    filterHint: 'click to filter',
    /** The rail's machine menu: the filter in use, on its row. */
    selected: 'Selected',
    /** The page's two tabs: the machines and their group first, the updates beside them. */
    tabs: { label: 'Machines and updates', machines: 'Machines', updates: 'Updates', pending: '{count} to install', byMachine: 'On each machine' },
    /** The rail's machine button names each machine and its state in its card. */
    state: '{name}: {state}',
    main: 'Main machine', mainLast: 'Last one used',
    mainHint: 'Boite opens on this machine. When it is off, Boite opens on another one.',
    mainLastHint: 'Boite opens on the machine you used last.',
    timeout: 'Machine did not answer within 12 seconds. Check its address and browser origins, then reconnect.',
    linkTitle: 'Connect to {host}?',
    linkBody: 'The link you opened points this page at a machine this device has never connected to. That machine will see everything you type here. Connect only if you made this link or trust who sent it. Cancel keeps your current machine.',
    linkConfirm: 'Connect',
    browserOrigins: 'Allowed browser origins',
    browserOriginsHint: 'Machines of the group, and the addresses they are served at, are allowed on their own. Add here only a page served by something outside the group. One exact http(s) origin per line.',
    you: '{machine} (you)', youTag: '(you)', nameEmpty: 'A machine needs a name: {machine} keeps this one.',
    /** Under a machine or group name field once it holds as much as it can. */
    nameMax: 'A name holds {count} characters at most.',
    pick: 'Machine whose settings these are',
    home: 'Settings', homeNone: 'Not shared', homeBadge: 'Settings',
    homeHint: 'The other machines follow the settings of this one: conversations, resources, keyboard and brain switches. A setting changed on another machine stays there and gets a star.',
    homeOlder: 'Update Boite on {machines} to follow the settings machine.',
    bots: 'Mochis', botsBadge: 'Mochis',
    botsHint: 'Hosts new mochis and the Contacts mochi, the group\'s one entry for contacts. Mochis made before stay where they are; move one from its settings.',
    botsOlder: 'Update Boite on {machine} to pick the mochis machine.',
    follows: '{machine} follows the settings of {home}. A setting you change here stays on {machine} and gets a star.',
    followsAway: 'Copies resume once {home} is connected.',
    isHome: '{machine} is the settings machine: the others follow its settings.',
    kept: 'Changed on {machine}. Click to follow {home} again.',
    syncStopped: 'The copy stopped at {stage}: {error}. What came before it stays copied.',
    syncStages: { settings: 'the settings', keybindings: 'the keybindings', brain: 'the brain switches' },
    threadFailed: 'A conversation failed here: {thread}',
    groupThreads: 'Conversations from other machines',
    /** A machine row's menu: the group switches it holds and its removal. */
    options: 'Options for {machine}',
    groupThreadsHint: 'Agents on the other machines of the group may start conversations on this machine, in its projects, on their own agent (boite thread new --machine), and add its folders as projects (boite projects add --machine). Off by default.',
    /** The line under each switch in a machine's menu; the request card an agent sends keeps the full hint. */
    groupThreadsBrief: 'Their agents may start conversations and add projects here.',
    groupBuilds: 'Builds between machines',
    groupBuildsBrief: 'Machines with this on run commands for each other, each in a folder of its own.',
    groupBuildsHint: 'Machines of the group with this on run commands for each other, such as builds and tests: agents on the others may use this machine, and agents here may send the files of their checkout to the others. Each command runs in a folder of its own, and what it changes stays there. Turning this off ends both. Off by default.',
    groupBots: 'Mochis from other machines',
    groupBotsBrief: "Their personal mochis can use all active projects here except drafts.",
    groupBotsHint: "Personal mochis on other machines in this group can list, read and steer conversations in every active project except drafts. They can answer questions. Only you can approve tools, delete conversations or change this machine's settings. Turning this off cuts access immediately. Off by default.",
    /** A project card's head and a Machines row while the machine is out of reach, beside Reconnect. */
    offlineLine: '{machine} is offline',
    connectingLine: 'Connecting to {machine}',
    agentLinkAddressRequired: 'Update both machines to relay through the app, or set a reachable HTTPS address for {machine} in General settings.',
  }
} as const;
