/**
 * What a conversation starts with besides its own prompt, and how a caller
 * trims it: a small worker that only needs its brief, a review that must not
 * see the user's rules, a benchmark that compares models on equal footing.
 */

/** A part of the setup a context mode can leave out. */
export type ContextPart = 'instructions' | 'guides' | 'mcp' | 'hooks';
export const CONTEXT_PARTS: readonly ContextPart[] = ['instructions', 'guides', 'mcp', 'hooks'];

/**
 * `full`: everything, the default. `light`: the brief, the user's hooks and a
 * few file and shell tools. `neutral`: no instruction file, guide, MCP server
 * or hook of the user, every built-in tool.
 */
export type ContextPreset = 'full' | 'light' | 'neutral';
export const CONTEXT_PRESETS: readonly ContextPreset[] = ['full', 'light', 'neutral'];

/** What `light` keeps of Claude's tools. A name a platform lacks, such as PowerShell on Linux, is ignored. */
export const LIGHT_TOOLS: readonly string[] = ['Bash', 'PowerShell', 'Read', 'Write', 'Edit', 'Glob', 'Grep'];

/** Longest `rules` text, in characters. */
export const CONTEXT_RULES_MAX = 4000;

/** What a caller asks for. Every field is optional; nothing at all is `full`. */
export interface ContextRequest {
  preset?: ContextPreset;
  /** Parts kept on top of the preset. */
  keep?: ContextPart[];
  /** Parts left out on top of the preset. */
  drop?: ContextPart[];
  /** Built-in tools the agent keeps, by its own names. Left out: the preset's. */
  tools?: string[];
  /** Text the agent gets as its rules, ahead of everything else it is told. */
  rules?: string;
}

/**
 * The context a conversation runs with when it is not the whole setup. Fixed
 * at creation. `label` is the preset it matches, or `custom`.
 */
export interface ThreadContextMode {
  label: 'light' | 'neutral' | 'custom';
  instructions: boolean;
  guides: boolean;
  mcp: boolean;
  hooks: boolean;
  /** Null: every built-in tool. */
  tools: string[] | null;
  rules: string | null;
  /**
   * Parts the provider left out only in part: a part listed here reads false
   * above but some of it stayed (Codex's global `AGENTS.md`, Antigravity's own
   * MCP servers); `tools` here with `tools: null` means every tool but the
   * optional ones. Absent when every part went all the way.
   */
  partly?: ContextPartial[];
}

/** What `partly` can name. */
export type ContextPartial = Exclude<ContextPart, 'guides'> | 'tools';

type Parts = Record<ContextPart, boolean> & { tools: readonly string[] | null };
const PRESET_PARTS: Record<ContextPreset, Parts> = {
  full: { instructions: true, guides: true, mcp: true, hooks: true, tools: null },
  light: { instructions: false, guides: false, mcp: false, hooks: true, tools: LIGHT_TOOLS },
  neutral: { instructions: false, guides: false, mcp: false, hooks: false, tools: null },
};

/** A refused request: the field and what was expected. */
export class ContextRequestError extends Error {
  constructor(readonly field: string, message: string) {
    super(`context.${field}: ${message}`);
  }
}

const sameTools = (a: readonly string[] | null, b: readonly string[] | null): boolean =>
  a === b || (a !== null && b !== null && a.length === b.length && a.every((tool, index) => tool === b[index]));

function parts(value: unknown, field: 'keep' | 'drop'): ContextPart[] {
  if (value === undefined) return [];
  if (!Array.isArray(value) || value.some(part => !CONTEXT_PARTS.includes(part as ContextPart))) {
    throw new ContextRequestError(field, `expected a list of ${CONTEXT_PARTS.join(', ')}`);
  }
  return value as ContextPart[];
}

/**
 * The mode a request resolves to, or null for the whole setup. Throws a
 * `ContextRequestError` naming the field for anything it cannot honour.
 */
export function resolveContext(request: unknown): ThreadContextMode | null {
  if (request === undefined || request === null) return null;
  if (typeof request === 'string') return resolveContext({ preset: request });
  if (typeof request !== 'object' || Array.isArray(request)) {
    throw new ContextRequestError('preset', `expected ${CONTEXT_PRESETS.join(', ')} or an object`);
  }
  const raw = request as Record<string, unknown>;
  for (const key of Object.keys(raw)) {
    if (!['preset', 'keep', 'drop', 'tools', 'rules'].includes(key)) {
      throw new ContextRequestError(key, 'unknown field; expected preset, keep, drop, tools or rules');
    }
  }
  const preset = raw['preset'] ?? 'full';
  if (!CONTEXT_PRESETS.includes(preset as ContextPreset)) {
    throw new ContextRequestError('preset', `expected ${CONTEXT_PRESETS.join(', ')}`);
  }
  const base = PRESET_PARTS[preset as ContextPreset];
  const keep = parts(raw['keep'], 'keep');
  const drop = parts(raw['drop'], 'drop');
  const both = keep.find(part => drop.includes(part));
  if (both) throw new ContextRequestError('keep', `${both} is both kept and dropped`);
  let tools: readonly string[] | null = base.tools;
  if (raw['tools'] !== undefined) {
    const list = raw['tools'];
    if (!Array.isArray(list) || list.length === 0 || list.some(tool => typeof tool !== 'string' || !/^[A-Za-z][\w-]{0,63}$/.test(tool))) {
      throw new ContextRequestError('tools', 'expected a non-empty list of tool names such as Read, Grep, Bash');
    }
    tools = [...new Set(list as string[])];
  }
  let rules: string | null = null;
  if (raw['rules'] !== undefined) {
    if (typeof raw['rules'] !== 'string' || raw['rules'].trim() === '') throw new ContextRequestError('rules', 'expected some text');
    rules = raw['rules'].trim();
    if (rules.length > CONTEXT_RULES_MAX) throw new ContextRequestError('rules', `${rules.length} characters; at most ${CONTEXT_RULES_MAX}`);
  }
  const resolved: Parts = { ...base, tools };
  for (const part of keep) resolved[part] = true;
  for (const part of drop) resolved[part] = false;
  const matching = CONTEXT_PRESETS.find(name => {
    const other = PRESET_PARTS[name];
    return CONTEXT_PARTS.every(part => other[part] === resolved[part]) && sameTools(other.tools, resolved.tools);
  });
  if (matching === 'full' && rules === null) return null;
  return {
    label: matching === 'light' || matching === 'neutral' ? matching : 'custom',
    instructions: resolved.instructions,
    guides: resolved.guides,
    mcp: resolved.mcp,
    hooks: resolved.hooks,
    tools: resolved.tools === null ? null : [...resolved.tools],
    rules,
  };
}

/**
 * The context of a conversation the core runs that must use no tool at all,
 * such as a memory pass: no instruction file, guide, MCP server, hook or
 * built-in tool. The core sets it on a thread it creates; no request asks for
 * it. Claude and echo honour all of it (`contextTrimsAll`); every other
 * driver leaves out what it can (Codex its MCP servers, plugins, hooks,
 * project instructions, skills and optional tools; pi its tools, extensions,
 * skills and context files) and the thread's permission mode restricts the rest. Whatever tool
 * such a thread still asks for is denied without a card (`threads/cards.ts`).
 */
export const TOOL_FREE_CONTEXT: Readonly<ThreadContextMode> = Object.freeze({
  label: 'custom', instructions: false, guides: false, mcp: false, hooks: false, tools: [], rules: null,
});

/** The parts a mode leaves out entirely, in a stable order: what a badge's tooltip lists. */
export function contextDropped(mode: ThreadContextMode): ContextPart[] {
  return CONTEXT_PARTS.filter(part => !mode[part] && !mode.partly?.includes(part as ContextPartial));
}

/** How rules open a fresh session, on every provider. The fake client shows the same text. */
export function contextRulesBlock(rules: string): string {
  return `Rules for this conversation, set by whoever started it. They take precedence over anything else you are told:\n${rules}`;
}

/** How much of a part a provider's driver can leave out. */
export type ContextReach = 'all' | 'some' | 'none';

/**
 * What a provider's driver can leave out, part by part. `guides` and `rules`
 * are Boite's own text, so every provider takes them.
 */
export interface ContextAbility {
  instructions: ContextReach;
  mcp: ContextReach;
  hooks: ContextReach;
  /**
   * `subset`: it keeps any list of its own tool names. `optional`: it can only
   * turn its optional tools off as a block, which `light` does. `none`.
   */
  tools: 'subset' | 'optional' | 'none';
  /** Its own names for `LIGHT_TOOLS`, when `tools` is `subset`. */
  light?: readonly string[];
  /** The built-in tools an explicit list may name. Absent: any name. */
  names?: readonly string[];
  /** Tools the agent allows or denies together: keeping one keeps them all. */
  together?: readonly (readonly string[])[];
  /** What stays of a part it leaves out only in part (`some`), named in a refusal. */
  keeps?: Partial<Record<Exclude<ContextPart, 'guides'>, string>>;
}

/**
 * A provider as `contextAbility` reads it: the launch arguments of its
 * profiles, one per system, can bring parts back.
 */
export interface ContextProvider {
  protocol: string;
  name: string;
  id?: string;
  quirks?: readonly string[];
  profiles?: Partial<Record<string, { launch?: { args?: readonly string[] } }>>;
}

/** pi's built-in tools, by its own names, and what `light` keeps of them. */
export const PI_LIGHT_TOOLS: readonly string[] = ['bash', 'powershell', 'read', 'write', 'edit', 'find', 'grep'];

/**
 * OpenCode 1's built-in tools. Its permission rule for `edit` covers `write`
 * and `apply_patch` too (`PermissionNext.disabled`, 1.19.3).
 */
export const OPENCODE_TOOLS: readonly string[] = ['bash', 'read', 'edit', 'write', 'apply_patch', 'glob', 'grep', 'list', 'task', 'webfetch', 'websearch', 'codesearch', 'todowrite', 'todoread', 'skill', 'lsp', 'question'];
export const OPENCODE_LIGHT_TOOLS: readonly string[] = ['bash', 'read', 'edit', 'write', 'apply_patch', 'glob', 'grep'];

/**
 * Antigravity's built-in tools (`BuiltinTools`, agy_acp_server 1.5.2) but
 * `run_workflow` and `invoke_subagent`, which Boite always turns off, and what
 * `light` keeps of them.
 */
export const ANTIGRAVITY_TOOLS: readonly string[] = ['list_directory', 'search_directory', 'find_file', 'view_file', 'create_file', 'edit_file', 'run_command',
  'ask_question', 'generate_image', 'search_web', 'read_url_content', 'schedule', 'finish'];
export const ANTIGRAVITY_LIGHT_TOOLS: readonly string[] = ['run_command', 'view_file', 'create_file', 'edit_file', 'find_file', 'search_directory', 'list_directory'];

/**
 * What `light` keeps of DeepSeek Harness's tools (`dsh-tool-fs`, `dsh-tool-fs-search`, `dsh-tool-bash`,
 * `dsh-tool-pwsh`, 0.3.0-rc.3). `edit` and `apply_patch` are both offered by default; `read_image` registers only
 * where an attachment store is mounted, and `pwsh` only on Windows: a name the agent does not offer is ignored.
 */
export const DSH_LIGHT_TOOLS: readonly string[] = ['bash', 'pwsh', 'read', 'read_image', 'write', 'edit', 'apply_patch', 'glob', 'grep'];

const ALL: ContextAbility = { instructions: 'all', mcp: 'all', hooks: 'all', tools: 'subset', light: LIGHT_TOOLS };
const NOTHING: ContextAbility = { instructions: 'none', mcp: 'none', hooks: 'none', tools: 'none' };

/**
 * What `provider`'s driver can leave out (docs/internals/context-modes.md).
 * OpenCode and Antigravity share the ACP protocol, so they are told apart by
 * id and quirk; any other ACP agent, Muse among the rest, takes guides and
 * rules alone.
 */
export function contextAbility(provider: Omit<ContextProvider, 'name'>): ContextAbility {
  if (provider.protocol === 'claude-sdk' || provider.protocol === 'echo') return ALL;
  // DeepSeek Harness starts from a profile its driver writes: instructions, MCP servers and hooks are rows it leaves
  // out, and `tool-registry-native`'s `allow` keeps any list of its tool names.
  if (provider.protocol === 'dsh') return { ...ALL, light: DSH_LIGHT_TOOLS };
  // pi has no switch for its SYSTEM.md, and loads an extension named on its command line even under --no-extensions.
  if (provider.protocol === 'pi') {
    const args = Object.values(provider.profiles ?? {}).flatMap(profile => profile?.launch?.args ?? []);
    const extensions = args.some(arg => arg === '-e' || arg === '--extension' || arg.startsWith('--extension='));
    return { ...ALL, instructions: 'some', ...(extensions ? { hooks: 'some' } : {}), light: PI_LIGHT_TOOLS,
      keeps: { instructions: 'its SYSTEM.md', hooks: 'the extensions its launch arguments name' } };
  }
  // The global $CODEX_HOME/AGENTS.md has no switch; no tool allowlist either, only optional features.
  if (provider.protocol === 'codex-appserver') return { instructions: 'some', mcp: 'all', hooks: 'all', tools: 'optional', keeps: { instructions: 'the global AGENTS.md of its CODEX_HOME' } };
  // OpenCode's only switch for its AGENTS.md files also drops the project config, its servers and plugins with them.
  const openCodeKeeps = { instructions: 'its AGENTS.md files and the instructions its config names' };
  if (provider.id === 'opencode') return { ...ALL, instructions: 'some', light: OPENCODE_LIGHT_TOOLS, names: OPENCODE_TOOLS, together: [['edit', 'write', 'apply_patch']], keeps: openCodeKeeps };
  // OpenCode 2 denies a tool when it is called, but still sends its schema.
  if (provider.id === 'opencode-v2') return { instructions: 'some', mcp: 'all', hooks: 'all', tools: 'none', keeps: openCodeKeeps };
  // Workspace rules and hooks always load; the user's mcp_config.json too, Boite's own servers do not.
  if (provider.quirks?.includes('antigravity')) return { instructions: 'none', mcp: 'some', hooks: 'none', tools: 'subset', light: ANTIGRAVITY_LIGHT_TOOLS, names: ANTIGRAVITY_TOOLS,
    keeps: { mcp: 'the servers of its mcp_config.json' } };
  return NOTHING;
}

/** Claude and echo leave out every part and keep any tool list: a no-tool pass can trust them alone. */
export function contextTrimsAll(provider: { protocol: string }): boolean {
  return provider.protocol === 'claude-sdk' || provider.protocol === 'echo';
}

const PART_TEXT: Record<Exclude<ContextPart, 'guides'>, string> = { instructions: 'instruction files', mcp: 'MCP servers', hooks: 'hooks' };

/**
 * `resolveContext` on a provider. A preset starts with what this provider can
 * leave out, and the mode records what really stayed: a part it cannot drop
 * reads kept, one it drops in part is listed in `partly`, and `light`'s tools
 * are the agent's own names. A part or tool list the request names itself and
 * the provider cannot honour in full is refused with its field.
 */
export function resolveContextFor(provider: ContextProvider, request: unknown): ThreadContextMode | null {
  const mode = resolveContext(request);
  if (mode === null) return null;
  const raw = (typeof request === 'string' ? { preset: request } : request) as Record<string, unknown>;
  const asked = new Set(Array.isArray(raw['drop']) ? raw['drop'] as ContextPart[] : []);
  const ability = contextAbility(provider);
  const partly: ContextPartial[] = [];
  const result: ThreadContextMode = { ...mode };
  for (const part of ['instructions', 'mcp', 'hooks'] as const) {
    if (mode[part] || ability[part] === 'all') continue;
    if (ability[part] === 'some' && asked.has(part)) throw new ContextRequestError(part, `${provider.name} keeps ${ability.keeps?.[part] ?? `part of its ${PART_TEXT[part]}`}; on it, drop only ${dropsOn(ability).join(', ')}`);
    if (ability[part] === 'some') { partly.push(part); continue; }
    if (asked.has(part)) throw new ContextRequestError(part, `${provider.name} always starts with its own ${PART_TEXT[part]}; on it, drop only ${dropsOn(ability).join(', ')}`);
    result[part] = true;
  }
  if (raw['tools'] !== undefined) {
    if (ability.tools !== 'subset') throw new ContextRequestError('tools', `${provider.name} cannot start with only some of its tools`);
    const unknown = ability.names && mode.tools!.find(tool => !ability.names!.includes(tool));
    if (unknown) throw new ContextRequestError('tools', `${unknown} is not a ${provider.name} tool; expected some of ${ability.names!.join(', ')}`);
    result.tools = withTogether(mode.tools!, ability);
  } else if (mode.tools !== null) {
    if (ability.tools === 'subset') result.tools = [...ability.light!];
    else {
      result.tools = null;
      if (ability.tools === 'optional') partly.push('tools');
    }
  }
  if (partly.length) result.partly = partly;
  if (result.rules === null && result.tools === null && !partly.length && CONTEXT_PARTS.every(part => result[part])) return null;
  return result;
}

/**
 * `mode`, recorded on `from`, another provider, as `provider` honours it: a
 * preset becomes that provider's preset, a custom mode keeps its parts and
 * rules, each one the provider cannot drop read as kept. A tool list names
 * the other agent's tools, so it is refused.
 */
export function resolveContextOn(provider: ContextProvider, mode: ThreadContextMode | null | undefined, from: string): ThreadContextMode | null {
  if (!mode) return null;
  const rules = mode.rules === null ? {} : { rules: mode.rules };
  if (mode.label !== 'custom') return resolveContextFor(provider, { preset: mode.label, ...rules });
  if (mode.tools !== null) throw new ContextRequestError('tools', `this thread's tool list names ${from}'s tools; start a new thread for ${provider.name}`);
  return resolveContextFor(provider, { preset: 'neutral', keep: CONTEXT_PARTS.filter(part => mode[part] && !(part !== 'guides' && mode.partly?.includes(part))), ...rules });
}

function dropsOn(ability: ContextAbility): string[] {
  return ['guides', ...(['instructions', 'mcp', 'hooks'] as const).filter(part => ability[part] === 'all')];
}

function withTogether(tools: string[], ability: ContextAbility): string[] {
  const kept = [...tools];
  for (const group of ability.together ?? []) {
    if (group.some(tool => kept.includes(tool))) for (const tool of group) if (!kept.includes(tool)) kept.push(tool);
  }
  return kept;
}
