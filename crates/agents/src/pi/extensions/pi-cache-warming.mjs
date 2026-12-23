import { SettingsManager, getAgentDir } from '@mariozechner/pi-coding-agent';

export default function boiteCacheWarming(pi) {
  pi.on('cache_warming_decision', (_event, ctx) => {
    if (!ctx.isIdle()) return;
    try {
      const settings = SettingsManager.create(ctx.cwd, getAgentDir(), { projectTrusted: false });
      if (settings.getGlobalSettings().cacheWarming === 'idle') return;
    } catch {
      // Idle refreshes require a readable, explicit profile setting.
    }
    return { action: 'stop' };
  });
}
