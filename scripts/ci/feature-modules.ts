/**
 * The modules of each cut feature, by bundle: everything its lazy entry
 * loads and nothing else imports. Each calls `markFeature` with its marker at
 * its top level (docs/internals/experiments.md#the-proof), and
 * `feature-cut.test.ts` checks that and fails on a file of a feature's
 * directory that is neither here nor in `STAYS`.
 */
import type { ExperimentId } from '../../packages/contracts/src/experiments.ts';

export const FEATURE_MODULES: Partial<Record<ExperimentId, { ui: string[]; core: string[] }>> = {
  'panel-apps': {
    ui: ['packages/ui/src/components/PanelAppSurface.svelte', 'packages/ui/src/components/PanelAppFrame.svelte', 'packages/ui/src/lib/panel-app-document.ts'],
    core: ['packages/core/src/panel-app-store.ts', 'packages/core/src/panel-sources.ts', 'packages/core/src/panel-apps-cli.ts'],
  },
  contacts: {
    ui: [
      'packages/ui/src/components/home/AddContact.svelte',
      'packages/ui/src/components/home/ContactChat.svelte',
      'packages/ui/src/components/home/ContactInboxRows.svelte',
      'packages/ui/src/components/home/ContactPage.svelte',
      'packages/ui/src/components/home/ContactRequestNotice.svelte',
      'packages/ui/src/components/home/ContactRows.svelte',
      'packages/ui/src/components/home/ContactSettings.svelte',
      'packages/ui/src/components/home/ContactsRail.svelte',
      'packages/ui/src/components/home/FingerprintWords.svelte',
      'packages/ui/src/components/home/HomePage.svelte',
      'packages/ui/src/components/home/MailCard.svelte',
      'packages/ui/src/components/home/OperatorCard.svelte',
      'packages/ui/src/components/home/RequestCard.svelte',
      'packages/ui/src/components/home/SidebarContacts.svelte',
      'packages/ui/src/components/home/ThreadChoice.svelte',
      'packages/ui/src/components/shared/SharedAssociations.svelte',
      'packages/ui/src/components/shared/SharedCompute.svelte',
      'packages/ui/src/components/shared/SharedDialog.svelte',
      'packages/ui/src/components/shared/SharedHostSettings.svelte',
      'packages/ui/src/components/shared/SharedProjectDialog.svelte',
      'packages/ui/src/components/shared/SharedProjectThreads.svelte',
      'packages/ui/src/components/shared/SharedProtection.svelte',
      'packages/ui/src/components/shared/SharedThreadDialog.svelte',
      'packages/ui/src/lib/contact-accept.ts',
      'packages/ui/src/lib/contact-inbox.ts',
      'packages/ui/src/lib/contacts.svelte.ts',
    ],
    core: [],
  },
  'work-details': {
    ui: ['packages/ui/src/components/ThreadWork.svelte', 'packages/ui/src/components/WorkDetails.svelte'],
    core: [],
  },
  'draft-backdrop': {
    ui: [
      'packages/ui/src/components/backdrop/BackdropPicker.svelte',
      'packages/ui/src/components/backdrop/DraftBackdrop.svelte',
      'packages/ui/src/lib/backdrop/drawing.ts',
      'packages/ui/src/lib/backdrop/choice.svelte.ts',
      'packages/ui/src/lib/backdrop/engine.ts',
      'packages/ui/src/lib/backdrop/feature.ts',
      'packages/ui/src/lib/backdrop/palette.ts',
      'packages/ui/src/lib/backdrop/previews.ts',
      'packages/ui/src/lib/backdrop/scenes.ts',
      'packages/ui/src/lib/backdrop/scenes/neon.js',
      'packages/ui/src/lib/backdrop/scenes/lake.js',
      'packages/ui/src/lib/backdrop/scenes/park.js',
      'packages/ui/src/lib/backdrop/scenes/silk.js',
      'packages/ui/src/lib/backdrop/scenes/dial.js',
      'packages/ui/src/lib/backdrop/scenes/swell.js',
      'packages/ui/src/lib/backdrop/scenes/chrome.js',
      'packages/ui/src/lib/backdrop/scenes/aqua.js',
      'packages/ui/src/lib/backdrop/scenes/memory.js',
      'packages/ui/src/lib/backdrop/scenes/riviera.js',
      'packages/ui/src/lib/backdrop/scenes/echoes.js',
    ],
    core: [],
  },
  design: {
    ui: [
      'packages/ui/src/components/ComposerDesignPins.svelte',
      'packages/ui/src/components/design/DesignArtboard.svelte',
      'packages/ui/src/components/design/DesignBanners.svelte',
      'packages/ui/src/components/design/DesignCarousel.svelte',
      'packages/ui/src/components/design/DesignEdges.svelte',
      'packages/ui/src/components/design/DesignEmptyState.svelte',
      'packages/ui/src/components/design/DesignImportDialog.svelte',
      'packages/ui/src/components/design/DesignInspector.svelte',
      'packages/ui/src/components/design/DesignMinimap.svelte',
      'packages/ui/src/components/design/DesignSurface.svelte',
      'packages/ui/src/components/design/DesignToolbar.svelte',
      'packages/ui/src/components/design/DesignZoom.svelte',
      'packages/ui/src/lib/design/camera.svelte.ts',
      'packages/ui/src/lib/design/frame-doc.ts',
      'packages/ui/src/lib/design/io.ts',
      'packages/ui/src/lib/design/view.ts',
    ],
    core: [
      'packages/core/src/design/cli.ts',
      'packages/core/src/design/extract-system.ts',
      'packages/core/src/design/figma-kiwi.ts',
      'packages/core/src/design/importers.ts',
      'packages/core/src/design/store.ts',
    ],
  },
};

/** The directories that belong to one feature: a new file there must be listed above, or below with its reason. */
export const FEATURE_DIRECTORIES: Partial<Record<ExperimentId, string[]>> = {
  contacts: ['packages/ui/src/components/home', 'packages/ui/src/components/shared'],
  'draft-backdrop': ['packages/ui/src/components/backdrop', 'packages/ui/src/lib/backdrop', 'packages/ui/src/lib/backdrop/scenes'],
  design: ['packages/ui/src/components/design', 'packages/ui/src/lib/design', 'packages/core/src/design'],
};

/** Files of those directories that every build holds. */
export const STAYS: Record<string, string> = {
  'packages/ui/src/components/shared/SharedProjectThreadsLoader.svelte': 'renders local threads even when the shared rows are absent',
};
