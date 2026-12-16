/**
 * Settings > Providers > Local ACP command: an ACP agent the owner describes by
 * the command that starts it, written as an ordinary user descriptor under
 * `<dataDir>/providers/`, so the loader and the ACP driver
 * treat it like a file written by hand.
 */
import { existsSync, mkdirSync, renameSync, unlinkSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';
import {
  checkLocalAcpCommand,
  threadActive,
  type LocalAcpCommand,
  type Os,
  type ProviderId,
  type ProviderRejected,
  type ProviderSummary,
} from '@boite/contracts';
import type { Core } from '../core.ts';
import { invalidParams, messageOf, notFound, refused } from '../errors.ts';
import { currentOs, homePath } from '../paths.ts';
import { clearRemoval, commitRemoval, finishRemoval, REMOVING } from './removals.ts';
import { launcherScriptOnly, profileFor, resolveCommand } from './resolve.ts';
import { Rejection, validateDescriptor } from './validate.ts';

type ProviderList = { loaded: ProviderSummary[]; rejected: ProviderRejected[] };

/**
 * The descriptor a command becomes. No `login` and no isolation: the agent
 * signs in and keeps its settings in its own files, so its default account
 * reads the owner's own configuration. The single `default` model leaves the
 * agent on the model it is configured with until `providers.probe` reads its list.
 */
function localAcpDescriptor(id: ProviderId, command: LocalAcpCommand, executable: { kind: 'file' | 'path'; value: string }, os: Os): Record<string, unknown> {
  const agy = /^agy(?:\.exe)?$/i.test(basename(executable.value)) && command.args[0] === 'acp';
  const candidates = [executable];
  // A desktop process started before the CLI installer can still have the old PATH.
  // An explicit path always stands alone.
  if (agy && executable.kind === 'path') {
    const file = os === 'windows'
      ? join(process.env.LOCALAPPDATA || join(homePath(), 'AppData', 'Local'), 'agy', 'bin', 'agy.exe')
      : join(homePath(), '.local', 'bin', 'agy');
    candidates.push({ kind: 'file', value: file });
  }
  return {
    id,
    schemaVersion: 1,
    name: command.name,
    shortName: command.name,
    protocol: 'acp',
    roots: ['{isolationDir}'],
    profiles: {
      [os]: {
        detect: {},
        executable: candidates,
        launch: { args: command.args },
        isolation: {},
        ...(Object.keys(command.env).length === 0 ? {} : { env: command.env }),
      },
    },
    auth: { kind: 'none' },
    ...(agy ? { quirks: ['antigravity'] } : {}),
    models: [{ id: 'default', name: 'Agent default', default: true }],
    // ACP's own answers decide the rest: `initialize` says whether images and
    // `session/load` are supported, and the driver checks before using either.
    capabilities: { approvals: true, hooks: false, checkpoint: false, images: true, planMode: false, resume: true },
  };
}

function refusal(message: string, field: string, expected: string, extra: Record<string, unknown> = {}): never {
  throw invalidParams(message, { field, expected, ...extra });
}

/**
 * `reload` reads the descriptors again and tells every client, as `providers.reload` does; it runs only inside
 * `exclusive`, the queue every reload shares, so the descriptor written or removed here, the reload that loads it and
 * the undo of a failed one are one turn of that queue: no other reload reads the file before its own does.
 */
export function registerLocalCommands(core: Core, reload: (commit?: () => void) => Promise<ProviderList>, exclusive: <T>(work: () => Promise<T>) => Promise<T>): void {
  const dir = join(core.dataDir, 'providers');

  core.router.register('providers.addLocal', async (params) => {
    const os = currentOs();
    const checked = checkLocalAcpCommand(params, os);
    if (!checked.ok) refusal(checked.refusal.message, checked.refusal.field, checked.refusal.expected);
    const { id, command, executable } = checked;
    return exclusive(async () => {
      const file = join(dir, `${id}.json`);
      if (core.providers.get(id) !== undefined || existsSync(file)) {
        refusal(`a provider with the id ${id} already exists`, 'name', 'a name no other provider uses', { providerId: id });
      }

      const raw = localAcpDescriptor(id, command, executable, os);
      const shipped = new Set(core.providers.list().loaded.filter((entry) => entry.source === 'shipped').map((entry) => entry.id));
      let profile;
      try {
        profile = profileFor(validateDescriptor(structuredClone(raw), file, shipped, core.dataDir), os);
      } catch (error) {
        if (error instanceof Rejection) refusal(error.rejected.message, error.rejected.field, error.rejected.expected);
        throw error;
      }
      if (profile === undefined || resolveCommand(profile) === null) {
        const launcher = profile === undefined ? null : launcherScriptOnly(profile);
        refusal(
          launcher === null
            ? `Boite cannot find ${command.command} on this machine`
            : `${command.command} on PATH is the launcher script ${launcher}: enter the program it starts`,
          'command',
          'a program this machine can start',
        );
      }

      mkdirSync(dir, { recursive: true });
      const partial = `${file}.${process.pid}.part`;
      // Owner-only: the file holds the environment values in plain text.
      writeFileSync(partial, `${JSON.stringify(raw, null, 2)}\n`, { encoding: 'utf8', mode: 0o600 });
      renameSync(partial, file);
      let list: ProviderList;
      try {
        list = await reload();
      } catch (error) {
        // The provider loaded before the reload failed (a default account it could not store): the file leaves with it.
        unlinkSync(file);
        await reload().catch(() => undefined);
        throw error;
      }
      if (!list.loaded.some((entry) => entry.id === id)) {
        // Only a file that loads stays: a refusal here would otherwise sit on the page as a rejected descriptor.
        const why = list.rejected.find((entry) => entry.file === file);
        unlinkSync(file);
        await reload();
        throw invalidParams(why?.message ?? `${id} did not load`, { field: why?.field ?? 'command', expected: why?.expected ?? 'a descriptor that loads' });
      }
      return { providerId: id, ...list };
    });
  });

  core.router.register('providers.removeLocal', (params) => exclusive(async () => {
    // Checked in the queue's turn: a turn started while the removal waited behind a reload keeps its agent.
    const id = params.providerId;
    const summary = typeof id === 'string' ? core.providers.summary(id) : undefined;
    if (summary === undefined) throw notFound(`unknown provider ${String(id)}`, { providerId: id });
    if (summary.source !== 'user') {
      throw refused(`${summary.name} ships with Boite and cannot be removed; turn it off instead`, { providerId: id, field: 'providerId', expected: 'a provider added on this machine' });
    }
    const threads = core.journal.listThreads().filter((thread) => thread.providerId === id);
    if (threads.some((thread) => threadActive(thread.status))) {
      throw refused(`a turn of ${summary.name} is still running: stop it first`, { providerId: id });
    }
    for (const thread of threads) core.threads.releaseAgent(thread.id);
    const file = core.providers.userFile(id);
    // Moved aside, not deleted: the loader reads only `*.json`, and a rename back needs no room on the disk.
    let aside: { file: string; moved: string } | null = null;
    if (file !== undefined) {
      const moved = `${file}${REMOVING}`;
      if (existsSync(file)) {
        clearRemoval(core.journal, moved);
        renameSync(file, moved);
        aside = { file, moved };
      } else if (existsSync(moved)) {
        // An earlier removal failed and could not put the file back: that copy is the provider's only one.
        aside = { file, moved };
      }
    }
    let list: ProviderList;
    try {
      // Recorded in the reload's transaction, before the clients hear the provider left: a removal they were told of
      // is one the next start keeps, and one rolled back leaves no record.
      list = await reload(aside === null ? undefined : () => commitRemoval(core.journal, aside.moved));
    } catch (error) {
      // The failed reload put the provider back: its file comes back with it, or the next reload would remove it unasked.
      if (aside !== null) {
        try { renameSync(aside.moved, aside.file); }
        catch (back) { core.log('error', `${aside.file} could not be put back after a failed removal, and comes back at the next start: ${messageOf(back)}`); }
      }
      throw error;
    }
    if (aside !== null) finishRemoval(core.journal, aside.moved, (level, message) => core.log(level, message));
    return list;
  }));
}
