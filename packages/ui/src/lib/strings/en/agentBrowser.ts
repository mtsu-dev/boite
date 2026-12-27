export const strings = {
  /** The browser the thread's agent drives on the machine that runs it, watched from any client. */
  agentBrowser: {
    openPage: 'Open page',
    background: 'Boite browser in the background',
    cookies: 'Cookies: {name}',
    changeCookies: 'Change cookies and reload',
    pageLoading: 'Page loading',
    pageError: 'Page returned HTTP {status}',
    scriptsFailed: 'Failed scripts: {count}',
    cover: 'This agent controls a browser on {machine}', coverHint: 'Nothing streams to this device until you show it.',
    show: 'Show', hide: 'Hide', hideHint: 'Stop watching and cover the view again',
    none: 'The agent has no browser open', noneHint: 'It appears here when the agent opens a page.',
    unavailable: 'No agent browser on {machine}', tabs: 'The agent\'s tabs', untitled: 'Untitled page',
    newTab: 'New tab', closeTab: 'Close {name}', newTabHint: 'Open a page in this conversation\'s browser on {machine}. The agent sees it and can use it.',
    tabLimit: 'A conversation has at most {count} browser tabs. Close one to open another.',
    passkeyWaits: 'The page waits for a passkey',
    passkeySignIn: '{site} asks to sign in with a passkey', passkeyCreate: '{site} wants to make a passkey', passkeyFor: 'For {name}',
    passkeySignInHint: 'The agent can sign in with a passkey from your vault. Cancel refuses it, and the site offers another way.',
    passkeyCreateHint: 'The agent can let the site make it and keep it in your vault. Cancel refuses it, and the site offers another way.',
    passkeyLeft: 'Refused in {seconds} s without an answer'
  }
} as const;
