export const strings = {
  coordination: {
    options: 'Advanced settings',
    heading: 'Linked conversations', off: 'Off', on: 'On',
    summaryOff: 'Other agents cannot find, read or contact this conversation.',
    summaryOn: 'Other agents here and on linked machines can find this conversation, read it and message it.',
    summaryLocal: 'Other agents of this project on this machine can find this conversation, read it and message it.',
    ownerOnly: 'Only the owner can change coordination. This device can inspect the directory and exchanges.',
    resources: 'Resources and responsibilities', resourcesPlaceholder: 'What this agent owns, can answer, or should avoid',
    remote: 'Across projects and machines', remoteHint: 'Let agents in other projects and on linked machines find this conversation, read it and message it. Both conversations must enable this. It only narrows Settings > General > Other conversations an agent reaches, never widens it.',
    pause: 'Pause coordination', resume: 'Resume coordination', paused: 'Paused',
    headerPaused: 'Linked conversations are paused. Open Linked conversations to resume them.',
    pauseHint: 'Suspends the automatic delivery of messages until you resume coordination.',
    sends: '{used} of {limit} sends this hour', wakes: 'Other agents woke this conversation {used} of {limit} times this hour', receives: 'Recipients accept up to {limit} letters each hour.',
    sent: '{used} messages sent this hour', woken: 'Other agents woke this conversation {used} times this hour',
    directory: 'Authorized contacts', directoryEmpty: 'No contact yet. Other conversations this conversation can reach show here once their Linked conversations is On.', unavailable: 'Unavailable contacts',
    machineNotConnected: 'Connect to this machine in Settings to open its conversation.',
    status: {
      queued: 'Queued in the outbox', received: 'Received by the recipient core', delivered: 'Submitted to the recipient agent',
      uncertain: 'Submission outcome uncertain. Boite will not replay it.', expired: 'Expired', rejected: 'Rejected'
    },
    bubbleStatus: {
      queued: 'Waiting', received: 'Waiting', delivered: 'Sent', uncertain: 'Unconfirmed', expired: 'Expired', rejected: 'Failed'
    }
  }
} as const;
