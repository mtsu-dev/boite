import { DSH_AUTO_MODEL, DSH_AUTO_POOLS, dshModel, isDshAuto, type ModelInfo } from '@boite/contracts';
import { modelCapabilities } from '../drivers/model-capabilities.ts';

/** A row of the gateway's `/v1/models`. */
export interface GatewayRow { id: string; name: string; raw: Record<string, unknown> }

interface Source extends GatewayRow {
  pool: string;
  /** The model without its version and checkpoint: `flash`, `flash-fast`, `pro`. */
  line: string;
  /** Major, minor, then the dated checkpoint, 0 when the id names none. */
  version: number[];
}

// `v4.1`, `v4-1` and `v4p1` are one version. Older generations, `:tee` twins and `~vendor/...-latest` aliases stay out.
const MODEL = /^deepseek-v(\d+)(?:[.p-](\d{1,2})(?!\d))?((?:-[a-z0-9]+)*)$/i;

function sourceOf(row: GatewayRow): Source | null {
  const slash = row.id.indexOf('/');
  const match = MODEL.exec(row.id.slice(row.id.lastIndexOf('/') + 1));
  if (slash <= 0 || !match || row.id.includes('/~') || Number(match[1]) < 4) return null;
  const words = match[3]!.toLowerCase().split('-').filter(Boolean);
  const checkpoint = words.find(word => /^\d{4}$/.test(word));
  return { ...row, pool: row.id.slice(0, slash).toLowerCase(), line: words.filter(word => word !== checkpoint).join('-'),
    version: [Number(match[1]), Number(match[2] ?? 0), Number(checkpoint ?? 0)] };
}

const newer = (a: Source, b: Source) => (a.version[0]! - b.version[0]! || a.version[1]! - b.version[1]! || a.version[2]! - b.version[2]!) > 0;

/** Every DeepSeek model a source of the gateway serves, the newest checkpoint of each. An Auto keeps every version. */
function sources(rows: readonly GatewayRow[]): Source[] {
  const best = new Map<string, Source>();
  for (const row of rows) {
    const source = sourceOf(row);
    if (!source) continue;
    const key = isDshAuto(source.id) ? source.id : source.pool + '/' + source.line;
    const listed = best.get(key);
    if (!listed || newer(source, listed)) best.set(key, source);
  }
  const rank = (pool: string) => pool === 'auto' ? 0 : (DSH_AUTO_POOLS.indexOf(pool) + 1) || DSH_AUTO_POOLS.length + 1;
  return [...best.values()].sort((a, b) => rank(a.pool) - rank(b.pool) || a.pool.localeCompare(b.pool) ||
    (a.pool === 'auto' ? Number(newer(b, a)) - Number(newer(a, b)) : 0));
}

function label({ id, name }: Source): string {
  // OpenRouter puts the vendor first ("DeepSeek: DeepSeek V4 Pro"). A gateway with no name of its own repeats the id.
  const text = name.replace(/^[^:]+:\s+/, '');
  if (/\s/.test(text)) return text;
  return id.slice(id.lastIndexOf('/') + 1).replace(/-v(\d+)[p-](\d{1,2})(?!\d)/i, '-v$1.$2').split('-').map(word => word.toLowerCase() === 'deepseek' ? 'DeepSeek' : word[0]!.toUpperCase() + word.slice(1)).join(' ');
}

/** The pools behind an Auto, from the model ids its row lists. */
function poolsOf(row: GatewayRow): string[] | undefined {
  const { sources: ids } = row.raw;
  if (!isDshAuto(row.id) || !Array.isArray(ids)) return undefined;
  const pools = ids.flatMap(id => typeof id === 'string' && id.includes('/') ? [id.split('/', 1)[0]!.toLowerCase()] : []);
  return pools.length ? [...new Set(pools)] : undefined;
}

/**
 * The model list of DeepSeek Harness: the Autos this Douane serves, the one of
 * any version then the newest first, then every source by name, subscriptions
 * first. The default is the Auto of any version, else the newest Flash Auto,
 * else a Flash of the first source that has one.
 */
export function dshCatalog(rows: readonly GatewayRow[]): ModelInfo[] {
  const listed = sources(rows);
  const models = listed.map(source => {
    const levels = modelCapabilities(source.raw).effort?.levels.map(level => level.id);
    // Every source takes `none`, which not all of them list.
    const pools = poolsOf(source);
    return { ...dshModel(source.id, label(source), levels?.length ? ['off', ...levels] : undefined), ...(pools && { sources: pools }) };
  });
  const auto = rows.find(row => row.id === DSH_AUTO_MODEL);
  if (auto) {
    const pools = poolsOf(auto);
    return [{ ...dshModel(DSH_AUTO_MODEL, 'DeepSeek Flash'), default: true, ...(pools && { sources: pools }) }, ...models];
  }
  const flash = listed.filter(source => source.line.startsWith('flash'));
  const first = flash.find(source => source.pool === flash[0]!.pool && source.line === 'flash') ?? flash[0];
  return models.map(model => ({ ...model, default: model.id === first?.id }));
}
