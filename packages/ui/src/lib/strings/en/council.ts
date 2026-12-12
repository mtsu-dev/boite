export const strings = {
  /** A council (`docs/internals/council.md`): its card in the thread that started it, and the salon where the owner follows it. */
  council: {
    /** The salon's tab in the right panel. */
    salon: 'Council',
    title: 'Council · {topic}',
    /** Under the card's title: who takes part. */
    cast: '{count} AIs and you',
    /** The round under way, on the card's chip and in the salon's header. */
    round: 'Round {round}',
    /** Before the first round is asked. */
    starting: 'Starting',
    /** On the card's chip: the round is over and nothing runs until the thread asks another. */
    waiting: 'Round {round} done',
    done: 'Closed',
    stopped: 'Stopped',
    failed: 'Failed',
    open: 'Open the salon',
    /** The divider of the turn that brings a round's answers, or the council's end, back to its thread. */
    delivered: 'Council round {round}: {topic}',
    deliveredEnd: 'Council ended: {topic}',
    you: 'You',
    members: 'Who takes part',
    /** The line over a round's answers: no member reads another's. */
    divider: 'Round {round} · each reviews alone',
    /** The line over messages the next round will read, before it starts. */
    nextRound: 'For the next round',
    toOne: 'To {name} only',
    replyTo: 'In reply to {name}',
    /** Who wrote what changed between two rounds: the thread that started the council. */
    author: 'The conversation',
    /** Who wrote the last post of a debate from before the council. */
    summary: 'Summary',
    /** Who has not answered the round yet. */
    writingOne: '{name} is writing…',
    writingMany: '{names} are writing…',
    allAnswered: 'Everyone answered.',
    /** Between two rounds. */
    betweenRounds: 'Round {round} is done. For another round, ask for it in the conversation that started the council.',
    closed: 'Council closed. Its reviews went back to the conversation.',
    closeRound: 'Close this round',
    closeRoundHint: 'Close this round now: a reply still being written is dropped, and a member with no finished reply has no score',
    stop: 'Stop the council',
    placeholder: 'Write to the salon · @ to address one AI',
    send: 'Send',
    sending: 'Sending',
    /** The `@` list over the composer. */
    mention: 'Address one AI',
    readsAll: 'Every AI reads it next round.',
    readsOne: 'Only {name} reads it, next round.',
    tooLong: 'Too long: {max} characters at most.',
    /** Under the field while the machine is not connected: the message stays in the field. */
    offline: 'Not connected to this machine: send it once it reconnects.',
    /** In the composer's place once nothing more is read. */
    over: 'The salon takes no more messages.',
    /** Under a message written before the council ended, kept so its words are not lost. */
    unsent: 'Not sent: the council ended first.',
    loading: 'Loading the council',
    missing: 'This council no longer exists.',
    /** The core does not answer for councils: an older core, where the Council was an experiment. */
    unavailable: 'This machine does not answer for councils yet: update Boite on it.',
    empty: 'The members are reviewing. Their answers appear here.',
    /** The table of scores, as `councilTable` writes it. */
    table: {
      title: 'Council review',
      rounds: 'Rounds: {count}',
      delegate: 'Delegate',
      round: 'Round {round}',
      noScore: 'no score',
    },
  },
} as const;
