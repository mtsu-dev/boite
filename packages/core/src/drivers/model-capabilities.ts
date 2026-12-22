import { MEDIA_INPUTS, type EffortLevel, type MediaInput, type ModelInfo, type SpeedTier } from '@boite/contracts';

interface CapabilityRefusals {
  effort?: true;
  speeds?: true;
  adaptive?: true;
}

export type DiscoveredModel = ModelInfo & { capabilityRefusals?: CapabilityRefusals };

type Row = Record<string, unknown>;

function object(value: unknown): Row | undefined {
  return value !== null && typeof value === 'object' && !Array.isArray(value) ? value as Row : undefined;
}

/** The English word for an effort or speed id the row gave no label for. */
export function effortLabel(id: string): string {
  if (id === 'xhigh') return 'Extra high';
  if (id === 'extra-low') return 'Extra low';
  return id[0]!.toUpperCase() + id.slice(1);
}

function text(value: unknown, limit: number): string | undefined {
  return typeof value === 'string' && value.trim() ? value.slice(0, limit) : undefined;
}

function choices(input: unknown, idKey: string): Map<string, EffortLevel & { markedDefault?: true }> {
  const result = new Map<string, EffortLevel & { markedDefault?: true }>();
  for (const value of Array.isArray(input) ? input.slice(0, 40) : [input]) {
    const row = object(value);
    const id = typeof value === 'string' ? value : row?.[idKey] ?? row?.id ?? row?.effort ?? row?.reasoning_effort;
    if (typeof id !== 'string' || !/^[a-zA-Z0-9_-]{1,40}$/.test(id) || result.has(id)) continue;
    const description = text(row?.description, 2000);
    result.set(id, { id, label: text(row?.label ?? row?.name, 200) ?? effortLabel(id),
      ...(description ? { description } : {}), ...(row?.default === true ? { markedDefault: true } : {}) });
  }
  return result;
}

/** Effort ids from the least thinking to the most, as the providers that share them order them. */
const EFFORT_ORDER = ['none', 'off', 'minimal', 'extra-low', 'low', 'medium', 'high', 'xhigh', 'max', 'ultra'];

/**
 * A scale from the least effort to the most. An agent may list its levels in
 * another order (OpenCode puts the ones its configuration adds after its own);
 * a scale holding an id this order does not know is the provider's, and is kept.
 */
export function orderedEffort<Level extends { id: string }>(levels: Level[]): Level[] {
  if (levels.some(level => !EFFORT_ORDER.includes(level.id))) return levels;
  return [...levels].sort((a, b) => EFFORT_ORDER.indexOf(a.id) - EFFORT_ORDER.indexOf(b.id));
}

function normalizeEffort(row: Row, scale: unknown, declared: Row | undefined, adaptive: unknown, preferred: readonly string[]): ModelInfo['effort'] {
  const metadata = choices(row.reasoning_efforts, 'id');
  const primary = choices(scale ?? [...metadata.keys()], 'reasoningEffort');
  primary.delete('ultrathink');
  if (adaptive === true) primary.set('ultrathink', { id: 'ultrathink', label: 'Ultrathink' });
  const levels = [...primary.values()].map(({ markedDefault: _, ...level }) => {
    const detail = metadata.get(level.id);
    if (detail === undefined) return level;
    const { markedDefault: _marked, ...fields } = detail;
    return { ...level, ...fields };
  });
  if (!levels.length) return undefined;
  const marked = [...metadata.values(), ...primary.values()].find(level => level.markedDefault && primary.has(level.id));
  const defaultEffort = [row.defaultReasoningEffort, row.default_reasoning_effort, declared?.default, marked?.id, ...preferred]
    .find(candidate => typeof candidate === 'string' && primary.has(candidate));
  return { levels, default: typeof defaultEffort === 'string' ? defaultEffort : levels[0]!.id };
}

/** The tiers that mean "no speed-up": never offered as a choice. */
const STANDARD_TIERS = ['default', 'standard'];

/**
 * A row's speed tiers. `service_tiers` is the list when it names one; the
 * `additional_speed_tiers` of older catalogs are read only when it names none,
 * since a newer catalog repeats its tiers there under their old ids. `fast` is
 * the old id of `priority`: a row that lists both offers one tier, not two.
 */
function normalizeSpeeds(row: Row, speed: unknown): SpeedTier[] | null | undefined {
  if (speed === false) return null;
  const declared = object(speed)?.options ?? speed;
  const tiers = row.service_tiers ?? row.serviceTiers;
  const legacy = row.additional_speed_tiers ?? row.additionalSpeedTiers;
  const options = choices(declared, 'id');
  const named = choices(tiers, 'id');
  const sources = [named, ...([...named.keys()].some(id => !STANDARD_TIERS.includes(id)) ? [] : [choices(legacy, 'id')])];
  for (const source of sources) {
    for (const [id, tier] of source) {
      if (!options.has(id)) options.set(id, tier);
    }
  }
  if (speed === true && !options.has('fast') && !options.has('priority')) options.set('fast', { id: 'fast', label: 'Fast' });
  const known = options.size > 0 || [declared, tiers, legacy].some(list => Array.isArray(list) && list.length === 0);
  for (const id of STANDARD_TIERS) options.delete(id);
  if (options.has('priority')) options.delete('fast');
  if (!options.size) return known ? null : undefined;
  return [...options.values()].map(({ markedDefault: _, ...tier }) => tier);
}

/**
 * The input kinds a catalog row lists (`inputModalities` in Codex's
 * `model/list`, `input_modalities` in a gateway's list), lowercased, or null
 * when the row lists none.
 */
export function inputModalitiesOf(row: Row): string[] | null {
  const listed = row.inputModalities ?? row.input_modalities;
  if (!Array.isArray(listed)) return null;
  return listed.slice(0, 20).flatMap(entry => typeof entry === 'string' ? [entry.trim().toLowerCase()] : []);
}

/** The sounds or videos a row says its model reads, in `MEDIA_INPUTS` order. Undefined: none. */
function mediaOf(row: Row): MediaInput[] | undefined {
  const listed = inputModalitiesOf(row);
  const media = MEDIA_INPUTS.filter(kind => listed?.includes(kind));
  return media.length ? media : undefined;
}

/** The first version of each family Claude Code starts at `medium`; the ones before start at `high`. */
const CLAUDE_MEDIUM_SINCE: Readonly<Record<string, readonly [number, number]>> = { opus: [5, 5], sonnet: [5, 5], fable: [5, 2], haiku: [5, 5] };

/**
 * The levels a Claude model starts on when its row announces none, best first.
 * Claude Code's list never does, so this is what Claude Code 2.1.355 applied
 * with no setting (`applied.effort` of `get_settings`, 2026-12-22). Opus 4.7
 * alone started at `xhigh` there and stays at `high` here.
 */
function claudeStartLevels(id: unknown): string[] {
  const [, family, major, minor] = /(opus|sonnet|fable|haiku)-(\d{1,2})(?:[-.](\d{1,2}))?(?!\d)/i.exec(String(id)) ?? [];
  const since = CLAUDE_MEDIUM_SINCE[family?.toLowerCase() ?? ''];
  const before = since !== undefined && (Number(major) - since[0] || Number(minor ?? 0) - since[1]) < 0;
  return before ? ['high', 'medium'] : ['medium', 'high'];
}

/** Whether a Claude row's default is the one Boite supplies for its levels: it says nothing the row announced, or no more than that. */
function startsAssumed({ id, effort }: ModelInfo): boolean {
  const offers = (start: string) => effort?.levels.some(level => level.id === start);
  return effort !== undefined && effort.default === (claudeStartLevels(id).find(offers) ?? effort.levels[0]?.id);
}

/** Parse native and gateway catalog fields into the same explicit controls. */
export function modelCapabilities(row: Row, options: { claude?: boolean } = {}): Partial<DiscoveredModel> {
  const caps = object(row.capabilities);
  const adaptive = options.claude ? caps?.adaptive_thinking : undefined;
  const speeds = normalizeSpeeds(row, caps?.speed);
  const declared = object(caps?.effort);
  const scale = row.supportedReasoningEfforts ?? declared?.levels ?? object(row.thinking)?.levels;
  const declaredEfforts = scale ?? row.reasoning_efforts;
  const effortRefused = row.supportsEffort === false || caps?.effort === false
    || (Array.isArray(declaredEfforts) && declaredEfforts.length === 0);
  const effort = normalizeEffort(row, effortRefused ? [] : scale, declared, adaptive, options.claude ? claudeStartLevels(row.id) : []);
  const refusal: CapabilityRefusals = {
    ...(effortRefused ? { effort: true } : {}),
    ...(speeds === null ? { speeds: true } : {}),
    ...(adaptive === false ? { adaptive: true } : {}),
  };
  const media = mediaOf(row);
  return {
    ...(effort ? { effort } : {}),
    ...(speeds ? { speeds } : {}),
    ...(media ? { media } : {}),
    ...(Object.keys(refusal).length ? { capabilityRefusals: refusal } : {}),
  };
}

function fillEffort(native: DiscoveredModel, proxy: DiscoveredModel, claude: boolean): ModelInfo['effort'] {
  const refusal = native.capabilityRefusals;
  const effort = native.effort ?? (refusal?.effort ? undefined : proxy.effort);
  if (!effort) return undefined;
  const proxyAdaptive = proxy.effort?.levels.find(level => level.id === 'ultrathink');
  const hasAdaptive = effort.levels.some(level => level.id === 'ultrathink');
  const levels = refusal?.adaptive ? effort.levels.filter(level => level.id !== 'ultrathink')
    : proxyAdaptive && !hasAdaptive ? [...effort.levels, proxyAdaptive] : effort.levels;
  if (!levels.length) return undefined;
  // A scale with no default is the agent's to start: no level is made up for it.
  if (effort.default === undefined) return { levels };
  const offered = (start: string | undefined) => levels.some(level => level.id === start);
  // The CLI announces no default for Claude: one the gateway announces replaces the one Boite supplied.
  const announced = claude && startsAssumed(native) && !startsAssumed(proxy) ? proxy.effort?.default : undefined;
  return { levels, default: [announced, effort.default].find(offered) ?? levels[0]!.id };
}

export function fillModelCapabilities(native: DiscoveredModel, proxy: DiscoveredModel, claude = false): DiscoveredModel {
  const effort = fillEffort(native, proxy, claude);
  const speeds = native.speeds ?? (native.capabilityRefusals?.speeds ? undefined : proxy.speeds);
  const aliases = new Map([...(proxy.aliases ?? []), ...(native.aliases ?? [])].map(alias => [alias.id, alias]));
  const media = native.media ?? proxy.media;
  return { ...native, effort, speeds, ...(media ? { media } : {}), ...(aliases.size ? { aliases: [...aliases.values()] } : {}) };
}

export function publicModel({ capabilityRefusals: _refusals, ...model }: DiscoveredModel): ModelInfo {
  const { effort, speeds, ...identity } = model;
  return { ...identity, ...(effort ? { effort } : {}), ...(speeds ? { speeds } : {}) };
}
