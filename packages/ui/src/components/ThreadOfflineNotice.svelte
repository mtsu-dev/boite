<script lang="ts">
  import { CloudOff } from '@lucide/svelte';
  import type { Store } from '../lib/store.svelte';
  import { fill, strings } from '../lib/strings';
  import { machineName, workspace } from '../lib/workspace.svelte';
  import MachineReconnect from './MachineReconnect.svelte';
  import Notice from './Notice.svelte';

  /*
   * Over the composer of a thread whose machine is out of reach, said once:
   * the machine's name, what becomes of a message sent now behind the "i",
   * and Reconnect, as the project card's and Machines' do. It leaves by
   * itself once the machine answers. `copy`: no hello yet, the conversation
   * is the one this device kept, read-only until the machine answers.
   * Without `machine`, the name is the one the machine list gives this Store.
   */
  let { store, machine: given, copy = false }: { store: Store; machine?: string; copy?: boolean } = $props();
  let machine = $derived(given ?? (() => { const found = workspace.machines.find((m) => m.store === store); return found ? machineName(found) : strings.machines.local; })());
</script>

<Notice icon={CloudOff} testid="composer-offline" kind={copy ? 'copy' : undefined} title={fill(copy ? strings.composer.machineOfflineCopy : strings.composer.machineOffline, { machine })}
  info={fill(copy ? strings.composer.machineOfflineCopyHint : strings.composer.machineOfflineHint, { machine })} docked replaces>
  {#snippet actions()}<MachineReconnect {store} testid="thread-reconnect" inline />{/snippet}
</Notice>
