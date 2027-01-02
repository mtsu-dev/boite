export const strings = {

  /** The guided connection: from "nothing works yet" to a composer on a signed-in agent. */
  connect: {
    button: 'Connect an agent',
    title: 'Connect an agent',
    intro: 'An agent is the AI program that works in your conversations, such as Claude Code or Codex. Pick the one of a subscription you already have: Boite installs what it needs and opens its sign-in page.',
    more: 'Other agents',
    plan: {
      antigravity: "Personal Google account or Gemini Enterprise",
      claude: 'Uses a Claude Pro or Max plan',
      codex: 'Uses a ChatGPT plan',
      opencode: 'Free models, no account needed',
      'opencode-v2': 'Free models, no account needed',
      dsh: 'Uses the DeepSeek models of your Douane'
    },
    otherPlan: 'Uses your {provider} account',
    install: 'Install {provider}',
    repair: 'Repair {provider}',
    installNote: 'Download size: {size}.',
    signIn: 'Sign in to {provider}',
    signInNote: 'Your browser opens the sign-in page. Come back here once it says you are connected.',
    manual: '{provider} installs with its own installer. Run it, then check again here.',
    manualOpen: 'Open the installer page',
    external: '{provider} signs in from its own window. Sign in there, then check again.',
    /** A provider that runs only behind Douane, which is off or not set up. */
    gateway: '{provider} runs only through Douane. Turn Douane on in Providers, then come back.',
    gatewayOpen: 'Set up Douane',
    checkAgain: 'Check again',
    stillMissing: 'Boite still does not find {provider} on this machine.',
    stillSignedOut: 'Boite still finds no signed-in account for {provider}.',
    gatewayPending: 'Boite hasn\'t found an account for {name} yet. Check again to refresh the account list.',
    ready: '{provider} is connected.',
    readyFree: '{provider} is ready on its free models. No account needed.',
    signInMore: 'Sign in for more models',
    use: 'Use {provider}',
    back: 'Back',
    device: 'No agent is connected on the computer running Boite yet. Connect one from that computer.',
    reconnect: 'Sign in again',
    signedOut: '{provider} is signed out'
  }
} as const;
