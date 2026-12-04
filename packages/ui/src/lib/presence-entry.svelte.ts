type PresenceFeature = typeof import('./presence/feature');

/**
 * The one way to the rich presence's code, a chunk of its own: the
 * publisher, which runs in the desktop app, and the block under the switch in
 * Settings, General.
 */
class PresenceEntry {
  /** The publisher and the Settings block, once fetched. */
  feature = $state.raw<PresenceFeature>();
  #asked = false;

  /**
   * Fetches the feature and starts the publisher, which then follows the
   * switch itself, clearing the presence when it goes off. A failed fetch
   * says nothing: the next call asks again.
   */
  need(): void {
    if (this.#asked) return;
    this.#asked = true;
    void import('./presence/feature').then((feature) => { feature.presence.start(); this.feature = feature; }, () => { this.#asked = false; });
  }
}

export const presenceEntry = new PresenceEntry();
