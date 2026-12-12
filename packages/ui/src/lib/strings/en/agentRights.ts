export const strings = {
  /** A mochi's rights in three lists, in its settings (`AgentProfile.rights`). */
  agentRights: {
    title: 'What it may do',
    hint: 'One rule per line: 8 per list, 120 characters per rule at most. Only you change them; the mochi reads them as instructions.',
    alone: 'Alone',
    ask: 'Shows you and waits',
    never: 'Never, even with your go',
    placeholder: 'One rule per line',
    empty: 'No rules yet: it works as it always has.',
    propose: 'Start from the proposed lists',
    /** Under a list whose lines cannot be kept; nothing saves until they are fixed. */
    problems: {
      count: '{count} rules here: keep {max} at most, one per line.',
      long: 'A rule holds {max} characters at most: shorten the longest one.',
      twice: '"{line}" is listed twice: keep it once.',
    },
    proposed: {
      alone: ['read', 'search', 'prepare a fix or a draft', 'commit locally'],
      ask: ['push', 'merge', 'send a message or a mail', 'write to an outside service', 'touch a server', 'spend money'],
      never: ['force-push', 'delete a conversation', 'read a password'],
    },
  }
} as const;
