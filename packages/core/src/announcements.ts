/**
 * `announcements.list`, `announcements.translate` and `announcements.markRead` (docs/internals/announcements.md).
 * Nothing loads or fetches at startup: the service and its first fetch wait
 * for the first call a client makes.
 */
import type { Core } from './core.ts';
import type { AnnouncementsService } from './announcements/service.ts';

export function registerAnnouncementMethods(core: Core): void {
  let service: Promise<AnnouncementsService> | null = null;
  const load = (): Promise<AnnouncementsService> => service ??= import('./announcements/service.ts').then(module => new module.AnnouncementsService(core));
  core.router.register('announcements.list', async (_params, ctx) => (await load()).list(ctx.connection));
  core.router.register('announcements.translate', async params => (await load()).translate(params.version, params.locale));
  core.router.register('announcements.markRead', async params => (await load()).markRead(params.ids, params.undo));
}
