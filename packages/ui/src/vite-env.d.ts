/// <reference types="svelte" />
/// <reference types="vite/client" />

declare global {
  /** The release this build belongs to, from the root package.json (`release-version.ts`). */
  const __BOITE_VERSION__: string;
  /**
   * The build `lib/experiments.ts` takes as the app's own, where it is not the stamped one: the tests'
   * setup sets it on a tree stamped for a Release or a Nightly, and a build of another kind defines it
   * (`BOITE_BUILD_VERSION` in `vite.config.ts`). A published build has none.
   */
  const __BOITE_SUITE_BUILD__: string | undefined;
  interface Window {
    __TAURI_INTERNALS__?: unknown;
    /**
     * The machine's regional format, set by the desktop shell before the page runs
     * (`apps/shell/src-tauri/src/platform/region.rs`). A missing, null or unparsable
     * `locale` falls back to the webview's languages; a tag without a region (`en`)
     * means none. An explicit `hour12` applies either way.
     */
    __BOITE_REGION__?: { locale?: string | null; hour12?: boolean | null };
    /** Visual-test fixture, read only on a `?fake=1` page. */
    __BOITE_APP_UPDATE_TEST__?: import('./lib/app-update.svelte').AppUpdateTestFixture;
    /** Lets the press-preload test run under a driven browser, which otherwise skips it. */
    __BOITE_PRESS_PRELOAD_TEST__?: boolean;
    /** Lets the idle read-ahead run under a driven browser or a unit test, which otherwise skip it. */
    __BOITE_IDLE_PRELOAD_TEST__?: boolean;
  }
}

export {};
