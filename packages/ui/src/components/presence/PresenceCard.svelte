<script lang="ts">
  import CardScope from '../CardScope.svelte';
  import SettingField from '../SettingField.svelte';
  import SettingSwitch from '../SettingSwitch.svelte';
  import SettingsSection from '../SettingsSection.svelte';
  import { toggled } from '../../lib/autosave.svelte';
  import { presenceEntry } from '../../lib/presence-entry.svelte';
  import { presenceOn } from '../../lib/presence-switch';
  import { strings } from '../../lib/strings';
  import type { Store } from '../../lib/store.svelte';

  /**
   * The Discord rich presence's card in Settings, General: the machine's
   * `discordPresence` switch, off by default, and while it is on the
   * project-name choice, the preview and the chat apps that show it, from
   * the presence's own chunk (`lib/presence-entry.svelte.ts`).
   */
  let { store }: { store: Store } = $props();
  let on = $derived(presenceOn(store));
  $effect(() => { if (on) presenceEntry.need(); });
</script>

<SettingsSection id="settings-discord-presence" testid="presence-card" title={strings.presence.title} info={strings.presence.hint}>
  {#snippet actions()}<CardScope {store} desktop />{/snippet}
  <SettingField title={strings.presence.show} hint={strings.presence.effect}>
    {#snippet control(attributes)}
      <SettingSwitch {...attributes} data-testid="setting-discord-presence" checked={on} disabled={!store.settings}
        onchange={(event) => void toggled(event.currentTarget, discordPresence => store.saveSettings({ discordPresence }))} />
    {/snippet}
  </SettingField>
  {#if on && presenceEntry.feature}{@const PresenceSettings = presenceEntry.feature.PresenceSettings}
    <PresenceSettings />
  {/if}
</SettingsSection>
