import { LazyComponent } from './lazy-component.svelte';
import { parts as nested } from './nested-parts';
import { isExperimentEnabled } from './experiments';

export const lazyTeamCard = typeof __BOITE_HAS_TEAMS__ === 'undefined' || __BOITE_HAS_TEAMS__
  ? new LazyComponent(() => import('../components/TeamCard.svelte'))
  : null;

/**
 * Components that rows and bars of the first screen hold but do not draw on
 * it: the image viewer, the dictation panel's microphone, a diff, the quota
 * popup's table and the limits glance, question, secret, host access, team and council cards, the coordination
 * settings, the updates card, a robot's face and the model picker's popover.
 * Each is its own chunk; the place asks when it mounts
 * (`components/Deferred.svelte`), and App fetches them all once the app is
 * idle, so a first open finds its code already here.
 */
export const parts = {
  ImageViewer: new LazyComponent(() => import('../components/ImageViewer.svelte')),
  Dictation: new LazyComponent(() => import('../components/Dictation.svelte')),
  DiffView: new LazyComponent(() => import('../components/DiffView.svelte')),
  QuestionCard: new LazyComponent(() => import('../components/QuestionCard.svelte')),
  SecretCard: new LazyComponent(() => import('../components/SecretCard.svelte')),
  HostAccessCard: new LazyComponent(() => import('../components/HostAccessCard.svelte')),
  CouncilCard: new LazyComponent(() => import('../components/council/CouncilCard.svelte')),
  QuotaOverview: nested.QuotaOverview,
  LimitsGlance: new LazyComponent(() => import('../components/LimitsGlance.svelte')),
  MobileLimits: new LazyComponent(() => import('../components/MobileLimits.svelte')),
  PinnedQuota: new LazyComponent(() => import('../components/PinnedQuota.svelte')),
  CoordinationPanel: new LazyComponent(() => import('../components/CoordinationPanel.svelte')),
  UpdatesNotice: new LazyComponent(() => import('../components/UpdatesNotice.svelte')),
  ActivityNews: new LazyComponent(() => import('../components/ActivityNews.svelte')),
  ActivityNewsDot: new LazyComponent(() => import('../components/ActivityNewsDot.svelte')),
  RobotFace: new LazyComponent(() => import('../components/agents/RobotFace.svelte')),
  ModelPickerMenu: nested.ModelPickerMenu
};

/** The idle prefetch of every part (App.svelte). A failure is quiet: the part asks again when drawn. */
export function prefetchParts(): void {
  for (const part of Object.values(parts)) void part.load().catch(() => undefined);
  if (lazyTeamCard && isExperimentEnabled('teams')) void lazyTeamCard.load().catch(() => undefined);
}

/** Shared rows load only for an expanded project. */
export const sharedProjectThreads = new LazyComponent(() => typeof __BOITE_HAS_CONTACTS__ === 'undefined' || __BOITE_HAS_CONTACTS__ ? import('../components/shared/SharedProjectThreads.svelte') : Promise.reject(new Error('Contacts are not in this build')));

/** Association controls load their dialog only when the owner opens it. */
export const sharedProjectDialog = new LazyComponent(() => typeof __BOITE_HAS_CONTACTS__ === 'undefined' || __BOITE_HAS_CONTACTS__ ? import('../components/shared/SharedProjectDialog.svelte') : Promise.reject(new Error('Contacts are not in this build')));
