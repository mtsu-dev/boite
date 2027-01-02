export const strings = {

  composer: {
    /** Above the box while a sent message is being edited. */
    editing: 'Editing a sent message: sending replaces it and everything after it, and restores the files those turns changed',
    /** The same on a phone, where the long line took three. */
    editingShort: 'Editing: Send replaces it and what follows',
    editingQueued: 'Send or remove the queued messages before replacing a sent message.',
    /** A toast after Ctrl+Enter: the message went to its thread and the window moved on to a fresh draft. Its button opens that thread. */
    sentAway: 'Message sent',
    sentAwayDetail: 'The agent works on it while you write the next one.',
    openSent: 'Open conversation',
    stashed: 'Text stashed',
    stashedDetail: '{keys} in an empty box brings it back.',
    unstash: 'Take it back',
    /** The `/undo` row of the slash menu, and the error when the thread has nothing it can take back. */
    undoDescription: 'Take back the last exchange and the file changes it made; its message returns to the box',
    undoNothing: 'Nothing to undo: wait for the agent to finish, and send or remove the queued messages first.',
    /** The toast after `/undo`, whose Undo puts the exchange back. */
    undone: 'Last exchange undone. Its message is back in the box.',
    putBack: 'Put back',
    /** The `/redo` row, offered after `/undo` until the next message is sent, and its error when there is nothing to put back. */
    redoDescription: 'Put back the exchange /undo took back, with the file changes it made',
    redoNothing: 'Nothing to put back: /redo works after /undo, until you send another message.',
    /** What putting an undone exchange back did to the files. */
    filesPutBackTitle: 'Files put back',
    filesPutBackOne: '1 file is back as the removed turns left it.',
    filesPutBackMany: '{count} files are back as the removed turns left them.',
    draftCleared: 'Draft cleared',
    draftReplaced: 'Draft replaced',
    editUnavailable: "This conversation's provider is unavailable. Reconnect it before editing a sent message.",
    filesUnavailable: 'The messages were rewound, but this edit has no complete file backup. The code could not be restored.',
    filesBusy: 'The messages were rewound. Another agent is still working in this folder, so the files were left as they are.',
    /** After an edit of a sent message, when files may hold work a Git operation of the removed turns brought (a pull, a merge, a popped stash) beside other edits, or somebody wrote them after the last turn and before its files were saved: they stay as they are, on purpose. Git may not have changed them itself (a dropped stash entry is read as popped), hence "may". A notice, not an error. `{paths}`: the first names, then filesGitMore. */
    filesGitTitle: 'Files left as they are',
    filesGitRefusedOne: "{paths} may hold work that is not the agent's (a pull, a merge, a stash, an edit after its turn), so it was not put back.",
    filesGitRefusedMany: "{count} files may hold work that is not the agent's (a pull, a merge, a stash, an edit after its turn), so they were not put back: {paths}.",
    filesGitMore: 'and {count} more',
    /** After an edit of a sent message that put files back as they were before the removed turns. */
    filesRestoredTitle: 'Files restored',
    filesRestoredOne: '1 file the removed turns changed is back as it was.',
    filesRestoredMany: '{count} files the removed turns changed are back as they were.',
    editingCancel: 'Stop editing (Esc)',
    editingQueuedPrompt: 'Editing a queued message',
    editingQueuedCancel: 'Put it back in the queue (Esc)',
    /** The box while the agent works: what is written answers. One line on a 360 px phone. */
    replyPlaceholder: 'Reply to {name}',
    /** The box while a question at its top takes a written answer beside its options, or alone: Send reads Answer and answers it. */
    answerPlaceholder: 'Or type your own answer',
    answerTextPlaceholder: 'Type your answer',
    /** The box while a question at its top takes no text: a message is queued until the answer. */
    afterAnswerPlaceholder: 'Sends after you answer',
    /** The box while a permission waits on its command row in view, beside its Deny and Allow once: sending declines it first, so the box says so before a word is typed. One line on a 360 px phone. */
    permissionPlaceholder: 'Or decline, tell {name} what to do',
    /** Send while a permission waits and the box holds text: it denies the permission, stops the turn and sends the message as the next one. */
    declineSend: 'Decline and send',
    /** Its tooltip, the permission named by its title ("Push orbit/csv-import"). */
    declineSendHint: 'Declines this request ({title}), then sends your message',
    /** With several waiting, Send declines them all. */
    declineSendHintMany: 'Declines the {count} waiting requests, then sends your message',
    declineSendHintFallback: 'Declines this request, then sends your message',
    switchTitle: 'Switch this conversation to {provider}?',
    switchBody: '{provider} starts a new session that receives about 20K tokens of this conversation: its last compaction summary, or excerpts of the opening, then the latest exchanges. The rest of the {tokens} tokens stays in the history, but {provider} does not read it. Nothing is compacted.',
    switchConfirm: 'Switch',
    switchCancel: 'Stay on {provider}',
    cacheTitle: 'Rebuild the cache of a {tokens} token conversation?',
    cacheBody: 'This change may make the provider process the whole conversation again uncached on the next turn, using more quota. Changing a model or reasoning effort can affect the cache, as can enabling Claude Fast mode for the first time.',
    cacheConfirm: 'Change',
    cacheCancel: 'Keep as is',
    /** A send to a long conversation whose prompt cache expired (`lib/cold-resume.ts`). */
    coldTitle: 'Compact this {tokens} token conversation before sending?',
    coldBody: 'Its prompt cache has expired, so this message would make the agent read the whole conversation again uncached. Compacting first replaces it with a summary of about 20k tokens: this turn costs a little more, every later one less. Your message goes as soon as the compaction ends.',
    coldCompact: 'Compact, then send',
    coldSend: 'Send as is',
    coldRemember: 'Remember my choice on this device',
    coldFailed: 'the compaction before it failed. Send it as is, or compact again',
    options: 'Add to the message',
    mentionFile: 'Mention a file',
    commands: 'Commands',
    /** A mochi's model, effort and permission chips: read at rest, changed in its settings. */
    botSettings: "Set in {name}'s settings",
    /** The same chips while the mochi's account is gone: the banner above holds the remedy. */
    botAccountGone: "{name}'s account was removed. Pick another account to continue.",
    /** The box at rest, on a new conversation or one under way: who reads the message. */
    placeholder: 'Message {name}',
    /** `{name}` in the two placeholders when the provider is unknown. */
    placeholderAgent: 'the agent',
    /** The field while the account behind the box is removed: it stays locked until another is picked. */
    placeholderPickAccount: 'Pick another account to send',
    placeholderOffline: '{machine} is offline: messages wait here and go out when it reconnects',
    placeholderOfflineDraft: '{machine} is offline: the conversation starts when it reconnects',
    /** The field under that notice: what Send does, the notice having said offline. */
    placeholderAway: 'Sends when {machine} is back',
    /** The notice over the box of a thread whose machine is out of reach, with Reconnect. */
    machineOffline: '{machine} is offline',
    machineOfflineAnswer: '{machine} is offline: your answer goes once it is back',
    machineOfflineStop: '{machine} is offline: your Stop goes once it is back',
    machineOfflineHint: 'Messages sent now wait on this device and go out in order once {machine} answers again.',
    /** The same notice before any answer from the machine: the conversation is the copy this device kept, read-only. */
    machineOfflineCopy: '{machine} is offline: saved copy',
    /** The same, with when the device last heard of it: `14:02`, `Tue 14:02`. */
    machineOfflineCopyAt: '{machine} is offline: copy as of {time}',
    machineOfflineCopyHint: 'This conversation is the copy kept on this device. It is read-only and updates once {machine} answers.',
    /** The field under that notice, and on a new conversation then: nothing sends from the copy. */
    placeholderCopy: 'Read-only until {machine} answers',
    /** A prompt put to the queue while that copy shows, whatever asked: it is refused rather than kept to send unseen. */
    copyNotQueued: 'This conversation is a saved copy: nothing is sent or kept to send until its machine answers.',
    /** The foot's row while a permission waits out of view: what waits, by its title, and the way back to it. */
    footDecision: 'Waiting for approval:',
    footDecisions: '{count} decisions waiting:',
    footShowHint: 'Scroll to the command that asks',
    /** The strip over the composer, the same on every screen: what this conversation waits on (`delegation.waiting`); a press unfolds it. */
    stripOpen: 'Show each one',
    stripClose: 'Fold into one line',
    /** The strip's Stop, worded by what it stops, its tooltip saying the rest. */
    stopAgent: 'Stop agent',
    stopAgentHint: 'Stops the agent\'s turn',
    stopAll: 'Stop all',
    stopAllHint: 'Stops the agent\'s turn and everything it waits on',
    stopSubagents: 'Stop subagents',
    stopSubagentsHint: 'Stops the work this conversation sent and waits on. The agent itself is not stopped.',
    stopWorkflows: 'Stop workflows',
    stopWorkflowsHint: 'Stops the workflows this conversation waits on. The agent itself is not stopped.',
    stopSent: 'Stop all',
    stopSentHint: 'Stops the subagents and workflows this conversation waits on. The agent itself is not stopped.',
    send: 'Send',
    sendWhenLoaded: 'Sends once the files are ready',
    stop: 'Stop',
    queued: 'Sent after the next tool, or when the turn ends',
    /** After a refused send, a restart or an archive undone: nothing leaves until the user says so. A refusal gives its reason on its own message. */
    queuedPaused: 'Held until you send it',
    sendNow: 'Send now',
    sendNowHint: 'Stops the current turn and sends pending messages. Enter in the empty composer does the same.',
    retryQueuedHint: 'Sends all pending messages together again. Enter in the empty composer does the same.',
    /** The outbox: messages written while the machine was away, kept on this device. */
    outboxKept: 'Kept on this device and sent in order, once each',
    outboxStarts: 'Kept on this device: the conversation starts once {machine} is back',
    outboxWaiting: 'Waiting for {machine}',
    outboxNext: 'Goes out when the conversation is free',
    outboxSending: 'Sending',
    outboxFailed: 'Not sent: {reason}',
    outboxRetry: 'Send again',
    outboxSettings: 'The model and effort it was written with could not be set again.',
    removeQueued: 'Delete this pending message',
    picker: 'Provider and model',
    models: 'Models',
    searchModels: 'Search models',
    noModels: 'No model matches',
    noModelsAvailable: 'The agent has not listed any models. Refresh to retry.',
    showAllModels: 'Show all {count} models',
    legacyModels: 'Legacy models',
    refreshModels: 'Refresh models',
    probing: "Reading the agent's models",
    notInstalled: 'Not installed on this machine',
    installInSettings: 'Install in Settings',
    /** The effort chip and its slider: one short word, the levels say the rest. */
    /** In the model picker: a model's mark that it has reasoning levels, and the line under the current model that has none. */
    modelLevels: 'Effort levels: {levels}',
    effortTitle: 'Effort',
    /** After the effort chip's level in its tooltip: what the level changes. */
    effortHint: 'How long the agent thinks before it answers: higher is slower and uses more quota.',
    /** A chip's tooltip and name: what it sets and its value, read even when a narrow box hides the words. */
    chipValue: '{name}: {value}',
    /** A level after the chip's name ("Effort High"). */
    chipLevel: (level: string) => level,
    speed: 'Response speed',
    /** The reasoning chip of a model whose agent keeps its own level until one is picked. */
    effortDefault: 'Default',
    effortDefaultHint: 'Let the agent pick its own level for this model',
    standardSpeed: 'Standard speed',
    favorites: 'Favorites',
    favorite: 'Add to favorites',
    unfavorite: 'Remove from favorites',
    favoritesEmpty: 'Star a model to find it here.',
    favoriteUnavailable: 'This favorite is no longer offered by the account. Choose another model.',
    favoriteUnavailableBadge: 'Unavailable',
    favoriteAgentUnavailable: '{provider} is not available on this machine.',
    compact: 'Compact context',
    compactBusy: 'Wait for the current turn to finish',
    compactUnavailable: 'This agent has not advertised context compaction',
    compactNoSession: 'Send a message before compacting',
    compactHint: 'The agent swaps the conversation so far for a summary, which frees context. Every message stays here to read.',
    newBadge: 'new',
    lockedHint: 'A conversation keeps its provider and account',
    /** The model menu's provider name when it has several accounts: the button that lists them. */
    switchAccount: 'Switch account',
    /** The permission chip's name; on a phone, the "+" row that reads the mode beside it. */
    mode: 'Permission',
    model: 'Model',
    unavailable: 'not installed',
    noAccount: 'no account',
    noProvider: 'No agent connected',
    /** The draft's worktree switch, off and on. */
    worktree: 'Worktree',
    worktreeOff: 'Start in a git worktree on its own branch',
    worktreeOn: 'Starts in a git worktree on its own branch',
    /** Images sent with the prompt: the strip above the box and what refuses one. */
    attach: 'Attach files',
    /** The + row that picks a whole folder; each of its files goes as an attachment. */
    attachFolder: 'Attach a folder',
    editQueued: 'Edit this pending message, or press Up in the empty composer',
    attachReadError: '{name} could not be read.',
    /** On the tile of an attached picture the browser cannot draw: damaged, or not a picture at all. */
    attachUnreadable: 'Unreadable image',
    attachRemove: 'Remove {name}',
    attachAlt: 'Attached file',
    /** The file a pasted text goes in when it is too long for the box. */
    pastedText: 'Pasted text.txt',
    imageReference: '[Image {number}]',
    imagePreview: 'Preview {image}',
    imagePreviewClose: 'Close image preview',
    attachPending: 'Reload to recover',
    attachLoading: 'Loading',
    /** The last tile of a full strip: how many more it hides, and folding them back. */
    attachMore: 'Show {count} more',
    attachLess: 'Show fewer',
    attachUnnamed: 'the attachment',
    attachFormat: '{name} is {type}, and an image must be one of {formats}.',
    attachIncognito: '{name} exceeds the incognito limit of {max} per file and {total} per message. Drafts stay in memory.',
    attachShared: '{name} exceeds the shared job limit of {max} per file and {total} per message. Boite checks these files for secrets.',
    attachTooLarge: '{name} is too big: a file may weigh {max} at most.',
    attachTooMany: 'A turn carries at most {max} files, so {name} was left out.',
    attachTotalOver: 'These files still weigh over {max} together, even with the pictures at their smallest: remove some before sending.',
    attachTotalTooLarge: 'The files of one turn weigh {max} at most together, so {name} was left out.',
    attachNoImages: '{name} takes no images: send the prompt without them.',
    /** The agent's suggested next message in the empty box (Settings > General > Suggest the next message). */
    suggestion: {
      /** Read by a screen reader before the suggested text. */
      label: 'Suggested next message',
      /** The key badge after the ghost text: Tab writes it in. */
      key: 'Tab',
      /** The phone's chip above the box: a tap writes it in. */
      use: 'Use the suggested message: {text}',
      dismiss: 'Dismiss the suggestion'
    }
  }
} as const;
