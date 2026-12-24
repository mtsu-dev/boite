import { existsSync, readFileSync, realpathSync, mkdirSync, mkdtempSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { tmpdir } from 'node:os';
import { pathToFileURL } from 'node:url';
import { createRequire } from 'node:module';
import { AGENT_ENV, DSH_AUTO_MODEL, DSH_CONTEXT_WINDOW, DSH_DEFAULT_EFFORT, DSH_EFFORT_LEVELS, DSH_GATEWAY_ROUTE, type PermissionMode } from '@boite/contracts';
import { removeDir } from '../../fs-retry.ts';
import type { ProbeContext, SessionContext } from '../types.ts';
import { sessionMcp } from '../mcp.ts';
import { isolatedCli } from './cli.ts';
import { relay } from './relay.ts';
import sdk from './sdk.plugin.js' with { type: 'text' };
import compaction from './compaction.plugin.js' with { type: 'text' };

/**
 * The agent sees one model name whatever source the thread picked, so a session
 * resumes and forks across a change of source: the relay alone knows the route.
 */
export const selection = (effort: string | null = null) => {
  const reasoningEffort = effort ?? DSH_DEFAULT_EFFORT;
  if (!DSH_EFFORT_LEVELS.some(level => level.id === reasoningEffort)) throw Error('Unsupported dsh effort');
  return { provider: 'douane', model: DSH_GATEWAY_ROUTE, reasoningEffort };
};

export function preset(mode: PermissionMode): string {
  switch (mode) {
    case 'default':
    case 'plan': return 'read-only';
    case 'bypassPermissions':
    case 'yolo': return 'danger-full-access';
    case 'dontAsk': return 'workspace-no-approval';
    default: return 'workspace-write';
  }
}

function cleanEnv(home: string) {
  const env: Record<string, string> = {};
  for (const key of ['PATH', 'Path', 'SystemRoot', 'WINDIR', 'PATHEXT', 'ComSpec', 'LANG', 'LC_ALL', 'TZ']) {
    const value = process.env[key];
    if (value) env[key] = value;
  }
  return { ...env, HOME: home, USERPROFILE: home, DSH_HOME: home, DSH_TELEMETRY_MODE: 'OFF',
    DSH_RELAY_KEY: 'local', DSH_PRIMARY_RUNTIME: '', TERM: 'dumb' };
}

export type LaunchContext = SessionContext | ProbeContext;

function hooks(home: string, executable: string) {
  return ['claude', 'codex'].flatMap(dialect => {
    const configPath = join(home, 'hooks', dialect + '.json');
    if (!existsSync(configPath)) return [];
    const id = 'dsh-hooks-' + (dialect === 'claude' ? 'claude-code' : dialect);
    const pkg = '@deepseek-ai/' + id;
    try {
      const cli = createRequire(realpathSync(executable));
      const path = cli.resolve(pkg);
      const version = (file: string) => JSON.parse(readFileSync(join(dirname(file), '..', 'package.json'), 'utf8')).version;
      if (version(realpathSync(executable)) !== version(path)) throw Error('version mismatch');
      return [{ id, name: pathToFileURL(path).href, config: { configPath } }];
    } catch {
      throw Error(configPath + ' needs ' + pkg + ' installed alongside dsh at the same version');
    }
  });
}

export function profile(ctx: LaunchContext, executable: string, refuse: (message: string) => void) {
  const session = 'thread' in ctx ? ctx : null;
  const mode = session?.thread.permissionMode ?? 'plan';
  const home = ctx.accountEnv.DSH_HOME;
  if (!home) throw Error('Expected an isolated DSH_HOME for DeepSeek Harness');
  const bridges = session && session.thread.contextMode?.hooks !== false && !session.mochi ? hooks(home, executable) : [];
  const dir = mkdtempSync(join(tmpdir(), 'boite-dsh-'));
  let cli: ReturnType<typeof isolatedCli>;
  let server: ReturnType<typeof relay> | undefined;
  let mcp: ReturnType<typeof sessionMcp> = null;
  const dispose = () => {
    void cli?.close();
    mcp?.release();
    void server?.close();
    void removeDir(dir);
  };
  try {
    server = relay(ctx.accountEnv, 'dsh-' + (session?.thread.id ?? crypto.randomUUID()), session?.thread.model ?? DSH_AUTO_MODEL, {
      billed: source => {
        ctx.log('info', 'dsh: billing_source=' + source);
        if (source !== 'go') refuse('dsh: Douane did not confirm OpenCode Go billing');
      },
      routed: route => ctx.log('info', 'dsh: source=' + route),
    });
    const env: Record<string, string> = cleanEnv(home);
    env.TMPDIR = env.TMP = env.TEMP = dir;
    cli = session ? isolatedCli(session, env, dir) : undefined;
    mcp = session ? sessionMcp(session, env) : null;
    mkdirSync(home, { recursive: true, mode: 0o700 });
    const write = (name: string, source: string) => {
      const file = join(dir, name);
      writeFileSync(file, source, { mode: 0o600 });
      return file;
    };
    const policy = session?.backgroundCompaction?.();
    const limit = policy?.tokens ?? session?.autoCompactTokens?.();
    const thresholdRatio = limit ? Math.min(1, limit / DSH_CONTEXT_WINDOW) : 0.8;
    const instructions = session?.compactionSummary?.();
    if (policy?.tokens || instructions) env.BOITE_COMPACTION = JSON.stringify({ ...policy, instructions });
    env.DSH_PERMISSION_MODE = preset(mode) === 'workspace-no-approval' ? 'workspace-write' : preset(mode);
    const servers = Object.fromEntries(Object.entries(mcp?.entries ?? {}).map(([name, entry]) =>
      [name, { transport: 'streamable-http', url: entry.url,
        headers: { Authorization: 'Bearer ${credential:' + AGENT_ENV.token + '}' } }]));
    const disabled = [
      'llm-deepseek', 'llm-deepseek-account', 'web-search-deepseek', 'web-deepseek-api',
      'session-telemetry-otel', 'session-log-deepseek', 'tool-plugin-manager', 'tool-cordis',
      'tool-subagent', 'tool-subagent-fork', 'tool-subagent-control', 'tool-agent-team', 'tool-workflow', 'tool-schedule',
    ];
    if (!session || session.mochi || session.thread.contextMode?.instructions === false) disabled.push('agent-instructions', 'tool-skill');
    const allow = session?.thread.contextMode?.tools;
    const patch = [
      ...(allow ? [{ id: 'tool-registry-native', config: { allow } }] : []),
      ...disabled.map(id => ({ id, disabled: true })),
      { id: 'llm-pi-ai', config: { providers: { douane: {
        displayName: 'DeepSeek via Douane', apiKeyEnv: 'DSH_RELAY_KEY', api: 'openai-completions',
        baseURL: server.baseURL, reasoning: 'max', defaultContextWindow: DSH_CONTEXT_WINDOW, defaultMaxTokens: 128000,
        models: [{ id: DSH_GATEWAY_ROUTE, name: 'DeepSeek V4.1 Flash', input: ['text', 'image'],
          compat: { thinkingFormat: 'deepseek' }, reasoningEfforts: { off: null, low: 'low', high: 'high', max: 'max' } }],
      } } } },
      { id: 'agent-default-model', config: { provider: 'douane', model: DSH_GATEWAY_ROUTE } },
      { id: 'mcp-manager', config: { servers } },
      { id: 'approval', config: { policy: mode === 'dontAsk' || preset(mode) === 'danger-full-access' ? 'never' : 'ask' } },
      { id: 'permission', config: { presets: {
        'read-only': { sandbox: 'read-only', approval: 'ask' },
        'workspace-write': { sandbox: 'workspace-write', approval: 'ask' },
        'workspace-no-approval': { sandbox: 'workspace-write', approval: 'never' },
        'danger-full-access': { sandbox: 'danger-full-access', approval: 'never' },
      } } },
      { id: 'sdk-jsonrpc-server', disabled: true },
      { id: 'compaction-basic', disabled: true },
      { insert: [
      ...bridges,
      { id: 'boite-sdk', inject: ['sdkAppStartup', 'loader'], name: pathToFileURL(write('sdk.mjs', sdk)).href,
        config: { maxTokensAsSuccess: false, startupWaitMs: 5000 } },
      { id: 'boite-compaction', name: pathToFileURL(write('compaction.mjs', compaction)).href,
        config: { thresholdRatio, retainRatio: thresholdRatio * 0.2 } },
      ] },
    ];
    return { env, home, dir, dispose, cliDir: cli ? dir : undefined, patch: write('cordis.patch.yml', JSON.stringify(patch)) };
  } catch (error) {
    dispose();
    throw error;
  }
}
