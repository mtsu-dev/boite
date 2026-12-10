export const strings = {
  telemetry: {
    heading: 'Privacy and analytics',
    description: 'Enhanced analytics are optional. No messages, project names, paths, account details or recordings are collected.',
    choiceNotice: 'Your choice is counted anonymously (except turning analytics off).',
    basic: 'Anonymous counters',
    basicHint: 'Count active installations, launches, conversations and turn outcomes. Usage identifiers change daily; a separate identifier counts active installations only.',
    enhanced: 'Enhanced analytics',
    enhancedHint: 'Share selected public models, reasoning level, speed and permission modes, durations and token volumes with a stable random installation ID. Private models are grouped as other. Turning this off requests deletion of its profile and events.',
    unconfigured: 'This build has no analytics relay configured. Nothing is sent.',
    undecided: 'Nothing is sent until you choose.',
    pending: 'Deletion is pending. Boite retries in the background. PostHog removes events asynchronously after accepting the request.',
    export: 'Export analytics data', retry: 'Retry deletion',
    relayDown: 'The analytics relay did not answer. Boite keeps trying in the background; try again later.',
    /** The one-time question asked at a quiet moment after a first answer, never on the way to the first message. */
    ask: {
      title: 'Help improve Boite?',
      body: 'Anonymous counters tell us what to fix first. Your messages, files and accounts never leave this computer. Nothing is sent until you choose.',
      label: 'Usage analytics',
      basic: 'Counters only',
      enhanced: 'Counters and models',
      off: 'No analytics'
    },
  }
} as const;
