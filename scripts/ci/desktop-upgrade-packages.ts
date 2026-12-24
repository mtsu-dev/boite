/** A package of each kind: put on the machine as a person does, then replaced as the updater of the shell does. */
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readdirSync, renameSync, rmSync, statSync, utimesSync } from 'node:fs';
import { dirname, join } from 'node:path';

export interface Installation {
  /** What starts the app. */
  readonly program: string;
  install(file: string): Promise<void>;
  /** What the updater does once the core has ended and the shell is about to. */
  update(file: string): Promise<void>;
  /** The package starts the app itself after an update. */
  readonly startsItself: boolean;
}

export async function run(command: string[], env: Record<string, string | undefined> = process.env): Promise<string> {
  const child = Bun.spawn(command, { env, stdin: 'ignore', stdout: 'pipe', stderr: 'pipe', windowsHide: true });
  const [stdout, stderr] = await Promise.all([new Response(child.stdout).text(), new Response(child.stderr).text(), child.exited]);
  if (child.exitCode !== 0) throw new Error(`${command.join(' ')} ended with ${child.exitCode}: ${(stdout + stderr).slice(-2000)}`);
  return stdout;
}

/** `tauri-plugin-updater` puts the old file aside on the same disk and writes the new one at its path. */
function appImage(directory: string): Installation {
  const program = join(directory, 'Applications', 'Boite.AppImage');
  return {
    program, startsItself: false,
    async install(file) {
      mkdirSync(dirname(program));
      copyFileSync(file, program);
      chmodSync(program, 0o755);
    },
    async update(file) {
      const aside = mkdtempSync(join(dirname(program), 'tauri_current_app')), { mode } = statSync(program);
      renameSync(program, join(aside, 'current_app.AppImage'));
      copyFileSync(file, program);
      chmodSync(program, mode);
      rmSync(aside, { recursive: true });
    },
  };
}

/** It asks for a password with `pkexec dpkg -i`; a machine without a person at it has `sudo`, its last resort. */
const deb: Installation = {
  program: '/usr/bin/boite-shell', startsItself: false,
  async install(file) { await run(['sudo', 'apt-get', 'install', '-y', '--allow-downgrades', file]); },
  async update(file) { await run(['sudo', 'dpkg', '-i', file]); },
};

/** The new app is unpacked on the same disk, and the two folders change places. */
function application(directory: string): Installation {
  const app = join(directory, 'Applications', 'Boite.app');
  const unpack = async (file: string): Promise<string> => {
    const folder = mkdtempSync(join(directory, 'tauri_updated_app'));
    await run(['/usr/bin/tar', '-xzf', file, '-C', folder]);
    return join(folder, readdirSync(folder).find(name => name.endsWith('.app'))!);
  };
  return {
    program: join(app, 'Contents', 'MacOS', 'boite-shell'), startsItself: false,
    async install(file) {
      mkdirSync(dirname(app));
      renameSync(await unpack(file), app);
    },
    async update(file) {
      const fresh = await unpack(file);
      chmodSync(fresh, 0o755);
      renameSync(app, join(dirname(fresh), 'before'));
      renameSync(fresh, app);
      utimesSync(app, new Date(), new Date());
      rmSync(dirname(fresh), { recursive: true });
    },
  };
}

/** `platform/windows_installer.rs`: the installer beside the data, opened through the Windows shell. */
function nsis(data: string, environment: Record<string, string | undefined>): Installation {
  const open = async (file: string, options: string): Promise<void> => {
    const command = `$run = Start-Process -FilePath '${file}' -ArgumentList '${options}' -WindowStyle Hidden -PassThru; $null = $run.Handle; $run.WaitForExit(); exit $run.ExitCode`;
    await run([join(process.env.SystemRoot!, 'System32', 'WindowsPowerShell', 'v1.0', 'powershell.exe'), '-NoProfile', '-NonInteractive', '-Command', command], environment);
  };
  return {
    program: join(process.env.LOCALAPPDATA!, 'Boite', 'boite-shell.exe'), startsItself: true,
    async install(file) { await open(file, '/S'); },
    async update(file) {
      const prepared = join(data, 'verified-update.exe');
      copyFileSync(file, prepared);
      await open(prepared, '/S /UPDATE /R /ARGS ');
    },
  };
}

export function installation(file: string, directory: string, data: string, environment: Record<string, string | undefined>): Installation {
  if (file.endsWith('.AppImage')) return appImage(directory);
  if (file.endsWith('.deb')) return deb;
  if (file.endsWith('.app.tar.gz')) return application(directory);
  if (file.endsWith('.exe')) return nsis(data, environment);
  throw new Error(`Expected an AppImage, a .deb, an .app.tar.gz or an installer: ${file}`);
}
