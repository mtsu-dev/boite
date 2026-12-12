/*
 * What the rest of the app may take of the rich presence, through
 * `lib/presence-entry.svelte.ts` alone, a chunk of its own: the publisher
 * that keeps it true and the block under its switch in Settings, General.
 */

import PresenceSettings from '../../components/presence/PresenceSettings.svelte';
import { presence } from './publisher.svelte';

export { presence, PresenceSettings };
