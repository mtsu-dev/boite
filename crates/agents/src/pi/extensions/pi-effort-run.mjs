function modelEffort(ctx, options, resolveCliModel) {
  const registry = ctx.modelRegistry;
  if (!ctx.model || !registry?.getAll || !registry?.hasConfiguredAuth || typeof resolveCliModel !== 'function') return undefined;
  const models = registry.getAll();
  const resolved = resolveCliModel({ ...options, modelRuntime: {
    getModels: () => models,
    hasConfiguredAuth: provider => {
      const model = models.find(model => model.provider === provider);
      return model !== undefined && registry.hasConfiguredAuth(model);
    },
  } });
  if (!resolved.model || resolved.model.id !== ctx.model.id || resolved.model.provider !== ctx.model.provider) return undefined;
  return resolved.thinkingLevel ?? null;
}

export function install(pi, resolveCliModel) {
  const launch = JSON.parse(process.env.BOITE_PI_RESTORE_EFFORT || '{}');
  pi.on('session_start', (event, ctx) => {
    if (event.reason !== 'startup') return;
    const explicit = launch.level ?? (launch.model ? modelEffort(ctx, launch.model, resolveCliModel) : null);
    if (typeof explicit === 'string') {
      ctx.ui.setStatus("boite:launch-thinking-level", explicit);
      return;
    }
    if (explicit !== null || !launch.restore || !ctx.model) return;
    const settings = pi.getSettings?.();
    if (!settings) return;
    const key = ctx.model.provider + '/' + ctx.model.id;
    const level = settings.modelThinkingLevels?.[key] ?? settings.defaultThinkingLevel ?? 'medium';
    pi.setThinkingLevel?.(level);
  });
  pi.on('model_select', (event, ctx) => {
    const level = pi.getThinkingLevel?.();
    if (level !== undefined) {
      const { provider, id, reasoning, thinkingLevelMap } = event.model;
      ctx.ui.setStatus("boite:model-thinking-level", JSON.stringify({ provider, id, level, reasoning, thinkingLevelMap }));
    }
  });
}
