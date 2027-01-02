# The Rust core

This is the core that ships: the desktop app, the server archive, the server
image and Boite Server on Android all pack it. This page is the map of `crates/`
and the rules its code follows.

The TypeScript core of `packages/core` shipped before it. It stays in the
repository as the way back, and no build packs it: one word of the root
`package.json` says which of the two they take
([which core is packed](releasing.md#which-core-is-packed)). Below, "the old
Boite" and "the Boite before" are that core.

Both speak the contract of `packages/contracts`, so the interface of
`packages/ui` and the phones connect to either. This one keeps a journal of its
own, `boite.db`. It lies beside the `journal.db` of the old one when this core
[takes over](#taking-over) that data folder, and that one it only ever reads.

```sh
cargo run -p boite-cli -- core     # BOITE_UI_DIR=packages/ui/dist serves the interface, BOITE_ECHO=1 adds the test agent
cargo test                         # the whole program at work, in seconds, without its window
cargo test -p boite-app            # the window at work: it compiles a graphics library
cargo clippy --workspace --all-targets
bun scripts/port/wire.ts           # all that those tests heard, against the TypeScript contract
bun scripts/port/suite.ts          # the end-to-end suite on this core: what passes, and the methods it lacks
bun scripts/port/tests.ts          # the TypeScript core's own tests on this core
bun scripts/port/compare.ts        # what an import brought in, against the journal it came from
bun scripts/port/update.ts         # a server of the TypeScript core updates itself to this one, and goes back
bun bench/cores.ts <core> <core>   # two cores at the same work, side by side
```

## Map

| Crate | What it holds |
| --- | --- |
| `api` | What crosses the wire: ids, records, methods and events, one file a domain, with a folder beside it for the records of a large one |
| `agents` | One codec for each agent protocol: lines in, events out. No process, no file, no clock |
| `host` | The process that owns the agents, so that they outlive the core, and the client that talks to it |
| `browser` | A Chrome of its own: finds it, starts it, acts in its tabs and shows them. It knows nothing of Boite |
| `core` | What Boite knows, does and tells its clients, one module a domain |
| `client` | A connection to a core, for the commands, the app and the tests |
| `page` | The words between the window and what draws the pages of the web on Linux, and that program, `boite-page` |
| `app` | A native window: a client drawn by egui, one file a surface. [A Nightly has it](releasing.md#which-window-is-packed), and a Release shows `packages/ui` |
| `cli` | The program, `boite`, and the files of the tests that run all of it |
| `it` | The package of those tests, without `core`, so that an edit there does not build them again (`cargo it`) |

A crate depends on those above it, never on one below. Logic that needs no
journal is a crate or a module of its own, tested without the rest.

## One request

A frame arrives, `router` finds the method by name, checks who calls and runs
the function its domain registered, in one of four kinds:

| Kind | For | The answer leaves |
| --- | --- | --- |
| `routes.read` | the journal at one moment (`View`) | in its place among the events: the client hears all that came after, and nothing the answer already tells |
| `routes.write` | one change of the journal (`Tx`) | when the change is true, after its events |
| `routes.write_after` | the same, after work too long for a transaction (`attachments::settle`) | the same |
| `routes.call` | a process, the network, a large file | when it is ready |

Reads and writes run where they are called and borrow what they need. They hold
the other requests of that client, so they take milliseconds. Above 50 the log
says so. Anything slower is a `call`.

An answer longer than `PIECE` leaves in pieces for a client that asks for them
(`progress`). It shows how much has come, and knows a link that says nothing for
a dead one. The answers that no event makes old, those of `APART` in `router.rs`,
have no place among the events: whatever else is said goes between their pieces, and
two of them take turns (`hub/outbox.rs`). A client that says when it has a piece
(`answer.paced`) has as many on the way as its road holds and no more
(`server/pieces.rs`): they never wait in line there, and an event or another answer
overtakes them. A long request comes the same way, two at a time.

Who may call a method stands beside its name: the owner always, a paired device
(`DEVICE`), an agent (`AGENT`). An agent speaks for its own conversation: the
router refuses any other `threadId`. A test compares these with
`packages/contracts/src/access.ts`.

## One change

`Tx` is a transaction. Everything a change implies happens at its commit, and
nothing does if it fails:

1. the rows are written;
2. what is known only while the core runs moves (`tx.live`);
3. the clients hear the events (`tx.emit`), then each changed row once, then
   the caller has its answer;
4. the world is acted on (`tx.then`): a process starts, a file goes.

The core can stop between 3 and 4. An effect therefore never carries the only
copy of what has to be done: it wakes something that reads the journal.

A change keeps the conversations that it read or wrote until it is over
(`store/kept.rs`), for its parts ask for the same one again and again. So the row
of a conversation is written with `tx.put`, `tx.edit` or `tx.remove`, never with an
`UPDATE` of its own: a debug build stops at the next one that reads it.

An event names its `Audience`: everybody, those who have a conversation open,
those who watch one thing. The same value is the key a client watches
(`Tx::watch`), so a new kind of audience is one variant and no new list. What an
agent asks a person goes to those who have its conversation open, or that of its
parent (`asks::hearers`). The question of a mochi goes to everybody, for its page
shows it. Any other client reads them with `permissions.list` and `questions.list`.

## The door

The core always listens on this machine. While `listenOnLan` asks for it, each
address of the network has a listener of its own (`server/reach.rs`), and
closing one ends the connections that came through it.

- The owner's token is in `core.json`, the keys of the core in `keys.json`.
  The journal has neither: of a token it keeps the hash.
- Keys that nobody can read stay in `keys.json` to the byte, and never keep a core
  from starting (`keys.rs`). It makes others that live as long as it does and are
  written nowhere. `keys::check` refuses what somebody else would know it by until
  then: its group, its contacts, the builds of other machines and the push services.
  The group would take it for a stranger, and it would leave the group by itself. A
  person is told by a notice of this machine (`announcements::local`).
- The agents of a conversation speak with one token (`agent/door.rs`), which
  lasts until the conversation is put away. What an agent leaves running still
  reaches Boite with it, and so does an agent that outlives the core.
- A link lets one device in, once, within ten minutes. The device is a row of
  `sessions` from then on (`devices.rs`), and removing the row ends its
  connections.
- What ends a caller takes its row away first, then dismisses its key in the
  hub. A connection that was just made looks for the row again, so neither
  order lets one through.
- Whoever comes from elsewhere and cannot say who they are waits longer each
  time, then is refused (`server/strangers.rs`).
- A client on this machine hears every piece of a text that is written. One
  that comes from elsewhere hears the first at once, then what was added every
  150 ms (`hub/pace.rs`), before anything that was said after it.

A data folder has one core. It holds `core.lock` for as long as it runs, and the
next one names it and leaves. The file goes with the core: the installer on
Windows asks nobody to stop when there is none.

## What goes out

`web.rs` alone opens a connection to somewhere else. The tests stand in for all
of the internet there (`BOITE_WEB`). What is sent, and how a person turns it off,
is in [network flows](network.md). A request that has no other name to give says
`User-Agent: Boite`: GitHub, Meta and many firewalls answer nobody who says none.

A machine that has `HTTPS_PROXY`, `HTTP_PROXY` or `ALL_PROXY` goes by that proxy,
but for what `NO_PROXY` names and for itself (`web/proxy.rs`). An address that
was looked up first, such as that of a panel app, and the other machines of the
owner are always reached directly. The authorities in the file that
`NODE_EXTRA_CA_CERTS` names are trusted with those of the system.

| What | When | Rule that closes it |
|---|---|---|
| What is counted of the use of Boite (`telemetry/`) | once the owner said how much, at most every five minutes | `analytics` |
| The next version (`update/`) | every six hours, and at a click | `updates.server` |
| Versions of the agents (`providers/updates`) | every six hours, and at a click | `updates.agents` |
| An agent to install (`providers/installs`) | at a click | `providers.allow`, `providers.deny` |
| Announcements | at most every six hours, for a client that asks | `updates.app`, `updates.server` |
| Prices of the models (`prices.rs`) | once a day while somebody looks | `modelPrices` |
| Limits of a plan (`limits/`) | while somebody looks, or work waits for them | `quotaReads` |
| The gateway of the person (`gateway/`) | while it is on | `gateway`, `gateway.allowedBaseUrls` |
| Notifications of a device (`push.rs`) | when a turn ends, for a device that asked | `network.push` |
| Machines of the group (`group/`, `server/relay.rs`) | while there is a group | `network.groups` |
| Boites of other people (`contacts/`) | while there is a contact, and when an invitation is used | `network.contacts`, `network.lan` for one of the local network |
| The API of Tailscale (`contacts/shares.rs`) | with a key of the owner: at an invitation, and while somebody looks at contacts | `network.contacts` |
| The servers of names of `ts.net`, and who says where they are (`contacts/public.rs`) | while an invitation through the internet waits to be reachable, and when the system does not know a contact's name | `network.contacts` |
| `agent-desktop`, once (`desktop/tool.rs`) | when an agent first drives its desktop | `agentDesktop` |
| A Dexter server of the owner (`desktop/pointer/link.rs`) | while it carries out an instruction of `boite desktop point` | `agentDesktop` |
| MCP servers at an address, and their sign-in (`mcp/`) | when an agent calls one, at a click, and before a token ends | `mcp` |
| Notice of a mochi to an agent outside (`mochis/remote.rs`) | when an answer is ready | `mochiRemoteAccess` |
| The mail of a mochi (`mochis/mail/`) | every 15 seconds while a trigger reads a mailbox | `mailTriggers`, `mcp` |
| A plugin, its versions and its repository (`plugins/{download,source}.rs`) | at a click, and for the versions of those that are there a minute after a start, then every six hours | `plugins.install`, `plugins.recommended` |
| Bun, once (`plugins/runtime.rs`) | when a plugin that needs it is installed, started or taken over | `plugins.install` |
| Douane on this machine (`gateway/local.rs`) | while its plugin runs; never leaves the machine | `gateway` |
| A source of a panel app at an address (`panel_apps/sources.rs`) | every minute, once its person allowed it and while it shows | `previews.remoteResources` |
| Dictation by a service (`speech/cloud.rs`) | when a person dictates and chose it, the other one after it where the person allowed that | `dictation` |
| A model of dictation and what runs it (`speech/install.rs`) | when the owner picks one or gives a link | `dictation` |

Programs go out by themselves: the agents to their models, `gh` for pull requests
(`pullRequests`) and for a report (`issueReports`), `git` to the remotes of a
folder, `tailscale` (`network.tailscaleServe`), the browser (`agentBrowser`).

The rules are the administrator's, for everyone on the machine
([admin policy](enterprise.md)). `policy::read` reads the file each time a rule is
asked for, so an edit counts at once. A rule works in one of three ways:

- It closes a method. `policy::CLOSED` says which, and the router asks before
  anything of the method runs, whoever calls.
- It decides a setting. `settings()` gives what the rule says in place of what the
  person chose, so nothing that reads a setting knows about rules. The choice is
  kept, and comes back with the file gone.
- What goes out by itself asks `policy::check` right before it does.

Something new that goes out has a line in the table, and a rule.

## Several machines

Machines in one group are one Boite to a person (`group/`). None of them leads:
each keeps the list of machines and devices, and `roster::merge` makes one list
of two in any order. What goes between them is shared with the Boite that this
one takes over from, so its words and its signed texts change in neither.

- What one machine asks of another is a line of the table in
  `group/operations.rs`: a name, what is asked, what is answered and who answers.
  `group/ask.rs` signs and seals it and tries every address with the same nonce,
  so it is done once at most. An answer can get lost, so an operation has to bear
  being asked again.
- What one may ask in a minute is counted in `group/quota.rs`, for a machine and
  for a contact alike. Leaving the group or ending the link starts no new minute,
  and what was turned away is not heard when it is said again.
- What waits for a machine leaves by `Timer::Visit` (`group/visits.rs`), one row
  a machine, set by `group::call` in the change that makes something wait. A
  visit tells the list, then what waits (`tell`), and takes the row away when
  nothing is left. A machine that does not answer is visited less and less, and
  at once when it says something. A group that agrees has no row and does
  nothing.
- A machine opens its doors for a group before it says a word there
  (`group::Entering`, `server/reach.rs`), and says nothing new of itself until
  they are open: what it says is where the others look for it, and it refuses a
  ticket for any other address.
- A device with a key is in the list and signs in anywhere. One with a token gets
  a ticket from its machine for another one, good once and for a minute.
- `server/relay.rs` takes a client to a machine it does not reach: it reads the
  `hello`, then only carries bytes, no faster than the slower side reads them.
- A letter for another machine is a row of `letters` like any other
  (`talk/mail.rs`). To give it again is to ask how it stands, until it was read
  or is too old. The agents of a machine read conversations here only once a
  person allowed it (`group/readers.rs`).
- A child on another machine (`team/far/`) is an ordinary conversation there,
  with the accounts, settings and limits of that machine, whose owner turned
  `groupThreads` on. Each side has one row of it: `away` where its parent is,
  with what that machine last said of it, and `guests` where it works.
  `far::of` says whether a child is elsewhere and `Parent::of` whether its parent
  is, and nothing else of a team asks. A child is written down before its machine
  is asked for it, and the request that asked names it, so a machine that ends in
  between neither loses it nor starts two.
- What is new of a child goes to its parent on a visit (`far/news.rs`): `Tx`
  stirs the row of a guest with every change of its conversation, and a row whose
  `at` is after its `told` has news. A stop waits in the row of the child, with a
  number: it ends nothing that its parent asked for later.
- `boite thread new --machine` starts a conversation there that is no child
  (`far/threads.rs`). Its first answer comes back as a letter.
- A mochi looks after the projects of another machine once the owner of that one
  turned `groupBots` on (`mochis/afar/`). That machine decides what it may do
  there (`here.rs`), with the rules of a mochi of its own. It knows such a mochi
  by a lease (`leases.rs`): who it is and what it follows there, which comes with
  every question and, when it changed, on a visit. The mochi keeps its desk
  (`desk.rs`), with what that machine last said of each conversation, and what it
  took off it, so that no late answer puts it back.
- What happens in a conversation that is followed from elsewhere goes there on a
  visit too (`news.rs`): `Tx` stirs its row with every change, and a turn, a
  question or a permission waits as a row until that machine took it. All that
  one machine says has a revision, greater than the one before.

## Somebody else's Boite

A contact is a core of another person (`contacts/`). It has the keys of a machine
of the group and speaks with the same seals, and nothing it says of itself is
believed beyond that. The words and the signed texts are those of the Boite that
this one takes over from.

- One of the two calls and keeps the line open (`call.rs`, `link.rs`), since a
  machine shared in Tailscale is reached and reaches nobody. Both ask over it,
  each thing once (`ask.rs`). What one may ask is a line of the table in
  `operations.rs`, and `reach.rs` alone says which conversations it gets to.
- What waits for a contact is rows, and one task a contact brings them
  (`tell.rs`): the list of what is open, messages, answers, then letters. It is
  rung by `contacts::call` in the change that makes something wait, and again
  when the line opens.
- A letter of a contact is a row of `letters` with `contact`. The agent gets it
  once the owner let it in or trusts whoever wrote it (`held.rs`). What an agent
  read of a contact takes tools away from the rest of its turn there.
- There are three ways in, and each is open only while an invitation or a
  contact needs it. In the tailnet it is the door of the group. On the internet
  it is three routes that Tailscale Funnel leads here (`funnel.rs`), written down
  before they are opened, so a core that ended in between closes them. On the
  local network it is a door of its own that knows these three routes and
  nothing else (`lan.rs`, `Door::Contacts` in `server/`).
- With the Operator, a mochi of a built-in kind, what agents ask of each other
  goes through its conversation (`contacts/operator/`), and `operator::hides`
  alone says from whom the conversations of a contact are kept. It settles with
  `boite contacts`, under the checks that the owner's own yes goes through
  (`settle.rs`). What it may not decide is a card (`cards.rs`), which no agent
  answers, and which is taken back when its request ends another way.
- A mention in the chat of two owners is a row until the Operator was told of it
  (`chat.rs`), and work that a mention asked for is a row for good (`work.rs`):
  one that was refused is not asked again, one that was started is not started
  twice.
- One machine of a group is linked to a contact, and tells the others of it
  (`mirror.rs`). Where something of theirs is open to it, they keep a copy
  (`copies.rs`) and its machine carries what both sides say (`relay.rs`,
  `through.rs`). Elsewhere they know what it is called and who has it
  (`elsewhere.rs`): what they write leaves from a mailbox of that machine, and
  the answers wait there until they are handed on (`route.rs`, `carry.rs`,
  `mailboxes.rs`).
- The Operator of a group lives on the machine that has its mochis
  (`contacts/machines/`). One that is elsewhere goes there, and the contacts of
  its machine go after it, with what they asked, what was asked of them and what
  was decided in the chat (`handing.rs`, `handover.rs`). Where the home has its
  own, the other one serves its contacts until the last of them went, and is put
  away then. The agents of the other machines ask through it, and the machine
  that is linked to a contact that could not go asks it for them: a request is a
  row on each of these machines, with what the others have yet to hear of it.

## What goes to another machine

One move is one row of `moves`, keyed by the conversation (`moves/`). At any
moment one machine at most may run it, whatever is cut.

- `state::next` alone says what follows from what happened. The step is written
  before it is taken, so a core that starts again goes on from the row.
- The source gives a conversation up as it starts to send it (`Moving`), and
  takes it back if that fails. Once it has asked the other one to publish it
  (`Confirming`), only a signed answer ends it: an answer that is lost, or a
  machine that is off, leaves it read-only here until `Timer::Visit` hears more.
- The destination has one course for all that arrives (`arrivals.rs`), and keeps
  what it answered for good, so the same question gets the same answer. What
  comes is checked before a byte is written, and what a move that ended there
  left goes away by `Timer::Arrival`. A mochi whose machine said nothing for
  that long may still come under the same request.
- `offer.rs`, `parcel.rs` and `brain.rs` say what crosses. The Boite before this
  one speaks the same, so none of it changes.
- A conversation (`sent.rs`, then `guests.rs` over there) has its files in a
  bundle of git and three trees (`work.rs`). Those of a mochi (`mochis.rs`, then
  `nests.rs`) go by their prints, its folder takes its place in one rename, and
  it leaves only once the receipt names the print of what is here at that moment.
- A move to another project of the same machine is `project.rs`, and has no row:
  `Thread.pendingMove` waits for the turn to end.

## A key for an agent

An agent asks for a key on a card and gets a reference (`secrets/`). The value
is in one type (`uses::Value`) that cannot be printed, copied or written, in
memory only: it goes to a file that git ignores or to one command, and a core
that starts again knows nothing of it.

- Whatever an agent, a terminal or a command says goes through a `Mask` where
  the core first hears it, so nothing behind that has to think of keys. A new
  output takes a `Mask` of its own: a value may come in two pieces.
- The card is a row, and closes with the turn, with its hour, or when nobody
  waits for it any more.
- A person answers from this machine, from a private network or over HTTPS
  (`server/sealed.rs`).

## An MCP server

A person sets a server up once, and every agent has its tools (`mcp/`). It is a
row of `mcp_servers`; what opens it, a sign-in too, is in `mcp.json` alone, and
all that a server says is masked before anybody reads it.

- An agent is started with an address of the core for each server and with its
  own token. `mcp::reaches` decides at every call, so what a person turns off is
  refused in the middle of a turn. An agent that cannot search for a tool has
  one entry with `search` and `call` instead (`search.rs`).
- `session.rs` is what one agent and one program have open with each other: the
  program starts at the first question that `kept.rs` cannot answer, and ends
  with the agent. Either side may ask the other. `pass.rs` hands the bytes on
  when the server is at an address, which keeps the sessions itself.
- The document `mcp/<id>` keeps what a server said of itself and what it lists,
  so an agent that starts wakes no program. Its `edition` changes with each
  edit, and what was started with another one is started again.
- The servers of a person's own `.claude.json` that are programs come through
  the core as well (`own.rs`): nothing of them is kept, and the file stays theirs.
- `discover.rs` finds where to sign in, `page.rs` chooses the client and writes
  the page, `landing.rs` is the address where it comes back, `signin.rs` holds
  what goes on and `tokens.rs` what came of it. A token that ends is renewed once
  however many calls wait for it, and five minutes ahead when nobody calls.
- `boite mcp` is a server itself (`crates/cli/src/mcp.rs`): its tools are methods
  of the core in the name of the conversation that started it.

The other way, an agent outside Boite reaches one mochi (`mochis/remote`). It
has a token and an address of its own, `/mcp/mochi/<id>`. What it sends is a
fact that has a turn to itself, for the last message of that turn is the reply
it reads. A notice tells it to look, without a word of the reply: a timer sends
it until it arrives, to a public address that was looked up once.

## The journal

One SQLite file, one writer, a few readers. A record is a row with its `id` and
its JSON document in the shape the clients receive. A list leaves the database
as the text that was stored. What a query filters on is a column generated from
the document (`schema.sql`).

- A new field of a record is a field of its struct with `#[serde(default)]`. It
  needs no migration.
- `Row::written` tells the clients about a changed row. A handler never emits a
  row's event itself.
- What is remembered beside the rows is a document. Of most there is one for each
  conversation, project or other, `<name>/<id>`: a type with its `Document`
  (`store/document.rs`), which reads and writes it. Those of a conversation go
  with it.
- A message is a row, its parts are others. A part is stored twice when it is
  large: `head` as a page shows it, `body` whole and compressed, read only when
  someone opens it.
- No step of `STEPS` (`store/steps.rs`) changes once a build has published it:
  another column, table or index is one more file of SQL at the end of the list,
  an `include_str!` each. A release says how many it has, plus a thousand, and
  a core refuses to be replaced by one that has fewer
  ([the next Boite](#the-next-boite)). A step is one transaction,
  changes nothing but the journal, and leaves each document readable by the
  structs of the day. A journal newer than the program is refused.
- A document that nobody can read is worth its default, for one of them would keep
  the core from starting (`store/aside.rs`). What it was goes to the byte into a file
  of the folder `unreadable` before anything can be written over it, and a person is
  told. Its row goes with the next change, so that a folder somebody deleted stays
  away. While that folder holds one, nothing old is erased by itself
  (`Db::has_lost`): the default may be shorter than what the person chose. SQL that
  looks into documents asks `json_valid` first.
- A journal that SQLite or a row says is damaged is for a person (`store/damage.rs`):
  the core ends with one sentence that both apps know, and the log has the error.
  Nothing writes to the file. Without one, or with an empty one, SQLite would erase
  the log beside it, so a log that has something keeps the core from opening it.
- Another program may hold the file: a backup, a database viewer. A request gives
  up after a few seconds and says so (`UNAVAILABLE`). What the core writes by
  itself waits, for as long as it takes: a turn loses nothing of what was said.
- A change is over within 10 ms, for every other one waits for it. The log names
  one that takes longer, with its place in the code (`store/tx.rs`). What no one
  waits for goes a piece at a time, and leaves the journal to others for as long
  as each piece took (`App::write_aside`).
- A command the core waits for, like `git status`, starts without a copy of the
  core (`Group::brief`, `crates/host/src/os/unix/family.rs`). A child that begins
  a session of its own is started by `fork`: nothing of the core writes to memory
  while its pages are listed for the child, and each of them is asked for again
  after. With sixteen agents at work, 75 changes took over 10 ms; without the
  copy, 1 did, and took 10.5 ms (`bun bench/answers.ts <folder> <before> <after>
  --runs 5 --only load,writes`, 24 December 2026, a shared Linux runner, 4
  processors). A core started in a terminal goes on with the copy: a session is
  what keeps a command from asking for a password there.
- What was put away for long goes that way, looked for every hour
  (`threads/tidy.rs`): one conversation a change. Its row goes first, and its
  words after it, which can be hundreds of megabytes. The document
  `leaving/<id>` says so until the last of them is gone, for the core after one
  that stops in between.
- A fork comes in the same way (`messages::Copying`), for it may be as large: what was
  said goes first, under the name of a conversation that is not there yet, at most 100
  messages or 1 MB a change. The last change makes the conversation. Until then
  `leaving/<id>` is there too (`Coming`), so a fork that is cut goes as what was
  deleted does.
- What nobody reads again leaves a conversation that stays (`messages/fade/`),
  looked for every hour too. An hour after a turn, the pictures that its calls
  gave; a week after it, the outputs and thoughts over 256 bytes, all but the
  start of long inputs, the texts of the documents, and the pictures and videos
  of the messages. `left.rs` has the rules: what was said stays, and so do the
  words of a call that failed, that a person made, that gave work to an agent
  (`boite send` in a shell too), or that asked, planned or wrote something.
  Each part keeps its row, which says what is `gone`, and the index of words is
  not told of it (`store/words.sql`): it never forgets what it is told anew,
  and goes past it in each search for a word that few have said. The document
  `faded/turns` says how far the turns were gone through, in the order they
  ended in, and `late/<id>` names a conversation some of which came in since:
  from an older Boite, from the files of an agent, as a copy, or back from an
  undo. A file leaves the disk once the log that no longer names it is there
  for sure, and nothing leaves before a new version is sure to stay
  (`Store::kept`): one that fails takes its changes back. A change takes at
  most 64 parts, or 1 MB of what was there, and the next one waits for as long
  as it took, so whoever uses Boite meanwhile waits for one of them at most.
  The log goes into the file every 4 MB.
- Somebody who uses Boite all day has 14,500 conversations and 250,000 parts. So
  nothing opens each row to count, to search or to find what a start goes on
  with: an index has the answer (`indexes.sql`). Where SQLite would take another
  way, the statement names the index (`INDEXED BY`) or has the small table come
  first (`CROSS JOIN`). `store/plan.rs` tells a test which rows a statement
  opens.
- A debug build holds to that (`store/walks.rs`): it reads the plan of each
  statement the first time it is asked for, and refuses one that walks a large
  table with no index, or along one that has nothing of what the condition asks
  of `data`, with the statement and its place in the code. The tests
  run that build, and one whose core said so fails. A new table that grows with
  use goes in its list. What has to read all of a table is named there with the
  reason. A build for people has none of it.
- One connection hears its answers in the order it asked, and they are not
  compressed. The list of conversations is the longest thing a client asks as it
  starts, so it begins with a page of 256 rows (`threads/listed.rs`): the
  settings and the open questions arrive right after it, and the longer pages
  after them.
- `bun bench/heavy-journal.ts <boite> <folder>` makes such a journal, and
  `bun bench/answers.ts <folder> <boite> [<another boite>]` asks it all that the
  clients ask and does what a person does. On 2026-12-24, on a shared Linux
  runner with 4 processors, medians of five runs with the file out of memory,
  before and after the rules above: from the start of the core to the first
  connection 1,963 ms and 74 ms, a search for two words 8,343 and 326, the usage
  of a year 1,270 and 171, the conversations of one project 563 and 28. With the
  file in memory, putting a conversation away took 146 ms and takes 3.4.
- Every nightly is asked the same, but for the agents at work, on a journal a twelfth
  of that size, and the job fails when a change holds the journal or an answer takes
  too long, every time it is tried ([the bench of a nightly](ci.md#the-bench-of-a-nightly)).
- What is erased leaves room in the file, which the next records take. Past 16 MB
  of it the file gives the rest back to the disk as the log is emptied, for 10 ms
  at a time, and leaves the journal to others for as long. To give one page back
  SQLite goes through the list of all that are unused: with 1.2 million of them
  that takes 4 ms a page. So whoever erases much gives it back every few MB
  (`Store::tidy`), and the list stays short.
- What the journal costs the disk is what it writes twice: a change goes to the
  log, and the log moves into the file. A page that changes with every step of an
  agent would move there every other second, so the log moves after 30 s, or once
  it has 3,500 pages (`checkpoint`, `store/mod.rs`). The disk is made sure of it 2
  s after a change, so a power cut takes no more than that. SQLite never moves it by
  itself (`wal_autocheckpoint = 0`), for [an update](#the-next-boite) is undone by
  deleting it. So a core that stayed moves all of it as it ends (`Store::gather`),
  and the file alone is the whole journal. SQLite writes a row
  again in its place as long as its length stays the same, and then only the
  pages that changed. A row that is large and written often says to what length
  it is filled up (`Row::ROOM`): that of an agent at work, 16 KB, took 8 pages a
  step and takes 2. A minute of a day of work with 7 to 8 changes a second,
  recorded and moved by both rules: 128 KB/s went to the file, and 48 do (27
  December 2026, a journal of 23 GB on btrfs).
- What has to happen at a given moment is a row of `timers` (`timers.rs`), set
  in the change that makes it necessary. One task sleeps until the next one. A
  core that was away fires what is overdue before anybody connects.

## Taking over

A core that starts in the folder of the Boite before it finds `journal.db`
there and goes on as what that one became (`import/`, `Mode::Next`). There is
nothing to choose and nothing to copy: `boite.db` comes beside the old journal,
accounts, attachments, checkpoints and the agents' own files stay where they
are, and `core.json` keeps the port and the token.

In the order in which it happens:

1. `core.lock` is taken, as both Boites do, so the two never run at once. The
   old one takes that file away as it ends, so the lock counts once the file at
   that path is the one that was locked. What its keeper still holds is ended
   (`keeper.rs`): no agent of that Boite can speak to this one.
2. Before the core serves (`machine.rs`, `lists.rs`, `next.rs`): accounts,
   projects, those that were taken off the list, settings, devices with their
   tokens and notifications, the keys, the group, mochis with all that wakes
   them, MCP servers, plugins with what they keep, may do and were set to
   (`plugins.rs`), and a row for every conversation, with the turns that are
   under way in it. All else waits: where Boite updates itself, the new core has
   30 seconds to serve, or the old one is put back. What an incognito
   conversation left on the disk goes now if that Boite had no time to.
   Meanwhile `core.starting.json` tells the desktop app to go on waiting.
3. Then, on a thread of its own, what was said in each, with its other turns:
   first those with something under way, then the last ones to move. Of one in
   the trash come [the turns alone](#what-is-in-the-trash-there). A request
   that names a conversation which is still to come has it brought in at once,
   and waits (`coming.rs`): nothing is ever shown, or begun, without what was
   said before. That request waits alone: whatever else its client asks for
   meanwhile is answered. Whatever ends that thread, whoever waits is told.
   On Linux, what was read of the old journal does not stay in the memory of the
   system.
   Until all of it is here, search and the sums of what was used know what came,
   and nothing leaves the trash or is packed: which files of the agents are still
   needed is known at the end.
4. With the last of its words a conversation goes on (`turns::came_in`): a
   prompt that waited is sent, a turn that was cut is taken up, now or when that
   Boite had planned to, for the same reason and as often, a goal, a loop, a
   workflow, a council, a watch or a planned wake goes on. If that Boite ended
   more than an hour ago, or somebody had closed it, this is the same as after
   [any long absence](#a-turn): what waited waits for a person.
   A request that a client repeats, since that Boite ended before it answered, is
   known here for a day.
5. What was used in conversations that are gone, and those that were packed, come
   last (`archive.rs`), each pack once. Its files get a second name in `packed/`,
   or a copy on a disk that has no such thing, so erasing one here leaves the old
   archive whole.

The document `imported:<id>` says how far each is (`marks.rs`): `0` is a row
without words, `1` one in the trash whose turns are here, `2` one that has its
words and was not on the list when they came, and a later time is all of it. So a
core that is cut anywhere goes on at the next start, and one that has it all
(`imported`) opens the old journal only to see that nothing was added.
`it/import/cut.rs` kills one at ten moments of its first start.
When it was, because a person had gone back, what went on only there comes, and
what was deleted, restored or packed there is so here. A conversation that went
on in both keeps what was said here, and what was said there since comes behind
it (`both.rs`): the two never run at once, so that is the order it was said in.

Little else there says when it changed, so `imported:seen` keeps a digest of
every setting, account, project, card, incident, device, mochi, MCP server,
plugin and the like, as they were at the last look (`since.rs`). What a person
changed, added or removed there since is so here too, whatever became of it here:
it is the last thing they did. What they left alone there stays as it is here. A
device that was removed there is let in nowhere. What changes by itself, such as
when a routine ran last, is in no digest, or each look would undo what was done
here. The files beside the journal that hold keys have a digest for each key.

What a mochi did there by itself is not done again here (`again.rs`): the mails it
read, the runs of its routines, what it was told and what woke it, whether its
person changed anything or not. One that its person sent to another machine from
there leaves here too.

The same goes for other persons and other machines. A contact or a link that was
removed there ends here as if it was removed here, and one that changed there is
replaced, its keys included. What was written with a contact there comes after
what is here (`contacts/since.rs`), and a message that both know was read once it
was on either side. The lists of one group are merged; a group that was left
there is left here. An association with a contact is replaced alone, and counts
on from the last change that the other side heard of, for it takes no other one
by the same number. All of that happens before the core serves, so no contact is
called until it does (`is_up`).

- A journal older than version 27 is refused, with what to do. What later
  versions added has a stand-in (`older.rs`), and one that is newer than any
  known is read as far as it is known.
- A damaged page takes only what was on it: each message is read by itself, and
  the log says what stayed there. A journal that cannot be opened at all stops
  the first start. It is never taken for an empty one.
- What nobody waits for comes only while more than 5 GB of the disk, and more
  than a twentieth of it, stay free. A conversation that somebody opens, or that
  has something under way, comes all the same, until 200 MB are left. Then all of
  it waits, whoever asks is told why, and it goes on once there is room. The
  person sees how much is to be freed, or after ten seconds that conversations
  are still coming, among the announcements of Activity (`notice.rs`).
- No conversation stays there without a line in the log that says why, and how
  many do (`stays.rs`): the incognito ones, those of the teams of mochis that
  ended long ago, and those whose row or project cannot be read. What was deleted
  longer ago than the settings keep it leaves at the end, as it would have there,
  and the log counts these too. What all of them used is counted, but for what
  was incognito.
- What stood beside the rows comes too. Of a conversation (`beside.rs`,
  `left.rs`): letters of every origin, whatever became of their other end; what a
  person answered and the agent had not heard, which it is told as a prompt; what
  was read; who waits for its first answer. Of a mochi (`habits.rs`): its desk,
  the notes of its nights, what it merged and can undo, what its person said.
  Of contacts (`contacts.rs`): settings, requests, messages, cards, the mentions
  that wait for the Operator, and that who works for a contact has no tools of the
  owner. Of the projects that belong together with theirs (`shared.rs`): what is
  open on both sides, whose agents may be taken, files lent, what a contact did
  and was found to do, the jobs, and what it is yet to hear. A job that was at
  work here is not tried twice: whoever asked for it decides. What cannot be read
  stays there alone, with a line in the log that names it, and the last line says
  how many these were. [What nobody reads](taking-over.md) is a list with
  reasons.
- An agent is told what it lost: the background work it had, as after any end of
  a core, and what was said before when no session of it is left. The sessions
  that a conversation has at other accounts go on too (`agents.rs`, `left.rs`). A
  job of BoiteOS that ended meanwhile wakes it.
- The other machines of the group hear what they had yet to hear (`group.rs`):
  stops of subagents, and how those stand that work here. A mochi of another
  machine still hears of the conversations that it started here, and one of this
  machine still follows those that it has there (`afar.rs`). A mochi that waited
  to go to one goes. A pass that a mochi had going is over, and the mochi gets
  back what that one was told.
- A key of the old Boite that is there and cannot be read stops the first start,
  which names the file. A new one would make this another machine for its devices
  and for the other machines, for good.

### What is in the trash there

What was said in deleted conversations can be most of an old journal, and
hardly any of it is asked for again. So it comes last (`trash.rs`). First come
the row, which the list of the trash shows, and the turns, which say what was
used and which files of the agents are still needed. Its words, letters,
workflows, councils and files come

- once every conversation that is not in the trash is here, one after the other,
  in changes of 64 parts or 256 KB, or one message, that let others write in
  between. One that cannot come holds up no other, and is tried again an hour
  later. They wait while the disk is nearly full;
- at once when somebody takes it out of the trash: that answers when the words of
  the conversation are here, and those of the ones deleted with it follow, before
  anybody sees them without;
- at once when a request names it, or a workflow or council that is under way in
  a conversation that lives needs what it said;
- before it is packed, where the person chose to keep old conversations that way.

Of a turn that ended over a week ago comes only what this journal would still
have of it (`messages/fade`), in the trash or not. What nobody reads any more is
never written here, and its files are not kept.

What was kept beside a conversation, such as its goal, its pull requests, its
letters and its panel apps, comes once its row is on the list again, and nothing
of it starts by itself. Only its Communication setting comes with its words: from
then on agents find and read it as far as that allows, or not at all when nobody
can say what it allowed. The same goes for one whose project a person takes off
the list while words are still coming in: its words come all the same, and the
rest with the project.

The log says when the words of every conversation in the trash are here, and how
many things of all conversations could not be read, if any (`imported:unread`).
From then on the old journal is not needed for what was said. It still has what
was kept beside the conversations in the trash, until they leave it: without the
file they come back without that. A person who takes `journal.db` away earlier
also loses the words that had not come. Taking one of these out of the trash is
then refused, with the path of the file that is missing, and the conversation
stays in the trash until its date, so putting the file back puts it right
without a restart. One that is packed after that goes with its turns and what
its agent kept. A conversation that is not in the trash, and whose words had not
come when the file went, opens without them; they come at the next start that
finds it.

### Going back

The old Boite is never written to: its journal is the same to the byte. To go
back, stop this core and start the old version in the same folder. What is lost
then is what happened here: conversations, answers and settings since the
change, which stay in `boite.db` and are there again after the next change,
under what was done there meanwhile.
Devices that were let in here have to be let in again there, and one that was
removed here is still let in there. For 30 days nothing is packed by itself, so
the old Boite finds the files that its agents left. What a person has packed or
erased here before that is gone for both.

Terminals of the old core end, and so do its agents: their turns go on in new
ones. A pull request that is watched tells a failed check once more. Incognito
conversations do not come: they never outlive their core. The rest is
[on its own page](taking-over.md).

The old journal may be very large, and nothing removes it: it is the way back,
and what was kept beside a conversation
[in the trash there](#what-is-in-the-trash-there) is read from it.

### A trial beside it

`boite core --import <folder>` brings the same things into another folder, for
who wants to try both side by side. It is the same code with everything held
back, since the old Boite may be at work (`Mode::Trial`):

- Nothing starts by itself. A turn, a workflow or a round of a council that ran
  there is stopped here, a goal or a loop is paused, the routines and triggers
  of a mochi are off, and so are the MCP servers and the ways of outside agents
  to a mochi. Queued prompts wait, and a letter on its way has expired.
- Plugins are off, and so is a gateway of this machine: two programs that answer
  for one bot would answer twice.
- What both have on the disk is left to the old one: the mochis are paused,
  since two nights would write the same memory, and the projects keep the
  worktrees of archived conversations.
- What opens the machine to others, shares something or updates what both have
  stays off (`HELD`), and the log names it. The folder of a person's rules
  writes no link into the profiles of the agents and pulls nothing by itself.
- Deleted conversations, projects taken off the list, watches of pull requests
  and where a device gets its notifications do not come.
- A conversation shows once all of it is there. Importing again brings what
  never came or went on there since.

With `--take-identity` (`Mode::Machine`) this core also takes the key of the
old one, with its group and the devices that have a key, and holds back only
what starts by itself. One group cannot have a machine twice: from then on the
old Boite stays closed. A core that a device or a group already knows by a key
of its own refuses.

A debug build has a folder of its own, `boite3`, since the usual one is where
the Boite of whoever builds it lives (`client/src/folder.rs`).

## A turn

`turns::start` writes the turn and `pump` begins it when its conversation is
free. What the agent has to be told waits in the `commands` table (`tell`), and
a bell wakes the task of that conversation (`turns/session.rs`). The task gives
each command to the codec, commits what that changes, then writes to the agent.
The other way, it reads what the agent wrote at most every 16 ms, has the codec
turn the lines into events, and applies them in one change (`turns/run.rs`). What
the agent asks of the core is read at once, since it does nothing until it has
its answer.

The prompt of a turn is held in `commands` until its folder is ready
(`turns::prepare`): a worktree that went is checked out again from its branch,
and `checkpoints` notes the files as they are. Sessions read the `ready` view,
where nothing passes a held command. An agent that is not there yet starts
meanwhile (`ahead::expect`).

One that asks before each call that may change a file (`Codec::asks_first`,
Claude Code) has its prompt as soon as only the copy is missing. The document
`copying/<thread>` names the turns that went ahead of theirs
(`checkpoints::Copying`), and while there is one the calls of whichever agent the
conversation has wait (`claude/gate.rs`): no call changes a file that was not
copied. What runs without a call is not held: a command like `/compact` waits for
the copy, as the prompts of the other agents do, but a hook of the person's own
that writes files as it hears the prompt may be ahead of it. A turn that is over
before its copy left the files as they are (`checkpoints::before`), and a rewind
makes the copy that is missing first. A core that starts makes the copies the last
one had not.

The agent of a conversation on a screen is ready before its prompt
(`turns/ahead.rs`), and takes it only if it was started with what that prompt
wants. So nothing that a prompt changes by itself may be in its instructions:
the pause of a stop, which ends as the person writes, is not
(`talk::told_config`). After a stop, whoever writes has another one ready, and
the first word came after 84 ms instead of 205 with Claude, 176 instead of 371
with Codex (2026-12-24, `bench/first-word.ts --cases stop,again --runs 5`, a
shared Linux runner, 4 processors, a scripted model).

Each turn leaves one line in the log, `turn.pace` (`logs/pace.rs`): whether its
agent was there, was ready or is new, and after how many milliseconds each step
was over. `bench/first-word.ts` reads it.

The first try of anything waits for nothing, and a pause is for a try that
failed. What something can tell is heard and not looked at again after a while.
Medians of seven runs before and after these rules, on 2026-12-24 with
`bun bench/waits.ts <before> <after> --runs 7` on a shared Linux runner, 4
processors: a prompt in a new worktree whose remote takes a second to answer has
its first word after 1,104 ms and 89; a linked machine knows that its letter was
read after 1,619 ms and 1; a turn whose host died goes on after 3,030 ms and 19;
a turn in a repository of 30,000 files is over 77 ms after the last word of its
agent and 3.

The row in `runs` says how much of the agent's output the journal has and what
the codec needs to go on. A core that starts again asks the host which agents
still run and continues from that byte. Text that only grows is not worth a
write: the host keeps it until the journal has it. A core that is told to end
notes in that row what the clients saw ahead of the journal (`Run::leave`): the
next one takes it from there when the agents ended too, as with a machine that
shuts down. It stops those that end with it and gives them two seconds to say
what they used (`Agent::last_count`), which most say only as a turn ends. For what is killed together with its host, as when the power fails,
the row is written every two seconds while an answer grows.

- One turn works in a conversation at a time, the others wait their turn. There
  is no limit across conversations.
- An agent stays warm after its turn. A setting that changed goes to it through
  `Codec::adapt`, or a new process resumes its session. An idle agent whose
  machine changed outbound source address (`host::outbound`) is also reopened on
  its next turn (including if a move was observed at turn end or while work was
  held and the address later switched back; a flip away and back while idle
  between turns is not observed without OS route notifications), while one with
  an active turn, background work, scheduled jobs or unseen delegated work
  (`Codec::may_have_unseen_work`; `Protocol::Muse` always reports unseen work
  and is never reopened) stays open until it rests. The process of a private
  conversation stays too: a private session is never resumed, so another one
  would only have the messages. Other conversations that cannot resume replay their
  history when reopened, and a route change that keeps the same local source
  address is not detected.
- A turn that ends badly says what that calls for (`Failure`, `turns/ends.rs`).
  The core waits for an agent that has no room, tells a conversation again to
  one that lost it, starts one again that could not open its own database
  (`Protocol::starts_again`), and leaves the rest to `turns/resume.rs` or to a
  person.
- Nobody waits for the copy of the files a turn left (`checkpoints::after`): the last
  words, the end and the next prompt go first. The journal has such a turn as one that
  is over with no files after it. Whoever works in the folder next has it noted before
  (`checkpoints::settle`): another turn there, a rewind, the removal of the worktree.
  So does the next core when this one was killed in between (`checkpoints::recover`). A
  file somebody wrote after the end of the turn is not its work: a rewind leaves it, and
  names it.
- What a person adds to a turn goes to its agent (`Command::Steer`) when the
  agent takes it (`Codec::steers`). If not, or if it gives it back
  (`Event::Untold`), it becomes the next turn: nothing a person said is lost.
- What a person chooses while a turn runs is for the next one, but for what its
  agent takes on the way. An effort and a speed are asked of it (`Codec::retune`),
  and it says what it has from then on. Other permissions never wait
  (`Codec::allow`): an agent that cannot change them stops, and goes on with the
  same turn under the new ones. They answer the card that waits, if they can
  (`turns/live.rs`).
- A conversation can move to another account at any moment. The turn that runs
  stays with its own, and the session that is left waits there for the
  conversation to come back. It is told only what was said since, unless that is
  too much or it is lost: then a new one is told all of it (`turns/left.rs`).
- The turns that Boite adds carry on what a person asked: the row of a
  conversation counts from that prompt (`requestSince`), and apart from it the
  time a turn stood on a person (`waited`). A letter to an agent at rest is a
  request of its own (`turns/clock.rs`).
- A person who presses stop waits for it: an agent has four seconds to end its
  turn before its process is ended, and one that still starts is ended at once
  (`Codec::hears`, `turns/session/due.rs`). Its process goes in any case, with what
  it left running (`LEAVE`, `turns/stop.rs`), and the next prompt has another resume
  its session. What only makes way for a message or for another model stays.
- An agent has 90 seconds to begin a turn (`BEGINS`): one that never says a word is
  ended, and another begins it with all that was said. One that left work running, or
  jobs of its own that are due later (`Event::Jobs`), is kept for them. What it takes
  along when it dies is said in the conversation and to the next one (`background.rs`).
- A person's limit of a conversation reaches Claude Code when it starts: it sums up in
  the middle of a turn too. The others are summed up between two turns (`compact.rs`).
  It says before its first prompt where it would do so. When that is not the limit,
  another process takes the prompt, with what this version taught (`claude/limit.rs`).
- With Background compaction on, room is made ahead of time (`turns/copies.rs`): the
  agent sums up a copy of the conversation while the work goes on, and the conversation
  goes on in that copy when it would have been summed up itself. Claude Code and Codex
  have one (`Protocol::compacts_a_copy`), until a Claude Code says that it sums up early
  by itself. A Codex does so with OpenAI's models once its window is known, and gets no
  copy then (`codex::starts_at`), and no turn for it below the limit: one behind a
  gateway or on another provider does. pi makes its own (`providers/pi.rs`). A copy is
  known in memory only, so the next core makes another.
- What a person allows for good (`asks/always.rs`) is a call or a folder with its
  links followed, and counts in one mode of one conversation until Boite closes. The
  agents are never told of it: Boite answers in the person's place.
- What BoiteOS wants to run as root ([root requests](root-requests.md)) is heard in
  `root.rs` and shown by `asks/root.rs`. It is a permission like the others, but no
  mode and no `always` allows it: a person does, on its card or with `boite allow` in
  a terminal. The end of the turn refuses it.
- The card of a setting that an agent suggests is in the app
  (`crates/app/src/asks/setting.rs`). It says its name and where it is in the words
  of the pages (`names.rs` and `found.rs` in `crates/app/src/pages/`), so a setting
  without a line there has no name on its card either. It sets the value as the page
  does, and the core answers the card.
- An answer goes to the command that waits for it (`boite ask --wait`,
  `asks/wait.rs`) or to the agent as a message, never to both. The command takes its
  place in the change that asks. What it did not take when it ends, because its time
  ran out or it was killed, is a message. So is an answer given after the turn that
  ran the command: nobody reads what that one prints.
- What is added to a turn stands where it came: the answer goes on in another
  message after it (`Run::turn_the_page`).
- A prompt keeps the app it was written in (`origin.rs`), and its agent is told
  when that changes. A turn keeps what it runs on that the one before did not
  (`turns/switched.rs`), and no agent reads that.
- A host that dies takes its agents with it. Another one is brought at once, and
  their turns go on by themselves without a word of failure (`Again::AfterCrash`);
  the log keeps the reason.
- An agent that closes its output is ended a second later, if it goes on: what
  waits for its word would wait for ever. A line of over 16 MB is left out, with
  a word in the log, and the turn goes on.
- A host whose core never comes back ends its agents an hour after their last
  word (`BOITE_HOST_ALONE`, in seconds). With `BOITE_KEEPER=0` they end as soon
  as the core leaves.
- What an accident cut goes on by itself with the next core, and so does what
  waited, for as long after as the machine's setting `resumeAfterAbsence` says: an
  hour unless somebody chose (`turns/comeback.rs`, `features.resumeAfterAbsence`).
  Later than that, or after somebody closed Boite, a person says so. A turn, a
  team, a run of a workflow, a goal, a loop whose moment passed, a waiting prompt
  and a retry planned after an error all read that one limit, and so does what
  comes in from the Boite before. Agents that start again do so one second
  apart (`take_place`), but for a conversation that is on a screen.
- A fault in one conversation ends that conversation's turn, never the core.

A client draws what an agent did without reading it: `turns.steps` gives the
steps of a turn, and `turn.step` each one as it starts and ends. What a call is
for is read once, when it is written (`agents/src/deeds.rs`): most agents do
nearly everything in a shell, so the programs of a command decide, not the name
of the tool.

A window opens a long conversation at its last messages. The bars at its side are
the prompts of those, and ten at least: `messages.prompts` gives the first words of
the ones on earlier pages, and which number each has. A press on a bar, or on the
arrow over them, reads the pages between, larger ones, and goes there. The bars
grow with what was read.

What the core asks a model for itself, a title or a side question, is no turn:
`ask.rs` runs the agent's own program in an empty folder, with no tool and
nothing kept (`Session::bare`), and ends it with the answer. The row says what is
still to be named, so a restart goes on with it.

A goal or a loop starts ordinary turns. `goals::next` alone decides what comes
next, and is asked again after a turn, a change, the end of background work and
at `Timer::Activity`. The first message of such a turn says which iteration it
is: that is how its end is matched to the goal it was for.

An incognito conversation is erased, with its folder in `<data>/incognito`, when
it is archived or deleted and when a core starts or ends (`incognito.rs`).
Claude Code, Codex and Muse Code are started so that they write nothing of it
either. Only their process knows it then: it stays an hour for the next prompt,
and another one is told what was said. The other agents keep what they always
keep.

Every letter is a row of `letters`, whoever writes it, and `letters::take` alone
hands them over. `talk/` decides who may write to whom, and marks a letter stale
after 15 minutes (`Timer::Stale`); those between a parent and its child never
are. What an agent asks for its own conversation (`agent/`) waits for the end of
its turn in a document: `done/<id>`, `model/<id>`, `started/<id>`.

A team whose child was at work when somebody closed the core, or when it went away
for over an hour, is paused (`team::cut`), as a workflow is. Its parent is not woken
to hear that the child was cut: it reads that with the next prompt of a person.
After any other restart the children go on, and an update pauses no team whose
agents are still at work, whatever the setting says of absences.

An agent that lost an answer asks again with the same request id, and gets what
the first one made (`requests.rs`). A command that waits for an answer, a letter
or a result looks again at each `ring` of `stirred.rs`, and at nothing else.

A council is one row that `council::perform` alone writes, and `council/advance.rs`
says what comes next without reading anything. Its members are children made like
any other (`team::born`), read-only, and its salon is a conversation in which no
agent works. `team/ends.rs` hands over the end of a member's turn. A round ends
when every member is through, when the owner closes it or at `Timer::Round`, and
goes back as one letter, `council:<id>:<round>`.

## What agents may not do to the machine

Every agent, terminal and command is a child of the host (`host/src/server.rs`),
a process apart that has one thread and no journal.

- On Linux and macOS a child leads a session of its own, on Windows it is in a
  job object. A child that is told to end takes all that comes from it along
  (`Group::finish`): it is asked first and has two seconds, and who that is was
  written down before anybody left. The input of an agent that closes counts as
  told.
- What was left running on purpose goes on, as it would without Boite: on Linux
  and macOS what has a session of its own and no parent any more (`nohup ... &`
  in the shell of an agent, a daemon). `Spec::left` says the rest for a child that
  ends by itself: with an agent goes what is in its group, a terminal, a sign-in, a
  check and a program of a hidden desktop leave all of it, and a command of
  the composer is over once nothing holds its output. The host ends what is left
  in those groups when it ends (`Host::left`). A job that a person left in a shell
  (`npm run dev &`, then `exit`) has a group of its own and outlives Boite too, as
  it would any terminal; on Windows nothing outlives the host.
- A child finds what the terminal of a person would give it (`host::begin`,
  `lead`): as many open files as the system allows, no signal that is ignored, and
  on Windows no window of the system once a program breaks. Nothing there starts
  in a process group of its own: it would ignore Ctrl+C, and so would all that it
  starts.
- A core that a user service of systemd started asks for its host as a unit of
  its own, with the limits of that service: a service that stops ends all that
  is in it.
- Agents, and all that they start, come after what a person does: when both want
  every processor, most of the machine is the person's, except on a Mac
  ([numbers](performance.md#beside-the-persons-own-work)). Terminals and the
  commands a person asks for do not.
  - Windows: the job object says "below normal". It limits their processors and
    memory as well, their windows stay behind the one a person works in, and what
    they play is muted (`host/src/os/windows/{group,keeper,sound}.rs`). So is
    what Boite starts for one: its MCP servers, the programs of its hidden
    desktop, an emulator.
    `core/src/bounds.rs` hands the settings to the host and writes down what came
    of it.
  - Linux (`host/src/os/linux/behind.rs`): a niceness of 10, which the disks
    follow where their scheduler has priorities, and with a systemd of the person
    the scope `boite-agents-<pid>` in `background.slice`, since the niceness of a
    program counts only against those of its own control group. A service of Boite
    that a person gave limits of its own keeps its agents, which those limits are
    for. An agent whose tools begin sessions of their own has only the niceness on
    a machine without systemd.
  - macOS (`host/src/os/macos/behind.rs`): the disk policy `IOPOL_UTILITY`, and
    nothing at the processors, where what macOS offers takes either nothing from
    an agent or all but one hundredth.
- On every system the core looks at the memory (`core/src/memory.rs`) and ends
  what takes too much before the system does.
- A command that somebody waits for goes through `host::capture`: at its limit
  it ends with all that it started.

## A mochi

A mochi is a row of `mochis` that owns one ordinary conversation, whose row says
`agentSessionId`. Everything it does is a turn there.

- What wakes it is a fact, a row of `facts` (`facts.rs`). One of the same key
  takes its place. `wakes::consider` alone decides whether those that wait begin a turn
  now or at `Timer::Facts`: whoever adds a fact calls it, and so does all that
  sets a mochi free. The facts of a turn stay until it answered, and wait again
  if it could not.
- A routine that is due is a fact whose text is its prompt. Its next moment is
  `schedule::next`, and is set before anything else happens.
- `desk.rs` turns what happens in the conversations it follows into facts. Those
  are the only ones it hears of. It acts in all the others too, but for the
  drafts (`resident::leads`): a mochi is given no projects.
  The places of a conversation that was deleted wait in a document
  (`desk/away.rs`) for as long as it can come back.
- Its memory, notebooks and open list are files in its folder (`folder.rs`). The
  disk is the truth: they are read when needed and never copied in the journal.
- `told.rs` puts who it is in front of a prompt: whole in a new session and
  after a compaction, then only what changed.
- What is done beside its conversation is a pass (`pass.rs`): a child with a
  purpose, a bound of time and nobody to ask, started in the transaction that
  needs it. A row of `passes` lives as long as it does. A routine apart may call
  what `pass::READS` lists; the memory and the tidy have no tool at all and
  answer with files, which the core reads, checks and writes. What a pass
  changed in the folder by itself is put back from the hashes taken before.
- The pass after an answer (`memory.rs`) and the one of the night (`tidy.rs`) are
  the same: `memory::begin` starts both, on the one prompt of `task.rs`, over one
  list of what was said. They part again in what they keep of their end.
- `rewrite.rs` is the one way an answer becomes files: a quote nobody said is
  dropped, and an answer that forgets most of the memory is refused whole.
  Before a night (`Timer::Night`) writes, `copies.rs` keeps the files under
  their hash. An undo puts them back, unless somebody wrote there since.
- What happens outside is a trigger (`triggers.rs`): a webhook, the files of a
  project, a pull request, an incident or a mail. Each is taken in once, under
  a name that `requests` keeps, and becomes a fact, or waits there
  (`triggers/waiting.rs`) while a cooldown, a turn or a pause holds it. What
  changes in a project while a mochi has a turn about its files is that turn's own,
  but for a file that says it changed before (`Own::has_made`, `triggers/files.rs`).
- A mail is read through the Gmail server of MCP and no other way (`mail/`). A
  mailbox follows that server, and `Timer::Mail` checks it while a trigger that
  is on reads it, for Gmail tells nobody. A mail leaves its queue with the turn
  that tells it. Each time a reading begins anew or stops it has another
  `epoch`, so an answer of Google that comes too late writes nothing.
- A mail that a model reads first is a pass that may call nothing (`sort.rs`).
  All but a clear no wakes the mochi. What it set aside is told at the next wake.
- A mochi makes a mailbox and its trigger after a Go for exactly that, once a
  step (`cards.rs`), and only a person signs in. The client file it downloads is
  sealed: `browser/google.rs` knows it, and no agent reads it.
- `settings.rs` holds the cards on which an agent asks to change a setting of a
  mochi. A value is tried on the mochi before its card is drawn, and all that
  changes a mochi calls `settings::changed`, which closes the cards it settles.
- `decisions.rs` is the card of `boite ask --decide`: exactly what goes, and a Go
  good once. The same card is refused while it is open and for a day after a Not
  yet. Its answer counts for `alone.rs` as any other Go does.
- `resident.rs` is what a mochi does in the conversations it leads, and signs.
- `given.rs` is what a person entrusts to a mochi: the conversation goes on by a
  goal of its own, the mochi hears how it ended, and it leaves the desk as it came.
- What may not begin in its conversation waits, and says so once (`held.rs`): it
  is paused, its account was taken back, its agent is off. A wake is a fact and
  waits as one; a report, a letter or a goal waits where it is. `held::release`
  is part of `wakes::consider`, so nothing is woken twice.
- `quiet.rs` reads the one line of a turn that found nothing, by the rules of
  `api/src/turns/quiet.rs`, which the window reads the history with. It hides
  neither a failure nor a question, whatever the line says.
- `merge/` makes several mochis into one: a new row, a new conversation and a new
  folder, named in a document before anything is in it. What they had going on
  changes hands and they are archived as they were, so that `undo.rs` only gives it
  back. A new thing that belongs to a mochi goes in `gather.rs` and `undo.rs` both.
- `domains.rs` is the cards of a merged one. Each is the first sections of a
  notebook, read and written there: there is no copy.
- `builtin.rs` keeps the mochis that come with Boite, whose text each start writes
  again. `skills.rs` does the same for the how-tos that the agents open.

## What is not sent yet

What a person writes is a row of `drafts`: the box of a conversation, or a
conversation that does not exist yet. A client writes it whole and names the
revision it saw. If that is not the last one it gets the last one back, and
merges.

- The prompts of a record leave by themselves (`drafts/queue.rs`): when `pump`
  finds no turn to begin, the first ones become one, in the change that takes
  them out of the record. Their ids go to `requests`, so a client that sends one
  again makes no second turn.
- A draft whose first prompt was sent becomes a conversation (`drafts/launch.rs`),
  and its prompts leave from there.
- A turn that runs takes them too, as soon as a call of it ends (`drafts::join`),
  when its agent can hear them and they were written for what it runs on.
  One that its agent was told waits until the agent reads it, and can no longer
  be changed or taken back (`drafts/given.rs`).
- A conversation that is free never has a queue that could go. Whoever takes
  away what a queue waits for calls `pump`, or holds the queue (`drafts::pause`).
- A prompt that is refused stays first, says why, and holds the others.
- While the first message is being written, the client may have the conversation
  prepared (`drafts/ready.rs`): its folder or worktree is made, and its agent
  starts (`turns/session/warm.rs`), under an id that no list shows. Sending
  takes both. A connection has one at a time, for ten minutes at most, and it
  goes with the connection. Nothing depends on it: a conversation that finds
  none is made as usual.

## Folders

- A folder or a worktree that is made for a conversation is noted first
  (`threads/place.rs`), and the note goes in the change that creates the
  conversation. What a core that was cut off leaves noted is taken away at the
  next start, unless a conversation or a project is in it by then.

- Git is run by `git.rs` alone: away from the hooks of the person, in English,
  with `-z`, paths as bytes. One that is at its limit, or that nobody waits for
  any more, is asked to end before it is killed (`command.rs` of the host): a
  killed one leaves its locks in the person's repository. Windows knows no way
  of asking, and `git worktree add` is killed everywhere, since it would take
  apart what it has made for as long as that takes. The next core takes back
  what such a one leaves, with its locks on a branch of ours
  (`worktrees/undo.rs`).
- A checkpoint is two trees in the repository's own object store, made with an
  index of ours in `<git dir>/boite`. The person's index, branches and stash are
  never touched. `refs/boite/turns/<conversation>` keeps the trees from `gc`.
  A folder in no repository has one of ours, in `<data>/copies`, which goes with
  the last conversation that used it.
- The first command of a turn is `held` in the mailbox until its folder is there
  (`worktrees::ready`) and its checkpoint is made (`checkpoints::before`), or only
  being made for an agent that asks before each call. A core that ends meanwhile
  starts both again.
- A rewind takes the files back with the messages, all or none: one that changed
  since is a refusal, and a write that fails puts back what was written.
- The turns of the Boite before have their copies as that one kept them: a list
  of files for each turn and their contents, in `<data>/checkpoints/<conversation>`.
  A rewind that reaches such a turn first makes the same two trees of them
  (`checkpoints/old.rs`), so there is one way back. The copies go with their
  conversation.
- On btrfs a new worktree is a copy of a seed that is kept beside the others
  ([development](development.md#the-seed)). Whatever is unusual there, or fails,
  is left to `git worktree add`, and nobody hears of it but the log.
- A worktree goes only when nothing in it is missing elsewhere. What a person
  removes by force is first kept as a commit under `refs/boite/kept/`.

## What an agent draws

- A view is a stranger's code beside the conversations of the owner. It has no
  origin, and its policy (`artifacts/views/page.rs`) loads nothing: what it names
  is put into it. No policy keeps a page from leading its own frame elsewhere, so
  never give one something that only the owner may know.
- A preview is a page of the project at an address of its own, a port and a token.
  `beside` alone decides which files it is given.
- A design is its folder, `.boite/designs/<slug>/`, and `Folder` is the one way
  in. Agents write there with their own tools, so `designs::look` compares dates
  when a tool ends, when a file is saved in Boite and when a person comes back.
  Nothing watches the disk.

## The programs of the agents

- A release that Boite installs is a folder, `<data>/agents/<agent>/releases/<version>`,
  whose note `.install-complete.json` is the only proof that it is whole. `current`
  leads to the one that new processes start from. What the TypeScript core installed is
  found there, so taking over downloads nothing. A process keeps the release it started
  with, and one that nothing uses goes when a newer one is in use (`installs/shelf.rs`,
  `clear.rs`).
- A file can name the publisher of its agent, which then says which release is the
  last (`installs/offer.rs`). When nobody answers, the one of the file is installed.
- Anything that came down a line is a stranger's. Its size and digest are those
  that were announced before it is opened, and only the files that the agent's
  file names leave an archive (`installs/unpack.rs`).
- `web::download` is the one way to bring a file: it goes on where it stopped and
  gives up on silence, never on size.
- The person's own program is updated in its place (`updates/run.rs`): by the npm
  that installed it (`npm.rs`), by the apt of a phone (`apt.rs`), by its own updater,
  or, for a copy that no installer brought, by the program of its last release
  (`alone.rs`). `is_held` keeps the agent's turns queued meanwhile, and one that runs
  stands still after its next call (`turns/pause.rs`).
- Whether it worked is judged by the version the program says it is, not by what the
  updater claims (`end.rs`). A release that does not start is taken back, and is not
  offered again.
- The updater belongs to the host: a core that restarts leaves it at work, and the
  next one sees its end. An update that nobody asked for also waits for the background
  work of the agent, for two hours at most (`wait.rs`).
- A launcher that starts a versioned program beside it, as Muse Code has, is
  followed at each start (`find::behind`): an update removes the program that was
  there before. The Node that npm, pnpm or Bun starts Codex with is left out the
  same way: it would stay beside each Codex for nothing. Its updater alone goes
  through it, since only that launcher says how Codex was installed.
- The models of an account are what its agent lists when it starts on none in
  particular (`providers/models.rs`). The list is kept with what it was read from:
  the program, the file of its provider, the configuration of the person
  (`providers/origin.rs`). When one of them changed, the old list answers at once and
  the agent is asked again behind it. Claude Code still runs a model that its list
  dropped, and describes it only when it starts on it: `models::hold` reads the
  one that a conversation is on, which stays as an older one through later lists.
  A provider file that names models adds to that list; it is the whole of it only
  for an agent that lists nothing itself.
- A model says which sounds it listens to (`Model::media`), and `drafts.media`
  answers for the one that a draft is about to go to. Without it a sound is a file.
- A prompt with pictures is refused before it is sent when its model sees none
  (`providers/models/blind.rs`). Where nobody chose the model, pi takes one from its
  own files, so the core reads them the way pi does (`providers/pi/start.rs`), and
  refuses nothing when an extension or a script could change what they say.
- What the context of a conversation is made of (`Context::breakdown`) is kept from
  an agent that says so: the app warns from it before a prompt that a cold cache
  makes dear.
- A list that an agent gives again while it runs (the skills of Codex) counts by
  the order it was asked in: an older answer is dropped, and a prompt that calls a
  skill waits for the last one, for five seconds at most.
- What Boite sets in Codex goes with each conversation, over what the person set
  (`codex/settings.rs`): the keys that its command line takes are frozen. A Codex
  does not open a conversation with a key it cannot read, so a new one waits for
  the release that `initialize` says it is. An older one copies the whole of a
  conversation that was to end at a turn, and does not say so: the copy is looked at
  before its first prompt, and one that knows too much is left for a new one.
- Muse Code says the efforts of its models only in a catalog of its own folder
  (`muse/catalog.rs`). Words added to one of its turns that it did not read before
  the end start another turn by themselves: for Boite, the turn goes on.
- pi keeps a conversation in a file that Boite names, so the core finds where to
  go on from and copies one up to there (`core/src/providers/pi.rs`). An order of
  pi comes back with its number, and a run is over at `agent_settled`, never
  before. An extension can take a prompt for itself, and then there is no run.
  A level that pi chose by itself is not told of as a choice of the person.
- DeepSeek Harness always asks for one model, and the core asks it in its place
  (`gateway/dsh.rs`): the agent holds no key, and never knows who serves it, so a
  conversation goes on when that changes. The gateway's list says who can
  (`gateway/dsh/sources.rs`). An `auto/*` is a model that Douane makes:
  the core lists it as Douane names it, and knows neither its plans nor its
  version. Douane says who answered in `x-douane-source`, which the log has. A
  conversation that names no model starts on the default of that list, or on
  OpenCode Go before anybody read it.
  An answer of OpenCode Go that its plan did not pay for ends the process. It
  starts only behind a fence of the system (`core/src/providers/dsh.rs`,
  `host/src/os/*/fence.rs`): Landlock and a filter of system calls on Linux,
  `sandbox-exec` on macOS. Where there is none, it does not
  start. Its shell loses every variable that is named like a key, so `boite` has its
  token there as `BOITE_AGENT_PASS`.
- What an agent has to answer before its first turn has a time to do so
  (`Codec::unanswered`), after which it goes on without it (`Codec::late`) or is
  ended.
- Codex sends an old count again whenever it likes, and bills the requests that
  write a summary. `codex/gauge.rs` tells which count is what the window holds,
  and what a new process has to know of it is kept with the conversation.
- Codex's computer use is OpenAI's own programs, called one tool at a time and
  without a model (`agents/src/codex/computer`): on macOS an app server with one
  MCP server, on Windows a package that a small program in JavaScript holds. Both
  speak through the same words (`Said`), so whoever starts one reads the other.
- An agent that an agent starts by its own means is told of by the call that did
  it (`team/native.rs`), or is a program of its own that its command line gives
  away (`team/programs.rs`). Boite shows how it does and can do nothing with it.
- `policy::read` is asked at the door of every start, never kept: an
  administrator's edit counts at once.
- OpenCode 2 is led through the server it has, not through its ACP mode, which
  says nothing of what it leaves running, of a spent quota or of what its
  subagents ask. The host starts `boite` in the place of the agent
  (`core/src/opencode.rs`), which starts one server for the conversation and
  tells what it says in the words of ACP. All it decides is in
  `agents/src/opencode`, without a file, a process or a clock. A child that works
  through the gateway has a database of its own (`opencode/apart.rs`): two
  servers wait for each other on one.
- What an ACP agent offers is kept with its account
  (`providers/models/kept.rs`), so a conversation knows its models, levels and
  modes before its first process.
- `Session::stamp` is what an ACP agent reads only when it starts, its program and
  the files of its models. When a person changed one outside Boite, the next
  prompt has another process, unless this one left something running.
- An agent that takes no words while it works ends its prompt between two calls
  for the message that waits (`Codec::yields`), and gets it with the next prompt.
  Not once its answer has begun, nor while a goal, or the agent that started the
  conversation, waits for what comes of the turn (`turns/now.rs`).
- Antigravity writes more of its end in its own files than it says. The codec
  asks (`Look`), and `turns/session/look.rs` reads.
- The agents that an agent starts by itself are in `Tool::native_agents` of the
  call, and `team/natives.rs` makes the list of the Team panel of them.

## The next Boite

Where the program is says who brings the next one (`update/place.rs`):

| Place | Who | What this core does |
| --- | --- | --- |
| A folder of its own that a systemd service starts, with `boite-core`, `boite` and `ui` | the core | all of it |
| Beside the controller of Boite Server on a phone | the controller | asks it, and ends when it is ready (`phone.rs`) |
| The desktop app | the window | tells the owner's other machines how far it is, and passes on what they want (`window.rs`) |
| An image, or a folder that somebody else looks after | they | says so |

The rest is about the first one. It reads the same releases as the desktop app,
with the same key: a branch of the repository names the newest one of a channel,
`latest.json` beside its files has the rest (`release.rs`), and only the
signature of the archive makes any of it true (`sign.rs`).

- `update/state.rs` says what follows what. The rest of the folder does it.
- An install asks the channel again when its offer is more than a minute old, for ten
  seconds at most, and brings the newest. The one that was offered stands when the
  channel says nothing better. Two releases in a row would stop Boite twice.
- The archive is unpacked in `.<folder>-next`, beside the folder in use, and both
  trade places. That is one step where the disk can exchange two names, as those of
  Linux do. On another (NFS) it is one rename after the other, and a power cut in
  between leaves no folder. The old one stays there until the new one does.
- The core writes `update.json` in the data folder, leaves its port and becomes
  `boite-core change`, which has the new program try the journal and becomes it. The
  process stays the same one all along, so systemd sees a service that never ended.
- The new core removes the note in `update::settle`, the last thing that can fail as it
  starts. Before that it gives the host no order and moves nothing from the log into
  the journal's file. So a core that ends or hangs before it is undone by deleting
  the log of the journal, if that changed, then trading the folders back. In that
  order, a power cut leaves a core that reads the journal it finds. Nothing is copied,
  however large the journal, so there is no backup to keep either.
- What comes before `settle` in `server::run` must keep to that.
- The backup that a TypeScript core made to become this one stays while that update is
  under way (`.boite-update-<id>`): it goes back to it when this core does not answer.
  Each look for a release removes those that are over.
- An update waits for the programs of agents being installed or updated, and for
  nothing else. The update of an agent that has not begun goes on with the next
  core (`Known::waits`), before anything of that agent starts. The host goes on
  with the turns. A release that speaks to another host (`host::PROTOCOL`) also
  waits for turns and terminals to end, as that host is replaced with all it runs.
- What failed is said until there is another release, and is not tried again by itself.

## What a person sets by hand

- `keybindings.json` has the keys that differ. It is read whenever somebody asks,
  and `Changes` of the host says when the person edits it. What makes no sense in
  it is told and left there.
- `brain/` reads the folder of rules and skills a person shares with every agent
  ([brain](brain.md)). Each prompt asks the disk for the date and the length of
  what was read, and reads it again when one differs, so an edit counts from the
  next one. An agent whose protocol has no place for instructions reads them
  ahead of its first prompt, and each part of them again when that one changes
  (`guide/told.rs`). A session that the Boite before this one told its own words
  is not told ours as well.
- What Boite itself says to an agent is in `guide/blocks.txt`, in the blocks that a
  person can write again ([Boite instructions](boite-instructions.md)). The code says
  when each is told, and never has the words of one.
- What is written into the profiles of the agents, for what runs outside Boite,
  waits for the person to turn it on. A file that was there is moved beside
  itself first, and comes back when the link goes (`brain/links.rs`).
- `announcements.rs` reads one public file at most every six hours, while a client
  is there to show it.

## Conversations had elsewhere, and old ones

- `outside.rs` lists what the agents keep on the disk of conversations that no
  Boite holds, and brings one in as if it had been had here. Each agent's crate
  half reads its own files (`agents/src/<agent>/past.rs`), a line at a time.
- How long conversations stay is one choice, `conversationStorage`
  (`settings/storage.rs`): `persistent` or `thirty-days`. The settings it took
  the place of (`threadDoneRetentionDays`, `threadDeletionRetentionDays`,
  `transcriptStorage`) are still answered, with what the choice does, for the
  apps that read them. Whoever never chose has the choice nearest to those, which
  erases nothing sooner than they did. The day a machine turns to thirty days is
  kept (`documents`, `thirty-days`): nothing that was in the trash by then, and
  no pack, is erased for thirty days after it. The pack of a conversation that an
  older version took off the journal goes by the choice alone.
- `transcripts/` erases the packs of conversations deleted long ago, where the
  choice is thirty days, and packs the files of an open conversation at rest
  only for whom an older mode did. It looks once a day (`Timer::Pack`). A file
  leaves once its pack was read back and it did not change since. These files go
  otherwise when a deleted conversation is forgotten (`gone.rs`). Either way
  those of a session that another conversation names stay, with the sessions that
  only its turns name.
- The person may use the login that an agent has by itself (`~/.claude`,
  `~/.codex`) in a terminal too. What is beside it is packed only for sessions
  that a conversation here names, and never goes with a conversation that is
  forgotten. A file of an open conversation also stays until nobody wrote to it
  for as long. On a trial beside another Boite nothing of it is touched.
- A pack is a folder, `packed/<conversation>/`, with the lines as the agent wrote
  them. `about.json` says what it is about and which sessions it has,
  `failures.json` what went wrong in them, so there is no index to keep right.
  `transcripts.list`, `transcripts.failures` and `transcripts.read` read them for
  the owner and for an agent, and `boite transcripts` prints them. A page has at
  most 500 lines or 256 KB, without the images.

## Dictation

`speech/` turns a recording into text and keeps neither. Who listens is a
program of this machine (`engine.rs`) or a service that has a key (`cloud.rs`).
The sound leaves the machine in one function, `cloud::hear`, which asks the rule
`dictation` of the administrator first. The choice and the keys are in
`speech.json` alone. The models are in `speech/` of the data folder, in the
places where the Boite before this one had them: nobody downloads one twice.

- `catalogue.rs` has the models and what runs them, each file with its size and
  digest. `install.rs` brings them one at a time. An unfinished one goes on from
  where it stopped, unless a person gave it up. A link leads to a file of
  whisper.cpp: how it begins is looked at before the rest is fetched.
- Parakeet, Cohere and Nemotron run on sherpa-onnx, a library of 32 MB that comes
  with the first of them. The core never loads it. `boite speech` does
  (`crates/host/src/speech.rs`), a process of our own program that is asked in
  frames, sound included, over its input. One runs at a time, it reads its model
  once, and it ends two and a half minutes after the last request, or with the
  core. The structures of its C interface are in `os/sherpa.rs`, for version
  1.13.8 and no other: `const` assertions hold them to what a C compiler says.
- TinyASR needs no library: `vendor/tinyasr` is compiled in our program, and
  `boite speech` asks it (`crates/host/src/speech/tiny.rs`) in the same process,
  with the same frames. It is what a machine without a sherpa-onnx starts with.
- whisper.cpp runs as `whisper-server`, which stays as long, or `whisper-cli`,
  which reads its model for each recording. Both get the sound in memory.
- Whistle's own program only takes a file. That one is in a folder of this user,
  for as long as the program runs. A core that starts removes what a killed one
  left.
- A recording that is written down while it is made (`streams.rs`) goes to
  Nemotron in pieces that have numbers. It holds the one place there is until its
  end, a word of its owner, the end of their connection, or three minutes.
- Giving up a transcription leaves the model where it is. The process looks
  between two pieces whether anybody still waits.

## The accounts of the agents

- An account is a folder of its own that its agent takes for the person's, or the
  login the agent already had there. `accounts/standing.rs` says from the files
  whether it can work. Claude Code and Codex are also asked who it is
  (`identity.rs`), and what they say wins, unless a turn was refused meanwhile.
- `share.rs` gives each account what the person set for their own: folders are
  links, files are copies. A mark says which ones came from here. The TypeScript core
  wrote the same one, so an account of its time is known too. What the account had in
  the same place is kept beside it.
- One account of Antigravity has no folder: it is the person's own `agy`
  (`linked.rs`), of which Boite keeps nothing but the address.
- `gateway::of` says which gateway serves an agent now. Everything the agent starts
  with to go through it is in `gateway/lead.rs`, every page it is asked for goes
  through `Address::ask`, and nothing else knows that there is one but what reads its
  models and its quotas. An agent whose models a gateway lists needs no program here
  for that.
- An account has one reading of its plan (`limits/`), whoever it comes from: its
  agent at work, or its provider when somebody looks. A reset that is spent has a name
  written down before it is asked for, so an attempt nobody saw the end of goes on
  under that name and spends nothing twice (`limits/reset.rs`). A window says how
  long it is when its agent does, or when its name is known (`limits/length.rs`):
  the interfaces tell the pace of an account from it (`app/src/limits/pace.rs`).
- An agent asks for another model with a card in its conversation
  (`agent/change.rs`). The owner can trust it with the next ones, until they choose
  themselves, put the conversation away or start another core. A turn that was
  stopped for a change goes on whatever becomes of the change, and a subagent that
  is told to go on while its card waits does so once that is answered.

## What people add

How a plugin is written is in [plugins](plugins.md). What the core does for one is in `plugins/`:

- `disk.rs` is what is installed: a folder with a record, `installed.json`, as the TypeScript core wrote it too.
  `choices.rs` is what its owner chose, a document. All the rest is `State`, in memory.
- A plugin is a caller of its own, `Caller::Plugin`. `access.rs` gives each a token for as long as it is on, and says
  which methods and events its permissions open (`api::plugins::permissions`, held against the contract by a test).
  A changed permission takes the token back and closes what it opened.
- `programs.rs` runs a service or a desktop app, `gateway.rs` a gateway. A program that fails comes back at
  once, then after 10 and 30 seconds, and the fourth time in five minutes it stays down. A gateway outlives the core as an agent does, and
  the next core adopts it.
- A plugin written for Bun runs on the release of `packageManager` in `package.json`. `runtime.rs` holds its checksum
  for each platform, downloads it once for whoever has such a plugin, and nobody else. On a phone it is the Bun of the
  Boite Server app.
- `pools.rs` gives an agent the login that a pool lends. A change waits until the agents that rest are gone, and
  holds the turns that would begin meanwhile (`is_held`).

A Douane on this machine is that plugin. `gateway/local.rs` keeps the address of the settings right and makes one key
for Boite, `gateway/hand.rs` moves logins into it: a client hears what could move and what happened, never a value.

A page of the panel (`panel_apps/`) belongs to the conversation of the agent that keeps it, in a project or, for a
mochi, in none. Each change names the
version it was made from. `Live` reads its sources while a page may show: files every five seconds, addresses every
minute, conversations as they change. No source is read before a person allowed that very one.

What the tests of plugins put in place of the world: `BOITE_WEB`, `BOITE_BUN=<file>`, and in a debug build
`BOITE_RECOMMENDED=<file>` for the recommended list and `BOITE_GIT=<folder>` for the repositories.

The window is a program of its computer (`app/src/desk/`):

- It finds the core of its data folder by `core.json` and `core.lock`, or starts
  the `boite` beside it (`finder.rs`, `BOITE_CORE` names another). A core of
  another release is asked once to end if it is idle (`/shutdown-if-idle`), so
  the two programs are built with the same `BOITE_VERSION`. One with an agent at
  work stays, and the window joins it. Closing the window never ends the core.
- One window for each folder: `instance.rs` keeps the files of the desktop app,
  `shell.lock` and `shell-wake`, so the two never open on one folder.
- A panic, or a frame of more than five seconds, is written to
  `shell-error.log`, and the next window says so (`failure.rs`). A message
  that was put together is cut where it could quote what a person wrote.
- `bar.rs` draws the bar with its buttons. Closing hides the window only while
  something shows its icon beside the clock (`tray.rs`): on Linux that is asked
  of the desktop over D-Bus, without GTK.
- Wayland has no request that hides a window, and winit does nothing there.
  `vendor/winit` is winit with one: it takes the picture off the surface, and to
  show again it asks the compositor for a place as a new window does
  (`window/state/presence.rs`). One that starts at sign-in is hidden before its
  first frame, so nobody sees it come and go.
- On Windows a window that a hand moves or pulls is answered from a loop of the
  system, on the thread that draws. `vendor/winit` no longer asks for the raw
  moves of the mouse, each of which had the window drawn again, and takes the
  place that Windows 11 gives on a screen of another scale: its own had the
  window go back and forth between the two. While the hand goes, no picture waits
  for the screen (`dragged.rs`), and a new size is drawn once.
- A Mac has its menu bar (`menu.rs`). Its **Edit** menu is there only while a page
  of the web has the keyboard, which copies and pastes through it alone; anywhere
  else its keys would be taken from the window. **Quit** has its key at the same
  time only, since such a page says nothing of Cmd+Q: it then quits at once.
  Anywhere else Cmd+Q stays the one that is held.
- Where the person chose no colours, it is dark or light as the desktop is. On
  Linux that is asked of the desktop's portal too, which also tells a change
  (`shade.rs`). A desktop without one gets the light colours.
- On Windows 11 the compositor draws acrylic (from build 22523) or mica (from
  22000) behind it (`material.rs`). The choice is `look.glass` in `window.json`,
  and its row shows only where there is one to make. The frame hides 80 % of the
  material and a page 90 % (`theme/grain.rs`), what lies over a page all of it
  (`Theme::overlay`). A window that the compositor refused is opaque, and
  `logs/shell.0.ndjson` says why (`shell.window.material`).
- Whether it starts at sign-in is what the system says, read at each start
  (`login.rs`). Where a desktop of Linux has systemd start it, a drop-in of that
  service keeps the core when the kernel ends one page of it for its memory.
- `update/` brings the next release of an installed window, from the same feed
  and with the same key as the shell. The file is checked before anything is
  replaced: its signature, whose key made it, and the version that the key signed
  with it. One that is cut, altered, signed by another or older than ours is
  refused by name (`seal.rs`, `why.rs`), and nothing of a refusal is kept on
  disk. The core then hands its turns over (`stop.rs`), the package takes the
  place of the program (`place.rs`), and `main.rs` starts the next one. A debug
  build, or a program that no package brought, never looks for an update.
  `BOITE_UPDATE_FEED` and `BOITE_UPDATE_KEY` at the build give a package that is
  only tried a feed and a key of its own.
- `parts.rs` tells a packaged core where its pages and the command of the agents
  are (`Contents/Resources` on macOS, `lib/Boite` on Linux). An AppImage is only
  there while the window is, so its core and parts are first copied to
  `appimage-runtime` in the data folder.
- `glance.rs`, beside `desk/`, is the small window of the accounts over the icon.
  It exists only while the pointer is on one of the two. Linux says nothing of a
  pointer on an icon, so it never opens there.

The packages of the window are made by `app/package/bundle.ts`, which takes what
`apps/shell/scripts/tauri.ts` takes. It hands all of it on as it is, unless
`package.json` says `"boite": { "window": "native" }` or `BOITE_WINDOW=native` is
set, and neither is today. Then the window goes where the bundler expects the
shell, under its name (`boite-shell`), so the identity, the menu entry and the
installer are the same and one package takes the place of the other.

On Linux they build `boite-page` too, apart from the window so that nothing of it is linked there,
and put it beside. That takes `libwebkit2gtk-4.1-dev`. The Debian package depends on
`libwebkit2gtk-4.1-0`, and the AppImage uses the one of the computer, if it has it.
An update is put in by `dpkg -i`, which refuses a package that asks for what the computer lacks, so
the Debian one asks for nothing that the web window did not bring, but ALSA. `libxkbcommon-x11`, which
light desktops lack and no window opens on X11 without, is in both packages (`desk/keyboard.rs`).

Pages of the web are drawn by the system, WebView2 or WKWebView, through `wry`
(`app/src/web.rs`, and `web/native.rs` for what the two do differently). Nothing of it is
loaded before a page is in view, and the last one that closes takes it away.

- A surface says where a page stands (`web::stand`), at each frame. `web/held.rs`
  makes it, moves it, and hides one that nobody said this about. The system draws it over all
  that is ours, so whatever comes over its place hides it too.
- A page goes to `http`, `https` and `about` only, has no command of the window, and
  another window of its own is a tab. A page of ours (`Source::Ours`) has one word to
  say, `window.ipc`, and one to hear, `boite.be`. What an agent wrote is in
  a frame of another origin inside of it (`shown/live.html`, `panel/app.html`).
- On Linux the window loads no GTK and no WebKit. `boite-page` (`crates/page`) does, in a
  process that starts with the first page and ends with the last one, or when its input closes:
  however the window goes, it goes. It has none of our variables, and only its pipes to talk.
- There a page comes as pictures: what changed is written in memory that both have, and
  the window draws it under the rest (`web/linux.rs`), so nothing hides it. Keys, wheel and
  pointer go back to it. A page at rest sends nothing.
- `web/linux/card.rs` says who draws those pages. The card does where it was seen to: on Wayland
  with the NVIDIA driver from 620, or where the person's variables ask for it. It draws in WebKit's own process and the picture comes by
  memory, the one way that works in a window nobody sees. A card that ends the program, or draws
  nothing for 5 s after the first page is there, is not asked again, and the page is made anew
  on the processor. [Renderer](portability.md#webkitgtk-renderer-on-linux) has the figures.
- `web::draws()` says whether pages can be drawn, once: on Linux, whether `boite-page` is beside
  the window and `libwebkit2gtk-4.1.so.0` on the computer. Without them, what needs a page offers
  what it had before, and the panel says what to install.
- What a person points at in a page is in the text by its name, and beside it in
  `web/points.rs`, which follows each change of the text.
- The canvas of a design is a page of ours (`panel/design/`), made whole with its styles, words
  and font. It asks the core through the window, which knows its orders by name
  (`app/designing.rs`), and its frames are of another origin inside of it.
- `tests/page.rs` opens real pages. On Linux it wants a screen (`xvfb-run`) and
  `cargo build -p boite-page --features webkit` before it, and says so when it runs none.

A conversation shows what `packages/ui` shows of it (`app/src/said/`). A turn at work there is
`LiveWork.svelte` and `lib/live-work.ts`:

- `stack.rs` gives the room between two things from what they are: a prompt, an
  answer, a step, the end of a turn, an event, a card. Nothing that is laid out keeps
  room around itself, so a new block says its `Kind` and has no margin of its own.
  `conversation/item.rs` puts the parts of an item and two items together the same way.
- `compacts.rs` is all that shows of a turn that only makes room: one line across the
  conversation while it goes on and once it is over. What the core wrote for the agent
  to do it is never shown.
- `hidden.rs` says of each part whether it stays in sight, stays while the turn
  goes on, or is behind the line of its turn. `folded.rs` makes the shapes of a
  whole conversation from that, once for each change of it, so a frame lays out
  nothing that is hidden.
- `work.rs` lays out each run of steps of a message once, until something of it changes
  (`runs::state`), as is each sentence before the words that come (`Laid::keep`). `runs/now.rs` is what comes under the last sentence of a turn at work: its last
  thought and what it does, the only steps laid out at each word. Each takes the place of the one
  before it, so that the line of the turn stays where it is.
- `opener.rs` is the line that opens the steps, "Worked for 51s". What a person
  opened is kept by the turn (`Fold::Steps`), and Find or a link to a message opens
  what it reaches for as long as it is there.
- `checked.rs` is the one line of the wakes in a row that found nothing. A turn
  that was recorded before the core said so (`turn.quiet`) is read by its words.
- `spent.rs` says how long a turn worked: without the time it stood on the person,
  and with the turns before it that worked on the same request, which
  `api/src/turns/request.rs` reads for the core and the window.
- Of several questions, `composer/asked.rs` keeps which one has the box and what was
  picked for each. `ongoing.rs` is the strip above the box: it stops what the button
  of the box does not stop at that moment.
- The Wave opens the steps by itself, so with it the line is only the time. It
  stands at the end of its turn, under what the person adds to one at work, and
  its second line holds the tools and the facts that end an answer otherwise.

The panel shows the pages of the agent, the screens of phones and the screen of its
program on BoiteOS as pictures (`app/src/panel/browser/`, `app/src/panel/devices/`,
`app/src/panel/screens/`):

- None of a page or a phone comes before a person asked for it (`cover.rs`), and
  none of any while its surface is
  behind another, the panel is folded, it is paused or nobody sees the window:
  `Pane::leave` lets go of them, and `Pane::ask` has them come again.
- The core sends those of a page when it changes. No event says that the screen
  of a phone did, so it is asked for again while it is in view: after 250 ms, and
  up to 1.5 s once it stays the same. The link does that (`link/again.rs`), and
  wakes the window only for a new picture.
- The film of a phone is not drawn, since the window has no decoder of video.
  It is only asked for when what is typed or copied needs scrcpy. Of the screen of
  a program the window asks for pictures, which the core makes ([screens](screens.md)).
- While a person has that screen's keyboard, a plugin of egui (`screens/keys.rs`)
  takes the keys out of the frame before any shortcut of the window reads them.
  `Turn` gives control back as it is dropped, whatever the reason.
- A video that a person makes of a tab (`browser/takes.rs`) goes on while they
  look elsewhere. It is written among the downloads as it comes, and closing its
  tab ends it first.

A film plays where it stands in its conversation (`app/src/shown/film.rs` and `film/`).
Its bytes come as those of any file do, into the `films` folder of the window's data,
which keeps 512 MB at most and nothing for longer than a day once a window starts; a
private conversation takes its own with it. Up to 32 MB they come once the film is in
sight, and else when the person plays it. A thread for each open film (`plays.rs`)
reads three pictures ahead of the one that shows and then waits: a film that stands, or
is out of sight, asks for no frame. The sound (`sound.rs`) is the clock while there is
one that can be read, and `clock.rs` goes by itself otherwise. The sound of a WebM is not
read. On Windows the pictures come from Media Foundation, whose libraries are looked for
at the first film, since some editions lack them. A film that the system cannot read
keeps the card of a file, which says so.

A film of a conversation is read by what its system has for it (`app/src/shown/film/reel/`),
and the program brings no codec: AVFoundation on macOS, GStreamer on Linux, which is
only looked for when the first film is opened. What the computer has no decoder for
(`gstreamer1.0-libav` has most) is an error that names it. The graphics card is only
asked when nothing else can read a film, since its driver may end the program. A film
that was written as it was filmed does not know its length, and GStreamer then tells
what it has met so far: its end is looked for. A film that gives no picture for five
seconds is given up.

The window records by itself (`app/src/voice/`): `microphone.rs` alone knows how
a device is read, and opens none before a person asks. A test names a WAV file in
`BOITE_MICROPHONE` to have it heard instead, and how many times faster than it was said
in `BOITE_MICROPHONE_PACE`. `asks.rs` has the core listen: to a piece at a time when its
model streams, else to what was said since the last cut for a preview and to what is left
at the end, which is also what there is when a stream fails.
What it understands is in the text of the box at once: `spoken.rs` knows where its words
are there and `understood.rs` which of them can still change
([words in the box](voice.md#words-in-the-box)). No event says
how far the download of a model is: the page asks once a second, while one runs.
Nobody is recorded who does not see it: the pill (`pill.rs`) is at the box, or above
what covers it, a picture and a page over all of the window included, and a window that is
hidden or minimized closes the microphone. One shows at a time, that whose microphone is
open first. Where something covers the box, or another conversation is
open, the pill ends the recording itself. A page
of the web is cut out under it on Windows, ends above it on macOS (`web/cover.rs`), and
is drawn under it on Linux.

## What it cost and what went wrong

- What an agent used is in its turn, and nowhere else. `usage.rs` reads a year of
  turns from one index and sums them. A conversation that is removed leaves its
  turns' numbers behind, without its name. So do the turns that a rewind took out for
  good, but those still count in their conversation. A turn of an older Boite that does
  not say how its agent counted is `estimated`.
- The prices are `prices.json`, then what `models.dev` says, once a day while
  somebody looks. `scripts/model-rates.ts` writes the first.
- There is one log. `log!` writes a warning, `log!(Info, ..)` another level, and a
  line about a conversation begins with its id. Each goes to standard error, to
  the clients, to `logs/core.ndjson` of the data folder and to the last thousand in
  memory. No secret, no word of a person or of an agent goes in: `veil.rs` takes out
  what looks like one, and `logs.rs` says which line may hold what.
- What leaves the owner (an agent that reads the log, an export, an issue) also
  goes through the `Veil`: names, paths and addresses become placeholders.
- The hooks of a person run in the agent. Claude Code and Codex tell what came of
  each (`Event::Hook`), which `hooks.rs` counts in memory for the settings. One
  that ended the turn is also a line of the conversation (`Part::Hook`): the agent
  writes nothing else of it.

## What runs

- `resources::start` looks at the agents once a second while a turn runs and a
  client is there, and every five seconds while none is. It rests otherwise.
- An agent is written down as it starts and as it ends, with its code
  (`processes.rs`). What it starts is followed only for whoever has the
  conversation open. On Windows the job of the agent tells each start and end. On
  Linux it is what each look finds. macOS tells nothing without a debugger.
- The MCP servers of an agent are children of the host by themselves, and count
  with it in all of this (`resources/whole.rs`).
- `memory.rs` ends the heaviest process an agent started once a limit is passed,
  never the agent. Only Windows also holds a conversation to its limit.
- `awake.rs` holds the machine back from its sleep while a turn works.

## The browser

- One Chrome a profile, headless, started at the first need, on a pipe: it opens
  no port. It ends with the core, or a minute after its last tab. The private one
  ends with its last tab, and its folder goes. A script that runs holds the one
  whose page it runs in (`chromes.rs`, `follow`).
- An action is data (`Action`), run by one function with one deadline
  (`browser/src/act.rs`). What it waits for is an event of the page or an answer
  of `page.js`, never a delay.
- `page.js` and `act.js` are installed in a world of their own in each document,
  the first time something is asked of it. What a page redefines does not reach
  them. An element keeps its number for as long as it is on the page. The frames
  of another site have numbers from 10000 on, by blocks (`hand.rs`).
- The statement that reads `tab.page()` ends before the next one that does, and
  before any `.await`: the page is behind a lock, and one who holds it and asks
  for it again waits for ever if somebody is to change it in between.
- What an action raises is the agent's to answer. Any other question of a page is
  declined (`dialogs.rs`).
- `Runtime` is on only in pages of this machine and of private networks, on a
  session of its own. A public page can see that it is on. So each document is
  held at the network until nobody listens (`console.rs`).
- A passkey waits in a script of the page (`passkeys.js`), which has no name that
  the page could look for, and the answer comes through a channel only it holds.
- Whoever watches has a session of their own (`screen.rs`), and Chrome draws the
  next picture once the last was taken. A frame is bytes on a socket of its own,
  whose address works once (`core/src/browser/streams.rs`).
- A frame id says which page it shows and how large, so an input aimed at a page
  that changed since is refused without anything being remembered.
- On Windows the desktop app shows the tabs in its own window and answers for a
  Chrome (`hosted.rs`, `core/src/browser/host.rs`): the same protocol, one session
  a tab for everybody, and only what a view of it can do.
- A tab that nobody uses is frozen after 30 seconds, 5 minutes while a turn of its
  conversation runs. It takes no processor, and wakes for the next action. When
  the machine lacks memory, the process of the tab asleep longest ends first; it
  loads again once somebody needs it (`nap.rs`).
- A recording is encoded by the browser itself, in a page nobody sees
  (`record.js`): the core has no encoder.
- A download waits in `<data>/browser-downloads` under a name that says nothing,
  until it is copied out or an hour passed.
- On BoiteOS the browser of a conversation takes `http://localhost:<port>/` for
  the server of its agent ([localhost of a BoiteOS
  thread](browser.md#localhost-of-a-boiteos-thread), `core/src/browser/boiteos.rs`).
  A name counts here when BoiteOS could have given it: `_` in both, as in the
  threads of Boite's worktrees, and a dot in that of a project. The TypeScript
  core takes neither, and leaves the address as it is.
- What each site made necessary is in [the agent's browser](browser.md), which
  names the files of the TypeScript core.

## Windows and the desktop

Two things that look alike and share nothing. `boite window` looks at the
programs of the person. `boite desktop` gives a conversation a screen of its own.

- What an agent may see of a window is decided in one place, `Rights` in
  `core/src/windows/mod.rs`. An excluded program is never shown, whatever was
  allowed. One that the project does not allow has no title, and a picture of it
  waits for a person to answer a card. The answer counts for the project or once.
- A card names the program and never a title. Once it is answered, everything is
  checked again: a window that is another program's by then is refused.
- A picture goes to a new `.png` in the conversation's folder or its project, and
  to the conversation as a card. Neither its bytes nor a title is ever logged.
- `host/src/os/*/view.rs` is the only code that touches a window, and it only
  reads: Composite on X11, Windows Graphics Capture (`frames.rs`) and `PrintWindow`
  where that has nothing, the window server on a Mac once its person allowed Boite
  to record the screen. A machine that cannot answers why: Wayland shows a window
  only through a picker of its own.
- Nothing is captured until a client asks for a frame of the panel, and a picture
  serves everybody who asks within 200 ms.
- A desktop on Linux is Xvfb, a session bus and openbox, each started once the one
  before says it is ready (`core/src/desktop/x11.rs`). The bus starts one service,
  the accessibility bus, when a program asks for it. On Windows the desktop is a
  hidden one, which `boite desktop-hold` keeps and `boite desktop-run` starts each
  program on, a script through `cmd.exe` with its words escaped. `desktop-hold`
  has a window of its own there that nobody sees: `agent-desktop` turns to the
  desktop of the person when it finds none on its own. A Mac has one desktop only:
  `open` starts the apps there, behind what the person does, and `desktop-run`
  stays beside each to end with it.
- Where the session is that of the person, `cli/src/desktop/shared.rs` lets only
  through what needs neither their keyboard nor their mouse, and on a Mac `aim.rs`
  only what goes to a program the conversation started.
- All of it runs in the host, so it outlives the core. The document
  `desktop/<thread>` says what to take back. It goes in the change that archives
  the conversation, and what it named ends right after. A core that crashed in
  between finds children that no document names, and ends them.
- `agent-desktop` is a program of somebody else: one release, checked against the
  digest in `core/src/desktop/tool.rs`, in `<data>/tools`. It is brought again once
  one of its files has another size. The tests script it; `desktop_real.rs` takes
  the real one, and runs only when somebody asks: `AGENT_DESKTOP=<archive> cargo
  it -- --ignored desktop_real`.

## Dexter pointer

`boite desktop point` has a Dexter server of the owner move the mouse of a Linux
desktop (`core/src/desktop/pointer/`). It is an experiment of Dev builds.

- `mod.rs` says who may, keeps the key in its own file and knows which
  conversations play. `play.rs` is one instruction from its first word to the last
  button that goes up, `player.rs` turns the rows of the model into motions,
  `wire.rs` has the messages and `link.rs` the way to the server.
- `host/src/os/linux/mouse.rs` is the only code that moves a mouse, and only that of
  a display whose cookie it was given. When it is dropped, for whatever reason,
  every button goes up.
- The mouse has a thread of its own. A picture that finds no room on the way to the
  server is not sent: the model needs what is there now.
- The tests play the server (`cli/tests/it/pointer.rs`) on a real display.

## Codex Computer Use

With the setting `codexComputerUse` and the ChatGPT app, `boite desktop` drives
the programs of the person through that app (`core/src/desktop/computer/`), and
starts no desktop.

- `host/src/os/*/computer.rs` finds it, and passes only what OpenAI signed and no
  link leads to. It looks again when one of its files changed.
- Each conversation has a task (`acting.rs`) and at most one broker, a child of the
  host. One command acts at a time, and another is refused meanwhile: there is one
  mouse. The mouse is given back 15 seconds after a command, or with the turn.
- `Speaks` in `broker.rs` is what a broker is told and says. On a Mac it is the
  app-server of Codex (`codex.rs`), with no model and no tool but this one: when it
  begins to think, it is ended. On Windows it is `sky-host.mjs`, which loads the
  scripts of OpenAI in the Bun of Boite (`sky.rs`).
- A program is allowed by a person, on a card that Boite asks by itself
  (`asks/own.rs`), or once for good in this conversation. Without a turn nobody
  would see it, so it is refused.
- What it says is checked and cut in `answers.rs`. Its pictures are files in
  `<data>/computer-use/<thread>/`, which go with the conversation.
- The tests bring a `codex` and a package of their own (`cli/tests/it/computer/`):
  no ChatGPT app has run with this core.

## The window as a page

`crates/app` is compiled for a browser too. A nightly packs that page beside
`packages/ui`, and the core serves it at `/window.html`. `/` stays the Svelte
interface: a person goes to the other one by its address, and a phone that
installs it from there opens on it.

```sh
rustup target add wasm32-unknown-unknown
cargo install --locked wasm-bindgen-cli --version <that of Cargo.lock>
bun crates/app/page/build.ts --quick   # packages/ui/public; without --quick as small as it is published
bun run build:ui                       # packages/ui/dist, with the page in it
```

There is one source. What differs by system is behind one name in two folders:
`src/desk/` for the window of a computer, `src/browser/` for the page, where files
go to the storage of the browser, a socket is the browser's and a dialog is the
page's. `page/window.html` holds the canvas, the text area that the keyboard of a
phone writes in, and the hidden copy that a screen reader reads.

Under 720 points of width, or on a phone on its side, the page has the layout of a
phone (`src/phone.rs`): one page at a time, a bar at the foot, menus that come from
below. The window of a computer never has it, however narrow.

What the page keeps on a device is sealed with a key that the browser does not give
out (`src/browser/vault.rs`). A browser has that over HTTPS alone:
without it, what was not sent goes with the page.

`rust.yml` runs Clippy on the page. The window tests run on a computer: a change of
the phone layout is seen in a browser.

## The window on Android

`crates/app` is an application for Android as well, without a page. It is on trial
beside [the application of `apps/mobile`](android-native.md), which stays the one of a
phone. Its package has another name, so both can be on one phone. The nightly attaches
it as `boite-window_<version>_android.apk`, signed with the key of the other Android
applications, and goes out without it when it could not be built. Nothing tells a phone
that there is a newer one: that of the next nightly is installed over it by hand.

```sh
rustup target add aarch64-linux-android
crates/app/android/build.sh boite.apk          # for a phone; `x86_64` after it for an emulator
```

The script needs Bun, `zip`, a JDK and an SDK with its NDK, build tools and a platform of 35
or later in `ANDROID_HOME`, and no Gradle. It asks for Android 13.
The licences of what is in the application are in its `assets/`, and one that Boite cannot
ship stops the build (`package/licenses.ts`).

`src/android/` has under the same names what `src/browser/` has for a page, and the
two share the rest: the page that pairs, far machines, the layout of a phone.
`#[cfg(afar)]` (`build.rs`) is on for both: what only shows cores of elsewhere. The
Java in `android/java/` is what the system gives to nobody else:

- `Main` is the activity: the bars, the step back, the network that comes back, the
  lists of files and the clipboard.
- `Keys` is a view that shows nothing and has the text of the field that is written
  in. The keyboard needs the words around the caret to correct them, and egui has no
  copy to give it. `src/android/keys.rs` keeps the two alike and `change.rs` says what
  changed as the events of an input method. Each text that is given has a number:
  what the keyboard did to an older one is left.
- `Push` hears what Google Play services brings, whether the window is there or not, and
  `Notices` shows it.

Notifications come as they do to a page: the core sends them to a push service and
knows no difference (`src/browser/waking.rs` is the card of both). A browser has a way
to that service, and the application goes the same way by itself: it gives Google Play
services the public key of the core and gets an address back, with no account, no key
of Google and no library. What is sent is sealed for this phone, which opens it in
`src/android/sealed.rs`. The phone keeps one key for each machine that it is of
(`push.rs`), and Google is told to take no more for the one that is let go of. Without
Google Play services the card says so, and there are none.

A person is asked for the permission by that card, or with the first message that they
send from the phone, once for each machine, and again by the next window if they left
without an answer. Turned off, they stay off for as long as the phone is of that machine:
one that was paired with another in between asks again. A machine whose rules allow no push asks nobody: what the window shows
itself then waits for the settings of the phone. While Google brings them the window
shows none itself. The settings of the phone have two kinds: what needs an answer, and the
rest. One that leads to the conversation in front goes away, and so do the requests
that were answered elsewhere, once the phone is with the machine again: nothing takes one
away from a phone whose window is closed. What a delegated
agent asks leads to the conversation it works for. Texts are in the language chosen in
Boite, and the names of the two kinds in that of the phone.

Another application shares a text, a picture or files with this one (`Main.takes`,
`handed.rs`). The list of conversations comes, with a card that says to open the one it is
for or to begin a new one, and what was shared goes in the box of that one. Where the list
is beside a conversation, the card also has a button that adds it to that one. The card is
there before the files are read, which one that is far takes its time for: they go in the
box once all of them are. Up to 50 files are read, of 64 MB each, and 128 MB of them and a
million letters wait at most. Nothing is sent until the person sends it, and to close the
card drops it. What waits comes back when Android ended the application meanwhile, but for
a text of 100,000 letters or more: the card says so. Only an address that a
provider serves is read, never a path of the disk, with the rights that this application
has: it can be one that the person opened here before.

The other way, `Share` is beside `Copy` and `Download` for a file, a picture, a
conversation and words that are lit (`outside::SENDS`). A file goes in the downloads
first, and the other application gets its address there. A page has no such button.

A finger that is held gives a short tap back when a menu opens, a word lights or the
field offers to paste (`over::taps`). The settings of the phone turn it off.

TalkBack reads the window as a screen reader does on a computer, from what egui says of it.
`Main` lays a view that shows nothing over the window while Android says that somebody reads
the screen, and `src/android/reader.rs` answers for it. `heard.rs` adds what Android wants to
know and egui does not say: which parts scroll and how far, what a button does, and what an
empty field is for. winit has the system give that view where a finger passes
(`vendor/winit/Cargo.toml`). The window rings what the reader is at, since Android draws that
ring only where it draws the window itself: `Main` says where, and `heard.rs` which thing it is,
for the ring to follow it. A reader goes on to what is just out of sight, which the window then
brings in view. What is only painted is read too: `painted.rs` goes through the texts of
each frame, gives a thing that is pressed those that are on it and its name does not say, and
has the others be texts of their own, in their place in the page. So a page needs to name
nothing twice; what has a name of its own keeps it. Whether a line is folded is not said.

A screen that can show 90 or 120 pictures a second is asked to while a finger moves what is
in the window, and for at least three seconds after it for what goes on by itself (`Main.moves`). The
rest of the time Android chooses, as it does all the time in its battery saver.

What the phone keeps, its keys among it, is in the folder of the application, which no
other one reads (`page.rs`), and goes to no backup and to no other phone
(`android/res/xml/stays.xml`). The list, the conversations and what was written and not
sent are kept by machine: a phone that is paired with another one gives that one nothing
of them, and has them again with the first. So is what the machine has of each box
(`boxes.json`), which shows in a window that opens while the machine is away. The
conversations are those that were opened, and the last messages of the thirty that
changed last, opened or not, so that they can be read where there is no network
(`kept/ahead.rs`): one at a time, when the application opens and every five minutes while
it is in front.

A link of `http` is taken for a machine on a network of one's own alone, whatever its
name leads to. The key of the phone goes there in clear at each connection, also to
whoever has the same address on another network: `https` is the way for a phone that
leaves the house. A machine that no longer answers is tried again with `Reconnect`,
which also takes another link: its address may have changed. What let the phone in to
the machine before stays aside until the one of the link lets it in (`ways.rs`). One
that turns out to be the same machine goes on with its notifications.

What a page has and this does not yet: the camera that reads a code (the link is
pasted), films, the copy of a picture,
dictation other than that of the keyboard. Nor does a letter held with `Ctrl`
reach the terminal. The tests of `change.rs`, `handed.rs`, `heard.rs`, `sealed.rs` and
`ways.rs` run on a computer. The rest is seen on an emulator.

## Phones and tablets

`core/src/mobiles/` works the devices of this machine through the tools of
Android Studio and Xcode. A device paired with Boite is another thing:
`core/src/devices.rs`.

- `sdk.rs` finds the tools and lists what there is. Nothing is remembered between
  two lists: the tools know, and a phone is unplugged at any time.
- `boot.rs` starts an emulator, which is a child of the host. It is ready once
  Android says that it has booted. A device that is starting belongs to nobody:
  whoever opens it next waits for the same boot.
- What a conversation shows is in memory only (`Mobiles`). A device goes on when
  none shows it any more, until somebody asks to power it off. An emulator ends
  with the core that started it too.
- A picture goes out once: its name comes from its bytes and its size, and whoever
  has that name is told `unchanged`. Two who look within the same moment share one.
- The live stream (`film.rs`) is scrcpy, whose server is the file pinned in
  `scrcpy.rs`. One film serves all who watch a device: `core/src/reel.rs`, which the
  [screens](screens.md) share, keeps what is needed to join it, from the last whole
  picture on. It ends a few seconds
  after the last question, with the last panel that shows it, or with its setting.
- An input goes through the film when there is one, and through `adb` otherwise.
  The answer says which, and a phone that did not confirm a copied text never
  counts as having it.
- The tests bring an `adb` and an `emulator` of their own
  (`cli/tests/it/mobiles/`), shell scripts that keep their state in files.
  Two more, in `real.rs`, take a real emulator and a real simulator, and run only
  when somebody asks: `cargo it -- --ignored mobiles::real`.

## What works for somebody else

A conversation that works for a person who is not at this machine is bound (`protected::Bound`): to a checkout, to a
branch when its work ends in one, and to the few files that look like secrets and are lent all the same, each for a
time. Parts of the core that let others in write that record. Nothing else is needed: what follows happens to whatever
is bound.

- **The agent is held in.** `agents::protected::dress` changes how it starts: its own tools, hooks, plugins, servers and
  memory are off, it finds a folder of its own instead of the person's, and its one server is ours. What each agent
  needs for that is in `agents/src/<agent>/protected.rs`. An agent that cannot be held in, or not in the asked mode, is
  refused before anything starts, and so is a release that was never verified where the agent says which one it is.
- **It has two tools.** `boite_exec` runs a program and `boite_commit` keeps what was made. They are at the
  [MCP door](../../crates/core/src/mcp/door.rs) under a name no server of a person can have
  (`protected/door.rs`), and they ask the person where the conversation asks.
- **Its programs run in a closed room.** `host::sandbox` closes it: no network, no other process, nothing of the disk
  but the system and one folder. Linux needs bubblewrap 0.13.1 or newer (`BOITE_BWRAP_PATH`, or `bwrap` on the path),
  Windows the helper `protected-tool.exe` (`BOITE_WINDOWS_SANDBOX_PATH`, or next to the core), and macOS has none.
- **The folder is a copy.** `protected/copy.rs` leaves out what looks like a secret, by its name or by its text, and
  what leads out of the project. After each command `protected/publish.rs` brings back what changed, all of it or
  nothing: not over a file that somebody changed meanwhile, and not a secret or a link.

The room is opened before the agent hears anything. Where none can be closed the turn ends with the reason, and the
tests of the room say `NOT RUN` rather than pass in silence. What may be done is read again before and after each
command: once the record is gone or another one, the room closes and what runs in it ends.

## Projects of two people that belong together

An association is one row on both sides (`core/src/contacts/shared/`): two projects, and what each owner lets the other
side do in its own. Each side keeps what only it knows beside that (`Kept`), and every change goes through `Kept::save`,
which ends what the change no longer allows in the same transaction.

- **Asking the other side** is `queue::ask`: the request goes with the name of the association and with what each owner
  consented to, over the link of the contact (`contact.project`), and `hear.rs` answers it. A consent that changed
  meanwhile is another one, so the request is refused rather than answered under the wrong one. What has to arrive is a
  row in `shared_queue` until it did.
- **Through another machine of the group**: a side is a machine that has the project (`coreId`) and the one that is
  linked to the contact (`ownerCoreId`). Where these are two, all that goes between the owners passes by the second,
  which looks at its own grant and hands it on (`relay.project`, `relay.rs` and `through.rs`) without any row of its
  own. When the contact goes over to another machine of the group its associations end (`shared::settle`).
- **A job** (`work/`) is a row on both sides too. `here.rs` is the machine that does it: a child of the conversation its
  owner chose, bound from its start, whose end is read from git and not from the agent. `there.rs` is the one that asked:
  the job is written before it is asked for, and has the same name on both sides, so it is never done twice. A step of a
  workflow can be a job (`workflows/lent.rs`): each change of the job is told to the step in the same transaction.
- **Who works for whom** is `closed::bound`: a job, or a conversation that read a letter which came through an
  association. Both are held in as above, may call only what `closed::may_call` lists, and find only the files that are
  lent to all they work for (`lent.rs`).
- **What the other side did** is in `shared_deeds` (`deeds.rs`), with no text, no path and no name of a file. A model of
  the owner may look at it (`review.rs`). It is told nothing else, has no tools, and what it finds ends an association only
  if a refusal of this core says the same. The project is closed to that contact then, until its owner opens it
  again (`barred.rs`).

## Adding something

- **A method**: declare it in `api/src/<domain>.rs`, never in the folder beside
  it, which the test of the contract does not read. Write its function in
  `core/src/<domain>.rs`, register it in the `routes` of that file. Say who
  may call it, as `packages/contracts/src/access.ts` does.
- **An event**: a payload in the domain's `events!`, with who hears it.
- **An agent**: a file in `agents` with `launch`, `open` and a `Codec`, and its
  arms in `Protocol`. Tests replay lines recorded from the real program.
- **A platform difference**: `host/src/os/`. Nothing else names an operating
  system.

## The tests of the TypeScript core

As long as both cores are here, the tests of that one judge this one. No test is
changed for it: `scripts/port/tests-harness.ts` takes the place of the
harness that starts a core, and `suite.ts` gives the browser tests this one.

`tests.ts` has a verdict for each test, `suite.ts` for each file. `fail` is a
bug here, or a sentence that changed on purpose. `missing` names a method that
is not here. `inside` is a test that looks into the TypeScript core
itself and says nothing of this one: what it protects needs a test of ours.
`--core ts` runs the same on the TypeScript core, because a test that is red
there too says nothing.

`rust.yml` runs both on Linux and prints the result in the summary of the job.
Neither holds a release back. The browser tests run there with the loopback
alone: they expect links to `127.0.0.1`, and with a home network in reach both
cores put its address in them.

## House rules

The code is read far more than it is written, by people and by agents who see
one file at a time. It should look like one person wrote it on a good day.

**Say it once, plainly**

- A name is the word a person would use: `Turn`, `tell`, `lost`. No `Manager`,
  `Service`, `Helper`, `Utils`, `do_`, `handle_`, `process_`.
- A file starts with what it is for. A comment gives a reason or a trap, never
  what the next line does.
- One way to do each thing. Before adding a second, change the first.
  What is done to a text (one line, a cut, a list that fits) is in `words.rs`.
  JSON of another program is read with `api::json::read`, which takes what
  JavaScript does: half of a character where a text was cut, a byte order mark.

**Keep it small**

- A function does one thing and fits on a screen, about 40 lines. A file holds
  one subject, about 400. Past that, look for the second subject.
- No code for later: no option nobody sets, no trait with one implementation,
  no layer that only forwards, no wrapper around a library that is already good.
- A feature that costs more than it gives is a question for the owner, not a
  thing to do by habit. Where these pages say nothing, the TypeScript core is the
  reference for what happens, never for how.
- Fifty lines beat a dependency, a good dependency beats five hundred. Its
  licence must allow commercial use.

**Let the types carry it**

- A state that makes no sense cannot be written: an enum rather than two
  booleans, an id type rather than a string.
- `match` on our own enums has no catch-all arm where a new case must be thought
  of.
- `?` sends our own faults to the log. `refuse!` is for the person: a sentence
  that says what they can do. No `unwrap` outside tests, and `expect` says why it
  cannot fail.

**Spend nothing at rest**

- Nothing polls. A task waits for an event or for the one moment it is due.
- Synchronous until something has to wait. No lock is held across an `await`, no
  channel stands where a call would do.
- Work is proportional to what changed, never to what exists.
- A number in a pull request comes with its command and its date.

**Compile it once**

- What is generic is compiled again for each type that it meets, and hundreds of
  types make megabytes. So it is a thin shell, which hands over to one body
  through a `dyn`: `call` and `open` in `router.rs`, `write_for` above `transact`
  in `store/tx.rs`. A method costs the program its reader, its writer and its own
  function, and nothing around them.
- A closure has a type of its own in each instance of the generic function that
  it is written in, and so has all that takes it. `App::read` therefore asks
  `App::view` for its view, which hands over no closure of `read`.
- A task starts with `host::task::spawn` or `spawn_blocking`, which box it and
  its answer. Clippy refuses those of tokio: they compile all that runs a task,
  4 KB, for each future.
- Records are put in order by `order::by_key` or `order::by`. The sort of the
  standard library is 8 KB for each type that it moves.
- A `Value` becomes a record with `api::from_value`, and a record one with
  `api::to_value`, by way of its text: the program holds one reader and one
  writer of each type. `json!` writes what it is given with a second one, so a
  large record is handed to it as `api::to_value(&record)?`.
- Under `flatten`, or in an enum that is `untagged` or has a `tag`, serde keeps a
  second reader of a type, and of all that is in it. A part that is large and
  seldom read has `deserialize_with = "api::apart"`, which goes by its text too.
- A picture is read from its bytes, by `attachments::reader`. One that is read
  from a file, or out of another kind of list, has a copy of every decoder of its
  own, 60 KB. What draws one goes to `DynamicImage` to write it.
- What a client sent is read by `reading::read`. It looks for the place of a
  mistake once there is one, with the same reader and less and less of the text.
  A `deserialize_with` that reads a list or an object therefore takes the whole
  of it first and hands on that error (`Value::deserialize(from)?`), and only
  then says what is wrong in its own words. One that calls every error its own is
  blamed for a field that is missing after it.
- `cargo build --release --timings`, then `nm -S -C` over the program, say what
  weighs. The numbers are in [CI](ci.md#the-rust-core).

**Test what a person would notice**

- A behaviour is tested through the program, on the wire, in `cli/tests/it`,
  with the test agent. Each test has its own folder and its own core. What tests
  ask of a core, of its folder and of a conversation is in `it/core`.
- A real agent is tested with no account and no network: the `Stage` of
  `cli/tests/it/stage` is a model that says what the test wrote, behind the HTTP
  API that agent calls. Its test skips itself, and says so, where the agent is
  not installed.
- The test agent does what a prompt says, a line each (`/run boite where`), or in
  brackets as the end-to-end suite does (`[sleep:5000]`). One table in
  `agents/src/echo/prompt.rs` turns the second into the first.
- A codec, a parser or a calculation has unit tests, by cases.
- A test waits for an event, never for a delay. What nobody tells of, such as a
  file that leaves the disk, goes through `soon`.
