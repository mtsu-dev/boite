import type { AgentCommand } from './threads.ts';

/** A brain lives on the core's machine. Detected plugins are not installed by Boite. */
export interface BrainConfig {
  path: string | null;
  /** Automatically share instructions and the model skill catalog. Manual commands only require a path. */
  enabled: boolean;
  /** Pull only. An interval of 0 disables periodic pulls. Defaults to off. */
  autoPull?: { onStartup: boolean; intervalMinutes: number };
  /** Link the root AGENTS.md into user-level harness profiles on this machine. */
  globalInstructions?: boolean;
  /** Inject Boite's guide once per agent session, even without a brain. Defaults to on. */
  boiteGuide?: boolean;
}

export interface BrainLink {
  name: string;
  path: string;
  state: 'linked' | 'existing' | 'blocked';
  error: string | null;
  /**
   * `windows-developer-mode`: a Windows file-symlink privilege refusal, with
   * localized recovery steps in the client. `brain-agents-md`: the brain
   * folder has no AGENTS.md that can be shared (a readable, nonempty file of
   * at most 64 KiB inside it); retrying cannot help until one is added.
   */
  remedy?: 'windows-developer-mode' | 'brain-agents-md';
}

/** A harness whose own skills folder can hold the brain's skills. */
export type BrainSkillHarness = 'claude' | 'codex' | 'opencode' | 'pi' | 'grok';

/**
 * Which brain skills a harness finds in its own skills folder on the core's
 * machine. Listed only for a harness whose profile folder exists or whose
 * command is installed. A skill counts as present when `<path>/<skill folder
 * name>` exists, whatever it is.
 */
export interface BrainSkillCoverage {
  harness: BrainSkillHarness;
  /** The display name, as Connected harnesses shows it. */
  name: string;
  /** The harness's skills folder. */
  path: string;
  /** Valid brain skills, by folder name. */
  total: number;
  present: number;
  /** Folder names of the brain skills absent from `path`. */
  missing: string[];
  /** Why the last Link left skills missing, naming the path. */
  error?: string | null;
  /** `windows-developer-mode`: Windows refused the link for lack of privilege. */
  remedy?: 'windows-developer-mode';
}

export interface BrainEntry {
  kind: 'instructions' | 'skill' | 'plugin';
  path: string;
  name: string;
  description: string;
  error: string | null;
  /** A skill that only a user slash command can invoke, excluded from model catalogs. */
  disableModelInvocation?: boolean;
}

export interface BrainStatus {
  config: BrainConfig;
  entries: BrainEntry[];
  problems: string[];
  git: { branch: string | null; upstream: string | null; ahead: number; behind: number; dirty: boolean } | null;
  lastSync: number | null;
  links?: BrainLink[];
  /** Absent from older cores: the client then hides the skill rows. */
  skills?: BrainSkillCoverage[];
}

export interface BrainRpcMethods {
  /** Manual skill names and descriptions for the composer, without paths or bodies. */
  'brain.commands': { params: Record<string, never>; result: AgentCommand[] };
  'brain.status': { params: Record<string, never>; result: BrainStatus };
  'brain.configure': { params: BrainConfig; result: BrainStatus };
  /** Fetch, fast-forward and push existing commits. Never stage, stash, reset or force. */
  'brain.sync': { params: Record<string, never>; result: BrainStatus };
  /**
   * Link each brain skill missing from that harness's skills folder, creating
   * the folder if needed. Never replaces or deletes an existing entry.
   */
  'brain.linkSkills': { params: { harness: BrainSkillHarness }; result: BrainStatus };
}

export interface BrainRpcEvents {
  /** Portable brain switches changed. The folder stays on its host. */
  'brain.configured': BrainConfig;
}
