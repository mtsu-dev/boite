import type { Principal } from './agent-door.ts';
import type { RpcEventName, RpcMethodName } from './index.ts';
import { PLUGIN_PERMISSIONS, pluginClosedReason, pluginPermissionFor, type PluginPermission } from './plugins.ts';

/*
 * The device and agent boundaries, declared once. The core's router enforces
 * them (`packages/core/src/access.ts`) and the in-memory client applies the
 * same sets and the same decision, so a method or event added or removed here
 * changes both at once.
 */

/** Dedicated stores can sit inside an otherwise legitimate project root. */
export const DEVICE_HOME_CREDENTIAL_STORES: readonly string[] = [
  '.codex', '.claude', '.dsh', '.gemini', '.grok', '.hermes', '.pi', '.vibe', '.password-store', '.mozilla',
  '.config/gh', '.config/rclone', '.config/google-chrome', '.config/chromium',
  '.config/muse', '.local/share/muse', '.local/state/muse',
  '.config/opencode', '.local/share/opencode',
  '.config/opencode-v2', '.local/share/opencode-v2', '.local/state/opencode-v2', '.cache/opencode-v2',
  '.local/share/keyrings', 'AppData/Local/hermes',
  'AppData/Roaming/GitHub CLI', 'AppData/Roaming/Mozilla/Firefox',
  'AppData/Local/Google/Chrome/User Data', 'AppData/Local/Chromium/User Data',
  'Library/Application Support/Google/Chrome', 'Library/Application Support/Chromium',
  'Library/Application Support/Firefox',
];

/** Folders that hold keys or tokens wherever they sit in a tree. */
export const DEVICE_SECRET_DIRS: ReadonlySet<string> = new Set(['.git', '.ssh', '.gnupg', '.aws', '.azure', '.kube', '.docker']);

/** Files that hold credentials; templates such as `.env.example` stay readable. */
export const DEVICE_SECRET_FILE =
  /^(\.env(\.(?!example$|sample$|template$)[^.]+)*|\.envrc|\.dev\.vars|\.netrc|_netrc|\.npmrc|\.pypirc|\.pgpass|\.htpasswd|\.git-credentials|\.credentials\.json|credentials(\.json)?|id_(rsa|dsa|ecdsa|ed25519)(\.pub)?|.+\.(tfvars|tfstate|tfstate\.backup)|.+\.(pem|key|p12|pfx|jks|keystore|kdbx))$/i;

/**
 * What a paired device reaches. Read this as the phone's screen: the sidebar,
 * a thread, the composer, the cards an agent raises, and the settings it only
 * displays. Model discovery may start the configured agent without a prompt.
 * Nothing here changes what the core trusts, with two exceptions: it may turn
 * the owner's saved subscription gateway on or off, never its kind, URLs or
 * key, and apply a mochi's setting card as it was proposed, whatever that card
 * changes (instructions, model, rights). The paths a device names are
 * read-only, inside a thread's working tree, except in the Add a project
 * form: the folders it browses to and the one it adds, a project the owner
 * sees appear and can remove.
 * Reserved shared-project methods stay owner-only until their handlers and
 * association scope checks are installed; see docs/internals/contacts.md for permissions.
 */
export const DEVICE_METHODS: ReadonlySet<RpcMethodName> = new Set<RpcMethodName>([
  // Paired devices read existing designs and may only append new review pins (author: 'device') inside .boite/designs/<slug>/design.json; they cannot edit, resolve or remove pins, and device pins are quoted as untrusted data.
  'design.list', 'design.get', 'design.annotate',
  // Paired apps share the owner's composer and its validated, content-addressed attachments.
  'composer.list', 'composer.put', 'composer.asset.put', 'composer.asset.get',
  'composer.listPage', 'composer.get', // Bounded and individual reads of the same composer records.
  // A paired phone lists the owner's agents with their state, desk, routines and triggers; talking to one is
  // `turns.start` on its thread, which the device already reaches.
  'agents.snapshot',
  // The agent's own thread, created again if it was lost: a thread the phone then opens like any other.
  'agents.open',
  'agents.runtime.get', 'agents.brain.get', // Read the same identity settings and memory shown on its host.
  'agents.checkpoints', // The brain's checkpoints of routines run apart, read as agents.brain.get reads its memory.
  'agents.notebooks.list', 'agents.notebook.get', // The rest of that memory: its notebooks, read as MEMORY.md is.
  'agents.domains.list', // A merged mochi's domains: the names, roles and rules its notebooks hold, read as the notebooks are.
  'agents.open.list', 'agents.tidy.notes', // Its open list and the notes of its nightly tidies, files and notes of the same memory, read only.
  // A bot's imported picture, drawn on its rows: bounded image bytes the owner stored, named by their hash; no path.
  'agents.picture.get',
  // The card a mochi's setting waits on, answered from the phone as its decision cards are: applied as proposed, never
  // with a value of the device's own (deviceParamsRefusal). The settings page behind it stays the owner's.
  'agents.settings.apply',
  'agents.event', // A paired script wakes a bot with an outside event, quoted as data; pair one device per service to revoke it alone.
  // Follow and steer an owner-enabled team from the phone, without changing routes or limits.
  // Bounded child results and event-driven waits expose the same family read scope as delegation.get.
  'delegation.get', 'delegation.result', 'delegation.wait', 'delegation.send', 'delegation.stop',
  // A phone may follow, pause or stop a workflow and skip non-checkpoint steps. workflows.control guards actions that release more work.
  'workflows.list', 'workflows.get', 'workflows.control', 'workflows.templates.list',
  // Coordination is visible with the conversation; only the owner enables it. Its contact
  // requests come with it: a phone shows where the thread's own asks stand, as the desktop does.
  'collaboration.get',
  // A phone's own rendering errors and failed calls land in the owner's diagnostics, bounded per connection.
  'diagnostics.report',
  'collaboration.directory',
  'contacts.sendHuman', // A paired human sends a contact letter, never an agent impersonation or host approval.
  // Exact associated-project views and connection-owned invalidations; administration remains owner-only.
  'sharedProjects.list', 'sharedProjects.get', 'sharedProjects.threads', 'sharedProjects.search', 'sharedProjects.read', 'sharedProjects.subscribe',
  'sharedCompute.models', 'sharedCompute.list', 'sharedCompute.get', 'sharedCompute.send', 'sharedCompute.cancel', // Paired humans follow and cancel scoped jobs; admission and host policy stay owner/agent-only.
  'sharedAccess.get', // Sanitized activity of an explicit association; host paths, overrides and reviewer configuration stay owner-only.
  // Dictation uses the owner's configured engine. Devices cannot change paths or credentials.
  'speech.status',
  'speech.transcribe',
  'speech.cancel',
  // Loads the owner's configured model a dictation is about to use: nothing a device could transcribe anyway.
  'speech.warm',
  // The admin policy draws a phone's locked controls as on the desktop; only the machine's policy file changes it.
  'policy.get',
  // The Boite team's announcements: public text the core fetched, and the read marks a phone clears its own dot with.
  // The read state is the owner's one list, as threads.markRead is; nothing else is written.
  'announcements.list', 'announcements.markRead',
  // Paired readers can translate a bundled note. The core owns the prompt, version lookup and title model.
  'announcements.translate',
  // Paired phones stream their microphone to the owner's configured local engine.
  'speech.streamStart',
  'speech.streamChunk',
  'speech.streamFinish',
  // Its own pairing, so a phone can show itself in the device list.
  'sessions.list',
  // The machines of the group and a ticket to each: a phone paired with one member reaches the others at its own role, never more.
  'group.get',
  'group.ticket',
  // A device paired the older way hands over its own device key: it gains no role, only one key for every member.
  'group.enrollDevice',
  // Each authenticated pairing manages only its own push destination.
  'push.status',
  'push.subscribe',
  'push.unsubscribe',
  'push.test',
  // Which kinds of notification its own subscription receives: the device's choice, about nothing else.
  'push.kinds',
  // The sidebar and the composer's `@`.
  'projects.list',
  'projects.git', // Refresh the selected registered project's two Git fields, both available in projects.list.
  // The logo the list announces: a bounded image already stored in the journal, no path and no disk read.
  'projects.icon',
  'projects.files',
  'brain.commands', // Paired phones draw the same manual skill menu, with no paths or skill bodies.
  // A phone starts a draft like the desktop: the core picks the folder, the device names no path.
  'projects.drafts',
  // Putting a project away only hides it from the sidebar, like archiving a thread; nothing on disk moves.
  'projects.archive',
  // Renaming changes only a listed project's display name; it never moves or writes to its folder.
  'projects.rename',
  // Categories only group the sidebar's cards, like a rename: no folder, thread or process is touched.
  'projects.categories', 'projects.addCategory', 'projects.renameCategory', 'projects.removeCategory', 'projects.orderCategories', 'projects.setCategory',
  // The Add a project form, from a phone or another computer of the owner's: browsing lists folder names, never a
  // file, and adding registers a folder this core checks is absolute and an existing directory, nothing written in
  // it. A device already starts agents that run commands in projects, so it reaches nothing it could not before.
  'projects.browse',
  'projects.add',
  // What a thread needs to name its agent.
  'providers.list',
  // Read or refresh the configured account's native catalog, including ACP
  // effort metadata. No prompt, executable, path or credential is supplied.
  'providers.probe',
  'accounts.list',
  // The threads themselves.
  'threads.list',
  'threads.archived',
  'threads.listChanges', // The same list after a reconnect, only the rows changed since: what a phone on a poor link reads.
  'threads.pullRequest', // Read-only branch metadata shown on the same phone thread cards.
  'threads.pullRequests', // Read-only conversation links, including dependency order, on phones.
  'threads.pullRequestReview', 'threads.pullRequestFiles', // Bounded read-only data for PRs the owner already linked.
  // Stopping a pull request watch only ends Boite's own polling: the phone's button beside the watch, never a GitHub write.
  'threads.unwatchPullRequest',
  'browser.remoteFrame', 'browser.remoteStream', 'browser.remoteInput', // Only the subscribed conversation's agent browser; taps, keys and http(s) addresses, no scripts or host paths.
  'browser.remoteSelection', // The text selected in that same page, password fields excluded: what the frames already show, as text.
  'browser.remoteStatus', // The subscribed conversation's agent tabs (address and title) and whether this machine has a browser.
  'browser.remotePasskeyCancel', // Refuses a passkey request of that same agent browser, as closing its dialog would; never gives or reads a passkey.
  // The Device panel on a phone. The core acts only on simulators and emulators its SDK lists, for the subscribed
  // conversation, runs no command a device names and returns no host path: what the phone could ask of the agent.
  'devices.list', 'devices.sessions', 'devices.frame', 'devices.input', 'devices.open', 'devices.close', 'devices.screenshot',
  // The same screen as live video, and the device's clipboard for the copy the person watching makes: what the frames
  // and a long press already show. Only for a device open in the subscribed conversation, with no command or path.
  'devices.stream', 'devices.clipboard',
  // The Screen panel on a phone: the program the agent of the subscribed conversation runs on a screen of its own, and
  // its mouse and keyboard once the person takes them. The core reaches no screen but that conversation's.
  'screens.list', 'screens.stream', 'screens.take', 'screens.input', 'screens.release',
  // The Window panel on a phone: the subscribed conversation's watched window as JPEG frames once the person presses
  // Show, the windows the agent could list, emptying the panel, and the owner's answer to a capture consent card,
  // which the phone shows like a question. No capture to a file, no input, and the allowed apps stay with the owner.
  'windows.list', 'windows.frame', 'windows.close', 'windows.consent',
  'threads.create',
  // Composing a phone draft uses the same creation authority, with no prompt or arbitrary executable.
  'drafts.expect', 'drafts.prepare', 'drafts.release',
  // Only this phone connection's bounded attachment bytes, with the same validation as Send.
  // A paired phone may stream its own files to the composer. The core chooses every path.
  'attachments.begin', 'attachments.append', 'attachments.cancel',
  'attachments.upload', 'attachments.release',
  'threads.get',
  'threads.search', // Read-only search of the owner's conversations for the desktop and phone palette.
  'threads.capabilities', // Read-only controls for the conversation already visible; never prepares or probes a runtime.
  'drafts.media', // Phones choose recording or dictation using the same read-only catalog as the desktop.
  'drafts.images', // Whether a phone draft's images can go, read from files of a project the phone already drafts in; starts nothing.
  'threads.previewAccountSwitch', // A phone confirms model picks for its conversations, including account switches.
  'threads.stats', // Two counts over the conversation the phone already reads in full through threads.get pages.
  // A phone can manage continued prompts in the same thread it can already send to.
  'threads.activity.set',
  'threads.activity.control',
  // The project's todo list on a phone: the cards are the user's own list. `done` and removal stay the user's, which a paired device is.
  'todos.list', 'todos.add', 'todos.update', 'todos.remove',
  // The project's incidents are the owner's own register; a paired device is the owner's.
  'incidents.list', 'incidents.create', 'incidents.update',
  // A paired screen may interact with an existing app, never publish code or grant access.
  'panelApps.list', 'panelApps.read', 'panelApps.save', 'panelApps.open',
  'messages.list',
  'messages.find', // Search in the conversation the phone can already read.
  'messages.toolOutput', // Read only the output of a tool in the conversation the phone can already read.
  'messages.toolPart', // The whole journalled tool call a phone's page deferred, in a conversation it can already read.
  'messages.thinking', // The whole reasoning step a phone's page sent as a preview, in a conversation it can already read.
  'messages.attachment', // Only journalled bytes in a conversation already readable from the phone.
  'artifacts.read', // Download only snapshots already published in a visible conversation, never host paths.
  // Shows an answer's ```view block: the HTML as a page on an opaque origin that loads and calls nothing. No path, nothing stored.
  'artifacts.viewBlock',
  'threads.update',
  'threads.retitle',
  'threads.compact', // A paired device can request the same session maintenance as the desktop.
  'threads.btw.cancel', // Dismissal cancels only the named temporary request.
  'threads.btw', // A phone asks the same temporary side questions as the owner's composer.
  'threads.btw.fork', // Paired devices can turn their temporary answer into a conversation.
  // Editing a sent prompt and branching a conversation are the composer's own
  // moves. A fork in a worktree writes no more than `threads.create` with one,
  // which a device already reaches, and names no path either.
  'threads.rewind',
  'threads.unrewind', // Puts back only what the device's own `/undo` took out of a thread it can already edit.
  'threads.fork',
  'threads.mergeBack', // A paired owner can return bounded conclusions to the recorded fork source.
  'threads.archive',
  // Deleting from the phone's thread menu, and its undo. Project files stay and
  // the conversation is kept for the owner's retention period; the list of
  // deleted conversations and that period stay on the owner's settings page.
  'threads.remove', 'threads.restore',
  // Moving a thread from the sidebar or its menu. The device names a project it
  // already lists, never a path: the core picks the folder or makes the
  // worktree, as it does for `threads.create` and `threads.fork`.
  'threads.move',
  // Taking back a move the device may ask for: it only forgets what waits in
  // memory for the turn's end, and changes nothing on disk.
  'threads.moveCancel',
  // The owner's paired device can choose a registered project on a group
  // machine, with that machine's permission to receive group threads.
  'threads.moveMachines', 'threads.moveToMachine', 'threads.moveMachineCancel',
  // The way out of a thread whose folder is gone, from the phone's card: the
  // device names a project it already lists, never a path, as for a move.
  'threads.recoverFolder',
  'threads.pin',
  // Putting a thread off for later is list keeping, as a pin: it runs nothing and the owner can undo it.
  'threads.snooze',
  'threads.markRead',
  'threads.subscribe',
  'threads.unsubscribe',
  // A paired phone may prepare the conversation it is viewing, with the same
  // account and permissions as its next prompt, without starting a turn.
  'threads.focus',
  'turns.start',
  // Paired phones can send the same user follow-ups as the owner's composer.
  'turns.steer',
  // The owner's councils on a phone (docs/internals/council.md): the salon is a thread the device already reads; a post, Close the round
  // and Stop act as the owner's salon buttons do. Starting a council or a new round stays the owner's or an agent's.
  'council.list',
  'council.get',
  'council.post',
  'council.closeRound',
  'council.stop',
  'turns.stop',
  // A paired phone can resume or discard the same retained prompt as the owner.
  'turns.recover',
  // The owner can choose a model and resume interrupted work from a paired phone.
  'turns.resume',
  // Cancelling a planned retry spends nothing and does less than turns.stop, which a phone already has.
  'turns.cancelRetry',
  // The point of carrying the phone: answering the agent from anywhere.
  'permissions.list',
  'permissions.answer',
  'questions.list',
  'questions.answer',
  'questions.openPage', // The address, or the decision card's review, a pending question of the subscribed conversation carries, rechecked by the core.
  // Paired phones can dismiss the same question cards as the owner's chat.
  'questions.skip',
  // A secret card answered from the phone, and the list an older client still reads. The core
  // refuses an answer over plain HTTP from outside a private network (core secrets/rpc.ts): the value
  // must not leave that network in clear. The list carries names and dates, never a value.
  'secrets.answer', 'secrets.list',
  'secrets.protect', // A paired device can protect a paste under the same check of the link as a card.
  'secrets.pending', // Restore open cards independently of history; metadata only, never values.
  // What conversations hold (names, lifetimes, use counts) and revoking one: taking a key back
  // from the phone only removes access, and the list carries no value.
  'secrets.held', 'secrets.revoke',
  // A phone says its own language and experiments, so the agent reads the screen the user reads; nothing the core trusts.
  'client.preferences',
  // Read-only Changes and Files panels on the phone: the thread's own changes and files.
  // The core runs git itself (no device command), refuses a diff against anything but
  // HEAD (core access.ts), and holds every path to a thread whose real working directory
  // is in its project or the core's worktrees (core workdir.ts). `files.write` stays the owner's.
  'git.status', // The changed paths and their counts, what the Changes list draws.
  'git.diff', // Both sides of one changed file against HEAD.
  'files.changes', // Outside Git, the files the thread's agent changed, read from its own calls.
  'files.changeDiff', // One of them: the file now and what it held before those calls.
  'files.list', // One directory of the thread's working tree, for the Files tree.
  'files.read', // One file of it: text inline, anything else through a short-lived ticket.
  // Read-only screens.
  // Sanitized per-thread usage has no command lines, executable paths or account identifiers.
  'resources.usage',
  // Machine-wide totals: model names, sizes and loads, no paths beyond drive letters or mount points.
  'resources.machine',
  'scheduler.get',
  'usage.get', // Machine totals and counts for threads visible to the device.
  // Sums by day, provider and model, with names limited to the projects and
  // threads the device can still open.
  'usage.history',
  // One thread's turns with their usage and model: what `usage.history` already
  // sums for the device, turn by turn, with no message text.
  'usage.thread',
  // A paired browser with a wide sidebar can crack the Whip. The core reads
  // the title and model itself and leaves private conversations unnamed.
  // Phones read the tally too, with names limited to threads still visible.
  'whips.record',
  'whips.stats',
  // The limit bars of the accounts `accounts.list` already names, and the gateway's.
  // A device reads what the core holds: forcing a refresh, switching monitoring and
  // spending a reset stay the owner's (core access.ts).
  'quotas.list',
  'subscriptionProxy.quotas',
  // The logos of those bars, which the gateway gives with them: an image, no account.
  'subscriptionProxy.logo',
  // When a window the device already reads notifies. It reads no provider itself:
  // the core's alert check keeps its own five-minute cadence (core access.ts).
  'quotas.alert',
  // Switching the gateway the owner configured on or off, from the Limits tab. The kind,
  // URLs and key stay the owner's: a phone only picks between two routes the owner set up.
  'subscriptionProxy.setEnabled',
  'settings.get',
  'keybindings.get',
  // A phone draws the plugin interfaces the owner installed and granted `ui`, as the desktop does: their code, no path or token.
  'plugins.ui',
]);

/** Push events must not bypass the read permissions enforced on RPC calls. */
export const DEVICE_EVENTS: ReadonlySet<RpcEventName> = new Set<RpcEventName>([
  'design.updated',
  'composer.updated', // Same metadata composer.list exposes, without attachment bytes or subscription routing.
  'composer.revision', // Point-read hint for a shared composer record.
  'sharedProjects.changed', // Direct delivery only to the connection's exact subscribed association and source.
  'threads.pullRequestsChanged', // Links already readable on the subscribed conversation.
  'browser.remoteChanged', // The subscribed conversation's agent tabs, as browser.remoteStatus says.
  'devices.changed', // The subscribed conversation's Device panel sessions, as devices.sessions returns them.
  'windows.changed', // The subscribed conversation's watched window, as windows.list returns it.
  'screens.changed', // The subscribed conversation's screens, as screens.list returns them.
  'agents.changed', // Invalidation only; agents.snapshot applies the device read policy.
  // Team invalidation contains only the subscribed root ID; delegation.get enforces its read scope.
  'delegation.changed',
  // Runs follow the subscribed root; template writes invalidate the project's library. Read methods enforce their scope.
  'workflows.changed',
  'collaboration.changed', 'thread.activity',
  'todos.updated', // The whole list todos.list already answers the device.
  'incidents.changed', // One incident incidents.list already answers the device.
  'panelApps.changed', // Only an id and its scope, to refresh the paired screen.
  'project.added', 'project.removed', 'project.updated',
  'project.categories', // The list projects.categories already answers the device.
  'thread.created', 'thread.updated', 'thread.removed', 'thread.commands', 'thread.background', 'thread.btw',
  // The agent's predicted next message, text the device already reads in the thread's answers; threads.get carries it too.
  'thread.suggestion',
  // The load `thread.updated` already carries to the same sockets, without the rest of the row.
  'thread.load',
  'thread.progress', // The active turn's progress already visible in thread.updated.
  'turn.started', 'turn.finished',
  'turn.switched', // An update to the divider of a turn the device already reads.
  'turn.toolCompleted',
  'message.started', 'message.delta', 'message.part', 'message.completed', 'message.truncated', 'message.restored',
  'permission.requested', 'permission.resolved', 'question.asked', 'question.answered',
  'secret.requested', 'secret.resolved', 'secret.held', // Names, reasons, refs and lifetimes, never a value.
  'scheduler.updated', 'accounts.updated', 'accounts.removed',
  'quotas.updated', 'quotas.progress', 'subscriptionProxy.quotasUpdated', // What quotas.list and subscriptionProxy.quotas answer.
  'quotas.alerted', // One window of a row quotas.list already answers the device.
  'settings.updated', 'keybindings.updated', 'sessions.updated',
  'policy.changed', // What policy.get answers the device.
  'announcements.changed', // What announcements.list answers the device: public text and read marks.
  // Experiment ids of the desktop app, as client.preferences already answers the device.
  'client.desktopExperiments',
  'group.updated', // Invalidation only; group.get applies the device read policy.
  'group.presence', // Invalidation only, as group.updated: a device reads its own dates.
  'council.changed', // A council's ids and version only; the device reads it again with council.get.
  'providers.updated', 'providers.installProgress', 'providers.probed', 'providers.catalogsDropped',
  'plugins.uiUpdated', // A digest only; the device reads the interfaces again with plugins.ui.
]);

/** The server also checks the thread or project scope of these agent events. */
export const AGENT_EVENTS: ReadonlySet<RpcEventName> = new Set<RpcEventName>([
  'sharedProjects.changed', // Direct delivery only to this agent's exact subscribed association and source.
  // The server restricts this invalidation to the agent's own subscribed thread.
  'delegation.changed',
  'thread.activity', 'todos.updated', 'collaboration.changed',
  'incidents.changed', // Only for the agents of the incident's project (agentHearsEvent).
]);

/**
 * What the agent of a thread reaches, and why each one is worth the risk of a
 * token that sits in the environment of a process the user did not write. Read
 * this as the CLI's manual: the agent says where it is, shows the user
 * something, keeps its task list and the project's cards, reads the changes and
 * the files around it. Delegation can start a child only on owner-approved
 * routes configured for that thread. Every call is held to the token's
 * thread; team methods check the relationship before reaching a child. None
 * of these methods changes the owner's trust, routes or permissions.
 */
export const AGENT_METHODS: ReadonlyMap<RpcMethodName, string> = new Map<RpcMethodName, string>([
  ['threads.capabilities', 'read implemented controls of its own conversation without probing or starting a runtime'],
  ['threads.pullRequests', 'read the pull requests attached to its own conversation'],
  ['threads.linkPullRequest', 'attach a verified GitHub PR to its own conversation; does not publish or modify the PR'],
  ['threads.unlinkPullRequest', 'remove a conversation link without changing the GitHub PR'],
  ['threads.watchPullRequest', 'have Boite read one of its own PRs on GitHub and wake its own conversation when it changes; reads only, never writes to GitHub'],
  ['threads.unwatchPullRequest', 'stop its own conversation\'s watches; changes nothing on GitHub'],
  // A persistent agent's own records, from its own thread only (agents/store.ts refuses any other agent's).
  ['agents.snapshot', 'its own identity, routines, desk and status; no other agent, grant or entrustment'],
  ['agents.brain.get', 'its own AGENTS.md and MEMORY.md, which its context block already carries'],
  ['agents.checkpoints', 'the checkpoints its own routines run apart wrote in its brain, which its shell reads anyway'],
  ['agents.memory.note', 'a dated line in its own MEMORY.md, at the end, under a heading or in place of one line, refused past the size every turn reads'],
  ['agents.notebooks.list', 'the names, subjects and sizes of its own notebooks, files of its own brain'],
  ['agents.notebook.get', 'one of its own notebooks, a file of its own brain it could open anyway'],
  ['agents.notebook.note', 'a dated line in one of its own notebooks, created at need, under the same caps as MEMORY.md plus a count of notebooks'],
  ['agents.memory.recall', 'bounded excerpts of what it already reads: its own notebooks and older notes, its own thread before its current session, and the final answers of the threads on its own desk'],
  ['agents.open.list', 'its own open list, a file of its own brain its context block already carries'],
  ['agents.open.add', 'one line in its own open list, under its caps; a thread it starts proposes, the mochi writes'],
  ['agents.open.update', 'one line of its own open list, rewritten in place'],
  ['agents.open.close', 'one line of its own open list moved to its own older notes'],
  ['agents.tidy.notes', 'the notes of its own nightly tidies'],
  ['agents.tidy.undo', 'its own brain files put back as they were before one of its tidies, refused when one changed since'],
  ['agents.session.new', 'a fresh provider session for its own thread, applied when its turn ends; memory, routines, desk and history stay, a mochi at most once in 30 minutes'],
  ['agents.routine.save', 'its own routines, the clock its wakes run on; the owner pauses it or caps its daily spend'],
  ['agents.routine.remove', 'removing one of its own routines'],
  // Its own triggers (agents/triggers.ts refuses another mochi's, a subagent's and a plain thread's).
  ['agents.trigger.save', 'its own triggers; never one that hands it a webhook secret, and a Mail trigger only as the Go on its plan card names it'],
  ['agents.trigger.remove', 'removing one of its own triggers'],
  ['agents.trigger.test', 'a sample event to one of its own triggers; reads no mailbox, folder or webhook'],
  // Remote access (agents/remote.ts): the owner adds, edits and removes accesses; the mochi only writes to them.
  ['agents.remote.notice', 'a notice to the outside agents of its own remote accesses, from its own conversation: a line they read over MCP and a webhook that carries no text; never a token, header or URL'],
  // A Mail trigger it sets up itself (agents/mail/): every step that connects anything waits for the owner's card.
  ['agents.mail.plan', 'a card proposing the Google client, the read-only Gmail connector and the Mail trigger it would set up; nothing is created, installed or connected until the owner answers Go'],
  ['agents.mail.client', 'after a Go on its plan: the redirect address to register on the Google client, then the client file its own browser downloaded, handed to the core, which keeps it in the connector\'s sign-in and answers no value of it'],
  ['agents.mail.access', 'a card whose button lets the owner sign the Gmail connector in on Google\'s page in the user\'s browser, or the connection its Go already covers; the mochi sees neither the page nor a token'],
  ['agents.mail.disconnect', 'stopping the reading of one of its own mailboxes; the Gmail connector stays as the owner set it'],
  ['agents.mail.models', 'the models it may already run a pass on, to pick the one that sorts its mail; names and ids only'],
  ['agents.watch', 'putting a thread of its projects on its own desk, or taking one off; it reads nothing it could not already read through resident.thread'],
  ['delegation.result', 'bounded assistant-text pages from an exact terminal turn of its direct delegated child'],
  ['delegation.wait', 'event-driven completion of its direct children; timeout/disconnect never stops their work'],
  ['delegation.get', 'its own team summaries, approved profiles and usage'],
  ['delegation.spawn', 'one direct child on its own model, a profile, or any installed model unless the owner turned that off'],
  ['delegation.models', 'the installed models and reasoning levels a child may run on, without credentials'],
  ['delegation.send', 'messages only between this parent and its direct children'],
  ['delegation.stop', 'stop its own children or itself, never unrelated work'],
  ['delegation.resume', "continue its own stopped children and lift its team's pause when it set it or a restart did, or after a Stop once the owner wrote again; never the owner's Settings pause"],
  ['workflows.list', 'the runs of its own thread, or of its parent for a step'],
  // The council (docs/internals/council.md): members are delegated children on the routes delegation.spawn already allows.
  ['council.start', 'read-only reviews by delegated children on routes delegation.spawn allows it; the answers come back to its own thread'],
  ['council.again', 'a new round, with the same members, of a council its own thread started'],
  ['council.list', 'the councils its own thread started'],
  ['council.table', 'the scores of a council its own thread started'],
  ['council.stop', 'stop a council its own thread started, never another'],
  ['workflows.get', 'one run of its own thread, or of its parent for a step'],
  ['workflows.check', 'validating a plan against its own profiles, without starting anything'],
  ['workflows.start', 'a graph of child threads on its own model or its owner-approved profiles, with concurrency set in its plan'],
  ['workflows.extend', 'more steps on a run it started, under the same checks'],
  ['workflows.edit', 'changing a step that has not started in a run it started, under the checks of extend'],
  ['workflows.control', 'pause, stop, resume, retry, continue past a checkpoint or skip a step that has not started, in runs it started; a pause the owner set lifts only once the owner wrote again, and the Settings pause of the team never'],
  ['workflows.output', 'the structured result of the step this thread is, checked against its declared shape'],
  ['workflows.templates.list', 'the plans kept for its own project'],
  ['workflows.templates.save', 'keeping a new plan for its own project, never replacing a saved one; a template runs only through workflows.start'],
  ['collaboration.get', 'its own coordination inbox and the contact requests it made, never other conversations; the Contacts mochi also its forwards and settlements, which it reads anyway'],
  ['sharedProjects.list', 'associations of its own project, with locally configured contact names'],
  ['sharedProjects.get', 'one explicit association of its own project'],
  ['sharedProjects.threads', 'only the two associated endpoints under live grants and coordination settings'],
  ['sharedProjects.search', 'scoped descriptors and chat only where the host grants readThreads'],
  ['sharedProjects.read', 'a canonical thread of one associated endpoint under destination readThreads'],
  ['sharedProjects.subscribe', 'connection-owned invalidations for its own source thread and exact association'],
  ['sharedCompute.models', 'only routes explicitly offered for its associated project; no account credentials'],
  ['sharedCompute.start', 'host-opted delegation from its authenticated project thread, under host permissions and resources'],
  ['sharedCompute.list', 'only its source jobs in this association'],
  ['sharedCompute.get', 'only its exact source job, with host-attested state and git provenance'],
  ['sharedCompute.send', 'external follow-up to its captured job, never a host-owner instruction'],
  ['sharedCompute.cancel', 'only its captured job; no parent or sibling control'],
  ['sharedAccess.get', 'sanitized activity of its own association, never host overrides, paths or credentials'],
  ['collaboration.directory', 'opted-in contacts in this project and explicitly trusted machines'],
  ['collaboration.archived', 'local Done and archived conversations this ordinary thread may already read, with only their list fields'],
  ['collaboration.unarchive', 'reopen one reachable local archived conversation without sending a message or granting any other thread controls'],
  ['threads.mergeBack', 'returning bounded conclusions only from this authenticated fork to its recorded origin, under existing coordination permissions'],
  ['collaboration.send', 'authenticated delivery as this thread to a separately authorized recipient'],
  ['collaboration.search', 'contacts it may already reach, found by their title, project, branch, model, resources or chat'],
  ['collaboration.read', 'the conversation of a contact it may already reach, text and tool names only, and its own conversation and tool output, which its carried history points to; the user wants agents to help with each other'],
  ['collaboration.wait', 'blocks on its own inbox until a reply arrives'],
  ['collaboration.contacts', 'the contacts it may write to and the project names each opened to this core, never their keys or addresses'],
  ['collaboration.ask', 'a request as this thread to a contact, sent to the contact it names or handed to this core\'s Contacts mochi to pick one; it opens nothing here'],
  // The Contacts bot's own thread only (contacts/bot.ts refuses every other thread): it settles the requests
  // between this owner's agents and contacts'. Opening a project, and any request of a contact not trusted, takes the owner's card.
  ['contacts.bot.view', 'the requests, relations, flags, contacts and project names the Contacts mochi settles; never keys, addresses or transcripts'],
  ['contacts.bot.chat', 'delivered shared chat messages for the local Operator, excluding private mail'],
  ['contacts.bot.reply', 'the Operator replies to a mention in that same contact chat'],
  ['contacts.bot.work', 'a mentioned Operator can start work in an open project with trust or owner approval'],
  ['contacts.bot.forward', 'sending a request one of this owner\'s threads made to the contact the mochi picked'],
  ['contacts.bot.connect', 'putting a contact\'s asking thread in relation with one thread here: letters only, no files or reads'],
  ['contacts.bot.start', 'starting one thread on a project here for a contact\'s request, in relation with the asking thread, as boite thread new would'],
  ['contacts.bot.share', 'a card asking the owner to open a project to a contact; only the owner\'s Yes opens it'],
  ['contacts.bot.askOwner', 'a card showing the owner what the mochi will do with a request of a contact not trusted; only their Accept runs it'],
  ['contacts.bot.refuse', 'refusing a contact\'s request with a reason its asking agent reads'],
  ['contacts.bot.cut', 'ending relations or closing projects a contact reaches here; the contact and its link stay the owner\'s'],
  ['contacts.bot.flag', 'refusing a flagged letter or delivering one that does not require the owner'],
  // Only personal mochis reach active projects outside drafts. Access does not subscribe them to events.
  ['resident.view', 'the active projects its machine and participating group machines make available, or the threads a built-in mochi started'],
  ['resident.threads', 'the state of the threads in those projects, nothing outside them'],
  ['resident.thread', 'one of those threads with its pending questions, permissions and last answer'],
  ['resident.act', 'marking done, archiving, moving between its projects, stopping or renaming one of those threads, with a line in its timeline saying so; deleting stays the owner\'s'],
  ['resident.answer', 'answering a question one of those threads asked, marked as the agent\'s in that timeline; tool permissions stay the owner\'s'],
  // The other machine checks group membership, its groupBots setting and a current lease.
  ['resident.send', 'a message to a project thread on another participating group machine, marked as the mochi\'s'],
  // The command runs the plugin the owner installed, as the owner saw it listed with its permissions; the plugin's token, not the agent's, reaches the core.
  ['plugins.command', 'run a `boite <name>` command an installed plugin provides, in its own working directory'],
  ['agent.where', 'the thread, its project, its working directory and its branch: what the CLI prints first'],
  ['agent.projects', 'the names and folders of the projects the owner added, so it can name one to delegation.spawn or agent.move; reading them opens nothing'],
  ['agent.projectCategories', 'grouping the owner\'s projects into named categories of the sidebar, as the owner does; it moves no folder and touches no thread, and a personal mochi can place active projects outside drafts'],
  ['agent.addProject', 'registering an existing folder as a project, which the owner sees appear and can remove; it opens no file access the agent\'s process lacks, and it stays within the communication settings and one agent generation, like agent.spawn; on another machine of the group, only while its owner keeps groupThreads on there, like a thread started there; a mochi only while the owner keeps its addProjects setting on, which no agent method writes, for a folder of its own machine'],
  ['agent.spawn', 'a new top-level thread in a project the owner added, on its own model, account and permission mode, within its communication settings and an hourly budget; a thread an agent started cannot start another until the user writes in it'],
  ['agent.move', 'its own thread into a project the owner already registered, applied when its turn ends; never another thread, never a folder the owner did not add'],
  ['agent.proposeMachineMove', 'a card in its own thread; only the owner can pick a destination and move the conversation'],
  ['agent.model', 'a next-turn model request on its own thread or a local target, within coordination reach and allowed accounts, always requiring owner approval to switch providers'],
  ['agent.done', 'its own thread into Done once its turn ends, as the user\'s Mark done would; never another thread, and the user can restore it'],
  ['design.list', 'designs stored under .boite/designs/ in its working directory'],
  ['design.get', 'artboards, tokens and user pins of one design in its working directory'],
  ['design.create', 'creating a design folder under .boite/designs/ in its working directory'],
  ['design.save', 'updating layout, edges, tweaks and tokens of a design in its working directory'],
  ['design.frame.write', 'adding or updating an artboard HTML file under .boite/designs/'],
  ['design.frame.remove', 'removing an artboard from a design under .boite/designs/'],
  ['design.annotate', 'adding or resolving design feedback pins inside its thread'],
  ['design.import', 'converting a Figma, Claude Design or HTML export into .boite/designs/'],
  ['design.extractSystem', 'reading CSS custom properties from stylesheets in its working directory'],
  ['panel.open', 'showing the user a file, a diff or a page instead of pasting it into the transcript'],
  ['browser.command', 'the headless browser its own conversation has on this machine, which it could start from its shell anyway; never another conversation\'s tabs'],
  ['devices.list', 'the simulators and emulators its SDK lists on this machine; adb and xcrun are already within its shell\'s reach'],
  ['devices.open', 'booting one of them and showing it in its own conversation\'s Device panel'],
  ['devices.sessions', 'what its own conversation\'s Device panel has open, to wait for a boot'],
  ['devices.screenshot', 'one PNG of a device open in its own conversation'],
  ['devices.input', 'taps, swipes, text and keys on a device open in its own conversation, as adb input would, or through the live stream a viewer keeps up'],
  ['devices.close', 'removing a device from its own panel; powering it off closes it in every conversation, as the emulator\'s own window would'],
  ['windows.list', 'the desktop windows of this machine with their process, size and state; a title only for an app its project allows, since another title can name a document or an account'],
  ['windows.screenshot', 'one PNG of a window of an app its project allows or the owner allows on a card, written inside its own folder, project or temporary folder; excluded apps never, and the capture shows in its timeline'],
  ['windows.clip', 'a contact sheet of a few seconds of such a window, on the same terms as windows.screenshot'],
  ['windows.watch', 'showing such a window in its own conversation\'s Window panel; nothing is captured until the person watching presses Show'],
  ['windows.close', 'emptying its own conversation\'s Window panel'],
  // The virtual desktop is Boite's own X server in memory, never the user's screen; a thread under execution
  // protection is refused there (desktop/service.ts), since what it starts would run outside that protection.
  ['desktop.status', 'whether this machine can start its conversation\'s virtual desktop and what runs on it'],
  ['desktop.start', 'an X server in memory for its own conversation, which it could start from its shell anyway, kept until it stops it or the conversation is archived'],
  ['desktop.run', 'a program on that desktop, as its shell would start it, kept past the turn until the desktop stops'],
  ['desktop.stop', 'stopping its own conversation\'s desktop and what runs on it'],
  ['desktop.tool', 'the path of the pinned agent-desktop Boite installs for its desktop commands, which it could download itself'],
  // Codex Computer Use runs in the core, in the user's session, where the agent's sandboxed shell cannot reach it; it
  // only runs with the owner's codexComputerUse setting on, and every app the broker asks to use is the owner's card.
  // The Dexter server and its key are the owner's: the agent gives an instruction, the core holds the key and the connection.
  ['desktop.point', 'one mouse instruction on its own conversation\'s Linux desktop through the owner\'s Dexter server, with the owner\'s setting on; never the key or the server address'],
  ['desktop.computerUse', 'one Codex Computer Use action for its own conversation, with the owner\'s setting on and each app approved on a card; never another conversation\'s broker'],
  // windows.frame stays with the owner and paired devices: the stream is for the person watching, a screenshot gives
  // the agent the window. windows.consent, windows.allowlist and windows.revoke are the owner's: the agent asks, never answers.
  // screens.* stays with the owner and paired devices: an agent has the screen it started in its own shell already,
  // and no conversation reaches the screen of another.
  // devices.stream and devices.clipboard stay with the owner and paired devices: the video is for the person
  // watching, a screenshot already gives the agent the screen, and the device's clipboard can hold what that person copied.
  ['questions.ask','a question card on its own thread that it does not wait on; the answer comes back as a message. A mochi\'s decision card (decision) only the owner answers, and its Go is good once'],
  ['questions.askAndWait', 'the same card, blocking until it is answered; the agent has the answer there instead of the message'],
  ['questions.withdraw', 'taking back a card it asked itself on its own thread, while nobody has answered it; it answers nothing, and the conversation says that the agent withdrew it'],
  ['questions.list', 'read pending question cards on its own thread without creating another card; answers remain the user\'s'],
  // Ask returns a ref that lives as long as the user chose on the card (once, the turn, an hour or
  // the conversation); use spends a once ref only when the value reaches its recipient (secrets/store.ts).
  // List remains metadata-only compatibility for older clients and guides.
  ['secrets.ask', 'a masked card on its own thread asking the user for a key; it gets back a ref, never the value'],
  ['secrets.use', 'using a ref its own thread received, within the lifetime the user chose: written to an ignored file of its folder, or handed to one command whose output comes back masked'],
  ['secrets.list', 'compatibility metadata for its own thread, always an empty list with no values'],
  ['secrets.held', 'the names, lifetimes and refs of the keys its own thread holds, so it finds a ref again; never a value'],
  ['secrets.revoke', 'erasing a key its own thread holds once it no longer needs it; it only removes access'],
  ['agent.state', 'what the user sees in Boite, read-only: version, limits by account label, machines, failing updates, its Activity rows and the task manager; no token, key, address credential or full email'],
  ['agent.settings', 'the settings it may ask the user about, with their values and pages; credentials, accounts and browser profiles are not among them'],
  ['builds.list', 'which machines of the group lend themselves to builds, so an agent knows why its command waits; names and yes or no, nothing that opens one of them'],
  ['settings.request', 'a settings card on its own thread proposing a change or pointing at a page; only the owner applies it, through settings.set'],
  ['agents.settings.read', 'the settings of one of the owner\'s agents a card may propose to change (name, domain, instructions, avatar, status, projects, model, effort, memory pass, event wakes, adding projects, subagents, daily budget), so it reads before it proposes; never their brains or conversations'],
  ['agents.settings.request', 'a card on its own thread proposing a change to one agent setting; only the owner, or a device they paired, applies it, through agents.settings.apply'],
  ['agents.create', 'asking for the mochi the user asked its thread for: with the machine setting agentBotCreation on ask (a new install) it only draws a card the owner approves through the owner-only agents.create.approve; on free (the owner\'s choice, kept on installs older than the setting) it creates the mochi at once, as the Mochis page would'],
  ['agents.picture.put', 'storing an image file for a mochi to wear, bounded to 512 KB of PNG, JPEG, WebP or GIF whose bytes match their type; it changes no mochi, and unworn pictures are swept (agents/pictures.ts)'],
  ['agents.avatar.set', 'changing the face of a mochi of this machine, its own or another\'s, without a card: the owner asked that agents may dress mochis themselves (2026-11-01); only the avatar changes, to a picture this machine holds or a robot, never a name, instructions or access'],
  ['artifacts.publish', 'explicitly sharing a bounded snapshot from its own working directory in its own conversation'],
  ['artifacts.prove', 'publishing recorded verification output and an optional checkout snapshot in its own conversation'],
  ['artifacts.read', 'reading back only a published snapshot belonging to its own conversation'],
  ['artifacts.view', 'showing one HTML page of its own working directory in its own conversation, embedded whole, on an opaque origin that loads and calls nothing'],
  ['artifacts.viewCheck', 'checking its own local HTML with the view sandbox in an isolated browser, returning captures without publishing or opening a panel'],
  ['artifacts.preview', 'showing an HTML artifact and its neighbouring assets inside its own working directory, on an isolated origin'],
  ['artifacts.previewClose', 'closing only an HTML preview belonging to its own conversation'],
  ['threads.tasks.set', 'the plan the tasks surface draws, from an agent whose protocol carries no todo tool'],
  ['threads.tasks.get', 'the same plan read back, so a new process continues the list it did not write'],
  ['threads.tasks.change', 'edit one task in the agent’s own plan atomically'],
  ['todos.list', 'the project cards, shared with the other threads of the project'],
  ['todos.add', 'what surfaced during the work and belongs to the project, not to this turn'],
  ['todos.update', 'claiming a card it finished, which is a request for confirmation, never the confirmation'],
  ['incidents.list', "its own project's incidents, to read a `!123` it was given or one it may already have reported"],
  ['incidents.create', 'reporting what broke or what it had to work around, in its own project or in the one that can fix it, of which it reads nothing; the core sets reporter, machine and thread'],
  ['incidents.update', 'taking, noting and resolving with an explanation an incident of its own project; the core records the agent as the actor'],
  ['incidents.fix', 'naming the pull request whose merge closes an incident; one of another project only by a pull request of its own repository, and without reading it'],
  ['panelApps.list', 'discovering the apps this thread maintains'],
  ['panelApps.read', 'reading the code, state and source snapshots of its own app'],
  ['panelApps.create', 'publishing an isolated page in this conversation'],
  ['panelApps.open', 'opening its own app in the panel'],
  ['panelApps.save', 'saving state against the versions it read'],
  ['panelApps.update', 'publishing a revision of its own app'],
  ['panelApps.restore', 'restoring an earlier revision of its own app'],
  ['panelApps.pin', 'making its app available to the owner throughout this project'],
  ['panelApps.request', 'requesting a source, only the owner can grant it'],
  ['panelApps.revoke', 'disconnecting a source of its app'],
  ['panelApps.remove', 'removing an app it maintains'],
  ['git.status', 'what it changed in the working directory, without spawning a git of its own'],
  ['git.diff', 'both sides of one file, for the same reason'],
  ['files.changes', 'outside Git, what it changed in the working directory, read from its own calls'],
  ['files.changeDiff', 'both sides of one of those files'],
  ['files.list', 'one directory of the working directory it already runs in'],
  ['files.read', 'one file of it, text inline and anything else through a ticket'],
  // Diagnostics reach an agent anonymized, and only while the owner leaves agentLogAccess on (checked in diagnostics.ts).
  ['diagnostics.logs', 'anonymized app records so it can tell whether Boite itself failed; paths, names and addresses are placeholders'],
  ['diagnostics.summary', 'the anonymized environment and grouped recent problems'],
  // The owner asked that agents reach the archive to audit past failures; it is read only, and a sandboxed agent cannot open the data directory.
  ['transcripts.list', 'list the compacted conversations of the archive'],
  ['transcripts.failures', 'read the failures the archive\'s index lists'],
  ['transcripts.read', 'read the records of a compacted conversation, a bounded page at a time'],
  ['diagnostics.export', 'the anonymized export a developer reads, the same file the owner would send'],
  ['diagnostics.issue', 'a GitHub issue draft about Boite and its prefilled link; only the owner publishes it, so an agent never posts publicly under their login'],
]);

/**
 * A caller held to what a paired device reaches: the device, and a plugin,
 * which gets no more than a device does on top of its permissions. A core
 * guard that narrows a device's reads or actions asks this, never
 * `principal === 'session'`, so no plugin slips past it.
 */
export function deviceBound(principal: Principal): boolean {
  return principal === 'session' || principal === 'plugin';
}

/**
 * The one diff a paired device asks for is the Changes panel's: the working
 * tree against HEAD. Any other revision would let it walk the repository's
 * history, which is the owner's to browse.
 */
export function deviceDiffRef(ref: unknown): boolean {
  return ref === undefined || ref === '' || ref === 'HEAD';
}

/**
 * Who calls: the owner, a paired device, the agent of the one thread its
 * token names, or a plugin with the permissions the owner granted it.
 */
export interface Caller {
  principal: Principal;
  threadId: string | null;
  /** Set on a plugin connection: what the owner granted of what its manifest asks for, nothing else. */
  permissions?: readonly PluginPermission[];
  /** Set on a plugin connection: the plugin its token was minted for. */
  pluginId?: string;
  /** Set on an agent connection of a routine's pass run apart (`agents/apart.ts`): it reaches `APART_METHODS` only. */
  apart?: boolean;
}

/**
 * What a routine's pass run apart reaches of `AGENT_METHODS`: it looks and
 * does not act. Its mochi's records, projects and threads read as the mochi's
 * own (`agents/apart.ts` names the mochi's thread for it); its own thread's
 * files, plan and browser. Asking the user, starting or steering a thread,
 * writing the mochi's memory or routines and asking for a setting are the
 * mochi's, which reads the pass's report and decides.
 */
export const APART_METHODS: ReadonlySet<RpcMethodName> = new Set<RpcMethodName>([
  'agents.snapshot', 'agents.brain.get', 'agents.checkpoints',
  'resident.view', 'resident.threads', 'resident.thread',
  'agent.where', 'agent.projects', 'agent.state', 'agent.settings',
  'threads.capabilities', 'threads.pullRequests', 'threads.tasks.get', 'threads.tasks.set', 'threads.tasks.change',
  'files.list', 'files.read', 'git.status', 'git.diff', 'files.changes', 'files.changeDiff', 'todos.list', 'questions.list', 'browser.command',
]);

/** What a pass run apart is told to do instead of the action it was refused. */
function apartHint(method: RpcMethodName): string {
  if (method === 'questions.ask' || method === 'questions.askAndWait' || method === 'secrets.ask') return 'nobody answers a pass: put the question in your report and your mochi asks the user';
  if (method === 'agents.memory.note' || method.startsWith('agents.routine.')) return 'put it in your report: your mochi keeps its memory and routines';
  if (method === 'settings.request' || method === 'agents.settings.request') return 'suggest the change in your report: your mochi asks the user';
  return 'suggest it as the next step in your report: your mochi reads it and acts';
}

/**
 * What every plugin reaches about itself with no permission: its own
 * settings, read and heard. The `id` a call names, or the event carries, must
 * be the plugin's own (`pluginSelfCall`, and the core's event fan-out).
 */
export const PLUGIN_SELF_METHODS: ReadonlySet<RpcMethodName> = new Set<RpcMethodName>(['plugins.settings.get']);
export const PLUGIN_SELF_EVENTS: ReadonlySet<RpcEventName> = new Set<RpcEventName>(['plugin.settings.changed']);

/** Whether a plugin's call is about itself: one of `PLUGIN_SELF_METHODS` naming its own id. */
export function pluginSelfCall(method: RpcMethodName, caller: Caller, params?: unknown): boolean {
  return PLUGIN_SELF_METHODS.has(method) && caller.pluginId !== undefined && (params as { id?: unknown } | null | undefined)?.id === caller.pluginId;
}

/** Whether a plugin holding `permissions` may call `method`. */
export function pluginMayCall(method: RpcMethodName, permissions: readonly PluginPermission[] = []): boolean {
  return permissions.some(permission => PLUGIN_PERMISSIONS[permission]?.methods.includes(method) === true);
}

/** Whether a plugin holding `permissions` hears `name`. */
export function pluginMayHear(name: RpcEventName, permissions: readonly PluginPermission[] = []): boolean {
  return permissions.some(permission => PLUGIN_PERMISSIONS[permission]?.events.includes(name) === true);
}

export interface AccessRefusal {
  message: string;
  data: { method: RpcMethodName; principal?: Principal; threadId?: unknown; permissions?: readonly PluginPermission[] };
}

/**
 * Why `caller` may not call `method`, or null when it may. The params are read
 * for little: an agent speaks for its own thread, so a call naming another one
 * is refused, and a device reads only the last quota reading and the working
 * tree's diff, and applies a mochi's card only as proposed. A method in
 * neither list is the owner's.
 */
export function accessRefusal(method: RpcMethodName, caller: Caller, params?: unknown): AccessRefusal | null {
  if (caller.principal === 'owner') return null;
  if (method === 'browser.command' && (params as { action?: { kind?: unknown } } | null | undefined)?.action?.kind === 'profile-switch') {
    return { message: 'changing an open browser tab’s profile is for the owner only', data: { method, principal: caller.principal } };
  }
  if (caller.principal === 'plugin') {
    if (pluginSelfCall(method, caller, params)) return null;
    if (PLUGIN_SELF_METHODS.has(method)) {
      return {
        message: `${method} reads only the calling plugin's own settings: id must be ${caller.pluginId ?? 'its own id'}, not ${String((params as { id?: unknown } | null | undefined)?.id)}`,
        data: { method, principal: 'plugin', permissions: caller.permissions ?? [] },
      };
    }
    return pluginRefusal(method, caller.permissions ?? [], params);
  }
  if (caller.principal === 'agent') {
    if (!AGENT_METHODS.has(method)) {
      // Say who may call it: `boite server check` from a thread only said what it was not (#991).
      const who = DEVICE_METHODS.has(method) ? 'the owner and paired devices call it' : 'it is for the owner only';
      return { message: `${method} is not one of the agent's methods: ${who}`, data: { method, principal: 'agent' } };
    }
    const named = (params as { threadId?: unknown } | null | undefined)?.threadId;
    if (caller.threadId === null || named !== caller.threadId) {
      return { message: `${method} is for thread ${caller.threadId ?? 'none'}, not thread ${String(named)}`, data: { method, threadId: named } };
    }
    if (caller.apart === true && !APART_METHODS.has(method)) {
      return { message: `${method} is refused in a routine pass run apart, which looks and does not act; ${apartHint(method)}`, data: { method, principal: 'agent' } };
    }
    return null;
  }
  const narrowed = deviceParamsRefusal(method, params, 'paired devices');
  if (narrowed !== null) return { message: narrowed, data: { method, principal: caller.principal } };
  if (DEVICE_METHODS.has(method)) return null;
  return { message: `${method} is for the owner only`, data: { method, principal: caller.principal } };
}

/** What a paired device, and a plugin after it, may not ask of a method it reaches. */
function deviceParamsRefusal(method: RpcMethodName, params: unknown, who: string): string | null {
  const read = params as { ref?: unknown; refresh?: unknown; value?: unknown } | null | undefined;
  if (method === 'git.diff' && !deviceDiffRef(read?.ref)) return `git.diff: ${who} compare the working tree with HEAD only`;
  if ((method === 'quotas.list' || method === 'subscriptionProxy.quotas') && read?.refresh === true) {
    return `${method}: ${who} read the last reading; refresh must be false or absent`;
  }
  if (method === 'agents.settings.apply' && read?.value !== undefined) return `agents.settings.apply: ${who} apply a card as it was proposed; value must be absent`;
  return null;
}

/**
 * A plugin reaches the methods of the permissions the owner granted it
 * (`PLUGIN_PERMISSIONS`), under the checks a paired device meets, and none
 * of `PLUGIN_CLOSED`. The refusal names the permission it lacks, or why no
 * plugin reaches the method.
 */
function pluginRefusal(method: RpcMethodName, granted: readonly PluginPermission[], params: unknown): AccessRefusal | null {
  const data = { method, principal: 'plugin' as const, permissions: granted };
  const refuse = (message: string): AccessRefusal => ({ message, data });
  if (!pluginMayCall(method, granted)) {
    const closed = pluginClosedReason(method);
    if (closed !== null) return refuse(`${method} is never open to plugins: ${closed}`);
    const needed = pluginPermissionFor(method);
    const holds = granted.length > 0 ? granted.join(', ') : 'none';
    if (needed === null) return refuse(`${method} is for the owner only; a plugin reaches the methods of its permissions (granted: ${holds})`);
    return refuse(`${method} needs the plugin permission ${needed}, which the owner did not grant (granted: ${holds})`);
  }
  const narrowed = deviceParamsRefusal(method, params, 'plugins');
  if (narrowed !== null) return refuse(narrowed);
  const read = params as { archived?: unknown } | null | undefined;
  if (method === 'threads.archive' && read?.archived === false) {
    return refuse('threads.archive: a plugin only archives; archived must be true or absent, restoring is for the owner only');
  }
  return null;
}

/**
 * Whether a connection of `principal` hears `name` at all; `agentHearsEvent`
 * narrows an agent's to its thread. A plugin hears what its granted permissions open.
 */
export function mayHearEvent(name: RpcEventName, principal: Principal, permissions?: readonly PluginPermission[]): boolean {
  if (principal === 'plugin') return pluginMayHear(name, permissions) || PLUGIN_SELF_EVENTS.has(name);
  return principal === 'owner' || (principal === 'agent' ? AGENT_EVENTS : DEVICE_EVENTS).has(name);
}

/** Events any socket hears only while it is subscribed to the thread they name. */
export const SUBSCRIBED_EVENTS: ReadonlySet<RpcEventName> = new Set<RpcEventName>(['design.updated', 'collaboration.changed', 'delegation.changed', 'workflows.changed']);

/** The thread an event is about, when its payload names one. */
export function eventThreadId(payload: unknown): string | null {
  if (typeof payload !== 'object' || payload === null) return null;
  const value = (payload as { threadId?: unknown }).threadId;
  return typeof value === 'string' ? value : null;
}

/**
 * Of the events `mayHearEvent` lets an agent hear, those about the thread its
 * token names (`threadId`, null when unbound), and the todo list of that thread's
 * project, which `projectOf` reads.
 */
export function agentHearsEvent(name: RpcEventName, payload: unknown, threadId: string | null, projectOf: (threadId: string) => string | null): boolean {
  if (!AGENT_EVENTS.has(name)) return false;
  if (name !== 'todos.updated' && name !== 'incidents.changed') return eventThreadId(payload) === threadId;
  return threadId !== null && projectOf(threadId) === (payload as { projectId?: unknown }).projectId;
}
