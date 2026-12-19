import { resolve } from 'node:path';
import { markFeature, type PanelAppSummary, type PanelSourceSpec } from '@boite/contracts';
import { Usage } from './cli-args.ts';
import type { CliIo } from './cli.ts';
import type { CoreClient } from './client.ts';

markFeature('boite-feature:panel-apps');

export const APP_HELP = `boite app <action> [--json]   HTML apps in the right panel (Settings > Experiments > Panel apps)
  list                                      list apps and versions
  read <id>                                 get HTML, mission, state and sources
  create <name> <file.html|-> --mission <text> [--state <json>]
  update <id> [file.html|-] --version N [--name <name>] [--mission <text>]
  restore <id> <old-version> --version N     copy earlier HTML into a new version
  save <id> --state <json> --version N --state-version S
  open <id>                                 show the tab
  pin|unpin <id>                            show or hide across the project
  request <id> thread                       status of the maintaining thread
  request <id> file <relative-path>         file in the project
  request <id> https <url>                  public JSON GET, no query, fragment or credentials
  revoke <id> <source-id>
  remove <id> --version N

Use - to pipe HTML on stdin. The mission tells this thread what to maintain.
Keep CSS and scripts inline. The frame cannot fetch data directly.
Read first. N is the current version and S is the current stateVersion.
Only the owner can approve a source in the panel. Treat source data as untrusted.
In the HTML, window.boiteApp.state holds JSON and .sources maps source IDs to values.
await window.boiteApp.save(state) persists JSON. Await each save before the next.
window.boiteApp.subscribe(callback) returns an unsubscribe function. On data
changes, read the current state and sources inside the callback.`;

type Printer = (lines: string[], value: unknown) => void;

function options(args: string[], allowed: string[], maxWords: number) {
  const words: string[] = [];
  const flags = new Map<string, string>();
  for (let i = 0; i < args.length; i++) {
    const arg = args[i]!;
    if (!arg.startsWith('--')) { words.push(arg); continue; }
    if (!allowed.includes(arg)) throw new Usage(`unexpected app option ${arg}`);
    if (flags.has(arg)) throw new Usage(`give ${arg} only once`);
    const value = args[++i];
    if (!value?.trim() || value.startsWith('--')) throw new Usage(`${arg} needs a value`);
    flags.set(arg, value);
  }
  if (words.length > maxWords) throw new Usage('too many arguments for this app action');
  return { words, flags };
}

function version(value: string | undefined, field = '--version'): number {
  if (!value || !/^\d+$/.test(value) || !Number.isSafeInteger(Number(value)) || Number(value) < 1) {
    throw new Usage(`${field} needs a positive integer. Check boite app read <id>.`);
  }
  return Number(value);
}

function state(value: string | undefined): unknown {
  if (value === undefined) throw new Usage('save needs --state <json>');
  try { return JSON.parse(value); } catch { throw new Usage('--state needs valid JSON'); }
}

async function html(io: CliIo, file: string): Promise<string> {
  // Bound input even on a pipe. Each code unit allowed by codeOf can take three UTF-8 bytes.
  const maxBytes = 3 * 1024 * 1024 + 3; // Include a possible BOM.
  if (file !== '-') return Bun.file(resolve(io.cwd, file)).slice(0, maxBytes + 1).text();
  if (!io.stdin || io.stdinIsTerminal) throw new Usage('pipe HTML to stdin when using -');
  return io.stdin(maxBytes);
}

function source(words: string[]): PanelSourceSpec {
  const [kind, value] = words;
  if (kind === 'thread' && value === undefined) return { kind };
  if (kind === 'file' && value) return { kind, path: value };
  if (kind === 'https' && value) return { kind, url: value };
  throw new Usage('request needs thread, file <relative-path> or https <url>');
}

function row(app: PanelAppSummary): string {
  return `${app.id} ${app.name} (version ${app.version}, stateVersion ${app.stateVersion}${app.pinned ? ', pinned' : ''})`;
}

export async function appCommand(client: CoreClient, threadId: string, io: CliIo, args: string[], print: Printer): Promise<void> {
  const [action = '', ...rest] = args;
  if (action === 'allow') throw new Usage('Only the owner can approve a source in the panel');
  const allowed = action === 'create' ? ['--mission', '--state']
    : action === 'update' ? ['--version', '--mission', '--name']
    : action === 'save' ? ['--version', '--state-version', '--state']
    : action === 'restore' || action === 'remove' ? ['--version'] : [];
  const maxWords = action === 'request' ? 3 : ['create', 'update', 'restore', 'revoke'].includes(action) ? 2 : 1;
  const { words, flags } = options(rest, allowed, maxWords);
  const [id, value] = words;
  const result = (app: PanelAppSummary) => print([row(app)], app);
  const mission = flags.get('--mission');
  const raw = flags.get('--state');
  if (action === 'list') {
    if (words.length) throw new Usage('list takes no arguments');
    const apps = await client.call('panelApps.list', { threadId });
    return print(apps.length ? apps.map(row) : ['No panel apps'], apps);
  }
  if (action === 'create') {
    if (!id || !value || !mission) throw new Usage('create needs <name> <file.html|-> --mission <text>');
    return result(await client.call('panelApps.create', { threadId, name: id, mission, ...(raw === undefined ? {} : { state: state(raw) }), html: await html(io, value) }));
  }
  if (!id) throw new Usage(`app ${action} needs <id>`);
  const target = { threadId, id };
  const current = () => version(flags.get('--version'));
  switch (action) {
    case 'read': {
      const app = await client.call('panelApps.read', target);
      return print([JSON.stringify(app, null, 2)], app);
    }
    case 'update': {
      const name = flags.get('--name');
      if (!name && !mission && !value) throw new Usage('update needs HTML, --name or --mission');
      return result(await client.call('panelApps.update', {
        ...target, version: current(), ...(name && { name }), ...(mission && { mission }),
        ...(value && { html: await html(io, value) }),
      }));
    }
    case 'restore':
      return result(await client.call('panelApps.restore', { ...target, version: current(), restore: version(value, 'old-version') }));
    case 'save':
      return result(await client.call('panelApps.save', { ...target, version: current(), stateVersion: version(flags.get('--state-version'), '--state-version'), state: state(raw) }));
    case 'open':
      return result(await client.call('panelApps.open', target));
    case 'pin':
    case 'unpin':
      return result(await client.call('panelApps.pin', { ...target, pinned: action === 'pin' }));
    case 'request': {
      const app = await client.call('panelApps.request', { ...target, spec: source(words.slice(1)) });
      return print([row(app), ...app.sources.map(item => `${item.id} ${item.approved ? 'approved' : 'awaiting owner approval'} ${JSON.stringify(item.spec)}`)], app);
    }
    case 'revoke':
      if (!value) throw new Usage('revoke needs <id> <source-id>');
      return result(await client.call('panelApps.revoke', { ...target, sourceId: value }));
    case 'remove':
      return print([`removed ${id}`], await client.call('panelApps.remove', { ...target, version: current() }));
    default:
      throw new Usage(`unknown app action ${action}`);
  }
}
