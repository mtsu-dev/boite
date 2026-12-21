/**
 * CLI commands and output, plus the temporary folders and model catalog of
 * an ACP sign-in. AccountStore owns the lifetime of each sign-in.
 */
import { mkdtempSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { Account, ProviderDescriptor } from '@boite/contracts';
import type { Core } from './core.ts';
import type { AcpLoginCatalog } from './drivers/acp/login.ts';
import { forgetProbes, rememberSessionModels } from './drivers/index.ts';
import { launchTemp } from './drivers/launch-temp.ts';
import { messageOf } from './errors.ts';
import { removeDir } from './fs-retry.ts';
import { profileFor, resolveLaunch } from './providers/resolve.ts';
import { markSignInRead, type ProviderProbe } from './providers/probe.ts';
import { activeSubscriptionProxy } from './subscription-proxy.ts';

/**
 * A descriptor names its executable the way a shell would (`claude`). When the
 * OS profile names it, use the resolved launch. An npm install may only have
 * a package script, so the command also needs its runtime and script prefix.
 */
export function loginCommand(provider: ProviderDescriptor, first: string, args: string[]): [string, ...string[]] {
  const profile = profileFor(provider);
  const named = profile?.executable.some((candidate) =>
    (candidate.kind === 'path' && candidate.value === first)
    || (candidate.kind === 'npm' && candidate.value.endsWith(`#${first}`)));
  const launch = named ? resolveLaunch(profile) : null;
  return launch === null ? [first, ...args] : [launch.executable, ...launch.prefix, ...args];
}

/** A stream read line by line, CRLF and LF alike, the tail counted as one more line. */
export async function pumpLoginLines(stream: ReadableStream<Uint8Array>, onLine: (line: string) => void): Promise<void> {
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

export interface LoginFolders {
  /** The empty folder the catalog session opens in, as a probe's does. */
  catalogCwd: string;
  /** What the launch adds to its environment: a folder to unpack in, for an agent that unpacks itself. */
  env: Record<string, string>;
  /** Removes both once the process tree has exited. Never throws. */
  dispose(): Promise<void>;
}

export function loginFolders(core: Core, account: Account, provider: ProviderDescriptor, threadId: string): LoginFolders {
  const log = (message: string): void => {
    core.log('warn', `signing in to ${provider.name}: ${message}`, { source: provider.id, event: 'account.login.cleanup', threadId });
  };
  const catalogCwd = mkdtempSync(join(tmpdir(), 'boite-login-'));
  let temp: ReturnType<typeof launchTemp>;
  try {
    temp = launchTemp(provider, account.isolationDir);
  } catch (error) {
    void removeDir(catalogCwd, log);
    throw error;
  }
  return {
    catalogCwd,
    env: temp?.env ?? {},
    async dispose() {
      await temp?.dispose(log);
      await removeDir(catalogCwd, log);
    },
  };
}

/**
 * The models the sign-in's own session listed become the account's catalog,
 * told to every client as a probe would be. Call it in the tick of the check
 * that announced the signed-in account: that announcement drops the list the
 * account had, and a picker asking next finds this one instead of starting the
 * agent again. A sign-in that read none says why in the log. While a
 * subscription proxy serves the provider, the agent runs on the proxy's models,
 * not on the ones its own sign-in lists: that list stays out of the catalog.
 * False when no list was published, so the caller reads the models instead.
 */
export async function publishLoginCatalog(
  core: Core,
  account: Account,
  provider: ProviderDescriptor,
  catalog: AcpLoginCatalog,
  threadId: string,
): Promise<boolean> {
  const context = { source: provider.id, event: 'provider.loginCatalog', threadId };
  if (activeSubscriptionProxy(core, provider) !== null) return false;
  if (catalog.created === null) {
    if (catalog.error !== null) core.logs.record('warn', `The ${provider.name} sign-in did not list its models: ${catalog.error}`, context);
    return false;
  }
  try {
    const models = await rememberSessionModels(provider, account.id, catalog.created);
    if (models === null || core.journal.isClosed() || core.journal.getAccount(account.id)?.status !== 'ok') return false;
    // The proxy came on while the list was read: what the driver kept is the native one.
    if (activeSubscriptionProxy(core, provider) !== null) {
      forgetProbes({ providerId: provider.id, accountId: account.id });
      return false;
    }
    core.bus.emit('providers.probed', { providerId: provider.id, accountId: account.id, models, probedAt: Date.now(), signIn: true });
    core.logs.record('info', `The ${provider.name} sign-in listed ${models.length} models`, { ...context, data: { models: models.length } });
    return true;
  } catch (error) {
    core.logs.record('warn', `The ${provider.name} sign-in did not list its models: ${messageOf(error)}`, context);
    return false;
  }
}

/**
 * A sign-in that left the account usable reads its models at once, so every
 * picker shows what the new login offers without being opened first. The
 * check that ended it dropped the old list; the read answers as
 * `providers.probed` with `signIn`. An ACP sign-in whose own session listed the models
 * publishes that list instead (`publishLoginCatalog`) and starts nothing.
 * While a subscription proxy serves the provider, its models are the proxy's,
 * which no sign-in changes: nothing is read.
 */
export function readSignedInModels(core: Core, probe: ProviderProbe | null, account: Account): void {
  if (probe === null || account.status !== 'ok' || core.journal.isClosed()) return;
  const provider = core.providers.get(account.providerId);
  if (provider === undefined || activeSubscriptionProxy(core, provider) !== null) return;
  // A refresh reads the agent, whatever list was saved before, and says it answers the sign-in.
  const unmark = markSignInRead(core, account.providerId, account.id);
  probe({ providerId: account.providerId, accountId: account.id, refresh: true }).catch((error: unknown) => {
    core.logs.record('warn', `Reading the models after the sign-in failed: ${messageOf(error)}`, { source: account.providerId, event: 'provider.loginCatalog' });
  }).finally(unmark);
}
