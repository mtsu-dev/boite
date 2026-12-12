import {
  PLUGIN_MANIFEST_FILE,
  RpcErrorCode,
  pluginSettingProblem,
  pluginSettingValues,
  readPluginSource,
  type PluginAppState,
  type PluginManifest,
  type PluginPermission,
  type PluginPool,
  type PluginPreview,
  type PluginState,
  type PluginUiBundle,
  type RpcEventName,
  type RpcEvents,
  type RpcMethodName,
  type RpcParams,
  type RpcResult,
} from '@boite/contracts';
import { RpcFailure } from '../client';
import { appCommands, FAKE_RELEASES, fakePluginPools, fakePlugins, PLUGIN_STEPS, poolCommands, runningGateway } from './plugins-seed';
import { INSTALL_STEP_MS } from './providers';
import { FAKE_UI, HELLO_MANIFEST, fakeDigest } from './plugins-ui-seed';

type PluginMethod = Extract<RpcMethodName, `plugins.${string}`>;
type Handlers = { [M in PluginMethod]: (params: RpcParams<M>) => RpcResult<M> | Promise<RpcResult<M>> };

interface PluginHost {
  emit<E extends Extract<RpcEventName, 'plugins.updated' | 'plugin.settings.changed' | 'plugins.uiUpdated'>>(event: E, payload: RpcEvents[E]): void;
  now(): number;
  nextId(): number;
  delayMs(): number;
}

/** Owns plugin state and installation cancellation for one in-memory client. */
export class FakePlugins {
  private readonly host: PluginHost;
  /** The interfaces' digest the clients were last told, as the core's `#uiDigest`. */
  #uiDigest: string | null = null;

  constructor(host: PluginHost) {
    // Every plugin change may change what `plugins.ui` serves: tell the clients when it did.
    this.host = { ...host, emit: (event, payload) => {
      host.emit(event, payload);
      if (event === 'plugins.updated' || event === 'plugin.settings.changed') this.#uiChanged();
    } };
    this.#uiDigest = this.#uiSetDigest();
  }
  close(): void { for (const [id, run] of this.#pluginRuns) this.#pluginRuns.set(id, run + 1); }
  handles(method: RpcMethodName): method is PluginMethod { return Object.hasOwn(this.handlers, method); }
  async call(method: PluginMethod, params: unknown): Promise<unknown> { return this.handlers[method](params as never); }
  /** The loopback port a gateway plugin listens on, Douane's default when it is not listed. */
  gatewayPort(id: string): number { return this.#plugins.find((entry) => entry.id === id)?.gateway?.port ?? 8787; }
  /** Whether that gateway answers now. */
  gatewayRunning(id: string): boolean { return this.#plugins.find((entry) => entry.id === id)?.gateway?.status === 'running'; }
  private readonly handlers: Handlers = {
    'plugins.list': () => { return structuredClone(this.#plugins).sort((a, b) => (Number(b.origin === 'recommended') - Number(a.origin === 'recommended')) || (a.origin === 'recommended' ? 0 : a.id.localeCompare(b.id))); },
    'plugins.inspect': (params) => { return this.#inspectPlugin(params); },
    'plugins.add': (params) => { return this.#addPlugin(params.previewId, params.grants); },
    'plugins.install': (params) => {
      const plugin = this.#requirePlugin(params.id);
      if (plugin.status === 'installing') return structuredClone(plugin);
      if (plugin.status === 'rejected' && plugin.origin === 'url') {
        throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${plugin.id} was refused (${plugin.rejected?.message ?? ''}). Remove it, then add it again from its URL.` });
      }
      // As the core's: the grants sent, else all on a first install and what was granted on an update.
      if (plugin.requested !== undefined) {
        const requested = plugin.requested;
        const kept = plugin.version === null || plugin.permissions === undefined ? requested : requested.filter((name) => (plugin.granted ?? plugin.permissions ?? []).includes(name));
        plugin.granted = params.grants === undefined ? kept : checkGrants(params.grants, requested, plugin.id);
      }
      Object.assign(plugin, { status: 'installing', progress: 0, error: null });
      this.host.emit('plugins.updated', structuredClone(plugin));
      void this.#runPluginInstall(plugin.id);
      return structuredClone(plugin);
    },
    'plugins.setGrants': (params) => {
      const plugin = this.#requirePlugin(params.id);
      if (plugin.status !== 'installed') throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${plugin.id} is not installed; its permissions are granted at install` });
      if (plugin.permissions === undefined) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${plugin.id} is a schema 1 plugin: its processes hold the owner token, which no grant narrows` });
      plugin.granted = checkGrants(params.grants, plugin.permissions, plugin.id);
      this.host.emit('plugins.updated', structuredClone(plugin));
      return structuredClone(plugin);
    },
    'plugins.cancel': (params) => {
      const plugin = this.#requirePlugin(params.id);
      if (plugin.status !== 'installing') return structuredClone(plugin);
      this.#pluginRuns.set(plugin.id, (this.#pluginRuns.get(plugin.id) ?? 0) + 1);
      if (plugin.origin === 'url' && plugin.version === null) return this.#dropPlugin(plugin);
      Object.assign(plugin, { status: plugin.version ? 'installed' : 'not-installed', progress: 0 });
      this.host.emit('plugins.updated', structuredClone(plugin));
      return structuredClone(plugin);
    },
    'plugins.uninstall': (params) => {
      const plugin = this.#requirePlugin(params.id);
      if (plugin.status === 'installing') throw new RpcFailure({ code: RpcErrorCode.Refused, message: 'Wait for the current plugin operation before uninstalling.' });
      this.#pluginRuns.set(plugin.id, (this.#pluginRuns.get(plugin.id) ?? 0) + 1);
      if (plugin.origin === 'url') return this.#dropPlugin(plugin);
      // The core kills the app and deletes its directory, `app.json` with it: what is left is a fresh, enabled app.
      const app: PluginAppState | null = plugin.app === null ? null : { enabled: true, autostart: true, status: 'stopped', pid: null, exitCode: null, error: null, startedAt: null };
      // A gateway's data directory stays; its program and `gateway.json` go.
      const gateway = plugin.gateway == null ? null : { ...plugin.gateway, enabled: true, autostart: true, status: 'stopped' as const, pid: null, version: null, startedAt: null, error: null };
      Object.assign(plugin, { status: 'not-installed', version: null, progress: 0, error: null, rejected: null, app, gateway, enabled: true, settingValues: pluginSettingValues(plugin.settings ?? [], {}) });
      this.host.emit('plugins.updated', structuredClone(plugin));
      return structuredClone(plugin);
    },
    'plugins.accounts': (params) => {
      const plugin = this.#requirePlugin(params.id);
      if (plugin.status !== 'installed') throw new RpcFailure({ code: RpcErrorCode.Refused, message: `Install ${plugin.id} first.` });
      if (plugin.enabled === false) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${plugin.id} is turned off. Turn it on in Settings > Plugins first.`, data: { id: plugin.id, enabled: false } });
      return structuredClone(this.#pluginPools[plugin.id] ?? []);
    },
    'plugins.accountAction': (params) => {
      const plugin = this.#requirePlugin(params.id);
      if (plugin.status !== 'installed') throw new RpcFailure({ code: RpcErrorCode.Refused, message: `Install ${plugin.id} first.` });
      if (plugin.enabled === false) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${plugin.id} is turned off. Turn it on in Settings > Plugins first.`, data: { id: plugin.id, enabled: false } });
      const pools = this.#pluginPools[plugin.id] ?? [];
      const pool = pools.find((pool) => pool.provider === params.provider);
      if (pool && params.action === 'switch') for (const account of pool.accounts) account.active = account.email === params.email;
      if (pool && params.action === 'remove') pool.accounts = pool.accounts.filter((a) => a.email !== params.email);
      return structuredClone(pools);
    },
    'plugins.app': (params) => {
      const plugin = this.#requirePlugin(params.id);
      if (!['start', 'stop', 'restart'].includes(params.action)) {
        throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'plugin app action must be start, stop or restart' });
      }
      if (plugin.status !== 'installed') throw new RpcFailure({ code: RpcErrorCode.Refused, message: `Install ${plugin.id} first.` });
      if (plugin.enabled === false) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${plugin.id} is turned off. Turn it on in Settings > Plugins first.`, data: { id: plugin.id, enabled: false } });
      if (plugin.app === null) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${plugin.id} provides no desktop app.` });
      plugin.app = params.action === 'stop'
        ? { ...plugin.app, enabled: false, status: 'stopped', pid: null, startedAt: null, error: null }
        : this.#running(plugin.app);
      this.host.emit('plugins.updated', structuredClone(plugin));
      return structuredClone(plugin);
    },
    'plugins.gateway': (params) => {
      if (!['start', 'stop', 'restart'].includes(params.action)) {
        throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'plugin gateway action must be start, stop or restart' });
      }
      const plugin = this.#requirePlugin(params.id);
      if (plugin.status !== 'installed') throw new RpcFailure({ code: RpcErrorCode.Refused, message: `Install ${plugin.id} first.` });
      if (plugin.enabled === false) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${plugin.id} is turned off. Turn it on in Settings > Plugins first.`, data: { id: plugin.id, enabled: false } });
      if (plugin.gateway == null) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${plugin.id} provides no gateway.` });
      plugin.gateway = params.action === 'stop'
        ? { ...plugin.gateway, enabled: false, status: 'stopped', pid: null, version: null, startedAt: null, error: null }
        : { ...runningGateway(plugin.version, 4000 + this.host.nextId(), this.host.now()), autostart: plugin.gateway.autostart };
      this.host.emit('plugins.updated', structuredClone(plugin));
      return structuredClone(plugin);
    },
    'plugins.autostart': (params) => {
      const plugin = this.#requirePlugin(params.id);
      if (plugin.status !== 'installed') throw new RpcFailure({ code: RpcErrorCode.Refused, message: `Install ${plugin.id} first.` });
      if (plugin.enabled === false) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${plugin.id} is turned off. Turn it on in Settings > Plugins first.`, data: { id: plugin.id, enabled: false } });
      if (plugin.app === null && plugin.gateway == null) throw new RpcFailure({ code: RpcErrorCode.Refused, message: `${plugin.id} provides no desktop app or gateway to start with Boite.` });
      if (plugin.app !== null) plugin.app = { ...plugin.app, autostart: params.autostart };
      if (plugin.gateway != null) plugin.gateway = { ...plugin.gateway, autostart: params.autostart };
      this.host.emit('plugins.updated', structuredClone(plugin));
      return structuredClone(plugin);
    },
    'plugins.ui': () => this.#uiBundles(),
    'plugins.checkUpdates': (params) => { return this.#checkUpdates(params?.id); },
    'plugins.command': (params) => {
      const known = this.#plugins.flatMap((plugin) => plugin.status === 'installed' && plugin.enabled !== false ? plugin.adds?.commands ?? [] : []);
      if (!known.includes(params.name)) {
        const expected = known.length === 0 ? 'no installed plugin provides a command' : `one of ${known.join(', ')}`;
        throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `boite ${params.name} is no boite command and no installed plugin provides it; plugin commands: ${known.join(', ') || 'none'}`, data: { field: 'name', expected } });
      }
      return { exitCode: 0, stdout: `${params.name}: nothing to report in the in-memory client.\n`, stderr: '', truncated: false };
    },
    'plugins.setEnabled': (params) => {
      const plugin = this.#requirePlugin(params.id);
      if (typeof params.enabled !== 'boolean') throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'enabled must be true or false', data: { field: 'enabled', expected: 'true or false' } });
      if (plugin.status !== 'installed' && plugin.status !== 'error') throw new RpcFailure({ code: RpcErrorCode.Refused, message: `Install ${plugin.id} first: only an installed plugin turns off and on.` });
      if (plugin.enabled !== params.enabled) {
        plugin.enabled = params.enabled;
        // Off stops what it runs and leaves its choices; on starts again what was left enabled.
        if (plugin.app) plugin.app = params.enabled ? (plugin.app.enabled ? this.#running(plugin.app) : plugin.app) : { ...plugin.app, status: 'stopped', pid: null, startedAt: null, error: null };
        if (plugin.gateway) plugin.gateway = params.enabled
          ? (plugin.gateway.enabled ? { ...runningGateway(plugin.version, 4000 + this.host.nextId(), this.host.now()), autostart: plugin.gateway.autostart } : plugin.gateway)
          : { ...plugin.gateway, status: 'stopped', pid: null, version: null, startedAt: null, error: null };
        this.host.emit('plugins.updated', structuredClone(plugin));
      }
      return structuredClone(plugin);
    },
    'plugins.settings.get': (params) => {
      const plugin = this.#requireInstalled(params.id, 'its settings come from its manifest');
      return pluginSettingValues(plugin.settings ?? [], plugin.settingValues ?? {});
    },
    'plugins.settings.set': (params) => {
      const plugin = this.#requireInstalled(params.id, 'its settings come from its manifest');
      const declared = plugin.settings ?? [];
      if (params.values === null || typeof params.values !== 'object' || Array.isArray(params.values)) {
        throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'values must be an object of setting keys and values', data: { field: 'values', expected: 'an object of setting keys and values' } });
      }
      for (const [key, value] of Object.entries(params.values)) {
        const setting = declared.find((entry) => entry.key === key);
        if (setting === undefined) {
          const expected = declared.length === 0 ? `none: ${plugin.id} declares no settings` : `one of ${declared.map((entry) => entry.key).join(', ')}`;
          throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `${plugin.id} declares no setting ${key}; expected ${expected}`, data: { field: `values.${key}`, expected } });
        }
        const problem = pluginSettingProblem(setting, value);
        if (problem !== null) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `${plugin.id} setting ${key} must be ${problem}, got ${JSON.stringify(value)}`, data: { field: `values.${key}`, expected: problem } });
      }
      plugin.settingValues = pluginSettingValues(declared, { ...plugin.settingValues, ...params.values });
      this.host.emit('plugin.settings.changed', { id: plugin.id, values: structuredClone(plugin.settingValues) });
      this.host.emit('plugins.updated', structuredClone(plugin));
      return structuredClone(plugin);
    },
    'plugins.dev': (params) => {
      const plugin = this.#plugins.find((entry) => entry.origin === 'dev' && entry.devPath === params.path);
      const expected = `an absolute path to a folder holding ${PLUGIN_MANIFEST_FILE}`;
      if (!plugin) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `plugin dev path must be ${expected}, got ${JSON.stringify(params.path)}`, data: { field: 'path', expected } });
      this.host.emit('plugins.updated', structuredClone(plugin));
      return structuredClone(plugin);
    },
  };

  /**
   * What the core's check answers, without git: each source "publishes" its
   * FAKE_RELEASES entry, offered while it is not the version installed.
   */
  async #checkUpdates(id: string | undefined): Promise<PluginState[]> {
    const sourced = this.#plugins.filter((plugin) => plugin.updates != null);
    if (id !== undefined && !sourced.some((plugin) => plugin.id === id)) {
      throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `plugin ${id} has no update source; expected a recommended plugin that names an update source: ${sourced.map((plugin) => plugin.id).join(', ')}` });
    }
    const checked = sourced.filter((plugin) => id === undefined || plugin.id === id);
    for (const plugin of checked) {
      plugin.updates = { ...plugin.updates!, checking: true };
      this.host.emit('plugins.updated', structuredClone(plugin));
    }
    await new Promise((resolve) => setTimeout(resolve, this.host.delayMs() * 10));
    // The page reads these against the wall clock, not the fake's.
    const at = Date.now();
    for (const plugin of checked) {
      const release = FAKE_RELEASES[plugin.id];
      const offered = release !== undefined && plugin.status !== 'installing' && release.version !== plugin.version;
      plugin.updates = { ...plugin.updates!, checking: false, checkedAt: at, nextCheckAt: at + 6 * 3_600_000, error: null, ignored: null,
        available: offered ? { version: release.version, commit: release.commit, checkedAt: at } : null };
      if (offered) Object.assign(plugin, { availableVersion: release.version, artifact: release.artifact });
      this.host.emit('plugins.updated', structuredClone(plugin));
    }
    return structuredClone(checked);
  }

  /** A desktop app the fake has just started, as the core reports it. */
  #running(app: PluginAppState | null): PluginAppState {
    return { enabled: true, autostart: app?.autostart ?? true, status: 'running', pid: 4000 + this.host.nextId(), exitCode: app?.exitCode ?? null, error: null, startedAt: this.host.now() };
  }

  #plugins: PluginState[] = fakePlugins();

  /** What the core's `plugins.ui` serves: the installed plugins left on, with an interface and the `ui` grant. */
  #uiBundles(): PluginUiBundle[] {
    const granted = (plugin: PluginState) => plugin.granted ?? plugin.permissions ?? [];
    return this.#plugins.filter((plugin) => plugin.status === 'installed' && plugin.enabled !== false && plugin.adds?.ui === true && granted(plugin).includes('ui')).map((plugin) => {
      const files = FAKE_UI[plugin.id] ?? { script: null, style: null };
      const permissions = [...granted(plugin)];
      const error = FAKE_UI[plugin.id] ? null : `The interface files of ${plugin.name} ${plugin.version ?? ''} are missing or altered. Reinstall ${plugin.name}.`;
      const digest = fakeDigest(JSON.stringify([plugin.version, permissions, error, files.script, files.style]));
      return { id: plugin.id, name: plugin.name, version: plugin.version ?? '', digest, script: files.script, style: files.style, permissions, settings: { ...plugin.settingValues }, error };
    });
  }

  #uiSetDigest(): string {
    return fakeDigest(JSON.stringify(this.#uiBundles().map((bundle) => [bundle.id, bundle.digest, bundle.settings])));
  }

  #uiChanged(): void {
    const digest = this.#uiSetDigest();
    if (digest === this.#uiDigest) return;
    this.#uiDigest = digest;
    this.host.emit('plugins.uiUpdated', { digest });
  }

  #pluginPools: Record<string, PluginPool[]> = fakePluginPools();

  #pluginPreviews = new Map<string, PluginPreview>();

  /** Bumped by cancel and uninstall, so a fake install in flight stops where it is. */
  #pluginRuns = new Map<string, number>();

  // -------------------------------------------------------------------------
  // Plugins
  // -------------------------------------------------------------------------

  #requirePlugin(id: string): PluginState {
    const plugin = this.#plugins.find((entry) => entry.id === id);
    if (plugin === undefined) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `unknown plugin ${id}; expected a plugin id from plugins.list`, data: { field: 'id', expected: 'a plugin id from plugins.list' } });
    return plugin;
  }

  #requireInstalled(id: string, why: string): PluginState {
    const plugin = this.#requirePlugin(id);
    if (plugin.status !== 'installed') throw new RpcFailure({ code: RpcErrorCode.Refused, message: `Install ${plugin.id} first: ${why}.` });
    return plugin;
  }

  /** A URL plugin leaves the list; the event carries it back `not-installed`, as the core's does. */
  #dropPlugin(plugin: PluginState): PluginState {
    this.#plugins = this.#plugins.filter((entry) => entry.id !== plugin.id);
    const gone: PluginState = { ...structuredClone(plugin), status: 'not-installed', version: null, progress: 0, error: null, rejected: null, app: null };
    this.host.emit('plugins.updated', structuredClone(gone));
    return gone;
  }

  async #runPluginInstall(id: string): Promise<void> {
    const run = (this.#pluginRuns.get(id) ?? 0) + 1;
    this.#pluginRuns.set(id, run);
    for (let step = 1; step <= PLUGIN_STEPS; step += 1) {
      await new Promise((resolve) => setTimeout(resolve, INSTALL_STEP_MS));
      const plugin = this.#plugins.find((entry) => entry.id === id);
      if (this.#pluginRuns.get(id) !== run || plugin === undefined) return;
      if (step < PLUGIN_STEPS) plugin.progress = Math.round((step / PLUGIN_STEPS) * 95);
      else {
        // An enabled desktop app starts once its install or update is in place.
        Object.assign(plugin, { status: 'installed', version: plugin.availableVersion, progress: 0, error: null, rejected: null });
        if (plugin.requested !== undefined) plugin.permissions = [...plugin.requested];
        // Installed, the release found is no longer an update.
        if (plugin.updates?.available != null) plugin.updates = { ...plugin.updates, available: null };
        if (plugin.app?.enabled) plugin.app = this.#running(plugin.app);
        if (plugin.gateway?.enabled) plugin.gateway = runningGateway(plugin.version, 4000 + this.host.nextId(), this.host.now());
      }
      this.host.emit('plugins.updated', structuredClone(plugin));
    }
  }

  /**
   * What the core's `plugins.inspect` answers, without git: https only, a URL
   * holding `broken` comes back refused, one holding `unreachable` is a
   * repository git cannot fetch, one holding `desktop` reads as a
   * desktop app, anything else as a Pi pool plugin named after the repository.
   */
  async #inspectPlugin(params: RpcParams<'plugins.inspect'>): Promise<PluginPreview> {
    const given = readPluginSource(params.url, params.ref);
    if (!given.ok) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: given.message, data: { field: given.field, expected: given.expected } });
    const text = given.url;
    const url = new URL(text);
    // The core takes a moment to fetch; the page shows it reading.
    await new Promise((resolve) => setTimeout(resolve, this.host.delayMs() * 10));
    const source = { url: text, ref: given.ref ?? 'HEAD', commit: 'e7d1c9a35b2f4e6d8a0c1b3f5d7e9a2c4b6d8f0e' };
    // A repository git cannot reach, as the core refuses it: git's line in the message, the reason in the data.
    if (text.includes('unreachable')) {
      throw new RpcFailure({ code: RpcErrorCode.Refused, message: `git could not fetch ${source.ref} from ${text}: fatal: unable to access '${text}/': The requested URL returned error: 400`, data: { url: text, ref: source.ref, reason: 'unreachable' } });
    }
    const base: PluginPreview = { previewId: null, source, manifest: null, rejected: null, artifact: null, platform: 'win32-x64', commands: [], replaces: null, expiresAt: this.host.now() + 600_000 };
    // A repository without a manifest at its root, as the core reports it.
    if (text.includes('no-manifest')) {
      return { ...base, rejected: { file: 'boite-plugin.json', field: '(file)', expected: 'a boite-plugin.json at the root of the repository', message: 'boite-plugin.json: (file) must be a boite-plugin.json at the root of the repository, found undefined' } };
    }
    if (text.includes('broken')) {
      return {
        ...base, rejected: {
          file: 'boite-plugin.json', field: 'artifacts.win32-x64.sha256', expected: '64 lowercase hexadecimal characters',
          message: 'boite-plugin.json: artifacts.win32-x64.sha256 must be 64 lowercase hexadecimal characters, found "TODO"'
        }
      };
    }
    const slug = (url.pathname.split('/').filter(Boolean).pop() ?? '').toLowerCase().replace(/\.git$/, '').replace(/[^a-z0-9-]+/g, '-').replace(/^-+|-+$/g, '') || 'plugin';
    const desktop = text.includes('desktop');
    const manifest: PluginManifest = {
      schema: 1, id: slug, name: slug.charAt(0).toUpperCase() + slug.slice(1).replace(/-/g, ' '), version: '1.5.0',
      description: desktop ? 'Opens a window of its own beside Boite.' : 'Saves Pi logins and switches the active one.', homepage: source.url, executable: slug,
      artifacts: { 'win32-x64': { url: `${source.url}/releases/download/v1.5.0/${slug}-win32-x64.exe`, sha256: '5a7c9e1b3d5f7a9c2e4b6d8f0a1c3e5b7d9f2a4c6e8b0d1f3a5c7e9b2d4f6a8c' } },
      provides: desktop ? { desktopApp: {} } : { accountPools: { providers: ['pi'] } }
    };
    if (text.includes('scoped')) {
      // A schema 2 desktop app run by the core's Bun: its own token, scoped to what it declares.
      Object.assign(manifest, {
        schema: 2, runtime: 'bun', description: 'Shows the threads that wait for you in a window of its own.', permissions: ['threads.read', 'ui.reveal'],
        artifacts: { any: { url: `${source.url}/releases/download/v1.5.0/${slug}.js`, sha256: '5a7c9e1b3d5f7a9c2e4b6d8f0a1c3e5b7d9f2a4c6e8b0d1f3a5c7e9b2d4f6a8c' } },
        provides: { desktopApp: {}, slashCommands: [{ name: 'waiting', description: 'Lists the threads that wait for you.', prompt: 'List the threads that wait for me.' }] },
      });
    }
    if (text.includes('bureau')) {
      // A schema 2 app asking for most of the domains, one of them dangerous: what the consent dialog draws at its fullest.
      Object.assign(manifest, {
        schema: 2, runtime: 'bun', description: 'A desk for your threads and boards.', permissions: ['threads.read', 'threads.write', 'todos.read', 'todos.write', 'questions.write'],
        artifacts: { any: { url: `${source.url}/releases/download/v1.5.0/${slug}.js`, sha256: '5a7c9e1b3d5f7a9c2e4b6d8f0a1c3e5b7d9f2a4c6e8b0d1f3a5c7e9b2d4f6a8c' } },
        provides: { desktopApp: {} },
      });
    }
    if (slug === 'hello') {
      // The repository's example plugin, its manifest and interface as they are in examples/plugins/hello.
      Object.assign(manifest, structuredClone(HELLO_MANIFEST));
    }
    if (text.includes('text-only')) {
      // Skills, a prompt and slash commands: nothing to download, nothing that runs.
      delete manifest.executable; delete manifest.artifacts;
      Object.assign(manifest, { schema: 2, description: 'Review prompts.', provides: { slashCommands: [{ name: 'review', description: 'Reviews the diff.', prompt: 'Review the diff.' }] } });
    }
    const artifact = manifest.artifacts?.['win32-x64'] ?? manifest.artifacts?.any ?? null;
    const commands = manifest.executable === undefined ? [] : manifest.schema === 2
      ? [`bun ${slug}.js`, `environment: BOITE_CORE_URL=<this core> BOITE_TOKEN=<${slug}'s token: ${(manifest.permissions ?? []).join(', ')}> BOITE_PLUGIN_ID=${slug} BOITE_PLUGIN_DATA=<its data directory>`]
      : desktop ? appCommands(slug, manifest.id) : poolCommands(slug);
    const read: PluginPreview = { ...base, manifest, artifact, commands };
    const existing = this.#plugins.find((entry) => entry.id === slug);
    if (existing?.origin === 'recommended') {
      const expected = `an id no recommended plugin uses (${this.#plugins.filter((entry) => entry.origin === 'recommended').map((entry) => entry.id).join(', ')})`;
      return { ...read, rejected: { file: 'boite-plugin.json', field: 'id', expected, message: `boite-plugin.json: id must be ${expected}, found "${slug}"` } };
    }
    if (existing !== undefined && existing.source !== null && existing.source.url !== source.url) {
      const expected = `an id not already used by the plugin from ${existing.source.url}`;
      return { ...read, rejected: { file: 'boite-plugin.json', field: 'id', expected, message: `boite-plugin.json: id must be ${expected}, found "${slug}"` } };
    }
    const preview: PluginPreview = { ...read, previewId: `preview-${this.host.nextId()}`, replaces: existing?.version ?? null };
    this.#pluginPreviews.set(preview.previewId!, preview);
    return structuredClone(preview);
  }

  #addPlugin(previewId: string, grants: PluginPermission[] | undefined): PluginState {
    const preview = this.#pluginPreviews.get(previewId);
    const manifest = preview?.manifest;
    // A preview is read once and only within its ten minutes, as the core's is.
    if (preview !== undefined && preview.expiresAt <= this.host.now()) this.#pluginPreviews.delete(previewId);
    if (preview === undefined || manifest == null || preview.expiresAt <= this.host.now()) {
      throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: 'plugin preview is unknown or expired; inspect the URL again' });
    }
    const requested = manifest.schema === 1 ? undefined : [...(manifest.permissions ?? [])];
    // Checked before the preview is spent, as the core checks the owner's ticks against the manifest they saw.
    const granted = requested === undefined ? undefined : grants === undefined ? requested : checkGrants(grants, requested, manifest.id);
    this.#pluginPreviews.delete(previewId);
    const existing = this.#plugins.find((entry) => entry.id === manifest.id);
    const pools = manifest.provides.accountPools?.providers ?? [];
    const app: PluginAppState | null = manifest.provides.desktopApp === undefined ? null
      : existing?.app ?? { enabled: true, autostart: true, status: 'stopped', pid: null, exitCode: null, error: null, startedAt: null };
    const plugin: PluginState = {
      id: manifest.id, name: manifest.name, origin: 'url', description: manifest.description, homepage: manifest.homepage,
      version: existing?.version ?? null, availableVersion: manifest.version, status: 'installing', progress: 0, error: null,
      source: preview.source, artifact: preview.artifact, platform: preview.platform, commands: preview.commands, pools, rejected: null, app,
      // What the core derives from the manifest it installs: the token's permissions and the names the plugin adds.
      ...(requested === undefined ? {} : { permissions: existing?.permissions ?? requested, requested, granted }),
      runsProgram: manifest.executable !== undefined,
      enabled: existing?.enabled ?? true,
      settings: structuredClone(manifest.settings ?? []),
      settingValues: pluginSettingValues(manifest.settings ?? [], existing?.settingValues ?? {}),
      adds: {
        commands: (manifest.provides.commands ?? []).map((command) => command.name), skills: (manifest.provides.skills ?? []).map((skill) => skill.name),
        slashCommands: (manifest.provides.slashCommands ?? []).map((command) => command.name), prompt: manifest.provides.prompt !== undefined,
        ...(manifest.provides.ui === undefined ? {} : { ui: true }),
      },
    };
    if (existing !== undefined) Object.assign(existing, plugin);
    else this.#plugins.push(plugin);
    this.#pluginPools[manifest.id] ??= pools.map((provider) => ({ provider, accounts: [] }));
    this.host.emit('plugins.updated', structuredClone(plugin));
    void this.#runPluginInstall(manifest.id);
    return structuredClone(plugin);
  }
}

/** The core's `checkGrants`: distinct names among what the manifest asks for, else refused naming the entry. */
function checkGrants(grants: unknown, requested: readonly PluginPermission[], id: string): PluginPermission[] {
  const expected = `an array of distinct permissions ${id} asks for: ${requested.join(', ') || 'none'}`;
  if (!Array.isArray(grants)) throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `grants must be ${expected}`, data: { field: 'grants', expected } });
  grants.forEach((name: unknown, index) => {
    if (typeof name !== 'string' || !(requested as readonly string[]).includes(name) || grants.indexOf(name) !== index) {
      throw new RpcFailure({ code: RpcErrorCode.InvalidParams, message: `grants[${index}] must be one of ${expected}; got ${JSON.stringify(name)}`, data: { field: `grants[${index}]`, expected } });
    }
  });
  return [...grants] as PluginPermission[];
}
