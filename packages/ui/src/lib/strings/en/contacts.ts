export const strings = {

  /** Contacts: the column on the right, one contact's page, and the page that adds one with Tailscale and the settings. */
  contacts: {
    chat: {
      retry: 'Reconnect',
      disconnected: 'Connect the machine that owns this conversation to send and receive messages.',
      waiting: 'Waiting for the other person to reconnect. Keep Boite open.',
      lan: 'Check that you are both on the same local network.',
      funnel: 'Check your internet connection and ask the other person to check Funnel.',
      tailscale: 'Check that Tailscale is connected and the other machine is still shared with you.',
      private: 'Direct messages',
      agents: 'Agent conversations',
      requests: 'Requests',
      projects: 'Projects',
      settings: 'Details',
      you: 'You',
      empty: 'Start a conversation with {name}',
      personal: 'Only the two of you can read these messages. No agent is involved.',
      placeholder: 'Message {name}',
      reply: 'Write to {thread} as yourself',
      send: 'Send',
      unavailable: 'Update both Boites to exchange direct messages.',
      offline: 'Queued messages will go out when you are both online.',
      earlier: 'Earlier messages',
      stop: 'Cancel sending',
      tooLate: 'Too late to cancel: this message already left.',
      withdraw: 'Cancel request',
      unread: '{count} unread',
      ending: 'End conversation',
      operator: {
        shared: 'Your Operator and {name}\'s can read this conversation at any time.',
        sharedLegacy: 'Only you two can read messages marked Private.',
        emptyShared: 'Type @Operator to bring {name}\'s Operator into the conversation.',
        unavailable: '{name} has no Operator available. You can still chat with them.',
        fallback: 'New messages are private. Both Operators can still read earlier shared messages.',
        mine: 'Your Operator',
        theirs: '{name}\'s Operator',
        private: 'Private',
        privateTip: 'Only the two of you can read this message.',
        called: '@Operator',
        call: 'Operator',
        callTip: 'Ask {name}\'s Operator. It reads this conversation and answers here.',
        uncall: 'Don\'t ask the Operator',
        ask: 'Ask {name}\'s Operator',
        calling: '{name}\'s Operator will answer this message',
        reply: 'Reply',
        replyTip: 'Reply to {name}\'s Operator',
        waiting: 'Delivered, waiting for the Operator'
      },
      close: 'Close details',
      review: 'Review',
      requestsWaiting: '{count} waiting for your answer',
      status: {
        pending: 'Waiting for connection',
        inboxFull: 'Their inbox is full',
        sending: 'Sending',
        delivered: 'Delivered',
        rejected: 'Refused',
        cancelled: 'Cancelled',
        queued: 'Queued',
        received: 'Received',
        expired: 'Expired',
        uncertain: 'Delivery unconfirmed'
      }
    },
    heading: 'Contacts',
    intro: 'Chat with someone, put two agents in touch or share a project.',
    tip: 'A contact never sees your other projects, your machines or your other contacts.',
    loadFailed: 'Could not read the contacts.',
    linkInvalid: 'This link is not a contact invitation, or it was cut. Ask the other owner to copy it again, whole, and paste it here.',
    linkExpired: 'This invitation expired. Ask the other owner for a new one.',
    retry: 'Retry',
    stale: 'This machine is disconnected: what shows may be out of date.',
    /** The column's button and its empty row. */
    add: 'Add a contact',
    /** The title bar's button that folds the column on the right. */
    rail: { show: 'Show contacts beside the conversations', hide: 'Hide contacts beside the conversations', home: 'Contacts home' },
    waiting: '{count} waiting',
    link: { connected: 'Connected', connecting: 'Connecting', offline: 'Offline' },
    lastSeen: 'Seen {time}',
    rename: 'Rename {name}',
    nameLabel: 'Contact name',
    trusted: 'Trusted',
    trustedTip: 'The Operator acts on its requests without asking you: it puts its agents in touch with the right conversation, or starts one. Opening a project always asks you. Its messages reach your agents without waiting for you. Reading conversations is never granted that way.',
    youShare: 'You share with {name}',
    theyShare: '{name} shares with you',
    nothingOpen: 'Nothing yet',
    openProject: 'Share a project',
    openTo: 'Share a project with {name}',
    noProject: 'Every project is already shared',
    read: 'Read',
    readTip: 'Its agents may read this project\'s conversations, not only write to its conversations. Off by default.',
    readLabel: 'Let {name} read {project}',
    closeProject: 'Stop sharing {project}',
    closeTitle: 'Stop sharing {project} with {name}?',
    closeBody: 'Its letters waiting for this project are rejected and its conversations leave {name}\'s directory.',
    closeConfirm: 'Stop sharing',
    about: 'This contact',
    words: 'Check words',
    wordsTip: 'Both owners see the same eight words. If the other owner reads different ones, someone sits between you: remove the contact.',
    role: { host: 'It dials your machine', guest: 'You dial its machine' },
    /** The address your machine dials a contact it joined, changed by hand once its Boite moved. */
    address: 'Address',
    addressTip: 'Where your machine reaches this contact. If its owner moved Boite to another machine or renamed it, enter the address they give you: the link reconnects there.',
    addressEdit: 'Change the address',
    added: 'Added {time}',
    remove: 'Remove',
    removeHint: 'Stops sharing every project and closes the link.',
    removeTitle: 'Remove {name}?',
    removeBody: 'This deletes your copy of the direct messages. Every project you share with it closes, letters waiting both ways are rejected and the link closes. The Tailscale share stays until you remove it in the admin console.',
    requests: {
      /** The same ask received more than once, merged into one Activity row: how many times, then the reason the
          copies get once one is accepted. */
      sentTimes: 'Sent {count} times',
      duplicate: 'Same request as one already accepted',
      title: 'Requests',
      review: 'Review the contact request',
      asks: '{contact} asks for a project',
      /** A merged ask's sub-row: the contact's thread it came from, then where it arrived and when. */
      from: '{thread} in {project}',
      /** A merged ask's copies folded into one line under its text: how many times, then where each arrived (among
          several machines) and when. Its Accept and Refuse settle every copy. */
      copies: 'Sent {count} times: {list}',
      asked: 'You asked {contact}',
      remote: 'Git remote',
      accept: 'Accept',
      /** Accept's tooltip, naming the project it shares; the row's menu picks another. */
      acceptInto: 'Accept: share {project}',
      acceptOther: 'Accept into another project',
      /** The row's menu: another project, or Refuse. */
      actions: 'More actions',
      /** Accept on a request for a thread the Operator settles: no project is shared. */
      approveTip: 'The Operator picks which of your conversations to put it in touch with. No project is shared.',
      refuse: 'Refuse',
      reason: 'Reason',
      reasonPlaceholder: 'Why, in a sentence the asking agent reads',
      send: 'Send',
      cancel: 'Cancel',
      decided: 'Decided ({count})',
      accepted: 'Shared {project}',
      refused: 'Refused',
      cancelled: 'Cancelled',
      by: { owner: 'Owner', match: 'Match', concierge: 'Concierge', bot: 'Operator' },
      byTip: { owner: 'Decided by the owner.', match: 'Its git remote matched exactly one project.', concierge: 'Decided by the concierge agent for a trusted contact.', bot: 'Decided by the Operator, Boite\'s built-in mochi.' },
      /** Where a pending request stands: with the Operator, or waiting on the owner's answer to its card. */
      stage: { bot: 'With the Operator', owner: 'Waiting for you', host: 'On its way to the Mochis machine' },
      /** What the Operator will do once the owner accepts a request of a contact not trusted. */
      plan: { connect: 'The Operator picks {thread}', connectIn: 'The Operator picks {thread}, in {project}', start: 'The Operator starts a new conversation in {project}', acceptTip: 'Does what the Operator picked. No project is shared.' },
      /** The arrow beside Accept: the owner picks the thread themselves. */
      pick: { label: 'Pick the conversation yourself', search: 'Search conversations and mochis', empty: 'No conversation here yet', none: 'No conversation matches "{query}"' },
      /** A request the Operator accepted by putting two threads in touch. */
      inTouch: 'In touch with {thread}'
    },
    /** The Contacts mochi's card: the threads it put in touch and what it flagged. */
    bot: {
      tip: 'The built-in mochi finds the right conversation when a request has no clear destination. It also holds letters that look dangerous.',
      open: 'Open',
      openTip: 'Open {name}\'s conversation',
      none: 'No conversation works with a contact yet.',
      relations: 'In touch',
      relationsTip: 'A conversation here and a contact\'s conversation the Operator put in touch. They write to each other; no project is opened.',
      end: 'End',
      endLabel: 'End the relation between {thread} and {contact}',
      endTitle: 'End this relation?',
      endBody: '{thread} and {contact}\'s {remote} stop writing to each other. Both sides forget it.',
      flags: 'Flags',
      flagsTip: 'A contact\'s letter or action that looked dangerous. The Operator decides; a flagged letter waits until it does.',
      openFlags: '{count} open',
      kind: { secret: 'Secret', destructive: 'Destructive', injection: 'Injection', boundary: 'Boundary', review: 'Review' }
    },
    /** Mail a contact sent outside a shared project, held until the owner delivers it to the agent it was written to. */
    mail: {
      title: 'Messages',
      tip: 'Sent outside a shared project: no agent reads it until you deliver it. A trusted contact\'s messages reach your agents directly.',
      writes: '{contact} writes to {thread}',
      from: 'Sent from: {thread}',
      until: 'Waits until {time}',
      deliver: 'Deliver',
      deliverTip: 'The agent of {thread} reads it as written.',
      refuse: 'Refuse',
      refuseTip: 'The sender reads that you refused it.',
      details: 'Details'
    },
    invite: {
      title: 'Invite someone',
      tip: 'A one-time link, valid 24 hours. Whoever holds it can join, so send it like a password.',
      pick: 'Copies a link. Where is the person?',
      /** Already reaches this machine on Tailscale: the link goes alone. */
      tailnet: 'Already on my Tailscale',
      tailnetTip: 'On your tailnet, or this machine is already shared with them: the link alone, no share.',
      /** On their own tailscale.com tailnet: the link also shares this machine through Tailscale. */
      create: 'On another Tailscale',
      createTip: 'On their own tailscale.com tailnet: the link also shares this machine with them.',
      /** Headscale, another network or no Tailscale: the link reaches this machine through Tailscale Funnel. */
      internet: 'Elsewhere',
      internetTip: 'Headscale, another network or no Tailscale: the link reaches this machine over the internet through Tailscale Funnel, on Boite\'s contact routes only.',
      internetOld: 'This Boite is too old to invite someone on another network: update it first.',
      /** An invitation refused because this machine is on no tailnet, or has no Tailscale at all. */
      noTailnet: 'This machine is not on a Tailscale network. Connect it to Tailscale, then invite again.',
      noTailscale: 'Tailscale is not installed on this machine. Install it and connect, then invite again.',
      noName: 'Tailscale gave this machine no name. Turn MagicDNS on for your tailnet, then invite again.',
      /** Under the buttons when this machine's tailnet is not a tailscale.com one. */
      selfHosted: 'Your tailnet is not on tailscale.com, so it can neither share this machine nor open Funnel. For someone on another network, they invite you.',
      link: 'Invitation link',
      copy: 'Copy',
      copied: 'Link copied',
      expires: 'Works once, until {time}',
      shared: 'Tailscale share created',
      noShare: 'No share: for someone already on your Tailscale',
      funnel: 'Reachable over the internet through Tailscale Funnel while a contact or an invitation needs it',
      /** Under a link for another network: whether a request from the internet reaches this machine yet. */
      reach: {
        checking: 'Checking that the internet reaches this machine…',
        ready: 'The internet reaches this machine: the link is ready to send',
        unknown: 'Public DNS did not answer this machine, so Boite cannot tell yet whether the internet reaches it',
        wait: 'Wait before sending the link.',
        unpublished: 'Tailscale has not put this machine\'s address on the internet yet, which usually takes a few minutes. Boite checks every 30 seconds and turns Funnel off and on again after 10 minutes.',
        repaired: 'Boite turned Funnel off and on again so that Tailscale publishes this machine\'s address, and is checking again…',
        stillUnpublished: 'Tailscale still has not put this machine\'s address on the internet, even after Funnel was turned off and on again. Restart Tailscale on this machine, then make a new invitation.',
        unreachable: 'This machine\'s address is on the internet, but requests do not reach Boite. Check that Tailscale is running here.',
        moved: 'Funnel moved to another port since this link was made, so it no longer reaches this machine. Make a new invitation.'
      },
      manual: 'Share this machine by hand',
      openConsole: 'Tailscale admin console',
      /** How many links sent from this machine can still join it. */
      open: 'Open invitations: {count}',
      cancel: 'Cancel them',
      cancelTip: 'Every link not used yet stops working, a leaked one included. Contacts already joined stay. A Tailscale share a link carried stays too: remove it in the Tailscale admin console.'
    },
    join: {
      title: 'Join a contact',
      tip: 'Paste the link another owner sent you.',
      label: 'Invitation link',
      placeholder: 'boite://contact#',
      submit: 'Join',
      joining: 'Joining',
      /** The inviter's Funnel address is not in public DNS yet: the same join goes again. */
      waiting: 'The inviter\'s address is not on the internet yet. Boite joins again every 30 seconds until {time}.',
      stop: 'Stop',
      acceptShare: 'Accept the Tailscale share',
      acceptShareTip: 'This invitation shares the other machine through Tailscale. Without an API key here, accept the share in your browser first, then join.',
      compare: 'Compare with {name}',
      compareTip: 'Read these eight words to each other, on a call or in person. The same words on both screens mean nobody sat between you.',
      done: 'Done'
    },
    tailscale: {
      title: 'Tailscale',
      tip: 'Tailscale carries the link between owners, each on their own tailnet. With an API key, invitations share this machine themselves and the policy is read.',
      configure: 'Configure',
      noTailnet: 'Not on a tailnet',
      key: 'API key',
      keyStored: 'Stored',
      keyMissing: 'None',
      keyPlaceholder: 'tskey-api-',
      keyTip: 'Kept by the core and never shown again. It creates and accepts machine shares and reads the policy.',
      save: 'Save',
      clear: 'Clear',
      policy: 'Policy',
      policyIs: 'Policy: {state}',
      state: { restricted: 'Restricted', open: 'Open', unknown: 'Unknown' },
      stateTip: {
        restricted: 'Shared users reach only Boite\'s port on this machine.',
        open: 'A shared user may reach other ports of this machine. Add these lines to the tailnet policy.',
        /** `unknown` without a stored key. */
        noKey: 'No API key yet: store one above and Boite reads the policy with it.',
        /** `unknown` with a stored key: the key did not read it. */
        unread: 'The stored key could not read the policy. Check in the admin console that the key is valid and may read the policy file, or that this machine is on the tailnet.'
      },
      copy: 'Copy the lines',
      copied: 'Copied'
    },
    settings: {
      title: 'Settings',
      minTier: 'Weakest model allowed',
      minTierTip: 'An agent on a weaker model cannot write to a contact or ask one, and a contact\'s letter from one is refused. Frontier: Opus, Fable, GPT-6 class. Mid: Sonnet, high Flash. Small: Haiku, Lite, open models. An unknown model counts as mid.',
      tiers: { frontier: 'Frontier', mid: 'Mid', small: 'Small' }
    }
  }
} as const;
