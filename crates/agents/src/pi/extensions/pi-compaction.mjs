import { compact, DEFAULT_COMPACTION_SETTINGS } from '@earendil-works/pi-coding-agent';
import { install } from './pi-compaction-run.mjs';

export default function boiteCompaction(pi) {
  const setting = JSON.parse(process.env.BOITE_COMPACTION || 'null');
  if (!setting || setting.background !== true || typeof setting.tokens !== 'number') return;
  install(pi, setting, { compact, settings: DEFAULT_COMPACTION_SETTINGS });
}
