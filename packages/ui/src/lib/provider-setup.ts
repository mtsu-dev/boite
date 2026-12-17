import { providerEnabled, subscriptionProxyOnly, type Account, type ProviderInstallState, type ProviderSummary } from '@boite/contracts';

/**
 * Where one provider stands for a user who only wants it to work. The Providers
 * page draws one row per provider and each row has exactly one of these, so it
 * never offers two next steps at once.
 *
 * - `installing`: Boite is downloading the agent.
 * - `install`: the agent is missing and Boite can download it.
 * - `repair`: the managed files are recorded as installed yet nothing resolves.
 * - `manual`: the agent is missing and only its own installer can put it there.
 * - `signing-in`: a login Boite started is running.
 * - `sign-in`: the agent is there, no account is logged in, Boite can log one in.
 * - `external`: same, but the agent only logs in from its own interface.
 * - `gateway`: the agent runs only behind a gateway (DeepSeek Harness behind
 *   Douane) and none serves it: turning that gateway on is the step.
 * - `ready`: at least one account is logged in, or the agent runs its free
 *   models with no login (`signInOptional`) on an account not signed out.
 */
export type SetupStep =
  | 'installing'
  | 'install'
  | 'repair'
  | 'manual'
  | 'signing-in'
  | 'sign-in'
  | 'external'
  | 'gateway'
  | 'ready';

/**
 * Agents Boite cannot download: their own installer is one click away, from
 * the Providers row and from the Connect dialog alike.
 */
export const SETUP_URLS: Readonly<Record<string, string>> = {
  claude: 'https://code.claude.com/docs/en/setup',
  codex: 'https://developers.openai.com/codex/cli',
  dsh: 'https://www.npmjs.com/package/@deepseek-ai/dsh',
  opencode: 'https://opencode.ai/docs/',
  'opencode-v2': 'https://opencode.ai/v2/docs/',
  grok: 'https://grok.com/build',
  hermes: 'https://hermes-agent.nousresearch.com/docs/getting-started/installation',
  muse: 'https://developer.meta.com/ai/products/muse-code/',
  pi: 'https://github.com/earendil-works/pi',
  vibe: 'https://github.com/mistralai/mistral-vibe#installation'
};

/** The Providers card of the subscription gateway, as `showSettings('accounts', GATEWAY_SECTION)` names it. */
export const GATEWAY_SECTION = 'subscription-proxy';

function installRunning(install: ProviderInstallState | null): boolean {
  return install !== null && install.state !== 'absent' && install.state !== 'installed' && install.state !== 'failed';
}

export function setupStep(
  provider: ProviderSummary,
  install: ProviderInstallState | null,
  accounts: Account[],
  loggingIn: (accountId: string) => boolean
): SetupStep {
  if (installRunning(install)) return 'installing';
  if (!provider.available) {
    if (install === null) return 'manual';
    return install.state === 'installed' ? 'repair' : 'install';
  }
  if (accounts.some((account) => loggingIn(account.id))) return 'signing-in';
  if (accounts.some((account) => account.status === 'ok') || freeOnly(provider, accounts)) return 'ready';
  if (subscriptionProxyOnly(provider)) return 'gateway';
  return provider.login ? 'sign-in' : 'external';
}

/**
 * True when the provider runs on its free models alone: no account is signed
 * in, yet the agent needs no login and one account is not signed out. A
 * sign-in is then an extra the row still offers, never a step before use.
 */
export function freeOnly(provider: ProviderSummary, accounts: Account[]): boolean {
  return provider.signInOptional === true
    && !accounts.some((account) => account.status === 'ok')
    && accounts.some((account) => account.status !== 'unauthenticated');
}

/** A provider something can run on right now: it is turned on, its agent is there and an account is signed in, or needs none. */
export function connected(provider: ProviderSummary, accounts: Account[]): boolean {
  const own = accounts.filter((account) => account.providerId === provider.id);
  return providerEnabled(provider) && provider.available && (own.some((account) => account.status === 'ok') || freeOnly(provider, own));
}

/** Offer maintained providers first, keeping the listed order within each group. */
export function preferCurrentProviders(providers: readonly ProviderSummary[]): ProviderSummary[] {
  return [...providers.filter((provider) => !provider.deprecated), ...providers.filter((provider) => provider.deprecated)];
}

/** The account a sign-in from the row lands on: one Boite already made and nobody is logged into. */
export function signInTarget(accounts: Account[]): Account | null {
  return accounts.find((account) => account.isolationDir !== null && account.status !== 'ok') ?? null;
}

/** "Claude", then "Claude 2": a label the user never has to type. */
export function nextAccountLabel(provider: ProviderSummary, accounts: Account[]): string {
  const taken = new Set(accounts.map((account) => account.label));
  if (!taken.has(provider.name)) return provider.name;
  let index = 2;
  while (taken.has(`${provider.name} ${index}`)) index += 1;
  return `${provider.name} ${index}`;
}
