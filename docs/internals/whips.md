# Whip tally

Every crack of the Whip is kept in the journal of one machine, with the
conversation open when it landed. Settings > Usage > Whip reads the sums, and
the [Discord rich presence](presence.md) can show today's count. User guide:
[usage](../usage.md#the-whip) and [Discord rich presence](../discord.md).

## Pieces

| Piece | File | Role |
| --- | --- | --- |
| Contract | `packages/contracts/src/whips.ts` | `whips.record`, `whips.stats`, their parameter rules, `WHIP_RANKING` and `WHIP_EDGES_MAX` |
| Table | `packages/core/src/journal/whips.ts` | `whips (at, thread_id, title, project_id, provider_id, model)` and its `whips_at` index, created by `migrate` without a version bump |
| Core | `packages/core/src/whips.ts` | Keeps a crack, sums them per bucket, conversation and model |
| Recorder | `packages/ui/src/lib/whip/tally.svelte.ts` | `recordCrack` from the overlay, `whipsAcross` for the presence, `whipTally.cracks` for the pages that follow it |
| Overlay | `packages/ui/src/components/WhipOverlay.svelte` | Calls `recordCrack` on each crack, beside the sound and the shake |
| Page | `packages/ui/src/components/WhipStats.svelte` | The Whip view of the Usage page |
| Merge | `packages/ui/src/lib/whip/stats.ts` | Several machines as one, the best day and the streak |
| Fake | `packages/ui/src/lib/fake-client/whips.ts` | Seeded cracks over 34 days for `?fake=1` and the same methods |

## Recording

`WhipOverlay` gets the active machine's Store. On a crack it calls
`whips.record` with that Store's open conversation, or `null`. The core
reads the conversation and writes one row:

- the title, project and provider as they are at that moment, so a renamed
  conversation keeps the name it had when whipped;
- the model of its latest turn's `execution` route (`turnRoute`), or the
  conversation's own model before any turn;
- an incognito conversation, or any thread below one (`incognitoParent`),
  writes `at` alone: no title, no model, nothing left once it is erased.

An unknown thread id is refused with `NotFound` on `threadId`; the app then
records the crack with `null`, as for a draft the core has not stored. An
older core answers `MethodNotFound`, and the crack is not counted there. A
Store that is not connected counts nothing.

## Reading

`whips.stats` takes `edges`, 2 to 367 ascending timestamps (`dayEdges` on the
app), and answers:

- `buckets`, the cracks between each pair of edges, and their `total`;
- `threads`, the ten conversations with the most cracks, the latest crack
  first among equals, each named by its latest row in the range;
- `models`, every provider and model pair with its cracks, most first, so
  the page adds machines before keeping ten; cracks with no conversation
  have no model;
- `unattributed`, the cracks that name no conversation the caller may see;
- `allTime` and `lastAt` over the whole table.

The owner sees deleted conversations by name, as on the Usage page. A paired
device sees only the conversations still listed (`VISIBLE_THREAD_ROWS`); the
others count in its `unattributed`.

Both methods are in `DEVICE_METHODS`. A paired browser with a wide sidebar
can crack the Whip. A phone can read the tally in Usage even though its
sidebar has no Whip button. The core reads the title and model it stores.

## The page

The Whip button sits at the end of the Usage filters while the `whip`
preference is on (`featureOn('whip')`), or while the view is open. The
range and the machine menu apply; the metric, project and provider menus
hide. Every machine in scope answers over the same edges, and
`mergeWhipStats` adds the buckets and the models and keeps each conversation
with its machine, since thread ids collide across machines. A row opens its
conversation through the owning Store only while that Store still lists it.
The view reads again 400 ms after a crack this app recorded, and on the
page's refresh. A machine whose core has no such method is named above the
page.

The streak counts the days in a row with a crack, ending today, or
yesterday while today has none yet. The best day is the latest of equals.

## The rich presence

With Show whips cracked today on (`localStorage` `boite.presence.whips`, off
by default), the publisher sums `whips.stats` over `dayEdges(1)` on every
connected machine, so the count starts at local midnight. It adds a crack at
once when this app records one, reads again 1.5 s later and every minute,
and appends `12 whips` to the tokens line (`1 whip`, `0 whips`). With no
answer from any machine it shows `0 whips`.

## Tests

- `packages/core/test/whips.test.ts`: sums per day, conversation and the model
  of the latest turn; a renamed conversation keeps its old name; private
  conversations name nothing; a device sees only listed conversations; bad
  parameters.
- `tests/contract/whips.ts`: the same recording and refusals on the real core
  and the in-memory client.
- `packages/ui/src/lib/whip/stats.test.ts`: the merge, the streak and the best
  day.
- `packages/ui/src/components/UsagePage.test.ts`: the button, the view and
  opening a conversation.
- `packages/ui/src/components/WhipOverlay.svelte.test.ts`: one crack, one
  `whips.record` on the open conversation.
- `packages/ui/src/lib/presence/activity.test.ts`: the words.
