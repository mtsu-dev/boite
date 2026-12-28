import type { CoreLogContext, CoreLogLevel, CoreLogRecord, CoreLogsQuery } from './diagnostics';
import type { ProviderId, Timestamp } from './ids';
import type { PROTOCOL_VERSION } from './index';
import type { Os } from './providers';
import type { TraceCapability } from './trace';

/**
 * Which install of Boite this is. `stable` is the app the user works in every
 * day; `dev` is a second install beside it, with its own identifier, its own
 * product name and its own data directory, so a beta build never overwrites
 * the stable one nor reads its journal.
 */
export type Channel = 'stable' | 'dev';

/**
 * The track a build follows, for a person reading a report: `dev` for the
 * second install, else `nightly` or `release` by its version. A Nightly build
 * runs in the `stable` install, so the install alone would call it stable.
 */
export function buildTrack(version: string, channel: Channel | string): 'dev' | 'nightly' | 'release' {
  if (channel === 'dev') return 'dev';
  return /-nightly\./.test(version) ? 'nightly' : 'release';
}

export interface CoreInfo {
  /** Display name reported by the execution host. */
  hostname?: string;
  version: string;
  /** SHA-256 of the loaded JavaScript entry bundle, captured before serving requests. */
  bundleHash?: string;
  protocolVersion: typeof PROTOCOL_VERSION;
  /** Optional optimizations. Their absence keeps older cores and clients interoperable. */
  features?: {
    /** This machine has a fleet, so it and the others can run each other's builds (`Settings.groupBuilds`). */
    fleet?: boolean;
    threadSnapshots?: boolean;
    /** Snapshot proofs cover the held messages before the resume anchor as well as its tail. */
    threadPrefixProofs?: boolean;
    /** Bounded composer pages and point reads of a record announced by revision. */
    composerPages?: boolean;
    /** Answers a request that carries `progress` in counted slices (`RPC_CHUNK_MARK`). */
    chunkedAnswers?: boolean;
    /** Takes a long request in pieces, and says back that it has each (`RPC_CHUNK_MARK`). */
    chunkedRequests?: boolean;
    /** `threads.get` takes `around` and `compactImages`; `messages.list` takes `after`. */
    readingPages?: boolean;
    /** Pages say where they sit (`messageOffset`, `offset`) and `messages.list` reads from a position (`from`). */
    messagePositions?: boolean;
    /** `threads.get` and `messages.list` take `compactToolParts`; `messages.toolPart` exists. No message is refused for its size then. */
    deferredToolParts?: boolean;
    /** `threads.get` and `messages.list` take `compactThinking`; `messages.thinking` exists. */
    deferredThinking?: boolean;
    /** A device of its group says hello with a signature of its own device key (`hello` `device`). */
    deviceKeys?: boolean;
    /** Prompt-free draft reservations and create-time subscription. */
    draftPreparation?: boolean;
    /** `providers.catalogsDropped` names the agents whose model lists a change dropped; before it, any change dropped them all. */
    catalogDrops?: boolean;
    /** Connection-owned attachment uploads resolved by turns.start. */
    attachmentUploads?: boolean;
    /** The id a file gets from `attachments.upload` is also its `composer.asset.put` one: it is sent once. */
    sharedUploads?: boolean;
    chunkedUploads?: boolean;
    /** Durable per-record composer CAS, shared assets and core-owned queue delivery. */
    composerPersistence?: boolean;
    /** `ui.reveal` takes `coreId` on a thread or an agent target and opens it on that machine. An older core drops the field and opens this core's. */
    revealMachines?: boolean;
    /** A load sample reaches a client whose hello `accepts` `thread.load` as that event alone, not as a whole `thread.updated` row. */
    loadEvents?: boolean;
    /** `core.desktopUpdateReport`, `core.desktopUpdateStatus` and `core.updateEverything` `app`: the desktop app of this machine updates on another machine's click. */
    desktopUpdates?: boolean;
    /** `subscriptionProxy.movePlan` and `subscriptionProxy.move`: this machine's logins move into Douane. */
    gatewayMove?: boolean;
    /** `plugins.add` and `plugins.install` take `grants`, `plugins.setGrants` exists: the app asks the owner what a plugin may reach. */
    pluginGrants?: boolean;
    /** `projects.browse` and `projects.add` answer a paired device: the Add a project form works from a phone. */
    deviceProjects?: boolean;
    /** `agents.settings.apply` answers a paired device, without `value`: a mochi's setting card has its Apply on a phone. */
    deviceAgentSettings?: boolean;
    /** Shared-project version 1 RPCs and scoped invalidations; absent until all enforcing handlers exist. */
    sharedProjects?: 1;
    /** contacts.sendHuman preserves a contact's human provenance without owner authority. */
    contactHumanLetters?: 1;
    /** `Settings.boiteInstructions` and `settings.boiteInstruction`: the owner edits the instructions Boite adds to agents. */
    boiteInstructions?: boolean;
    /** `group.settingsHome` and `Group.settingsHome`: one member's settings, chosen for the whole group, that the others follow. */
    settingsHome?: boolean;
    /** `group.botsHome` and `Group.botsHome`: the member that hosts the bots and the group's contacts. */
    botsHome?: boolean;
    /** `agents.move` and the `bot.move` group operation: this machine takes a bot another member of its group moves to it. */
    botMove?: boolean;
    /** `agents.move.queue|cancel` and `AgentStatus.leaving`: a move asked while the bot works waits for its turn to end. */
    botMoveQueue?: boolean;
    /**
     * `agents.move.preview` and the `bot.move.files` group operation: this machine
     * takes a moved mochi's whole brain folder (notebooks, skills, open list,
     * run checkpoints, any other file). A machine without it takes only
     * `AGENTS.md`, `MEMORY.md` and `memories-archive.md`, so a mochi whose brain
     * holds more is refused there rather than moved without it.
     */
    botMoveBrain?: boolean;
    /** `agents.merge`, `agents.merge.preview|undo` and `AgentStatus.merged`: several bots of this machine become one, and the merge can be undone. */
    botMerge?: boolean;
    /** `agents.domains.list` and `agents.domain.save`: a merged bot's settings show and edit one card per domain. */
    botDomains?: boolean;
    threadMachineMove?: boolean;
    /** `threads.listChanges`: a reconnect reads only the threads that changed while it was away. */
    listChanges?: boolean;
    /** `threads.listChanges` can return the full list in byte-bounded pages. */
    threadListPages?: boolean;
    /** `threads.archived`: the archive is read without the threads that a client has already. */
    archivedThreads?: boolean;
    /** `Settings.transcriptStorage.unlinked`: sessions no conversation uses are compacted by themselves. */
    unlinkedSessions?: boolean;
    /** `Settings.resumeAfterAbsence`: the owner says how long an outage may last for what it cut to go on by itself. */
    resumeAfterAbsence?: boolean;
    /** `threads.search` searches the text of conversations on this machine. */
    messageSearch?: boolean;
    /** `threads.subscribe` and an opening `threads.get` take `channels`: a client leaves live command output, or more, on the core. */
    streamChannels?: boolean;
    /** `browser.remoteStream`: a viewer's frames are pushed on a websocket of their own (`BROWSER_STREAM_ROUTE`). Without it a viewer asks for each frame with `browser.remoteFrame`, which every core answers. */
    browserStream?: boolean;
    /** `messages.toolPart` accepts `diffsOnly: true` to strip unrelated tool payloads before framing. */
    diffOnlyToolParts?: boolean;
  };
  /** The fingerprint of this core's identity key: the id its group knows it by, and the one a device signs its hello for. */
  coreId?: string;
  os: Os;
  /** The install this core belongs to. `--channel` on its command line decides. */
  channel: Channel;
  pid: number;
  startedAt: Timestamp;
  /**
   * The core's clock when it answered. A client compares it with its own to
   * count elapsed times from the core's timestamps; an older core omits it.
   */
  now?: Timestamp;
  /** Bind address, possibly a wildcard. `pairing.grant` gives the link a phone opens. */
  endpoint: { host: string; port: number };
  dataDir: string;
  trace: TraceCapability;
}

/** The server on one machine, independently of the desktop application's updater. */
export interface ServerUpdateStatus {
  mode: 'systemd' | 'android' | 'docker' | 'manual';
  /**
   * `blocked`: `version` is the newest build of the channel, and it reads an
   * older journal schema than this server's data holds, so nothing installs
   * until a build of that channel reads it (docs/internals/server.md#update-channel).
   */
  phase: 'idle' | 'checking' | 'current' | 'available' | 'blocked' | 'downloading' | 'waiting' | 'installing' | 'error';
  currentVersion: string;
  version: string | null;
  /** The channel the server follows: on a managed systemd server, the one stored in its data directory. */
  channel: 'stable' | 'nightly';
  /** True where `core.updateChannel` sets the channel: a managed systemd server. Absent from a core before it. */
  choosesChannel?: boolean;
  /**
   * History: the server followed Nightly without the owner's consent and
   * moved to Release at a start (`from`, the nightly build it ran then). The
   * marker is written once and kept, a later choice of channel included. Null
   * when it never moved; absent from a core before the move.
   */
  movedToRelease?: { at: string; from: string } | null;
  /**
   * The move under way, stored with the channel: the server still runs the
   * nightly build it moved from. `install` is `auto` when the Release offered
   * keeps the channel (its latest.json says `server_channel`) and installs by
   * itself, `held` when policy `updates.server: "check"` leaves it to the
   * owner, `waits` until such a Release is offered. Any choice of channel
   * clears it. Null otherwise; absent from a core before it.
   */
  pendingMove?: { at: string; from: string; install: 'auto' | 'held' | 'waits' } | null;
  /** In the `blocked` phase: the journal schema `version` reads and the one this server's data holds. */
  blocked?: { schema: number; data: number } | null;
  publishedAt: string | null;
  checkedAt: Timestamp | null;
  received: number;
  total: number | null;
  error: string | null;
}

/**
 * The desktop app's updater on the machine whose core this is, as that
 * machine's own window reported it. Only the window drives the installer, so
 * the core keeps the last report and nothing more.
 */
export interface DesktopUpdateStatus {
  phase: 'idle' | 'checking' | 'current' | 'available' | 'downloading' | 'ready' | 'waiting' | 'installing' | 'error';
  currentVersion: string;
  version: string | null;
  channel: 'stable' | 'nightly';
  received: number;
  total: number | null;
  error: string | null;
}

/** What `core.updateEverything` started on its machine. */
export interface UpdateEverythingResult {
  /** The agents whose update started, or was already under way. */
  agents: ProviderId[];
  /** Each agent named that did not start, with the core's reason. */
  failed: { providerId: ProviderId; message: string }[];
  /** Boite's own updater once the request is in: downloading, or as it was when `server` was null. */
  server: ServerUpdateStatus;
  /** Why Boite's own release did not start, null when it did or was not asked for. */
  serverError: string | null;
  /** The desktop app's updater as its window last reported it; absent from a core without `desktopUpdates`. */
  app?: DesktopUpdateStatus | null;
  /** Why the desktop app's release was not handed to its window, null when it was or was not asked for. */
  appError?: string | null;
}

export interface CoreRpcMethods {
  'core.logs': { params: CoreLogsQuery; result: CoreLogRecord[] };
  'core.shutdown': { params: Record<string, never>; result: { ok: true } };
  /** Owner only. Stop the way an update does, each running turn ending its tool call first, for the next core to resume; the desktop shell starts that core again. */
  'core.restart': { params: Record<string, never>; result: { ok: true } };
  'core.updateStatus': { params: { refresh?: boolean }; result: ServerUpdateStatus };
  /**
   * `version` names the offer shown to the owner: any other is refused. When the check that found it is over a minute
   * old, the core asks the channel again and installs the newest build it can; the status then names that one.
   */
  'core.updateInstall': { params: { version: string }; result: ServerUpdateStatus };
  'core.updateCancel': { params: Record<string, never>; result: ServerUpdateStatus };
  /**
   * Owner only. The channel this machine's managed server follows, stored in
   * its data directory; it checks that channel at once and answers after the
   * check. Nightly needs `consent: true`, given once the owner confirmed the
   * Switch to Nightly dialog; Release asks nothing and drops the consent.
   * Refused on a Docker, Android or hand-made server, which keep their own
   * channel, and while an update downloads, waits or installs.
   */
  'core.updateChannel': { params: { channel: 'stable' | 'nightly'; consent?: boolean }; result: ServerUpdateStatus };
  /**
   * Owner only. One click's worth of updates on this machine: every agent in
   * `agents` starts its update the way `providers.update` does, and Boite's
   * own release, when `server` names the version the client showed, starts
   * downloading at once. That release installs only once the agent updates
   * are done and the core is idle, so no updater is cut off by the restart.
   * Answers as soon as everything has started; progress arrives as
   * `providers.updatesChanged` and `core.updateChanged`. One part failing
   * leaves the others running. `app` names the desktop app's offered
   * release: once the agents named here finished, the core hands it to this
   * machine's own window, which installs it and restarts; `appError` says
   * when no window is open to do it.
   */
  'core.updateEverything': { params: { agents: ProviderId[]; server: string | null; app?: string | null }; result: UpdateEverythingResult };
  /**
   * Owner only, and only from this machine's own desktop window (the core
   * token on loopback): its updater's state, sent again on every change. A
   * paired device or another member of the group has no installer here to
   * speak for, so it is refused. Kept until that window's socket closes.
   */
  'core.desktopUpdateReport': { params: { status: DesktopUpdateStatus }; result: { ok: true } };
  /** Owner only. The desktop app's updater on this machine, null when no window of it is connected. */
  'core.desktopUpdateStatus': { params: Record<string, never>; result: DesktopUpdateStatus | null };
}

export interface CoreRpcEvents {
  'core.log': { level: CoreLogLevel; message: string; at: Timestamp } & CoreLogContext;
  'core.updateChanged': ServerUpdateStatus;
  /** Owner connections only: this machine's desktop updater as its window reported it, null once that window left. */
  'core.desktopUpdateChanged': { status: DesktopUpdateStatus | null };
  /**
   * Owner connections only: this machine's network addresses changed (Tailscale
   * came up or went down, another Wi-Fi). `addresses` is the new set of its
   * non-internal interface addresses, sorted. A client retries at once every
   * machine it could not reach.
   */
  'network.changed': { addresses: string[] };
}
