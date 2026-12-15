export const strings = {

  /** The guided invitation under Invite someone (`components/home/AddContact.svelte`): where the person is, who invites whom, and an explicit yes before a share or Funnel. */
  contactInvite: {
    start: 'Invite',
    startTip: 'Makes a one-time link. Boite asks where the person is first, and shares or publishes nothing without your yes.',
    where: 'Where is the person?',
    recommended: 'Recommended',
    tailnet: 'Already on my Tailscale',
    tailnetDetail: 'Private: the link alone. Nothing is shared or published.',
    lan: 'On the same Wi-Fi or wired network',
    lanDetail: 'Private, without Tailscale: the link reaches this machine on this local network only, encrypted. You both need this version of Boite and stay on that network to talk.',
    other: 'Elsewhere',
    otherDetail: 'On another tailnet, or without Tailscale.',
    noTailnet: 'This machine is not on Tailscale.',
    /** Why this machine cannot make a local network invitation now, from `ContactLanState.blocked`. */
    lanBlocked: {
      policy: 'Your administrator keeps this machine off the local network.',
      bound: 'This Boite answers only on the address it was started on.',
      firewall: 'Windows keeps the local network closed to Boite: allow Boite on private networks, or mark this network as private in Windows settings.',
      none: 'This machine is on no home or office network (Wi-Fi or Ethernet) now.'
    },
    lanOld: 'This Boite is too old to invite someone on the local network: update it first.',
    who: 'Who has Tailscale?',
    back: 'Back',
    both: 'We both do',
    bothDetail: 'They have their own tailscale.com tailnet.',
    me: 'Only me',
    meDetail: 'They have no Tailscale.',
    them: 'Only them',
    themDetail: 'This machine has no Tailscale, or its tailnet is not on tailscale.com.',
    neither: 'Neither of you has Tailscale: invite them on the same Wi-Fi or wired network, or install Tailscale on one machine first.',
    /** Beside `neither` when this machine has no Tailscale. */
    download: 'Download Tailscale',
    shareOptIn: 'Share this machine with their tailnet through Tailscale. Which of its ports they can reach depends on your tailnet policy; you can remove the share in the Tailscale admin console at any time.',
    shareMake: 'Share and copy the link',
    funnelOptIn: 'Publish Boite\'s contact routes on the internet with Tailscale Funnel. Nothing else of this machine is published, and Boite turns Funnel off once no contact or invitation needs it.',
    funnelMake: 'Publish and copy the link',
    theyInvite: 'They invite you: ask them to choose Invite, then Elsewhere, then Only me, and paste the link they send under Join a contact.',
    /** Under a local network link. */
    lanMade: 'Reachable on this local network only, while this invitation or a contact from it needs it'
  }
} as const;
