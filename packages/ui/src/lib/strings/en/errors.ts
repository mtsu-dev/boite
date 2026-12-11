export const strings = {

  errors: {
    draftStorage: 'This device could not save your draft. Keep this window open and copy your text before closing it.',
    draftAttachment: 'An attachment could not be read from storage. Reload to recover it, or remove it before sending.',
    draftOverLimit: 'This draft holds more than one message may carry ({count} attachments, {max} in total), so your other devices cannot get it. It stays on this device: remove some attachments or split it.',
    filesLoading: 'A file is still loading. Answer once it is ready.',
    prefix: 'Error',
    activityUnsupported: 'This core does not support goals or loops. Update Boite on {machine}, then reconnect. Your command has not been sent.',
    pullRequestUnsupported: 'Update Boite on the machine hosting this thread to show its pull request. This core does not support pull request lookup yet.',
    noEndpoint: 'No core endpoint could be resolved.',
    coreStart: 'The core on this computer did not start: {reason}',
    coreRetrying: 'Boite tries again by itself.',
    coreUnresponsive: 'Boite on this computer stopped responding.',
    forceCoreRestart: 'Force restart',
    forceCoreRestartBody: 'Boite will restart the local engine and interrupt running turns. It will resume the turns it can recover.',
    connect: 'Could not connect to the core.',
    clipboard: 'The clipboard refused the text.',
    revoked: 'This device was removed from the group. Add it again with a new code from one of your machines.',
    unpaired: 'This device is not in this machine\'s group yet. Add it with the code from Add a device.',
    olderCore: 'Boite on {machine} is too old for this. Update it in Settings, Machines and updates, then try again.',
    olderCoreHere: 'This machine runs a Boite too old for this. Update it in Settings, Machines and updates, then try again.',
    notConnected: '{machine} is not connected. Boite reconnects by itself once it answers again.',
    notConnectedHere: 'This machine is not connected. Boite reconnects by itself once it answers again.',
    providerOff: '{name} is turned off on this machine. Turn it on in Settings, Providers to use it.',
    signedOut: '{name} is not signed in on this machine. Sign in to it in Settings, Providers to use it.',
    /** A local ACP command the machine cannot start: `{command}` is what was typed. */
    commandNotFound: 'Boite cannot find {command} on this machine.',
    /** The command typed is a launcher script on PATH, not the program it starts. */
    launcherScript: '{command} on PATH is the launcher script {launcher}: enter the program it starts.',
    /** A call the machine did not answer in time: it may still have done it. */
    unanswered: '{machine} did not answer in time. Check the conversation before trying again: it may have been done.',
    unansweredHere: 'This machine did not answer in time. Check the conversation before trying again: it may have been done.',
    /** A read the machine did not answer in time: nothing was done, so it is simply asked again. */
    unansweredRead: '{machine} did not answer in time, so this could not be read. Try again in a moment.',
    unansweredReadHere: 'This machine did not answer in time, so this could not be read. Try again in a moment.',
    /** A call the connection lost before its answer: it may have been done. */
    dropped: 'The connection to {machine} was lost before it answered. Check whether it was done before trying again.',
    droppedHere: 'The connection to this machine was lost before it answered. Check whether it was done before trying again.',
    /** A pairing link opened again once it was spent or after it expired. */
    pairingLinkSpent: 'This link was already used or has expired. On one of your machines, open Settings, Machines and updates, Add a device, and use the new code.',
    /** An action an archived thread refuses, such as its terminal. */
    threadArchived: 'This thread is archived. Restore it to use it again.',
    pairingLink: 'That is not a link to add a device. Copy the link shown by Add a device on the other machine; it starts with http and contains ?grant=.'
  }
} as const;
