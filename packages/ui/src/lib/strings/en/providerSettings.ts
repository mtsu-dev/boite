export const strings = {
  providerSettings: {
    heading: 'Providers',
    intro: 'An agent is the AI program that works in your conversations, such as Claude Code or Codex; each provider here brings one. An agent already signed in on this computer is picked up on its own.',
    step: {
      installing: 'Installing',
      install: 'Not installed',
      repair: 'Installed files are missing',
      manual: 'Not installed',
      'signing-in': 'Signing in',
      'sign-in': 'Not signed in',
      external: 'Not signed in',
      gateway: 'Needs Douane',
      ready: 'Ready'
    },
    accountsCount: '{count} accounts',
    freeModels: 'free models',
    freeHint: '{provider} answers on its free models with no account. Sign in to use a plan or a key of yours.',
    thenSignIn: 'Sign-in starts when the download finishes.',
    manualHint: '{provider} comes with its own installer. Run it, then come back: Boite finds it on its own.',
    externalHint: '{provider} signs in from its own app. Sign in there, then check again.',
    /** A provider that runs only behind a gateway, with none turned on: the button leads to the gateway's card on this page. */
    gatewayAction: 'Set up Douane',
    gatewayHint: '{provider} has no sign-in of its own: every request goes through Douane, which serves its one model from the OpenCode Go subscription.',
    /** One line under a provider still to set up: what it asks of you before it answers. */
    needs: {
      claude: 'Needs a Claude plan or an Anthropic API key.',
      codex: 'Needs a ChatGPT plan or an OpenAI API key.',
      opencode: 'Runs free models with no account. A sign-in or a key adds more.',
      'opencode-v2': 'Runs free models with no account. A sign-in or a key adds more.',
      muse: 'Needs a sign-in, started from Boite.',
      antigravity: 'Needs a Google account.',
      grok: 'Needs an xAI sign-in, started from Boite.',
      hermes: 'Needs a model and its key, entered in Boite.',
      vibe: 'Needs a Mistral sign-in in a browser, or a Vibe key.',
      pi: 'Needs a sign-in or a key, chosen with /login in Boite\'s terminal.',
      dsh: 'Needs an OpenCode Go plan in Douane.',
      echo: 'Needs nothing: it repeats your message, to try Boite.'
    } as Record<string, string>,
    setup: 'Install guide',
    refresh: 'Check again',
    details: 'Details',
    isolated: 'Boite account',
    default: 'Your command-line login',
    reconnect: 'Sign in again',
    check: 'Check connection',
    connectionOk: 'Connected',
    checking: 'Checking connection',
    accountName: 'Account name',
    revealEmail: 'Reveal email',
    deviceHint: 'Enter this code on the sign-in page. Boite waits for you to finish.',
    addAccount: 'Add another account',
    useCli: 'Use my command-line login',
    executable: 'Runs from',
    accounts: 'Accounts',
    installation: 'Installation',
    managedCopy: "Boite's copy",
    addHeading: 'Add an agent',
    offHeading: 'Turned off',
    off: 'Turned off',
    experimental: 'Experimental',
    obsolete: 'Obsolete',
    replacedBy: 'Replaced by {name}',
    /** The switch's accessible name: `{provider}` is the provider's own name. */
    enable: 'Use {provider}',
    enableHint: 'Off, Boite starts nothing of this provider and no list offers it. Its accounts and conversations are kept.',
    /** Beside the switch of an agent turned on but not installed yet. */
    offeredOnceInstalled: 'Offered once installed',
    /** A thread whose provider is off: the owner's composer chip and the sentence behind it. */
    turnOn: 'Turn on',
    threadOff: '{provider} is turned off. Turn it on, or pick another model, to continue this conversation.',
    /** The same chip where nobody here may turn it on (a paired device, the admin policy). */
    threadOffLocked: '{provider} is turned off on this machine. Pick another model to continue this conversation.',
    defaultModel: 'Default model',
    checkUpdates: 'Check for updates',
    updating: 'Updating'
  }
} as const;
