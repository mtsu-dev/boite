<script lang="ts">
  import { CloudOff } from '@lucide/svelte';
  import type { Store } from '../lib/store.svelte';
  import { clockTime } from '../lib/format';
  import { leavesRoom, takesRoom } from '../lib/left-room';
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
  let at = $derived(copy ? store.copyAsOf(store.openThread?.id) : undefined);
  // A Stop or an answer that found no machine goes by itself (`StoreContext.again`).
  let live = $derived(store.stopLeaving ? strings.composer.machineOfflineStop : store.answersLeaving ? strings.composer.machineOfflineAnswer : strings.composer.machineOffline);
  let words = $derived(!copy ? live : at === undefined ? strings.composer.machineOfflineCopy : strings.composer.machineOfflineCopyAt);
  let machine = $derived(given ?? (() => { const found = workspace.machines.find((m) => m.store === store); return found ? machineName(found) : strings.machines.local; })());
</script>

<div {@attach takesRoom} out:leavesRoom>
  <Notice icon={CloudOff} testid="composer-offline" kind={copy ? 'copy' : undefined} title={fill(words, { machine, time: at === undefined ? '' : clockTime(at) })}
    info={fill(copy ? strings.composer.machineOfflineCopyHint : strings.composer.machineOfflineHint, { machine })} docked replaces={copy} strip={!copy}>
    {#snippet actions()}<MachineReconnect {store} testid="thread-reconnect" inline />{/snippet}
  </Notice>
</div>

<style>
  /* Its height is all the room it takes: the notice's margin is inside. */
  div { display: flow-root; }
</style>
