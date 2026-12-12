import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join, posix, resolve, win32 } from 'node:path';
import { fileURLToPath } from 'node:url';
import type { AgentCommand, ImageAttachment, ThreadContextMode } from '@boite/contracts';
import { stringify } from '../tool-text.ts';
import { resolveDataDir } from '../../paths.ts';
import { ANTHROPIC_DEFAULT, openAiCacheLife } from '../../prompt-cache.ts';
import type { PiCatalog, PiModelsFile, PromptCacheLife, SessionContext } from '../types.ts';
import { AGENT_ENV, AGENT_OWN_MODEL, SESSION_ROOT } from './protocol.ts';
import type { PiAssistantMessage, PiCommand } from './protocol.ts';

/** The OpenAI Responses shapes pi sends to OpenAI's own endpoint, with an API key or a ChatGPT login. */
const PI_OPENAI_APIS = new Set(['openai-responses', 'openai-codex-responses']);

/**
 * The prompt cache lifetime one pi request left. On Anthropic pi passes the
 * API's own split through as `cacheWrite1h`, so the lifetime is reported; a
 * pi too old to carry the field gets Anthropic's default. On OpenAI's own
 * endpoint the model's published default applies, whatever `PI_CACHE_RETENTION`
 * asks for: on a pre-5.6 model its `long` is the 24 hour retention an
 * organization already defaults to, and from 5.6 on it is the 30 minutes that
 * are the default anyway. Anything else has no published lifetime. A request
 * that wrote nothing on Anthropic names nothing, like the Claude driver.
 */
export function piCacheLife(message: PiAssistantMessage): PromptCacheLife | null {
  const usage = message.usage;
  if (message.api === 'anthropic-messages' && message.provider === 'anthropic') {
    if (usage === undefined || (usage.cacheWrite ?? 0) <= 0) return null;
    if (usage.cacheWrite1h === undefined) return ANTHROPIC_DEFAULT;
    return usage.cacheWrite1h > 0 ? { ttlSeconds: 3600, source: 'reported' } : { ttlSeconds: 300, source: 'reported' };
  }
  if (message.api !== undefined && PI_OPENAI_APIS.has(message.api) && (message.provider === 'openai' || message.provider === 'openai-codex')) {
    return openAiCacheLife(message.model ?? null);
  }
  return null;
}

/** `process.env` plus what Boite forces, plus the account's own isolation, which wins. */
export function agentEnv(accountEnv: Record<string, string>): Record<string, string | undefined> {
  return { ...process.env, ...AGENT_ENV, ...accountEnv };
}

/** One `ImageContent` per attachment, `data` and `mimeType` as `docs/rpc.md` names them. */
export function imagesOf(attachments: ImageAttachment[]): { type: 'image'; data: string; mimeType: string }[] {
  return attachments.map((attachment) => ({
    type: 'image' as const,
    data: attachment.data,
    mimeType: attachment.mimeType,
  }));
}

/** `get_commands`' list as the contract's `AgentCommand`. pi carries no argument hint. */
export function commandsOf(list: PiCommand[]): AgentCommand[] {
  const commands: AgentCommand[] = [];
  for (const entry of list) {
    if (entry.name === undefined || entry.name.length === 0) continue;
    commands.push({ name: entry.name, description: entry.description ?? null, hint: null });
  }
  return commands;
}

export function textOf(value: unknown): string {
  return typeof value === 'string' ? value : '';
}

export function numberOf(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

/**
 * A `ToolResult`, whose `content` is the block list every pi tool answers with.
 * The text blocks are the output the card shows; anything else is described
 * rather than dropped, so a card is never silently empty.
 */
export function contentText(value: unknown): string | null {
  if (value === null || value === undefined) return null;
  const content = (value as { content?: unknown }).content;
  if (!Array.isArray(content)) return stringify(value);
  const parts: string[] = [];
  for (const block of content) {
    const entry = block as Record<string, unknown>;
    if (entry['type'] === 'text') parts.push(textOf(entry['text']));
    else parts.push(`[${textOf(entry['type']) || 'content'}]`);
  }
  return parts.length === 0 ? null : parts.join('\n');
}


/**
 * Where this thread's transcript lives: its own directory under the account's
 * isolation directory, or under the core's data directory for an account on the
 * provider's own location, which must never write into the user's real `~/.pi`.
 */
export function sessionDirOf(ctx: { account: Pick<SessionContext['account'], 'isolationDir'>; thread: Pick<SessionContext['thread'], 'id'> }, threadId = ctx.thread.id): string {
  const base = ctx.account.isolationDir ?? resolveDataDir();
  return join(base, SESSION_ROOT, threadId);
}

/**
 * What a thread in a context mode leaves out on pi's command line. pi has no
 * approval gate in RPC mode, so a thread with no tool (`TOOL_FREE_CONTEXT`)
 * starts with none at all, and a tool list becomes `--tools` (pi's own names;
 * `light` resolves to `PI_LIGHT_TOOLS`). `--no-mcp` turns off pi's built-in
 * MCP extension alone, so `light` keeps the user's hook extensions;
 * `--no-extensions` drops every discovered extension, while the ones Boite
 * passes with `--extension` still load. Instructions go with the context
 * files, skills and prompt templates, and an empty `--append-system-prompt`
 * stands in for `APPEND_SYSTEM.md`, which pi reads only when no such flag is
 * given (`resource-loader.ts`).
 *
 * `mochi`: a mochi's own turn drops the instructions too. Its extensions stay:
 * one module can bring an MCP server, a hook and a guard at once, and pi
 * cannot keep one without the others.
 */
export function contextArgs(mode: ThreadContextMode | null | undefined, mochi = false): string[] {
  if (!mode && !mochi) return [];
  const tools = mode?.tools ?? null;
  return [
    ...(tools === null ? [] : tools.length === 0 ? ['--no-tools'] : ['--tools', tools.join(',')]),
    ...(mode?.mcp === false ? ['--no-mcp'] : []),
    ...(mode?.hooks === false ? ['--no-extensions'] : []),
    ...(mode?.instructions !== false && !mochi ? [] : ['--no-context-files', '--no-skills', '--no-prompt-templates', '--append-system-prompt', '']),
  ];
}

/**
 * What a session was started with. A turn that differs on any of it needs its
 * own, because pi reads all of it once, on the command line. A change from one
 * named model or level to another is not in here: pi's RPC mode takes both on
 * a running session (`set_model`, `set_thinking_level`), which `align` sends.
 * Going back to pi's own model or effort uses its startup selection, so whether
 * the thread names each one is in the key. The permission mode is not in here:
 * pi has no approval gate in RPC mode, so nothing about it ever reaches the
 * agent and changing it would drop a process for nothing.
 */
export function sessionKey(ctx: SessionContext): string {
  const model = ctx.thread.model;
  return JSON.stringify({
    protection: ctx.protectedExecution?.fingerprint ?? null,
    contextMode: ctx.thread.contextMode ?? null,
    ownModel: model === null || model === AGENT_OWN_MODEL,
    ownEffort: ctx.thread.effort === null,
    cwd: ctx.thread.cwd,
    accountId: ctx.account.id,
    providerId: ctx.provider.id,
    env: ctx.accountEnv,
  });
}

/** `PI_CODING_AGENT_DIR` as pi 1.6.1 normalizes it, else its own folder in the home. */
export function configuredAgentDir(env: Record<string, string | undefined>): string {
  const home = env['HOME'] || homedir();
  const configured = env['PI_CODING_AGENT_DIR'] || join(home, '.pi', 'agent');
  if (configured === '~') return home;
  if (configured.startsWith('~/') || (process.platform === 'win32' && configured.startsWith('~\\'))) return join(home, configured.slice(2));
  // Invalid URLs still go to pi, which reports the configuration error. They cannot name a catalog in Boite.
  if (configured.startsWith('file://')) {
    try { return fileURLToPath(configured); } catch { return configured; }
  }
  if (process.platform === 'win32' && !configured.includes('\\')) {
    const drive = /^\/(?:mnt\/|cygdrive\/)?([a-z])(?:\/(.*))?$/i.exec(configured);
    if (drive) return `${drive[1]!.toUpperCase()}:\\${(drive[2] ?? '').replaceAll('/', '\\')}`;
  }
  return configured;
}

/** Where pi keeps an account's settings and trust decisions, from the environment it starts with. */
export function piAgentDir(env: Record<string, string | undefined>, cwd: string): string {
  return resolve(cwd, configuredAgentDir(env));
}

/** Whether that folder is relative, so each folder pi starts in has its own: the account's probe, run elsewhere, read another one. */
export function piAgentDirFollowsCwd(env: Record<string, string | undefined>): boolean {
  return piPathFollowsCwd(configuredAgentDir(env));
}

export function piPathFollowsCwd(dir: string, platform = process.platform): boolean {
  // `win32.isAbsolute` includes paths rooted on whichever drive Pi starts on.
  return platform === 'win32' ? !win32.isAbsolute(dir) || win32.parse(dir).root.length === 1 : !posix.isAbsolute(dir);
}

/**
 * A digest of pi's `models.json` in `agentDir`, which gives each model its inputs: a catalog read under another one
 * may describe another file. The content, since a copy can keep a file's size and time. Null when there is none to read.
 */
export function modelsFileStamp(agentDir: string): string | null {
  try { return modelsContentStamp(readFileSync(join(agentDir, 'models.json'))); }
  catch { return null; }
}

/** Hash the source bytes even when the protected copy serializes them differently. */
export function modelsContentStamp(content: Uint8Array): string {
  return createHash('sha256').update(content).digest('base64url');
}

export function piModelsFile(dir: string): PiModelsFile {
  return { dir, stamp: modelsFileStamp(dir) };
}

/** A catalog captured by a turn can name a launch pair only while its configuration still matches. */
export function piCatalogModels(catalog: PiCatalog | null | undefined, file: PiModelsFile) {
  return catalog?.file.dir === file.dir && catalog.file.stamp === file.stamp ? catalog.models : null;
}
