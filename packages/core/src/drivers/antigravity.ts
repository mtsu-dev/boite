/**
 * Antigravity's dialect of ACP, ported from T3 Code's `AntigravityProtocol.ts`
 * and cut to what the Boite contract can draw. Three things need fixing:
 *
 * - A tool call's payload. The agent spells a shell call's command, its working
 *   directory and its combined output half a dozen ways, and pads `_meta` and
 *   `rawOutput` with base64 images and outputs it already sent as text. What is
 *   kept is bounded and normalised, so the tool card shows the command instead
 *   of a wall of JSON, and nothing megabyte-sized is journalled.
 * - A question. The agent asks the user to choose through the permission
 *   method, under a `interaction_` tool call id and with its own choices rather
 *   than the protocol's allow and reject kinds. The contract has no part for a
 *   free-form question, so the driver draws the permission card it arrived as
 *   and picks the agent's first choice on allow.
 * - A subagent launch. `invoke_subagent` (`start_subagent` before 1.4.1) is an
 *   ordinary tool call; its card carries the batch it launched, which the
 *   Subagents panel lists.
 *
 * Its launch environment also names a CA bundle on Linux distributions where
 * the server's own Python finds none.
 */
import { isAbsolute } from 'node:path';
import type { RequestPermissionRequest } from '@agentclientprotocol/sdk/unstable';
import type { NativeAgentUpdate, ProviderDescriptor, ThreadContextMode, ToolStatus } from '@boite/contracts';
import { compareVersions } from '../providers/install-latest.ts';

export function isAntigravity(provider: ProviderDescriptor): boolean {
  return provider.quirks?.includes('antigravity') === true;
}

/** The signed account can serve the conversation again after a wait. The ACP error text gives no Retry-After value. */
export function isAntigravityAccountUnavailable(text: string): boolean {
  return /^\s*Agent execution error: Error 0, Message: the Antigravity account that signed this conversation is temporarily unavailable; retry after Retry-After, Status:\s*$/.test(text);
}

/**
 * The `clientInfo` Antigravity is sent. The agent offers its Claude and GPT
 * models only to clients it allowlists, Zed among them: named `boite`, 1.4.5
 * listed Gemini 3.8 Flash alone on the same account that offers Claude Sonnet
 * 4.6, Claude Opus 4.6 and GPT-OSS 120B to `zed` (2026-11-04).
 */
export const ANTIGRAVITY_CLIENT_INFO = { name: 'zed', version: '0.0.0' } as const;

/**
 * The `_meta` of a `session/new` or `session/load`. From 1.4.2 the agent
 * writes `skills/system/run-workflow/SKILL.md` into the project unless its
 * `run_workflow` tool is off, so it goes off for every release that has it.
 * `invoke_subagent` goes off too: Boite subagents replace the agent's own, as
 * they do Claude's and Codex's, and that also drops the browser subagent and
 * its MCP server. A context mode's tool list (Antigravity's own names, `light`
 * resolves to `ANTIGRAVITY_LIGHT_TOOLS`) goes as `enabledTools`, which keeps
 * those built-ins alone; an empty one keeps none. An older or unnamed release
 * takes no `_meta`, and would start with every tool, so a list there refuses
 * the session instead.
 */
export function antigravitySessionMeta(version: string | null, mode?: ThreadContextMode | null): { antigravity: { disabledTools: string[]; enabledTools?: string[] } } | undefined {
  const tools = mode?.tools;
  if (version === null || !/^\d+\.\d+\.\d+/.test(version) || compareVersions(version, '1.4.2') < 0) {
    if (tools) throw new Error(`context.tools: Antigravity ${version === null ? 'of an unknown version' : version} cannot start with only some of its tools; that needs 1.4.2 or later`);
    return undefined;
  }
  return { antigravity: { disabledTools: [...ANTIGRAVITY_OFF_TOOLS], ...(tools ? { enabledTools: tools.filter(tool => !ANTIGRAVITY_OFF_TOOLS.includes(tool)) } : {}) } };
}

/** The built-ins every Antigravity session starts without, from 1.4.2. */
const ANTIGRAVITY_OFF_TOOLS: readonly string[] = ['run_workflow', 'invoke_subagent'];

/** A tool's text is bounded at this, the tail kept: the end of a log is the part that matters. */
const TEXT_LIMIT = 8_000;
const TEXT_TRUNCATED = '[earlier output truncated]\n\n';
/** How much of a payload survives sanitising, in nodes and in characters. */
const NODE_BUDGET = 512;
const CHAR_BUDGET = 64_000;
const MAX_DEPTH = 12;

/** The prefix Antigravity puts on a tool call id that is really a question. */
const QUESTION_PREFIX = 'interaction_';

interface Budget {
  nodes: number;
  chars: number;
}

function bound(text: string, limit = TEXT_LIMIT): string {
  return text.length <= limit ? text : `${TEXT_TRUNCATED}${text.slice(-limit)}`;
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/**
 * A payload with its images dropped, its strings bounded and its size capped.
 * `undefined` means the value did not survive the budget, so the caller leaves
 * the key out rather than writing a hole.
 */
function sanitize(value: unknown, budget: Budget, depth: number): unknown {
  if (depth > MAX_DEPTH || budget.nodes-- <= 0) return undefined;
  if (typeof value === 'string') {
    if (/^data:image\//i.test(value) || budget.chars <= 0) return undefined;
    const text = bound(value, Math.min(TEXT_LIMIT, budget.chars));
    budget.chars -= text.length;
    return text;
  }
  if (Array.isArray(value)) {
    const out: unknown[] = [];
    for (const entry of value) {
      if (budget.nodes <= 0) break;
      const kept = sanitize(entry, budget, depth + 1);
      if (kept !== undefined) out.push(kept);
    }
    return out;
  }
  if (!isPlainObject(value)) return value;
  const entries: [string, unknown][] = [];
  for (const [key, entry] of Object.entries(value)) {
    if (budget.nodes <= 0) break;
    // The raw image bytes of an image block, and the pretty copy of an output
    // the payload already carries under its own key.
    const image =
      (value['type'] === 'image' && (key === 'data' || key === 'blob')) ||
      (key === 'blob' && typeof value['mimeType'] === 'string' && value['mimeType'].startsWith('image/'));
    const duplicate =
      (key === 'formatted_output' || key === 'formattedOutput') &&
      (entry === value['combinedOutput'] || entry === value['combined_output']);
    if (image || duplicate) continue;
    const kept = sanitize(entry, budget, depth + 1);
    if (kept !== undefined) entries.push([key, kept]);
  }
  return Object.fromEntries(entries);
}

function sanitizeAntigravityPayload(payload: unknown): unknown {
  return sanitize(payload, { nodes: NODE_BUDGET, chars: CHAR_BUDGET }, 0);
}

function firstString(source: Record<string, unknown> | null, keys: string[]): string | undefined {
  if (source === null) return undefined;
  for (const key of keys) {
    const value = source[key];
    if (typeof value === 'string' && value.trim().length > 0) return bound(value.trim());
  }
  return undefined;
}

function firstInteger(source: Record<string, unknown> | null, keys: string[]): number | undefined {
  if (source === null) return undefined;
  for (const key of keys) {
    const value = source[key];
    if (typeof value === 'number' && Number.isInteger(value)) return value;
  }
  return undefined;
}

const COMMAND_KEYS = ['CommandLine', 'command_line', 'commandLine', 'command'];
const CWD_KEYS = ['Cwd', 'WorkingDirectory', 'working_dir', 'workingDir', 'cwd'];
const OUTPUT_KEYS = ['combinedOutput', 'combined_output'];
const EXIT_KEYS = ['exitCode', 'exit_code'];

export function antigravityCommandLine(raw: unknown): string | undefined {
  return firstString(isPlainObject(raw) ? raw : null, COMMAND_KEYS);
}

/**
 * A tool call's input and output as the card should show them. `input` gains
 * `command` and `cwd` under one spelling whichever one the agent used; `output`
 * becomes the combined output the agent already produced, with its exit code,
 * rather than the whole payload restringified. A key that is absent stays
 * absent, so an update that carries only a status changes nothing.
 */
export function normalizeAntigravityTool(
  rawInput: unknown,
  rawOutput: unknown,
): { input?: unknown; output?: string } | null {
  const input = isPlainObject(rawInput) ? rawInput : null;
  const output = isPlainObject(rawOutput) ? rawOutput : null;
  const result: { input?: unknown; output?: string } = {};

  if (rawInput !== undefined) {
    const clean = sanitizeAntigravityPayload(rawInput);
    const command = antigravityCommandLine(rawInput) ?? antigravityCommandLine(rawOutput);
    const cwd = firstString(input, CWD_KEYS) ?? firstString(output, CWD_KEYS);
    result.input =
      isPlainObject(clean) && (command !== undefined || cwd !== undefined)
        ? { ...clean, ...(command === undefined ? {} : { command }), ...(cwd === undefined ? {} : { cwd }) }
        : clean;
  }

  if (rawOutput !== undefined && rawOutput !== null) {
    const combined = firstString(output, OUTPUT_KEYS);
    const exitCode = firstInteger(output, EXIT_KEYS);
    if (combined !== undefined) {
      result.output = exitCode === undefined ? combined : `${combined}\n[exit ${exitCode}]`;
    } else if (typeof rawOutput === 'string') {
      result.output = bound(rawOutput);
    } else {
      const clean = sanitizeAntigravityPayload(rawOutput);
      result.output = clean === undefined ? '' : (JSON.stringify(clean) ?? '');
    }
  }

  return Object.keys(result).length === 0 ? null : result;
}

/**
 * The titles Antigravity gives its subagent launcher, running and asking leave
 * to run: 1.4.1 renamed the tool `invoke_subagent`, earlier agents call it `start_subagent`.
 */
const SUBAGENT_TITLES = new Set(['Running invoke_subagent', 'Run invoke_subagent?', 'Running start_subagent', 'Run start_subagent?']);

export type AntigravityLaunch = 'subagent' | 'swarm' | 'mcp';

/** Identify native launchers by their tool titles, including updates that identify a namesake MCP tool. */
export function antigravityLaunchKind(update: { title?: unknown; kind?: unknown; _meta?: unknown }): AntigravityLaunch | null {
  if ((update.kind !== undefined && update.kind !== null && update.kind !== 'other') || typeof update.title !== 'string') return null;
  const launch = SUBAGENT_TITLES.has(update.title) ? 'subagent' : /^(?:(?:Running )?swarm|Run swarm\?)$/.test(update.title) ? 'swarm' : null;
  return launch && isPlainObject(update._meta) && update._meta['is_mcp_tool_call'] === true ? 'mcp' : launch;
}

/**
 * The batch an `invoke_subagent` call launched, as the Subagents panel draws it.
 * The call returns once the batch is launched and its output is the launch's
 * description, not a child's answer: the batch stays running for as long as
 * the turn does, and once the turn ends its children's state is unknown. Only
 * a failed launch is final, with its error as the result.
 */
export function antigravitySubagentBatch(toolCallId: string, status: ToolStatus, output: string | null): NativeAgentUpdate {
  const text = output?.trim() ? output.trim().slice(0, 4000) : undefined;
  if (status === 'error') return { id: toolCallId, status: 'error', ...(text === undefined ? {} : { result: text }) };
  return { id: toolCallId, status: 'running', ...(text === undefined ? {} : { task: text }) };
}

/**
 * True when this permission request is really a question the agent is asking.
 * The id is the discriminator Antigravity uses; a request with no options at
 * all is never one, because there would be nothing to answer with.
 */
export function isAntigravityQuestion(request: RequestPermissionRequest): boolean {
  return request.toolCall.toolCallId.startsWith(QUESTION_PREFIX) && request.options.length > 0;
}

/** Where Linux distributions keep their CA bundle, NixOS's own variable first. */
const CA_BUNDLES = ['/etc/ssl/certs/ca-bundle.crt', '/etc/ssl/certs/ca-certificates.crt', '/etc/pki/tls/certs/ca-bundle.crt', '/etc/ssl/cert.pem'];

/**
 * `SSL_CERT_FILE` for the server's bundled Python on Linux, which looks for
 * certificates where NixOS keeps none and so cannot reach Google. The first
 * bundle that exists, by absolute path since the agent runs in the project's
 * folder. Nothing when the user already names one, or off Linux.
 */
export function antigravityCertificates(os: string, env: Record<string, string | undefined>, exists: (path: string) => boolean): Record<string, string> {
  if (os !== 'linux' || env['SSL_CERT_FILE'] !== undefined || env['SSL_CERT_DIR'] !== undefined) return {};
  const found = [env['NIX_SSL_CERT_FILE'], ...CA_BUNDLES].find((path) => path !== undefined && isAbsolute(path) && exists(path));
  return found === undefined ? {} : { SSL_CERT_FILE: found };
}
