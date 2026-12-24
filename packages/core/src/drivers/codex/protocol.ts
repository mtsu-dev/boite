import type { HookOutcome, NativeAgentUpdate, PermissionMode, ThreadContextMode, ToolStatus } from '@boite/contracts';

/** `hook/completed` statuses as the ledger counts them; `running` is not an end. */
export const HOOK_OUTCOMES: Record<string, HookOutcome> = {
  completed: 'ok',
  failed: 'failed',
  blocked: 'blocked',
  stopped: 'stopped',
};

/** What the agent sees as `clientInfo.name`. */
export const CLIENT_NAME = 'boite';
/**
 * `turn/settings/update` changes the effort and the service tier of a running
 * turn, and the app-server refuses it unless the thread opened with this
 * feature and `initialize` with the `experimentalApi` capability (codex
 * 0.160.1, where the feature is listed "under development"). An older codex
 * ignores the unknown feature with one `configWarning`.
 */
export const LIVE_TURN_SETTINGS = { 'features.step_model_switching': true } as const;
/** The answer to `initialize`; `userAgent` is `<client>/<version> (<system>)`. */
export type CodexInitialized = { userAgent?: string } | null;
/**
 * The minor of the app-server's `0.<minor>.<patch>`, for a key an older codex
 * refuses. A version that does not read, or a source build's `0.0.0`, counts as
 * the newest.
 */
export const codexMinor = (answer: CodexInitialized): number => Number(/^[^/]+\/0\.(\d+)\./.exec(answer?.userAgent ?? '')?.[1]) || Infinity;
/**
 * Subagents in Boite are Boite conversations; Codex's own `spawn_agent` family
 * stays off. `agents.enabled` does it for a model whose catalog entry names a
 * subagent version, as every GPT-6 one does in codex 0.177.4: the feature
 * switches alone leave it the tools there. Before 0.145 Codex reads that key as
 * a role and refuses the thread.
 */
export const noNativeSubagents = (codex: number): Record<string, boolean> => ({
  ...(codex < 145 ? {} : { 'agents.enabled': false }), 'features.multi_agent': false, 'features.multi_agent_v2': false,
});

/**
 * Config overrides every `thread/start`, `thread/resume` and `thread/fork` of a
 * conversation sends, layered by Codex above the user's and the project's
 * `config.toml`.
 *
 * - Codex 0.152 made the `update_plan` checklist tool opt-in; Boite draws it as
 *   the thread's tasks.
 * - Codex waits `mcp_optional_startup_grace_ms` for the MCP servers before the
 *   first model request and leaves out any still starting, so a cold `npx` or
 *   `uvx` server, or a slow bridge, has no tools on the first turn of a new
 *   process. 10 s covers most slow starts; a server that hangs delays only that
 *   first turn by 10 s. The key is read by codex 0.162.1.
 */
export const THREAD_CONFIG = {
  'tools.update_plan.enabled': true,
  mcp_optional_startup_grace_ms: 10_000,
} as const;

/**
 * Plugins and apps bring MCP servers of their own. Both go off at launch, not
 * with the thread: the app-server fetches the plugin catalog as it starts.
 * These follow the launch args, so they also win over a `features.plugins=true`
 * there. The user's own MCP servers are turned off by name at `thread/start`.
 */
export const NO_PLUGINS = ['--config', 'features.plugins=false', '--config', 'features.apps=false'] as const;

/**
 * Codex's optional tools, which `light` turns off as a block: Codex keeps no
 * list of tools by name, only these features. Its shell, `apply_patch` and the
 * checklist stay. (`features.shell_tool=false` would drop the shell too, which
 * protected execution does; a context mode keeps it.)
 */
export const NO_OPTIONAL_TOOLS: Record<string, unknown> = { web_search: 'disabled', ...Object.fromEntries([
  'browser_use', 'browser_use_external', 'computer_use', 'in_app_browser', 'image_generation', 'view_image', 'memories',
].map(feature => [`features.${feature}`, false])) };

/**
 * Codex's skills catalog, which goes with the instructions: the user's and the
 * host's. The bundled ones are `contextArgs`'s.
 */
const NO_SKILLS = { 'skills.include_instructions': false, 'features.skip_host_skill_discovery': true } as const;

/**
 * What a context mode leaves out on the command line, since the app-server
 * reads it outside any thread: plugins and apps as it starts, the bundled
 * skills when it lists the `/name` menu. The rest is `contextConfig`'s.
 */
export function contextArgs(mode: ThreadContextMode | null | undefined): string[] {
  return [
    ...(!mode || mode.mcp ? [] : NO_PLUGINS),
    ...(mode?.instructions === false ? ['--config', 'skills.bundled.enabled=false'] : []),
  ];
}

/**
 * What a thread in a context mode leaves out in its own `config`, above the
 * user's `config.toml` and launch arguments, `--enable` included. MCP servers
 * go off by name there too (`threadConfig`), plugins and apps in `contextArgs`.
 * Instructions: every folder's AGENTS.md and the skills catalog. The user's
 * global `$CODEX_HOME/AGENTS.md` has no switch, so `instructions` is in the
 * mode's `partly`. A thread with no tool (`TOOL_FREE_CONTEXT`) or `light`'s
 * tools (`partly` names `tools`) loses the optional tools; for no tool at all,
 * its `plan` mode keeps the sandbox read-only with no network.
 *
 * `mochi`: a mochi's own turn, which runs none of the user's hooks and reads no
 * AGENTS.md of a folder. The user's global `$CODEX_HOME/AGENTS.md` and skills
 * still reach it (docs/internals/mochis.md#its-brain-and-nothing-else).
 */
export function contextConfig(mode: ThreadContextMode | null | undefined, mochi = false): Record<string, unknown> {
  return {
    ...(mode?.hooks !== false && !mochi ? {} : { 'features.hooks': false }),
    ...(mode?.instructions !== false && !mochi ? {} : { project_doc_max_bytes: 0 }),
    ...(mode?.instructions === false ? NO_SKILLS : {}),
    ...(mode?.tools?.length === 0 || mode?.partly?.includes('tools') ? NO_OPTIONAL_TOOLS : {}),
  };
}

/**
 * `user`, the launch arguments of the user's profile, then `ours`, Boite's
 * own, with a `--disable` for each feature `ours` turns off with `--config
 * features.<name>=false` that `user` turns on with `--enable`: codex 0.174.0
 * applies `--enable` after every `--config`, whatever their order, and only
 * `--disable` beats it. A feature the user's own arguments both turn off and
 * on stays as codex settles it. Added only then, since `--disable` of a
 * feature an older codex does not know stops it at launch.
 */
export function overUserEnables(user: readonly string[], ours: readonly string[]): string[] {
  const enabled = new Set<string>();
  user.forEach((arg, at) => {
    if (arg === '--enable' && user[at + 1] !== undefined) enabled.add(user[at + 1]!);
    else if (arg.startsWith('--enable=')) enabled.add(arg.slice('--enable='.length));
  });
  const off = [...enabled].filter(feature => ours.includes(`features.${feature}=false`));
  return [...user, ...ours, ...off.flatMap(feature => ['--disable', feature])];
}

export const STDERR_MAX = 400;

/**
 * The model id that means "the agent keeps its own", the same spelling the ACP
 * driver uses. It is the descriptor's only model, and it is never sent on the
 * wire: Codex would refuse it as a model name.
 */
export const AGENT_OWN_MODEL = 'default';

/**
 * `localAudio` since 0.177, which refuses any other extension ("unsupported
 * audio format"); Codex has no video input yet.
 */
export const CODEX_MEDIA = { audio: ['wav', 'mp3', 'm4a', 'webm', 'ogg'] } as const;

/** How long a probe waits for `initialize` and `model/list` before giving up. */
export const PROBE_TIMEOUT_MS = 20_000;

/** `model/list` pages; a cursor loop that never ends is a bug, not a model list. */
export const PROBE_MAX_PAGES = 10;

/** How long a failed request waits for the child's exit before blaming itself. */
export { EXIT_GRACE_MS } from '../exit.ts';

/** Codex names no tool for a shell command, so the card carries the usual one. */
export const COMMAND_TOOL_NAME = 'Bash';
/** The Codex `sleep` item, drawn as a tool card. */
export const SLEEP_TOOL_NAME = 'Sleep';

/** Nor for a patch: `fileChange` is the apply-patch item under another name. */
export const FILE_CHANGE_TOOL_NAME = 'ApplyPatch';

/** `item/permissions/requestApproval`: a wider sandbox for the rest of the turn. */
export const PERMISSIONS_TOOL_NAME = 'Permissions';

// ---------------------------------------------------------------------------
// The slice of the generated protocol this driver speaks
// ---------------------------------------------------------------------------

/** `AskForApproval`, minus the `granular` object this driver never sends. */
type AskForApproval = 'untrusted' | 'on-request' | 'never';

/** `SandboxMode`. */
type SandboxMode = 'read-only' | 'workspace-write' | 'danger-full-access';

/** `TurnStatus`. */
type CodexTurnStatus = 'completed' | 'interrupted' | 'failed' | 'inProgress';

/** `TurnError`. */
export interface CodexTurnError {
  message?: string;
  /** `CodexErrorInfo`: a code such as `serverOverloaded` or `usageLimitExceeded`, or a one-key object. */
  codexErrorInfo?: unknown;
}

/** `Turn`, the fields an answer or a `turn/completed` is read for. */
export interface CodexTurnRecord {
  id: string;
  status: CodexTurnStatus;
  error?: CodexTurnError | null;
}

/** `HookRunSummary`, what `hook/completed` carries (0.157.1), the fields read. */
export interface CodexHookRun {
  eventName: string;
  sourcePath: string;
  status: 'running' | 'completed' | 'failed' | 'blocked' | 'stopped';
  entries?: { kind: 'warning' | 'stop' | 'feedback' | 'context' | 'error'; text: string }[];
}

/** `HooksListResponse`: every hook Codex found for each cwd, and whether it trusts it. */
export interface CodexHooksListed {
  data?: {
    hooks?: {
      eventName: string;
      sourcePath: string;
      enabled?: boolean;
      trustStatus: 'managed' | 'untrusted' | 'trusted' | 'modified';
    }[];
  }[];
}

/** `TokenUsageBreakdown`. */
export interface CodexTokenUsage {
  totalTokens?: number;
  inputTokens?: number;
  outputTokens?: number;
  cachedInputTokens?: number;
  cacheWriteInputTokens?: number;
}

/** `ReasoningEffortOption`: the effort id plus the sentence the server describes it with. */
interface CodexReasoningEffortOption {
  reasoningEffort?: string;
  description?: string;
}

/** `Model`, the fields the probe reads. The rest of the record is not Boite's business. */
export interface CodexModel {
  id?: string;
  displayName?: string;
  hidden?: boolean;
  isDefault?: boolean;
  supportedReasoningEfforts?: CodexReasoningEffortOption[];
  serviceTiers?: { id: string; name: string; description?: string }[];
  /** Older catalogs advertised only the extra tier ids. */
  additionalSpeedTiers?: string[];
  defaultReasoningEffort?: string;
  /** `InputModality` values: `text`, `image`, `audio` as of 0.177. Absent on older servers. */
  inputModalities?: string[];
}

/** `ModelListResponse`. */
export interface CodexModelListResponse {
  data?: CodexModel[];
  nextCursor?: string | null;
}

/**
 * `ThreadItem`, flattened. The wire is a tagged union of twenty-odd variants
 * and this driver draws four of them, so the fields are read off one shape
 * rather than discriminated: an item type nobody maps is dropped.
 */
export interface CodexItem {
  type: string;
  id: string;
  /** Completed agent messages carry their final public text. */
  text?: string;
  status?: string;
  command?: string;
  cwd?: string | null;
  aggregatedOutput?: string | null;
  exitCode?: number | null;
  source?: string;
  processId?: string | null;
  changes?: unknown;
  server?: string;
  tool?: string;
  arguments?: unknown;
  result?: unknown;
  error?: { message?: string } | null;
  contentItems?: unknown;
  /** `agentMessage`: `async` when the agent asked without stopping. */
  delivery?: string | null;
  /** `agentMessage` with `delivery: "async"`: what it asks, with option labels. */
  questions?: { title?: string; options?: string[] | null }[] | null;
  /** `sleep`: how long the agent waits before it goes on. */
  durationMs?: number;
  receiverThreadIds?: string[];
  prompt?: string | null;
  model?: string | null;
  agentsStates?: Record<string, { status: string; message?: string | null } | undefined>;
  agentThreadId?: string;
  agentPath?: string;
  kind?: string;
}

/**
 * One entry of `item/tool/requestUserInput`'s `questions`. `options` is null on
 * a free-text question and, when it is a list, its entries are either plain
 * strings or objects: both spellings are read, because the wire has carried
 * both and neither is worth a refusal.
 */
export interface CodexQuestion {
  id?: string;
  header?: string;
  question?: string;
  isOther?: boolean;
  isSecret?: boolean;
  options?: unknown;
}

/**
 * The thread's permission mode as the pair Codex takes: `approvalPolicy`
 * (`AskForApproval`) and `sandbox` (`SandboxMode`). Both go out on
 * `thread/start` and `thread/resume`.
 *
 * `acceptEdits` is the same pair as `default`: Codex has no "edits without
 * asking, commands with asking" step, and a workspace-write sandbox already
 * lets it edit inside the folder without a question. `plan` is the read-only
 * pair, so nothing can be written and nothing is ever asked.
 *
 * Unlike ACP's `session/set_mode`, Codex has no call that changes the pair on a
 * live thread, so the mode is part of the session key: changing it opens a new
 * process, which resumes the same Codex thread id with the new pair.
 */
export const MODE_POLICY: Record<PermissionMode, { approvalPolicy: AskForApproval; sandbox: SandboxMode }> = {
  default: { approvalPolicy: 'on-request', sandbox: 'workspace-write' },
  acceptEdits: { approvalPolicy: 'on-request', sandbox: 'workspace-write' },
  plan: { approvalPolicy: 'never', sandbox: 'read-only' },
  bypassPermissions: { approvalPolicy: 'never', sandbox: 'danger-full-access' },
  yolo: { approvalPolicy: 'never', sandbox: 'danger-full-access' },
  dontAsk: { approvalPolicy: 'never', sandbox: 'danger-full-access' },
};

/**
 * When Codex asks and who answers, on every `thread/start`, `thread/resume` and
 * `thread/fork`: always the user, on a card. With no reviewer named, codex
 * 0.180 has a model review the requests on OpenAI's own provider, and a resumed
 * or forked thread keeps the reviewer it last ran with. A managed policy that
 * imposes its reviewer still wins, without a refusal. A codex without the field
 * (0.100) ignores it.
 */
export const approvalsOf = (policy: { approvalPolicy: AskForApproval }) => ({ approvalPolicy: policy.approvalPolicy, approvalsReviewer: 'user' as const });

/**
 * The environment of a read-only session. Codex runs its commands in the first
 * `pwsh` on the PATH, and a PowerShell from the Microsoft Store cannot start
 * under the Windows sandbox's restricted token (`CreateProcessAsUserW failed: 5`,
 * codex-cli 0.166, 2026-11-04), so the session could not even read a file.
 * Without the Store's folders on its PATH, Codex falls back to Windows
 * PowerShell, which starts. The mode is part of the session key, so no session
 * with another mode shares this process.
 */
export function readOnlyEnv<Env extends Record<string, string | undefined>>(env: Env, platform: string = process.platform, shellOn: (path: string) => string | null = path => Bun.which('pwsh', { PATH: path })): Env {
  if (platform !== 'win32') return env;
  const key = Object.keys(env).find(name => name.toUpperCase() === 'PATH');
  const path = key === undefined ? undefined : env[key];
  if (key === undefined || !path) return env;
  const inStore = (place: string) => /[\\/]WindowsApps([\\/]|$)/i.test(place);
  const shell = shellOn(path);
  if (shell === null || !inStore(shell)) return env;
  return { ...env, [key]: path.split(';').filter(folder => !inStore(folder)).join(';') };
}

/** What `thread/start` and `thread/resume` answer beside the thread. */
export interface CodexThreadOpened {
  thread: { id: string };
  model?: unknown;
  modelProvider?: unknown;
}

export type Timer = ReturnType<typeof setTimeout>;

/** What one Codex `ThreadItem` is drawn as, or null when the contract has no part for it. */
export interface ToolView {
  exitCode?: number | null;
  nativeAgents?: NativeAgentUpdate[];
  name: string;
  input: unknown;
  output: string | null;
  status: ToolStatus;
}
