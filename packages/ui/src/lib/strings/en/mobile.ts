export const strings = {
  mobile: {
    clearSearch: 'Clear search',
    /** A narrow phone row's branch mark, which unfolds the branch's name under the row. */
    showBranch: 'Show branch {branch}', hideBranch: 'Hide branch {branch}',
    /** Recent's filter: the conversations whose agent or sub-agents are still at work. */
    atWork: '{count} at work', atWorkFilter: 'Show only the conversations at work',
    draftTitle: 'What would you like to do?', draftHint: 'Start a task, ask a question, or pick up your work.',
    pairTitle: 'Your Boite, on your phone',
    pairBody: 'On any of your machines, open Settings, Machines and updates, Add a device, then scan its QR code here.',
    pairInstalled: 'Just installed Boite? Add it here too: the iPhone app keeps its connection separately from the browser.',
    pairPrivacy: 'The QR code works once and expires within minutes. This phone then reaches every machine of the group.',
    scanInApp: 'Use the Scan button here rather than the Camera app: the camera opens the link in Safari, which keeps a connection of its own.',
    pairingRequired: 'Add this app to your group',
    offlineTitle: 'Waiting for your computer',
    offlineBody: 'Keep Boite running on your computer and check your connection. If you use Tailscale, keep it connected on both devices.',
    troubleshoot: 'Troubleshoot', troubleshootSteps: 'Connection checks',
    checkNearby: 'Nearby devices',
    checkNearbyHint: 'In Android settings: Apps, then your browser or the Boite app, whichever opens Boite, Permissions, Nearby devices if listed, Allow.',
    checkReach: 'Reach {host}', checkOpen: 'Open',
    checkReachHint: 'Open it in a browser tab. If the page does not load, this phone cannot reach the machine: check Tailscale, the VPN or the Wi-Fi.',
    emptyTitle: 'Start a conversation',
    emptyBody: 'Send a task to an agent. Your conversations will appear here.',
    emptyActivity: 'All caught up',
    /** Activity's head when only updates are left: nothing waits on the user. */
    nothingNeedsYou: 'Nothing needs you',
    computer: 'Connected computer',
    pairAgain: 'Add again',
    settingsPhone: 'Notifications',
    /** Settings' arrow on a phone: back to the place it was opened from. */
    settingsLeave: 'Back',
    /** Contacts' arrow on a phone: back to the list it was opened from. */
    contactsLeave: 'Back',
    settingsBack: 'Back to settings',
    /** Activity's second line: why the thread is listed. `updates` heads what the user reads, under what needs them. */
    feed: { needs: 'Needs you', run: 'Wants to run:', helperAsks: '{title} needs you', updates: 'Done by their agent', markAllRead: 'Mark news as read', verb: { answer: 'Answer', review: 'Review', deny: 'Deny', skip: 'Skip' } },
    navigation: 'Navigation', activity: 'Activity',
    /** The bottom bar's quotas place, and what its dot says once an account runs low or out. */
    limits: 'Limits', limitsLow: 'An account runs low', limitsOut: 'An account is out',
    waitingElsewhere: '{count} waiting for you',
    search: 'Find a conversation', noThreads: 'No matching conversations.'
  }
} as const;
