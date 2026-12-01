/**
 * What a phone's page tells the navigation around it. A page that opens a
 * conversation of its own, as Agents does, sets `detail` while it shows one:
 * the bottom bar steps aside for its composer, as it does for a thread.
 */
export const mobileChrome = $state({ detail: false });

/**
 * Where the boot stands for the phone's list. `primary`: the store shown is the one the window opened on; `booted`:
 * its boot is over; `navigated`: the user went somewhere already; `painted`: its cached list is on screen.
 */
export interface StartupListBoot { phone: boolean; primary: boolean; booted: boolean; painted: boolean; navigated: boolean }

/**
 * The cached list is placed only as the window opens: its first paint, on a phone, before the boot ends and before
 * the user moved. Painted wide, a later narrowing finds the screen the user has; a machine picked since is theirs too.
 */
export function startupListPlacement(boot: StartupListBoot): 'wait' | 'place' | 'skip' {
  if (!boot.primary || boot.booted || boot.navigated) return 'skip';
  if (!boot.painted) return 'wait';
  return boot.phone ? 'place' : 'skip';
}

/** Place the cached list once, leaving notification links and later navigation alone. */
export function placeStartupList(boot: () => StartupListBoot, show: () => void): () => void {
  let placed = false;
  $effect.pre(() => {
    if (placed) return;
    const decision = startupListPlacement(boot());
    if (decision !== 'wait') placed = true;
    if (decision === 'place') show();
  });
  return () => { placed = true; };
}
