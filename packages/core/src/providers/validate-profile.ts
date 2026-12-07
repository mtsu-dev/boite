// OS profiles and protocol-specific executable checks.
import type { OsProfile, Protocol, ProviderDescriptor } from '@boite/contracts';
import { piArgs, PI_SESSION_OPTIONS, PI_VALUED } from '../drivers/pi/args.ts';
import { OS_KEYS } from './expand.ts';
import { reject, asObject, asString, asArray, checkKeys, checkAgentEnv, checkNotPath } from './validate-primitives.ts';
import { checkCandidate, checkInstall, checkUpdate } from './validate-install.ts';

function checkProfile(value: unknown, file: string, field: string): OsProfile {
  const obj = asObject(value, file, field);
  checkKeys(obj, ['detect', 'executable', 'launch', 'install', 'update', 'isolation', 'env', 'unsetEnv', 'session', 'close'], file, field);

  const detectRaw = asObject(obj['detect'] ?? {}, file, `${field}.detect`);
  checkKeys(detectRaw, ['command', 'file'], file, `${field}.detect`);
  const detect: OsProfile['detect'] = {};
  if (detectRaw['command'] !== undefined) detect.command = asString(detectRaw['command'], file, `${field}.detect.command`);
  if (detectRaw['file'] !== undefined) detect.file = asString(detectRaw['file'], file, `${field}.detect.file`);

  const executable = asArray(obj['executable'] ?? [], file, `${field}.executable`).map((entry, index) =>
    checkCandidate(entry, file, `${field}.executable[${index}]`),
  );

  const profile: OsProfile = {
    detect,
    executable,
    isolation: checkAgentEnv(obj['isolation'] ?? {}, file, `${field}.isolation`),
  };

  if (obj['launch'] !== undefined) {
    const launch = asObject(obj['launch'], file, `${field}.launch`);
    checkKeys(launch, ['args'], file, `${field}.launch`);
    const args = asArray(launch['args'] ?? [], file, `${field}.launch.args`).map((entry, index) =>
      asString(entry, file, `${field}.launch.args[${index}]`),
    );
    profile.launch = { args };
  }

  if (obj['close'] !== undefined) {
    const close = asObject(obj['close'], file, `${field}.close`);
    checkKeys(close, ['processes'], file, `${field}.close`);
    const processes = asArray(close['processes'] ?? [], file, `${field}.close.processes`).map((entry, index) =>
      asString(entry, file, `${field}.close.processes[${index}]`),
    );
    profile.close = { processes };
  }

  if (obj['env'] !== undefined) profile.env = checkAgentEnv(obj['env'], file, `${field}.env`);

  if (obj['unsetEnv'] !== undefined) {
    profile.unsetEnv = asArray(obj['unsetEnv'], file, `${field}.unsetEnv`).map((entry, index) => {
      const name = asString(entry, file, `${field}.unsetEnv[${index}]`);
      checkNotPath(name, file, `${field}.unsetEnv[${index}]`);
      return name;
    });
  }

  if (obj['session'] !== undefined) {
    profile.session = asArray(obj['session'], file, `${field}.session`).map((entry, index) =>
      asString(entry, file, `${field}.session[${index}]`),
    );
  }

  if (obj['install'] !== undefined) profile.install = checkInstall(obj['install'], file, `${field}.install`);
  if (obj['update'] !== undefined) profile.update = checkUpdate(obj['update'], file, `${field}.update`);

  return profile;
}

export function checkProfiles(value: unknown, file: string, protocol: Protocol): ProviderDescriptor['profiles'] {
  const profilesRaw = asObject(value, file, 'profiles');
  checkKeys(profilesRaw, OS_KEYS, file, 'profiles');
  const profiles: ProviderDescriptor['profiles'] = {};
  for (const os of OS_KEYS) {
    if (profilesRaw[os] === undefined) continue;
    profiles[os] = checkProfile(profilesRaw[os], file, `profiles.${os}`);
    // pi binds an inline key to whichever provider its own reading of the other flags starts on, and Boite changes
    // those (a named model, a light context, a one-shot without extensions): a key there could reach another
    // provider. A provider's environment variable or pi's own login is bound to one provider.
    if (protocol === 'pi') {
      // Read as pi does, each option with its value: a value that spells an option is the value.
      const read = piArgs(profiles[os]!.launch?.args ?? []);
      const key = read.find(({ words }) => words[0] === '--api-key');
      if (key) {
        reject(file, `profiles.${os}.launch.args[${key.at}]`, "no --api-key: the provider's own variable in env (ANTHROPIC_API_KEY, OPENAI_API_KEY) or a pi /login", 'pi binds --api-key to whichever provider it starts on, so Boite cannot keep it on one provider');
      }
      // Boite gives every launch its session: `--session-id` and `--session-dir`, a side question's `--session` copy, a
      // probe's or one-shot's `--no-session`. pi 1.6.1 exits on `--session-id` beside `--continue`, `--resume` or
      // `--session`, `--no-session` would keep the transcript in memory only, and `--fork` would start another each time.
      const session = read.find(({ words }) => PI_SESSION_OPTIONS.has(words[0]!));
      if (session) {
        reject(file, `profiles.${os}.launch.args[${session.at}]`, `no ${session.words[0]}: Boite opens and resumes each thread's session itself`, `pi would exit on ${session.words[0]} beside the session Boite gives it, or lose that session`);
      }
      // pi 1.6.1 exits on a `--provider` without a `--model` ("--provider requires --model"), so every launch Boite
      // leaves to the profile, a fallback title or side question included, would fail.
      const provider = read.find(({ words }) => words[0] === '--provider' && words.length === 2);
      if (provider && !read.some(({ words }) => words[0] === '--model' && words.length === 2)) {
        reject(file, `profiles.${os}.launch.args[${provider.at}]`, '--provider with a --model, or neither', 'pi 1.6.1 exits on --provider without --model');
      }
      // pi reads every argument after `--` as the prompt's text, the ones Boite adds after the profile's included.
      const separator = read.find(({ words }) => words[0] === '--');
      if (separator) {
        reject(file, `profiles.${os}.launch.args[${separator.at}]`, 'no --', 'pi reads every argument after -- as text, so the session, mode and model Boite adds would be lost');
      }
      // An option left without its value would take the first argument Boite adds after the profile's.
      const last = read.at(-1);
      if (last && last.words.length === 1 && PI_VALUED.has(last.words[0]!)) {
        reject(file, `profiles.${os}.launch.args[${last.at}]`, `a value after ${last.words[0]}`, `pi would read the next argument Boite adds as the value of ${last.words[0]}`);
      }
    }
    // Only these drivers launch the program with the descriptor's arguments after
    // it, which is what `node <script>` needs; the SDK and app-server drivers do not.
    if (protocol !== 'pi' && protocol !== 'acp') {
      profiles[os]!.executable.forEach((candidate, index) => {
        if (candidate.kind === 'npm') {
          reject(file, `profiles.${os}.executable[${index}].kind`, 'path or file for this protocol', `an npm candidate needs the pi or acp protocol, not ${protocol}`);
        }
      });
    }
  }
  if (Object.keys(profiles).length === 0) {
    reject(file, 'profiles', 'at least one of: windows, linux, macos', 'profiles must describe at least one OS');
  }
  return profiles;
}
