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
  }
} as const;
