import { providerOffFailure } from './policy.ts';
import { chmodSync, existsSync, lstatSync, mkdirSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { effectiveCompaction } from '@boite/contracts';
import type { Account, AccountId, ProviderDescriptor, ProviderId, RpcEvents, TerminalState, ThreadSummary } from '@boite/contracts';
import type { Core } from './core.ts';
import { newId } from './ids.ts';
import { stripAnsi } from './ansi.ts';
import { invalidParams, messageOf, notFound, refused } from './errors.ts';
import { abortable } from './abortable.ts';
import { runAcpLogin, type AcpLoginRun } from './drivers/acp/login.ts';
import { antigravityCertificates } from './drivers/antigravity.ts';
import { loginFolders, publishLoginCatalog } from './account-login.ts';
import { AccountOperations } from './account-operations.ts';
import { openCodeBackgroundCompaction } from './providers/opencode.ts';
import { activeSubscriptionProxy, subscriptionProxyEnv } from './subscription-proxy.ts';
import { agentEnv, hostAgentsEnabled, profileFor, resolveLaunch } from './providers/resolve.ts';
import { sqliteHasRows } from './providers/sqlite-login.ts';
import { providerLoginHome, providerSessionFiles } from './providers/session-paths.ts';
import { browserNoopPath, browserNoopScript, currentOs, homePath } from './paths.ts';
import { shareKeys, shareProfile, unshareProfile, type ShareProblem } from './profile-share.ts';
import type { SpawnedPipedProcess } from './procs.ts';
import { logAccountStatus, logLoginState } from './account-log.ts';
import { announceAccount, dropLoginRevision, noteLogin, noteSignIn, shownAccount } from './account-login-revision.ts';
import { announcedCallback, loopbackCallback } from './login-callback.ts';

/** The thread a login process is traced under. It is a name, never a real thread. */
function loginThreadId(accountId: AccountId): string {
  return `login:${accountId}`;
}

/**
 * The directory `accounts.add` made for this account under the data
 * directory, real and not a link; null for the default account and for any
 * other path. Only such a directory is Boite's to delete from.
 */
export function ownIsolationDir(dataDir: string, account: Pick<Account, 'id' | 'isolationDir'>): string | null {
  const directory = account.isolationDir;
  if (directory === null) return null;
  const own = resolve(dataDir, 'accounts', account.id);
  if (resolve(directory) !== own) return null;
  if (existsSync(own) && lstatSync(own).isSymbolicLink()) return null;
  return own;
}

const URL_IN_OUTPUT = /https:\/\/\S+/;
/** What a sign-in link carries and a terms or privacy page does not. */
const SIGN_IN_LINK = /oauth|authorize|redirect_uri|client_id|user_code|\/device|\/login|\/auth/i;

/** How long the one GET on a pasted redirect URL waits before it is called failed. */
const CALLBACK_TIMEOUT_MS = 10_000;

interface LoginRun {
  cancelled?: boolean;
  /** Ends a wait the login has not started its program from (a reload under way). */
  stop?: AbortController;
  done: Promise<void>;
  /** The CLI form: a piped process whose stdin takes a pasted code. */
  spawned: SpawnedPipedProcess | null;
  /** The ACP form: one `authenticate` call over the agent's own stdio. */
  acp: AcpLoginRun | null;
  /** The first https link the agent printed, carried by every later event. */
  url: string | null;
  /** The last line printed, what the exit event carries. */
  lastLine: string;
}

/**
 * An account of its own needs something that points the agent at its
 * directory: an isolation variable, or a login Boite runs there. A provider
 * with neither would take the directory and then read the user's own login
 * anyway, so the second account would be the first one under another name.
 */
function refuseUnisolable(provider: ProviderDescriptor): void {
  const profile = profileFor(provider);
  if (profile === undefined) return;
  if (Object.keys(profile.isolation).length > 0 || provider.login !== undefined) return;
  throw refused(
    `${provider.name} has no variable that moves its login and no login command Boite can run, so an account of its own would still use your own login: use the default account`,
    { providerId: provider.id, field: `profiles.${currentOs()}.isolation`, expected: 'an isolation variable or a login block' },
  );
}

export class AccountStore {
  readonly #core: Core;

  readonly #checks = new Map<AccountId, Promise<Account>>();
  readonly #logins = new Map<AccountId, LoginRun>();
  readonly #removing = new Set<AccountId>();
  /** Sign-in refusals recorded by this core, per account (`refusalsRecorded`). */
  readonly #refusals = new Map<AccountId, number>();
  /** The share problems last logged per account, so a spawn repeats a warning only when it changed. */
  readonly #shareLog = new Map<AccountId, string>();

  /** Checks, discovery, quota reads and resets: what removal stops and waits for. */
  readonly operations: AccountOperations;

  constructor(core: Core) {
    this.#core = core; this.operations = new AccountOperations(core); }

  list(): Account[] {
    return this.#core.journal.listAccounts();
  }

  require(accountId: AccountId): Account {
    const account = this.#core.journal.getAccount(accountId);
    if (account === null) throw notFound(`unknown account ${accountId}`, { accountId });
    if (this.#removing.has(accountId)) throw refused('this account is being removed', { accountId });
    return account;
  }

  /** The top-level conversations that name this account: what removing it leaves without one. */
  threadCount(accountId: AccountId): number {
    this.require(accountId);
    const row = this.#core.journal.db.query('SELECT COUNT(*) AS count FROM threads WHERE account_id = ? AND parent_thread_id IS NULL').get(accountId) as { count: number };
    return row.count;
  }

  add(params: { providerId: ProviderId; label: string; useDefaultLocation?: boolean }): Account {
    const { account, provider } = this.#store(params);
    this.prepare(account, provider);
    return this.check(account.id, true);
  }

  /** Writes the account, and nothing else: no client hears of it, and its directory is the only file it leaves. */
  #store(params: { providerId: ProviderId; label: string; useDefaultLocation?: boolean }): { account: Account; provider: ProviderDescriptor } {
    const provider = this.#core.providers.require(params.providerId);
    const id = newId('acc_');
    // A provider that is always isolated has no default location to fall back
    // on: its own login belongs to the user's IDE and is never Boite's to use.
    const useDefault = params.useDefaultLocation === true && provider.isolation?.alwaysIsolated !== true;
    if (!useDefault) refuseUnisolable(provider);
    let isolationDir: string | null = null;
    if (!useDefault) {
      isolationDir = join(this.#core.dataDir, 'accounts', id);
      mkdirSync(isolationDir, { recursive: true });
    }
    const account: Account = {
      id,
      providerId: provider.id,
      label: params.label.length > 0 ? params.label : 'Account',
      isolationDir,
      status: 'unknown',
      identity: null,
      createdAt: Date.now(),
    };
    try {
      this.#core.journal.append({ type: 'account.added', threadId: null, version: 1, payload: account }, () => {
        this.#core.journal.putAccount(account);
        if (useDefault) this.#core.journal.deleteSetting(`account-default-removed:${provider.id}`);
      });
    } catch (error) {
      if (isolationDir !== null) rmSync(isolationDir, { recursive: true, force: true });
      throw error;
    }
    return { account, provider };
  }

  async remove(accountId: AccountId): Promise<void> {
    const account = this.require(accountId);
    const checkAgentReferences = () => {
      if (this.#core.workforce.records.list('profile').some(agent => {
        const config = this.#core.workforce.resident.config(agent.id);
        return agent.selection.accountId === accountId || [...config.allowedRoutes, ...config.subagents.profiles].some(route => route.accountId === accountId);
      })) {
        throw refused('this account is used by a mochi; choose another account in its settings first', { accountId });
      }
    };
    // A conversation that only names the account keeps it by name and asks for
    // another one on its next send; a turn in flight is using the login itself.
    const checkActiveTurns = () => {
      if (this.#core.scheduler.activeAccountIds().includes(accountId)) {
        throw refused('this account is running a turn; stop it or wait for it before removing the account', { accountId });
      }
    };
    checkAgentReferences();
    checkActiveTurns();
    const directory = account.isolationDir;
    if (directory !== null && ownIsolationDir(this.#core.dataDir, account) === null) {
      throw refused('the account isolationDir must be its own directory under accounts', { accountId, field: 'isolationDir' });
    }
    this.#removing.add(accountId);
    try {
      await this.#cancelLoginRun(accountId);
      await this.operations.drain(accountId);
      await this.#checks.get(accountId)?.catch(() => {});
      checkAgentReferences();
      // Cancelling yields to RPC work; a turn may have started on this account.
      checkActiveTurns();
      // A warm agent of an idle conversation still holds the login and its directory.
      for (const { id } of this.#core.journal.db.query('SELECT id FROM threads WHERE account_id = ?').all(accountId) as { id: string }[]) {
        this.#core.threads.releaseAgent(id);
      }
      if (directory !== null) {
        unshareProfile(directory);
        rmSync(directory, { recursive: true, force: true });
      }
      this.#core.journal.append(
        { type: 'account.removed', threadId: null, version: 1, payload: { accountId } },
        () => {
          this.#core.journal.deleteAccount(accountId);
          if (account.isolationDir === null) this.#core.journal.setSetting(`account-default-removed:${account.providerId}`, true);
          this.#core.journal.deleteSetting(`account-auth-rejected:${accountId}`);
          dropLoginRevision(this.#core, accountId);
          // A stale grant would make every later agents.accounts.set refuse the whole list.
          const grants = this.#core.workforce.resident.grants();
          if (grants.some(g => g.accountId === accountId)) this.#core.journal.setSetting('agents:account-grants', grants.filter(g => g.accountId !== accountId));
        },
      );
      this.#core.bus.emit('accounts.removed', { accountId });
    } finally { this.#removing.delete(accountId); }
  }

  /**
   * Reads the account's session again. An unchanged status writes nothing and
   * tells nobody, so a page that checks on every focus costs no journal row, no
   * broadcast and no model-list reset. `announce` writes and broadcasts anyway,
   * for a new account and after a login, which may change what an unchanged
   * status stands for.
   */
  check(accountId: AccountId, announce = false, signedIn = false): Account {
    const account = this.require(accountId);
    const status = this.#statusOf(account);
    if (!announce && status === account.status) return shownAccount(this.#core, account);
    const next = this.#storeStatus(account, status, signedIn);
    // Logged once stored, so the log never shows a change the journal refused.
    if (status !== account.status) logAccountStatus(this.#core, account, status);
    return announceAccount(this.#core, next);
  }

  #statusOf(account: Account): Account['status'] {
    // Judged on what the clients were told of: a reload still running (a removal) may yet put the provider back.
    const provider = this.#core.providers.announcedDescriptor(account.providerId);
    const status = provider === undefined ? 'error' : this.#sessionStatus(account, provider);
    // A session file cannot overrule an authentication refusal from the agent.
    return status !== 'error' && this.#core.journal.getSetting(`account-auth-rejected:${account.id}`) === true ? 'unauthenticated' : status;
  }

  #storeStatus(account: Account, status: Account['status'], signedIn = false): Account {
    const next: Account = { ...account, status };
    this.#core.journal.append({ type: 'account.checked', threadId: null, version: 1, payload: next }, () => {
      this.#core.journal.putAccount(next);
      if (signedIn && status === 'ok') noteSignIn(this.#core, account.id); // A status names no login.
    });
    return next;
  }

  rename(accountId: AccountId, label: string): Account {
    if (typeof label !== 'string' || !label.trim() || label.trim().length > 100) {
      throw invalidParams('label must contain 1 to 100 characters', { field: 'label', expected: '1 to 100 characters' });
    }
    const next = { ...this.require(accountId), label: label.trim() };
    this.#core.journal.append({ type: 'account.renamed', threadId: null, version: 1, payload: next }, () => this.#core.journal.putAccount(next));
    return announceAccount(this.#core, next);
  }

  /** `signedIn`: right after a successful sign-in, which a check begun before it cannot answer for. */
  async verify(accountId: AccountId, signedIn = false): Promise<Account> {
    const pending = this.#checks.get(accountId);
    if (pending && !signedIn) return pending;
    const check = () => this.#verifyConnection(accountId, signedIn);
    const checking = pending ? pending.then(check, check) : check();
    const promise = checking.finally(() => { if (this.#checks.get(accountId) === promise) this.#checks.delete(accountId); });
    this.#checks.set(accountId, promise);
    return promise;
  }

  async #verifyConnection(accountId: AccountId, signedIn: boolean, refusals = this.refusalsRecorded(accountId)): Promise<Account> {
    const account = this.require(accountId);
    const provider = this.#core.providers.require(account.providerId);
    if (activeSubscriptionProxy(this.#core, provider)) return this.check(accountId, signedIn, signedIn);
    // The check starts the agent: for a provider turned off, the files answer alone.
    if (!this.#core.providers.enabled(provider.id)) return this.check(accountId, signedIn, signedIn);
    if (provider.protocol !== 'codex-appserver' && provider.protocol !== 'claude-sdk') return this.check(accountId, signedIn, signedIn);
    const profile = profileFor(provider);
    const launch = resolveLaunch(profile);
    if (!launch) throw refused(`${provider.name} is not installed`, { accountId, field: 'executable' });
    let result: Pick<Account, 'status' | 'identity'>, failed: { error: unknown } | null = null, answered: number | null = null;
    const operation = this.operations.open(accountId, provider.id, `check:${accountId}`, message => this.#core.log('warn', `checking ${accountId}: ${message}`));
    try {
      const read = provider.protocol === 'codex-appserver'
        ? (await import('./drivers/codex/auth.ts')).readCodexAccount
        : (await import('./drivers/claude/auth.ts')).readClaudeAccount;
      result = await read({ executable: launch.executable, args: [...launch.prefix, ...(profile?.launch?.args ?? [])],
        cwd: account.isolationDir ?? this.#core.dataDir, env: agentEnv(provider, this.accountEnv(account, provider)),
        spawnChild: (cmd, args, opts) => {
          if (this.#logins.get(accountId)?.cancelled) throw refused('Sign-in cancelled', { accountId });
          return operation.spawnChild(cmd, args, opts);
        }, onLine: () => {}, onAnswer: () => { answered ??= this.refusalsRecorded(accountId); },
      });
    } catch (error) { failed = { error }; result = { status: 'error', identity: null }; } finally { answered ??= this.refusalsRecorded(accountId); await operation.close(); }
    // Judged and stored in one step with no reload running or waiting; asked again when the setup, the gateway or the switch changed meanwhile. A sign-in refusal recorded since the check began is newer than its answer and stays; for the check that ends a sign-in, one recorded since the agent answered.
    return this.#core.providers.betweenReloads(() => {
      if (JSON.stringify(this.#core.providers.get(provider.id)) !== JSON.stringify(provider) || activeSubscriptionProxy(this.#core, provider) || !this.#core.providers.enabled(provider.id)) return this.#verifyConnection(accountId, signedIn, refusals);
      const kept = this.refusalsRecorded(accountId) !== (signedIn ? answered : refusals);
      if (failed === null) return kept ? shownAccount(this.#core, this.require(accountId)) : this.#saveCheck(accountId, result, signedIn);
      if (!kept) this.#saveCheck(accountId, result);
      throw refused(`connection check failed: ${messageOf(failed.error)}`, { accountId });
    });
  }

  /** A sign-in that left the account usable is a login, whatever login it names: its credentials may be new. */
  #saveCheck(accountId: AccountId, result: Pick<Account, 'status' | 'identity'>, signedIn = false): Account {
    const current = this.require(accountId);
    if (result.status === 'ok') this.#core.journal.deleteSetting(`account-auth-rejected:${accountId}`);
    const login = signedIn && result.status === 'ok';
    if (!login && current.status === result.status && current.identity === result.identity) return shownAccount(this.#core, current);
    const next = { ...current, ...result };
    this.#core.journal.append({ type: 'account.checked', threadId: null, version: 1, payload: next }, () => { this.#core.journal.putAccount(next); if (login) noteSignIn(this.#core, accountId); else noteLogin(this.#core, current, next); });
    if (current.status !== result.status) logAccountStatus(this.#core, current, result.status);
    return announceAccount(this.#core, next);
  }

  /** How many sign-in refusals this core recorded for the account: a gateway change tells a later one by it. */
  refusalsRecorded(accountId: AccountId): number {
    return this.#refusals.get(accountId) ?? 0;
  }

  /** The native agent rejected this login, including during session preparation. */
  authenticationFailed(accountId: AccountId): void {
    if (this.#core.journal.isClosed() || this.#removing.has(accountId) || !this.#core.journal.getAccount(accountId)) return;
    const current = this.require(accountId);
    // Once per sign-out: later rejected turns of an account already marked signed out add nothing.
    const already = this.#core.journal.getSetting(`account-auth-rejected:${accountId}`) === true && current.status === 'unauthenticated';
    this.#core.journal.setSetting(`account-auth-rejected:${accountId}`, true);
    this.#refusals.set(accountId, (this.#refusals.get(accountId) ?? 0) + 1);
    if (!already) this.#core.logs.warn(`The agent rejected the login of account ${accountId}; it is marked signed out`, { source: 'accounts', event: 'account.auth-rejected', data: { accountId, providerId: current.providerId } });
    this.#saveCheck(accountId, { status: 'unauthenticated', identity: current.identity });
  }

  /**
   * Environment for a process of this account: the profile's fixed `env`, which
   * every account carries, plus the isolation variables, which only an account
   * with a directory of its own does. Preparing the account is part of it, so
   * the seed files and the browser launcher are on disk before any spawn.
   * `gateway: false` leaves the subscription proxy out: a sign-in is the
   * agent's own and lands in the account's directory, whatever the proxy is.
   */
  accountEnv(account: Account, provider: ProviderDescriptor, thread: Pick<ThreadSummary, 'parentThreadId' | 'agentSessionId'> = {}, { gateway = true }: { gateway?: boolean } = {}): Record<string, string> {
    if (profileFor(provider) === undefined) return {};
    this.prepare(account, provider);
    const env = this.profileEnv(account, provider);
    if (provider.quirks?.includes('antigravity') === true) Object.assign(env, antigravityCertificates(currentOs(), process.env, existsSync));
    // OpenCode 2's own background compaction follows the thread type, off included; the driver adds the limit once it knows the window.
    return openCodeBackgroundCompaction(provider.id, effectiveCompaction(this.#core.settings.get(), thread).backgroundCompaction, { ...env, ...(gateway ? subscriptionProxyEnv(this.#core, provider) : {}) });
  }

  /** The profile's own variables for this account, `{isolationDir}` filled in; reads and writes nothing. */
  profileEnv(account: Account, provider: ProviderDescriptor): Record<string, string> {
    const profile = profileFor(provider);
    if (profile === undefined) return {};
    const isolationDir = account.isolationDir;
    const env: Record<string, string> = { ...profile.env };
    if (isolationDir !== null) {
      for (const [key, value] of Object.entries(profile.isolation)) {
        env[key] = value.split('{isolationDir}').join(isolationDir);
      }
    }
    for (const [key, value] of Object.entries(env)) {
      env[key] = isolationDir === null ? value : value.split('{isolationDir}').join(isolationDir);
    }
    return env;
  }

  /**
   * What has to exist before the agent ever runs: the provider's own profile
   * shared into the isolation directory (hooks, instructions, skills, plugins),
   * the descriptor's seed files there, and the browser launcher `BROWSER`
   * points at when the profile names one. All idempotent, so this runs before
   * every spawn as well as at account creation; a seed file already there is
   * the agent's own and is left alone. What could not be shared is returned and
   * logged, never thrown: the agent still runs, with less of the profile.
   */
  prepare(account: Account, provider: ProviderDescriptor): ShareProblem[] {
    const profile = profileFor(provider);
    if (profile === undefined) return [];
    if (Object.values(profile.env ?? {}).some((value) => value === browserNoopPath(this.#core.dataDir))) {
      this.#writeBrowserNoop();
    }
    const isolationDir = account.isolationDir;
    if (isolationDir === null) return [];
    mkdirSync(isolationDir, { recursive: true });
    // `BOITE_HOST_AGENTS=0` keeps a test core away from the developer's own profile too.
    const problems = hostAgentsEnabled()
      ? [...shareProfile(isolationDir, profile, provider.shared ?? []), ...shareKeys(isolationDir, profile, provider.sharedKeys ?? [])]
      : [];
    const said = problems.map((problem) => `${problem.path}: ${problem.message}`).join('; ');
    if (said !== (this.#shareLog.get(account.id) ?? '')) {
      this.#shareLog.set(account.id, said);
      if (said.length > 0) this.#core.log('warn', `accounts: ${account.label} (${provider.id}) does not share ${said}`);
    }
    for (const [path, content] of Object.entries(provider.seedFiles ?? {})) {
      const target = join(isolationDir, path);
      if (existsSync(target)) continue;
      mkdirSync(dirname(target), { recursive: true });
      writeFileSync(target, content, 'utf8');
    }
    return problems;
  }

  #writeBrowserNoop(): void {
    const file = browserNoopPath(this.#core.dataDir);
    if (existsSync(file)) return;
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, browserNoopScript(), 'utf8');
    if (currentOs() !== 'windows') chmodSync(file, 0o755);
  }

  /** A sign-in starts the provider's program, which a provider turned off never does. */
  #assertOn(provider: ProviderDescriptor, accountId: AccountId): void {
    if (this.#core.providers.enabled(provider.id)) return;
    throw providerOffFailure(provider.name, this.#core.providers.policyBlock(provider.id), { accountId, providerId: provider.id });
  }

  /** Adopt existing CLI logins; guided sign-in creates its own isolated account. */
  ensureDefaults(commit?: () => void): void {
    const known = new Set(this.list().map((account) => account.providerId));
    const missing: ProviderId[] = [];
    for (const summary of this.#core.providers.available()) {
      if (known.has(summary.id) || this.#core.journal.getSetting(`account-default-removed:${summary.id}`) === true) continue;
      const provider = this.#core.providers.require(summary.id);
      if (provider.isolation?.alwaysIsolated !== true && provider.login !== undefined
        && provider.login.terminal !== true && this.#sessionStatus({ isolationDir: null }, provider) === 'unauthenticated') continue;
      missing.push(provider.id);
    }
    if (missing.length === 0) { commit?.(); return; }
    // All or none: a reload whose write fails puts its providers back (`registerProviderMethods`), and an account
    // stored before the failure would stay without one. Each account and its first status go in one transaction,
    // and nobody hears of one before all are committed.
    const stored: { account: Account; next: Account }[] = [];
    // Buffered stream text goes first, on its own: written inside the transaction below, a rollback would drop it.
    this.#core.journal.flushDeltas();
    try {
      this.#core.journal.db.transaction(() => {
        for (const providerId of missing) {
          const { account, provider } = this.#store({ providerId, label: 'Default', useDefaultLocation: true });
          stored.push({ account, next: account });
          // A file it could not write (a full disk) fails no reload: the agent's start reports what is missing.
          try { this.prepare(account, provider); }
          catch (error) { this.#core.log('warn', `accounts: preparing ${account.label} (${provider.id}): ${messageOf(error)}`); }
          stored[stored.length - 1]!.next = this.#storeStatus(account, this.#statusOf(account));
        }
        // A reload's last write (a removal's record) commits or rolls back with these accounts, before anyone hears of them.
        commit?.();
      })();
    } catch (error) {
      for (const { account } of stored) if (account.isolationDir !== null) rmSync(account.isolationDir, { recursive: true, force: true });
      throw error;
    }
    for (const { account, next } of stored) {
      if (next.status !== account.status) logAccountStatus(this.#core, account, next.status);
      announceAccount(this.#core, next);
    }
  }

  /**
   * Reads again every account last seen signed out, at startup. A refused turn
   * is all such an account gives, so a status left by an older rule would hold
   * until someone opened the Providers page: Claude on Windows was one, read
   * signed out once its CLI moved the login into Credential Manager.
   */
  recheckSignedOut(): void {
    for (const account of this.list()) {
      if (account.status === 'unauthenticated') this.check(account.id);
    }
  }

  /**
   * Run the provider's login command for this account. The process goes through
   * `procs.spawnPiped` under the synthetic thread `login:<accountId>`, so it sits
   * in a Job Object and shows in the trace like any other agent process.
   */
  login(accountId: AccountId): { ok: true } {
    const account = this.require(accountId);
    const provider = this.#core.providers.require(account.providerId);
    this.#assertOn(provider, accountId);
    if (provider.login === undefined) {
      throw refused(`${provider.name} has no login command Boite can run`, {
        accountId,
        providerId: provider.id,
        field: 'login',
      });
    }
    if (account.isolationDir === null) {
      throw refused(`${account.label} uses ${provider.name}'s own location: log it in with your own ${provider.shortName} CLI, outside Boite`,
        { accountId, providerId: provider.id, field: 'isolationDir' });
    }
    if (this.#logins.has(accountId) || this.#core.terminals.has(loginThreadId(accountId))) {
      throw refused(`a login is already running for ${account.label}`, { accountId });
    }

    const isolationDir = account.isolationDir;
    mkdirSync(isolationDir, { recursive: true });
    if (provider.protocol === 'codex-appserver') return this.#codexLogin(account, provider);
    if (provider.login.acp !== undefined) return this.#acpLogin(account, provider, provider.login.acp.methodId);

    const argv = provider.login.command;
    if (argv === undefined) throw refused('the login command is empty', { accountId, field: 'login.command' });
    const command = argv.map((part) => part.split('{isolationDir}').join(isolationDir));
    const env = agentEnv(provider, this.accountEnv(account, provider, {}, { gateway: false }));
    for (const [key, value] of Object.entries(provider.login.env ?? {})) {
      env[key] = value.split('{isolationDir}').join(isolationDir);
    }

    const [first, ...args] = command;
    if (first === undefined) throw refused('the login command is empty', { accountId, field: 'login.command' });
    const [executable, ...launchArgs] = this.#loginCommand(provider, first, args);

    let spawned: SpawnedPipedProcess;
    this.#core.providers.installs.acquire(provider.id);
    try {
      spawned = this.#core.procs.spawnPiped(loginThreadId(accountId), executable, launchArgs, { cwd: isolationDir, env });
    } catch (error) {
      this.#core.providers.installs.release(provider.id);
      throw refused(`the login command ${executable} did not start: ${messageOf(error)}`, {
        accountId,
        command: [executable, ...launchArgs].join(' '),
      });
    }

    const run: LoginRun = { spawned, acp: null, url: null, lastLine: '', done: Promise.resolve() };
    this.#logins.set(accountId, run);
    this.#emitLogin(accountId, 'running', '', run);
    run.done = this.#readLogin(accountId, run).finally(() => this.#core.providers.installs.release(provider.id));
    return { ok: true };
  }

  /**
   * The login command in a terminal the user drives, for a CLI whose
   * sign-in is a menu a pipe cannot answer. The shell runs with the account's
   * environment, in its directory. The default account is allowed here: it is
   * the user's own CLI in a terminal they see and type into, which is what the
   * refusal of `login` asks them to do anyway. Closing the shell rechecks the
   * account.
   */
  loginTerminal(accountId: AccountId, cols: number, rows: number): TerminalState {
    const account = this.require(accountId);
    const provider = this.#core.providers.require(account.providerId);
    this.#assertOn(provider, accountId);
    const argv = provider.login?.command;
    if (provider.login?.terminal !== true || argv === undefined) {
      throw refused(`${provider.name} does not sign in from a terminal`, {
        accountId,
        providerId: provider.id,
        field: 'login.terminal',
        expected: true,
      });
    }
    if (this.#logins.has(accountId)) {
      throw refused(`a login is already running for ${account.label}`, { accountId });
    }
    const id = loginThreadId(accountId);
    const isolationDir = account.isolationDir;
    if (isolationDir !== null) mkdirSync(isolationDir, { recursive: true });
    const place = (value: string) => (isolationDir === null ? value : value.split('{isolationDir}').join(isolationDir));
    const env = agentEnv(provider, this.accountEnv(account, provider, {}, { gateway: false }));
    for (const [key, value] of Object.entries(provider.login.env ?? {})) env[key] = place(value);
    const [first, ...args] = argv.map(place);
    if (first === undefined) throw refused('the login command is empty', { accountId, field: 'login.command' });
    const starting = !this.#core.terminals.has(id);
    if (starting) this.#core.providers.installs.acquire(provider.id);
    try {
      return this.#core.terminals.open(id, {
        cwd: isolationDir ?? homePath(),
        env,
        cols,
        rows,
        type: this.#loginCommand(provider, first, args),
        onExit: () => {
          this.#core.providers.installs.release(provider.id);
          if (this.#core.journal.isClosed()) return;
          // A usable account after the login shell is a login: it may be another one.
          try { this.check(accountId, true, true); } catch { /* the account was removed while its terminal ran */ }
        },
      });
    } catch (error) {
      if (starting && !this.#core.terminals.has(id)) this.#core.providers.installs.release(provider.id);
      throw error;
    }
  }

  /**
   * The ACP form of a login: the agent is started the way a turn starts it,
   * under `login:<accountId>`, then `initialize` and `authenticate` with the
   * descriptor's method id. Everything the agent writes outside the ndjson
   * stream, the Google sign-in link included, streams back as `account.login`.
   */
  #acpLogin(account: Account, provider: ProviderDescriptor, methodId: string): { ok: true } {
    const accountId = account.id;
    const profile = profileFor(provider);
    const launch = resolveLaunch(profile);
    if (launch === null) {
      throw refused(`${provider.name} is not installed on this machine yet`, {
        accountId,
        providerId: provider.id,
        field: 'executable',
      });
    }
    const env = agentEnv(provider, this.accountEnv(account, provider, {}, { gateway: false }));

    let acp: AcpLoginRun;
    let folders: ReturnType<typeof loginFolders> | null = null;
    this.#core.providers.installs.acquire(provider.id);
    try {
      folders = loginFolders(this.#core, account, provider, loginThreadId(accountId));
      acp = runAcpLogin({
        methodId,
        provider,
        executable: launch.executable,
        args: [...launch.prefix, ...(profile?.launch?.args ?? [])],
        cwd: account.isolationDir ?? this.#core.dataDir,
        env: { ...env, ...folders.env },
        catalogCwd: folders.catalogCwd,
        spawnChild: (cmd, args, opts) => this.#core.procs.spawnChild(loginThreadId(accountId), cmd, args, opts),
        onLine: (line) => this.#onLoginLine(accountId, line),
      });
    } catch (error) {
      this.#core.providers.installs.release(provider.id);
      this.operations.settle(accountId, folders?.dispose());
      throw refused(`the ${provider.name} agent did not start: ${messageOf(error)}`, { accountId, command: launch.executable });
    }

    const run: LoginRun = { spawned: null, acp, url: null, lastLine: '', done: Promise.resolve() };
    this.#logins.set(accountId, run);
    this.#emitLogin(accountId, 'running', '', run);
    run.done = this.#finishAcpLogin(accountId, run, acp, folders?.dispose).finally(() => this.#core.providers.installs.release(provider.id));
    return { ok: true };
  }

  #codexLogin(account: Account, provider: ProviderDescriptor): { ok: true } {
    if (!resolveLaunch(profileFor(provider))) throw refused(`${provider.name} is not installed`, { accountId: account.id });
    const run: LoginRun = { spawned: null, acp: null, url: null, lastLine: '', done: Promise.resolve(), stop: new AbortController() };
    this.#logins.set(account.id, run);
    this.#core.providers.installs.acquire(provider.id);
    this.#emitLogin(account.id, 'running', '', run);
    run.done = (async () => {
      try {
        const { runCodexLogin } = await import('./drivers/codex/auth.ts');
        // Found and started in one step with no reload running or waiting, which may put its PATH back; a cancel ends the wait.
        const login = await abortable(this.#core.providers.betweenReloads(() => {
          if (run.cancelled) return null;
          // Read as it stands now: the agent may have been turned off, or its descriptor reloaded, while this waited.
          this.#assertOn(provider, account.id);
          const current = this.#core.providers.get(provider.id) ?? provider, profile = profileFor(current), now = resolveLaunch(profile);
          return !now ? null : runCodexLogin({ executable: now.executable, args: [...now.prefix, ...(profile?.launch?.args ?? [])],
            cwd: account.isolationDir!, env: agentEnv(current, this.accountEnv(account, current, {}, { gateway: false })), onLine: line => this.#onLoginLine(account.id, line),
            spawnChild: (cmd, args, opts) => this.#core.procs.spawnChild(loginThreadId(account.id), cmd, args, opts) });
        }), run.stop!.signal).catch((error: unknown) => { if (run.cancelled) return null; throw error; });
        if (login === null) { this.#logins.delete(account.id); this.#emitLogin(account.id, 'failed', run.cancelled ? 'Sign-in cancelled' : `${provider.name} is not installed`, run, 1); return; }
        run.acp = login;
        await this.#finishAcpLogin(account.id, run, login);
      } catch (error) {
        this.#logins.delete(account.id);
        this.#emitLogin(account.id, 'failed', messageOf(error), run, 1);
      } finally { this.#core.providers.installs.release(provider.id); }
    })();
    return { ok: true };
  }

  loginStates(): RpcEvents['account.login'][] {
    return [...this.#logins].map(([accountId, run]) => ({
      accountId, state: 'running', output: run.lastLine, url: run.url, exitCode: null,
    }));
  }

  async loginCancel(accountId: AccountId): Promise<{ ok: true }> {
    this.require(accountId);
    return this.#cancelLoginRun(accountId);
  }

  /** Stop login and its final check, including while removal locks the account against new work. */
  async #cancelLoginRun(accountId: AccountId): Promise<{ ok: true }> {
    await this.#core.terminals.close(loginThreadId(accountId));
    const run = this.#logins.get(accountId);
    if (run !== undefined) {
      run.cancelled = true;
      run.stop?.abort();
      const pids = this.#core.procs.liveOf(loginThreadId(accountId)).map(process => process.pid);
      this.#core.procs.killTree(loginThreadId(accountId));
      run.acp?.kill();
      await this.#core.procs.stopAndWait(`check:${accountId}`);
      await run.done;
      // The login has closed, but on Windows its pid leaves the registry only
      // once the Job Object reports the exit: wait for that too. A sign-in
      // started again meanwhile runs in the same thread and is not waited for.
      await this.#core.procs.waitForExit(loginThreadId(accountId), pids);
    }
    return { ok: true };
  }

  async #finishAcpLogin(accountId: AccountId, run: LoginRun, acp: AcpLoginRun, scratch?: () => Promise<void>): Promise<void> {
    let failure: string | null = null;
    try {
      await acp.done;
    } catch (error) {
      failure = messageOf(error);
    }
    const catalog = acp.catalog === undefined ? null : await acp.catalog;
    acp.kill();
    this.#core.procs.killTree(loginThreadId(accountId));
    await acp.exited;
    // Removing an unpacked agent takes seconds; the sign-in result does not wait for it, an account removal does.
    this.operations.settle(accountId, scratch?.());
    if (!this.#core.journal.isClosed()) {
      // Chosen once no reload runs or waits: a removal still waiting on its reload may yet fail.
      try { await this.#core.providers.betweenReloads(async () => {
        const provider = this.#core.providers.require(this.require(accountId).providerId);
        if (!run.cancelled && provider.protocol === 'codex-appserver') {
          const checked = await this.verify(accountId, failure === null);
          if (failure === null && checked.status !== 'ok') failure = 'Codex finished signing in but the account is not connected. Retry the connection.';
        } else {
          const checked = this.check(accountId, true, !run.cancelled && failure === null);
          if (!run.cancelled && failure === null && checked.status === 'ok' && catalog !== null) void publishLoginCatalog(this.#core, checked, provider, catalog, loginThreadId(accountId));
        }
      }); } catch (error) { failure ??= messageOf(error); }
    }
    this.#logins.delete(accountId);
    if (run.cancelled) failure = 'Sign-in cancelled';
    if (failure !== null) run.lastLine = failure;
    this.#emitLogin(accountId, failure === null ? 'done' : 'failed', run.lastLine, run, failure === null ? 0 : 1);
  }

  /**
   * One line into the running login: a CLI login takes it on stdin, an ACP one
   * takes the redirect URL the Google page came back to and fetches it once,
   * which is how a phone or a remote client finishes a sign-in whose loopback
   * listener runs on this machine.
   *
   * That fetch happens on the core's machine, on an address the sender chose, so
   * the address is checked against the one the agent announced in its own
   * sign-in link: same port, same path. Without it, any client holding a session
   * key could aim a GET at any loopback port on the user's machine, and at
   * anything a redirect led to.
   */
  loginInput(accountId: AccountId, text: string): { ok: true } {
    const run = this.#logins.get(accountId);
    if (run === undefined) throw refused(`no login is running for ${accountId}`, { accountId });
    if (this.#core.providers.require(this.require(accountId).providerId).protocol === 'codex-appserver') {
      throw refused('enter the displayed code on the Codex sign-in page', { accountId, field: 'text' });
    }
    if (run.acp !== null) {
      const pasted = loopbackCallback(text);
      if (pasted === null) {
        throw refused('paste the whole redirect URL the Google sign-in page came back to', {
          accountId,
          field: 'text',
        });
      }
      const expected = announcedCallback(run.url);
      if (expected === null) {
        throw refused('this login has not printed a sign-in link with a redirect address yet', {
          accountId,
          field: 'text',
          url: run.url,
        });
      }
      if (pasted.port !== expected.port || pasted.pathname !== expected.pathname) {
        throw refused(
          `this login listens on ${expected.host}${expected.pathname}, not ${pasted.host}${pasted.pathname}`,
          { accountId, field: 'text', expected: `${expected.host}${expected.pathname}` },
        );
      }
      void this.#forwardCallback(accountId, pasted.toString());
      return { ok: true };
    }
    const spawned = run.spawned;
    if (spawned === null) throw refused(`no login is running for ${accountId}`, { accountId });
    try {
      spawned.proc.stdin.write(`${text}\n`);
      spawned.proc.stdin.flush();
    } catch (error) {
      throw refused(`the login process did not take the input: ${messageOf(error)}`, { accountId });
    }
    return { ok: true };
  }

  /** One GET on the loopback callback the agent is listening on. No redirect followed, no retry. */
  async #forwardCallback(accountId: AccountId, url: string): Promise<void> {
    try {
      const response = await fetch(url, { redirect: 'manual', signal: AbortSignal.timeout(CALLBACK_TIMEOUT_MS) });
      this.#onLoginLine(accountId, `the sign-in response was delivered (${response.status})`);
    } catch (error) {
      this.#onLoginLine(accountId, `the sign-in response was not delivered: ${messageOf(error)}`);
    }
  }

  /** Every login still running, killed with the core. */
  async closeLogins(): Promise<void> {
    await Promise.all([...this.#logins.keys()].map((accountId) => this.loginCancel(accountId)));
    await Promise.allSettled(this.#checks.values());
  }

  /** One line of a login's output, whichever form it takes. */
  #onLoginLine(accountId: AccountId, line: string): void {
    line = stripAnsi(line).trim();
    const run = this.#logins.get(accountId);
    if (run === undefined || line.length === 0) return;
    run.lastLine = line;
    const link = URL_IN_OUTPUT.exec(line)?.[0] ?? null;
    // An agent may print its terms or privacy page before the sign-in link: the
    // first link stands only until one that looks like a sign-in shows up.
    if (link !== null && (run.url === null || (!SIGN_IN_LINK.test(run.url) && SIGN_IN_LINK.test(link)))) run.url = link;
    this.#emitLogin(accountId, 'running', line, run);
  }

  /**
   * A descriptor names its executable the way a shell would (`claude`). When the
   * OS profile names it, use the resolved launch. An npm install may only have
   * a package script, so the command also needs its runtime and script prefix.
   */
  #loginCommand(provider: ProviderDescriptor, first: string, args: string[]): [string, ...string[]] {
    const profile = profileFor(provider);
    const named = profile?.executable.some((candidate) =>
      (candidate.kind === 'path' && candidate.value === first)
      || (candidate.kind === 'npm' && candidate.value.endsWith(`#${first}`)));
    const launch = named ? resolveLaunch(profile) : null;
    return launch === null ? [first, ...args] : [launch.executable, ...launch.prefix, ...args];
  }

  #emitLogin(
    accountId: AccountId,
    state: 'running' | 'done' | 'failed',
    output: string,
    run: LoginRun,
    exitCode: number | null = null,
  ): void {
    if (this.#core.journal.isClosed()) return;
    logLoginState(this.#core, this.#core.journal.getAccount(accountId), state, output, exitCode, run.cancelled === true);
    this.#core.bus.emit('account.login', { accountId, state, output, url: run.url, exitCode });
  }

  /** stdout and stderr merged, one event per line, then the exit and a recheck. */
  async #readLogin(accountId: AccountId, run: LoginRun): Promise<void> {
    const spawned = run.spawned;
    if (spawned === null) return;
    const onLine = (line: string): void => this.#onLoginLine(accountId, line);
    await Promise.all([pumpLines(spawned.proc.stdout, onLine), pumpLines(spawned.proc.stderr, onLine)]);
    const exitCode = await spawned.exited;
    if (this.#core.journal.isClosed()) { this.#logins.delete(accountId); return; }
    let failure = exitCode === 0 ? null : run.lastLine;
    // Chosen once no reload runs or waits: a removal still waiting on its reload may yet fail.
    try { await this.#core.providers.betweenReloads(async () => {
      const provider = this.#core.providers.require(this.require(accountId).providerId);
      if (!run.cancelled && exitCode === 0 && provider.protocol === 'claude-sdk') {
        const checked = await this.verify(accountId, failure === null);
        if (failure === null && checked.status !== 'ok') failure = 'The sign-in finished but the account is not connected. Retry the connection.';
      } else this.check(accountId, true, !run.cancelled && exitCode === 0);
    }); } catch (error) { failure ??= messageOf(error); }
    this.#logins.delete(accountId);
    if (run.cancelled) failure = 'Sign-in cancelled';
    this.#emitLogin(accountId, failure === null ? 'done' : 'failed', failure ?? run.lastLine, run, failure === null ? 0 : exitCode || 1);
  }

  #sessionStatus(account: Pick<Account, 'isolationDir'>, provider: ProviderDescriptor): Account['status'] {
    if (activeSubscriptionProxy(this.#core, provider)) return 'ok';
    if (provider.auth.kind === 'none') return 'ok';
    const { session, sqlite, mayBeExternal } = providerSessionFiles(provider);
    if (session.length === 0 && sqlite === undefined) return 'unknown';
    const base = account.isolationDir ?? this.defaultLocation(provider);
    if (base === null) return 'unknown';
    if (sqlite !== undefined) {
      // A database the agent keeps its sign-ins in: one row is a login, a file that will not open says nothing.
      const rows = sqliteHasRows(join(base, sqlite.file), sqlite.tables);
      if (rows !== false || session.length === 0) return rows === null ? 'unknown' : rows ? 'ok' : 'unauthenticated';
    }
    if (session.every((file) => existsSync(join(base, file)))) return 'ok';
    return mayBeExternal ? 'unknown' : 'unauthenticated';
  }

  /**
   * The provider's own login directory: its configured isolation variable,
   * the inherited variable, that variable's default when Boite knows it, else
   * `~/.<id>`.
   */
  defaultLocation(provider: ProviderDescriptor): string | null {
    return providerLoginHome(provider).path;
  }
}

/** A stream read line by line, CRLF and LF alike, the tail counted as one more line. */
async function pumpLines(stream: ReadableStream<Uint8Array>, onLine: (line: string) => void): Promise<void> {
  const decoder = new TextDecoder();
  let buffer = '';
  try {
    for await (const chunk of stream) {
      buffer += decoder.decode(chunk, { stream: true });
      let index = buffer.indexOf('\n');
      while (index >= 0) {
        onLine(buffer.slice(0, index).replace(/\r$/, ''));
        buffer = buffer.slice(index + 1);
        index = buffer.indexOf('\n');
      }
    }
  } catch {
    // the process died mid-read; the exit code is what reports that
  }
  const tail = buffer.trim();
  if (tail.length > 0) onLine(tail);
}
