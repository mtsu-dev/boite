# Announcements

Short messages from the Boite team (a release, a warning, news) that every app
shows behind one button with an unread dot. The user guide is
[News from Boite](../announcements.md).

## The file

One public JSON file, `announcements.json`, on the `announcements` branch of
`mtsu-dev/boite`. Every core reads it at
`https://raw.githubusercontent.com/mtsu-dev/boite/announcements/announcements.json`
(`ANNOUNCEMENTS_URL` in `packages/contracts/src/announcements.ts`).

```json
{
  "version": 1,
  "items": [
    {
      "id": "2026-12-04-boite-2-1-is-out",
      "at": "2026-12-04T09:00:00Z",
      "channels": ["stable", "nightly"],
      "minVersion": "2.1.0",
      "maxVersion": "2.9.9",
      "expires": "2027-01-31",
      "url": "https://github.com/mtsu-dev/boite/releases",
      "text": {
        "en": { "title": "Boite 2.1 is out", "body": "Plain text.\nA line break is a line break." },
        "fr": { "title": "Boite 2.1 est sortie", "body": "Texte brut." }
      }
    }
  ]
}
```

| Field | Rule |
|---|---|
| `version` | `1`. Another value refuses the whole file. |
| `id` | Required. Lowercase letters, digits and inner dashes, at most 80 characters, unique in the file. The read marks are kept by id. |
| `at` | Required. An ISO date (`2026-12-04`) or timestamp with a zone. The list is newest first. |
| `channels` | Optional, a non-empty list of distinct values among `stable` and `nightly`. Absent means both. |
| `minVersion`, `maxVersion` | Optional, semver, inclusive. A prerelease comes before its release, so `2.2.0-nightly.20261204.1` is below `2.2.0`. |
| `expires` | Optional ISO date. From that moment no app shows the item. |
| `url` | Optional. An `https://` address of at most 2000 characters, opened in the system browser. |
| `text` | Required. Language code to `{ title, body }`. `en` is required; an app in another language falls back to it. Title: one line of 1 to 120 characters. Body: plain text of 1 to 4000 characters, line breaks and tabs allowed, no other control character. Never HTML or Markdown: the app draws it as text. |

The file is at most 256 KB and 100 items. Fields this build does not know are
dropped before an item reaches a client.

`checkAnnouncements` in the same contract file is the only validator: the core
reads the fetched file with it and the publishing script checks the file with
it. A file that is not JSON, is too large, has another version or more than
100 items is refused whole. A bad item is dropped alone, as is a second item
with an id already seen, and the others stay. Every problem names the field
and the value expected, for example
`announcements.json: items[3].url is "http://example.com"; expected an https:// address of at most 2000 characters`.

## Which items a build lists

`announcementApplies` keeps an item when one of its channels is the build's,
the build's version is within its bounds and it has not expired. The channel
comes from the build kind (`buildKindOf(core.version)`): a Release reads
`stable`, a Nightly `nightly`, and a Dev build both.

## The core

`packages/core/src/announcements.ts` registers `announcements.list` and
`announcements.markRead`; the service in `announcements/service.ts` is
imported on the first call, so nothing loads or fetches at startup.

- The first `announcements.list` of a connection answers the cached list at
  once and starts a fetch when one is due. Fetches are at most every 6 hours,
  counted from the last attempt, failed or not, and only while a connection
  that called `announcements.list` is open. The core sends a fresh list when a
  cached item expires, even when policy stops fetches. The timer stops with
  the last connection.
- A fetch has 30 seconds. The body is read with a 256 KB cap enforced while
  reading, whatever `content-length` says.
- The cache is `announcements.json` in the data directory: the items the last
  successful fetch kept, the read ids, `fetchedAt`, `attemptedAt` and the last
  error. A restart or an offline start answers it before any fetch. The cached
  items are checked again when read. The Rust core keeps the same facts in its
  journal, as the document `announcements`, and takes over the file it finds.
- A failed fetch (network, HTTP status, timeout, a refused file) keeps the
  cached list and sets `error`. A successful one replaces the list, clears
  `error` and forgets the read ids of items no longer in the file.
  In the Rust core, a 404 while no fetch has ever succeeded sets no `error`:
  nothing is published yet.
- `announcements.markRead` takes up to 200 ids. It ignores unknown ids.
  Each change sends `announcements.changed` with the whole state.
- `BOITE_ANNOUNCEMENTS_URL` replaces the address. Tests serve the file locally
  with a temporary `BOITE_DATA_DIR` (`packages/core/test/announcements.test.ts`).

### Installed versions

The [release jobs](releasing.md#release-notes) place an English note in
`packages/core/src/announcements/version-note.json` before packaging. The
empty object in the checkout means no note. On first use the service checks
the embedded version against the running core, then keeps its text and read
mark alongside up to eleven earlier notes in the cache. A refresh replaces
only the remote messages. The optional `versions` field of the list and its
change event carries the history. Only the current version can be unread.
Its id is `version:<version>`, outside the file's id alphabet.
`announcements.markRead` with `undo: true` clears only the current note's
read mark. The in-memory client has a Nightly and a Release at
`?fake=1&announcements=versions`.

Only an explicit **Translate** calls `announcements.translate`. The core
accepts an installed version and a non-English interface locale (currently
`fr`). It supplies the text from its own cache to the [title model](titles.md#which-model-writes-it),
with no project, thread history or tools. Concurrent requests share one call.
The translated headings and changes must match the source structure. They
stay in the local cache with the version and are returned only to clients
that ask. A failed call leaves the original and the read mark alone.

### Admin policy

The fetch reaches GitHub like the update checks, so it obeys the same keys
([admin policy](enterprise.md)): when `updates.app` or `updates.server` is
`off`, nothing is fetched and the state carries
`blocked: { policy, message }` with the refusal's text. The list then holds
what an earlier fetch cached. Activity shows the section with its blocked
sentence even when that list is empty, so the reader learns why no news comes. When the policy file allows it again, the core
fetches for the clients still connected. Row 51 of
[network flows](network.md) lists the flow.

### Who may call

Both methods and the event are open to paired devices (`DEVICE_METHODS`,
`DEVICE_EVENTS`): the text is public, and a phone must clear its own dot. The
read state is the owner's one list, so dismissing on the phone clears the card
and the dot on the desktop too. Agents cannot call them.

## The app

The news lives at the bottom of Activity: `components/ActivityNews.svelte` is
its last section on the desktop page (`ActivityList.svelte`) and the phone's
(`MobileNavigation.svelte`), under the updates and the empty state, its cards
in the form of Activity's (`ContactInboxRows.svelte`) with the kind `news`
(`ActivityKind.svelte`). Only the unread items show: read means dismissed.
Opening a card shows its whole text and its link and changes nothing on the
core. Its Dismiss button, where a thread card keeps its menu, marks that item
read with `announcements.markRead`. Mark news as read in the section heading
(`ActivityNews.svelte`) dismisses all listed announcements. Filing finished
threads leaves the news in place. There is
no button of its own: `components/ActivityNewsDot.svelte` puts
an accent dot on each Activity entry (the sidebar foot's button in
`SidebarFoot.svelte`, the phone's tab in `MobileTabs.svelte`, and the title
bar's in `TitleBar.svelte` when no list column shows, before the first project
and mochi or with the sidebar folded, or in a shell window under 720 px, whose
list is a drawer and whose card then shows Activity too) while an item is unread and the
entry's Needs you count is empty. The dot never adds to that count; the
entry's `aria-describedby` reads it to a screen reader. Both components are
deferred parts (`lib/deferred-parts.ts`), out of the entry chunk.

`lib/announcements.svelte.ts` holds one feed for all of them: the core's list
for the shown machine (or the app's first machine), plus, on the desktop
and Android apps, the move to Release (`movedToRelease` in the update
snapshot) as a local first item with the copy of the update card's notice.
`follow` asks the core once per client and connection round
(`Store.returns`), however many components follow it, so a reconnect while
none is mounted still asks again on the next. The cards a reader opened are
kept for the client shown: another machine may list the same ids. The local item is marked through
`app_update_moved_seen`. A core without the method shows no section and no
dot unless the local item is there.

The in-memory client serves the same contract: `?fake=1&announcements=seed`
seeds three invented messages (one read), `announcements=failed` the same list
with a failed last fetch, and `policy=broken` shows the blocked state.

## Publishing

Run the `announce` workflow (Actions, announce, Run workflow) with:

| Input | |
|---|---|
| `id` | Optional; empty derives `<date>-<slug of the English title>`. |
| `title`, `body` | English, required. `\n` in the body is a line break. |
| `title_fr`, `body_fr` | French, optional, both or neither. |
| `channels` | `both`, `stable` or `nightly`. |
| `url` | Optional https link. |
| `expires` | Optional ISO date. |

The job checks out `scripts/ci/announce.ts` and the contract file from the
dispatched ref, then the `announcements` branch, creating it as an orphan
branch with an empty list when it does not exist. It appends the item,
validates the whole file and pushes one commit. If another run advances the
branch before it can push, it retries the append on that run's commit. Its
only permission is `contents: write`, its actions are pinned by SHA, and the inputs reach the
shell through the environment. actionlint checks it with the other workflows,
and `scripts/ci/announce.test.ts` checks the trigger, the pins and the
permission.

The same script works by hand on a checkout of the branch:

```sh
bun scripts/ci/announce.ts check announcements.json
bun scripts/ci/announce.ts add announcements.json --title "Boite 2.1 is out" --body "First line\nSecond line" \
  --title-fr "Boite 2.1 est sortie" --body-fr "Texte brut." --channels stable --url https://example.com --expires 2027-01-31
```

`check` fails on any problem, a dropped item included. To remove or fix a
message, edit the file on the branch and run `check` before pushing; an app
drops a removed item, with its read mark, at its next fetch.
