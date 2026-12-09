export const strings = {
  /** Temporary secret cards: metadata only, never the value. */
  secrets: {
    cardLabel: 'Secret requested by the agent',
    fieldLabel: 'Value of {name}',
    save: 'Send',
    saveFor: { once: 'for one use', turn: 'for this turn', hour: 'for 1 hour', conversation: 'for the conversation' },
    size: '{size} of {max} KiB',
    tooLong: 'Too long by {over} bytes: {max} KiB at most',
    neverShown: 'Never shown to the agent',
    decline: 'Decline',
    plainLink: 'Answer from the PC or over HTTPS',
    saved: '{name} sent for one use',
    keptUntil: '{name} kept until {time}',
    keptTurn: '{name} kept for this turn',
    keptConversation: '{name} kept for this conversation',
    erased: '{name} sent, now erased',
    revoke: 'Revoke',
    revokeLabel: 'Erase {name} now',
    lifetimeLabel: 'How long the agent may use it',
    lifetimes: { once: 'Once', turn: 'This turn', hour: '1 hour', conversation: 'Conversation' },
    lifetimeNotes: {
      once: 'One use, within 10 minutes and this turn. Memory only.',
      turn: 'Any number of uses until this turn ends. Memory only.',
      hour: 'Any number of uses for one hour. Memory only.',
      conversation: 'Kept until you revoke it or archive the conversation. Memory only.'
    },
    heldEmpty: 'No conversation holds a key now.',
    heldListLabel: 'Keys conversations hold',
    heldUntil: 'until {time}',
    heldTurn: 'until the turn ends',
    heldOnce: 'one use',
    heldConversation: 'until revoked',
    heldUses: '{count} uses',
    heldUse: '1 use',
    unknownThread: 'Another conversation',
    declined: '{name} declined',
    cancelled: '{name} not asked anymore',
    timedOut: '{name} timed out',
    heading: 'Keys for agents',
    transit: 'Memory only. Each card sets how long the agent may use its key; stopping Boite erases them all.',
    info: 'Secret Drop: when an agent needs a key, a card in its conversation asks you for it, and you choose how long the agent may use it: once, for the turn, for an hour or for the conversation. The agent gets a reference, never the value. Boite keeps the key in memory only and erases it at that limit, when you revoke it here or on the card, when the conversation is archived or when Boite stops. Nothing is kept for the project. An agent can still read a file it writes the secret to; that value can then reach its provider. Masking works only inside Boite.'
  }
} as const;
