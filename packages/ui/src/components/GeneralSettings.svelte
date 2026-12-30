<script lang="ts">
  import { desktopShell } from '../lib/shell-platform';
  import AgentRepliesSettings from './AgentRepliesSettings.svelte';
  import CardScope from './CardScope.svelte';
  import ShellSettings from './ShellSettings.svelte';
  import TelemetrySettings from './TelemetrySettings.svelte';
  import DeletedThreads from './DeletedThreads.svelte';
  import ConversationStorageCard from './ConversationStorageCard.svelte';
  import ArchivedThreads from './ArchivedThreads.svelte';
  import SettingsSection from './SettingsSection.svelte';
  import SettingField from './SettingField.svelte';
  import SettingSwitch from './SettingSwitch.svelte';
  import WorktreesCard from './WorktreesCard.svelte';
  import { strings } from '../lib/strings';
  import { openTour } from '../lib/onboarding.svelte';
  import type { Store } from '../lib/store.svelte';
  import ConversationSwitches from './ConversationSwitches.svelte';
  import NotificationKinds from './NotificationKinds.svelte';
  import PolicySettings from './PolicySettings.svelte';
  import WorkspaceCard from './WorkspaceCard.svelte';
  import QuietCard from './QuietCard.svelte';
  import AgentsAloneCard from './AgentsAloneCard.svelte';
  import PresenceCard from './presence/PresenceCard.svelte';
  import { untrack } from 'svelte';
  import { readTerminalGpu, setTerminalGpu } from '../lib/terminal-cursor';
  import { PageParts } from '../lib/page-parts.svelte';

  /**
   * What the app does for the person in front of it: how a thread
   * reaches them, the archive, the window and the tour. Where agents run and
   * how many at once live under Machines and Advanced.
   */
  /** `store` is the machine whose settings these are; `here`, this window's, holds its notifications and tour. `whole` is
      for the page drawn again under its reader, a machine picked on a card far down: they stay where they are. */
  let { store, here = store, whole = false }: { store: Store; here?: Store; whole?: boolean } = $props();
  const inShell = desktopShell();
  let terminalGpu = $state(untrack(() => readTerminalGpu()));
  /** The cards in five parts, each at least as tall as this many px. */
  const parts = new PageParts([900, 500, 500, 500, 400], () => whole || here.settingsSection !== null);
</script>

<div class="page" data-testid="settings-page">
  <!-- This device's switches by topic, then the machine's: each card saying where it applies. -->
  <SettingsSection id="settings-thread-list" testid="settings-card-thread-list" title={strings.settings.threadList}>
    {#snippet actions()}<CardScope />{/snippet}
    <ConversationSwitches part="list" />
  </SettingsSection>
  <SettingsSection id="settings-conversations" testid="settings-card-conversation" title={strings.settings.inConversation}>
    {#snippet actions()}<CardScope />{/snippet}
    <ConversationSwitches part="conversation" />
  </SettingsSection>
  {#if parts.has(1)}
    <SettingsSection id="settings-notifications" testid="settings-card-notifications" title={strings.settings.notificationsHeading}>
      {#snippet actions()}<CardScope />{/snippet}
      <SettingField title={strings.settings.notifications} hint={strings.settings.effects.notifications}>
        {#snippet control(attributes)}
          <SettingSwitch {...attributes} data-testid="setting-notifications" checked={here.notifications}
            onchange={(event) => void here.setNotifications(event.currentTarget.checked)} />
        {/snippet}
      </SettingField>
      <NotificationKinds store={here} />
    </SettingsSection>

    {#if store.owner}<AgentRepliesSettings {store} />{/if}
  {/if}

  {#if parts.has(2)}
    <!-- Notifications above, the sound and the windows of the machine here: what reaches the person at it. -->
    {#if store.owner}<QuietCard {store} /><AgentsAloneCard {store} />{/if}
    <WorkspaceCard />
    <!-- The list reads itself once this card is asked for (the palette, a project's menu, the search); else it waits for Show. -->
    <ArchivedThreads {store} eager={store.settingsSection?.id === 'archived'} />
  {/if}
  {#if parts.has(3)}
    <ConversationStorageCard {store} />
    <DeletedThreads {store} />
    <WorktreesCard {store} />
  {/if}
  <!-- The keys agents ask for live under Providers, the windows agents may see under Machines, the browser logins under Browser. -->

  {#if parts.has(4)}
    <SettingsSection id="settings-app" title={strings.settings.app}>
      {#snippet actions()}<CardScope />{/snippet}
      {#if inShell}<ShellSettings />{/if}
      <!-- How this device draws a terminal: a renderer choice, once under Appearance. -->
      <SettingField title={strings.settings.terminalGpu} hint={strings.settings.terminalGpuHint}>
        {#snippet control(attributes)}
          <SettingSwitch {...attributes} data-testid="terminal-gpu" checked={terminalGpu}
            onchange={(event) => { terminalGpu = event.currentTarget.checked; setTerminalGpu(terminalGpu); }} />
        {/snippet}
      </SettingField>
      <div class="switch-row">
        <span class="text">
          <span>{strings.onboarding.label}</span>
        </span>
        <button type="button" data-testid="settings-tour" onclick={() => { here.showChat(); openTour(); }}><span class="ui-label">{strings.settings.tourReplay}</span></button>
      </div>
    </SettingsSection>

    <!-- The Discord rich presence: the machine's switch, since the chat apps listen on the computer that runs it. -->
    {#if store.owner}<PresenceCard {store} />{/if}
    <TelemetrySettings {store} />
    <PolicySettings {store} />
  {/if}
</div>
