# Secrets

Secret Drop is a temporary tunnel from a masked card to the file operations
and commands of one conversation, for as long as the user picks on the card. The core holds the value in process memory only. It never saves it in
DPAPI, Keychain, Secret Service, the journal or logs, and never sends the value
to the agent as a result. There is no project key store or keep option.
Persistent credentials configured by the owner for managed MCP servers are
stored separately; see [MCP servers](mcp.md).

The implementation is `packages/core/src/secrets/`, `secret-cli.ts`, and the UI
components `SecretCard.svelte` (the card and its receipt) and
`SecretsCard.svelte` (the held list in Settings > Accounts).

## Protected pastes

`PasteKeyDialog.svelte` intercepts a recognized text paste before native
insertion. The local detector in `lib/pasted-keys.ts` finds token formats,
credential fields, authorization headers and standalone opaque values.
The dialog lists masked previews in first-occurrence order. Revealing a
value renders it locally until hidden, another reveal, window blur or close.
The client checks the link and host support with `secrets.list`
before sending values through `secrets.protect`. A refusal leaves the draft
alone. Only an explicit override inserts the raw paste.

The core stages up to 64 values per paste and 256 pending values in memory.
Drafts contain opaque references that expire in ten minutes. A queued send
keeps its references until delivery. Removing the message restores the
original deadline. An expired or out-of-scope reference blocks delivery.
A committed user message activates only the
references it contains, for its own thread or, for a new draft, a new thread
in the selected project. The message supplies the turn for Once and This
turn. From then on the normal masking, lifetime and revocation rules apply.
The generic label is `API_KEY`. The agent supplies the target variable with
`--as` or `--key`.

## The flow

1. The agent runs `boite secret ask API_KEY --why "to call the billing API"`.
2. The user enters a value on the masked card, picks a lifetime and sends it,
   or declines.
3. The command prints `saved secret:<id>`, `declined`, `cancelled` or
   `timed_out`, and after a save a note naming the lifetime.
4. The agent passes the ref to `write`, `run` or `pipe` operations until the
   lifetime ends, and can find it again with `list`.

```sh
boite secret ask <NAME> --why <reason> [--placeholder <example>] [--timeout <minutes>]
boite secret write <ref> --env-file <path> --key <VAR> [--allow-unignored]
boite secret run <ref> --as <VAR> -- <cmd> [args ...]
boite secret pipe <ref> [--check <arg>] -- <cmd> [args ...]
boite secret list
boite secret revoke <ref>
```

Names are uppercase letters, digits and `_`, starting with a letter, at most
64 characters. Values are 1 to 16,384 UTF-8 bytes. No CLI result includes one.

## Lifetime

Every fresh request opens a card. `secrets.answer` carries a `lifetime`
(`SecretLifetime` in `packages/contracts/src/secrets.ts`); the card offers all
four and starts on `hour`. An answer without one, from an older client, is
`once`; an unknown value is refused naming the field. A client learns that
its core keeps lifetimes from `secrets.held` answering; on an older core the
card shows no picker and says one use.

| Lifetime | Uses | Turn | Deadline |
| --- | --- | --- | --- |
| `once` | one, never two at once | the asking turn only | 10 minutes |
| `turn` | any, concurrent | the asking turn only | none |
| `hour` | any, concurrent | any turn | 60 minutes |
| `conversation` | any, concurrent | any turn | none, until revoked |

A ref belongs only to the conversation and project that requested it. A use
is counted, and a `once` ref spent, only once the value has reached its
recipient: after the env file is truncated for a `write`, after the process
spawned for a `run`, before the first byte is written to standard input for a
`pipe`. A refusal before that point (a path or cwd outside the conversation's
folder, a program that does not exist, a launcher refusal) leaves the ref as
it was. Right before that point the ref is checked again, so a revoke or an
expiry during the git checks or a slow launch keeps the value from leaving. A `once` ref cannot serve two operations at once, nor a second
recipient after a failed `pipe` retry.

Every value is wiped at its deadline, when a turn-bound ref's turn ends, on
`secrets.revoke`, when the conversation is archived or removed, when its
project is removed, or when the core stops, whichever comes first. A restart
loses every ref. The timer erases expired values; `use` also checks the
deadline before handing anything to a command. An erase that lands during a
use waits for the use to finish, so the buffer is never wiped under a running
operation, and is wiped once it does.

`secrets.held` lists metadata of the live refs (ref, request, conversation,
name, lifetime, creation, deadline, use count), never a value; the
`secret.held` event carries a conversation's list each time it changes.
Owners and paired devices read every conversation and revoke from the receipt
or Settings; an agent lists and revokes only its own conversation's refs.

The pending card waits ten minutes by default, with `--timeout` from 1 to 60
minutes. This deadline covers answering the card, not the value's lifetime.
Stop, turn completion, disconnecting the last waiting `ask` client, and timeout
close an unanswered card. A retried request with the same request ID gets its
original card or receipt; a consumed or expired receipt cannot revive a value.

Only pending card locations are persisted in `<data>/secrets/index.json`, so
startup can close cards left open by a crash. New transit values and their
metadata never enter that index.

## Destinations

- `run` gives the value to one command as the environment variable `VAR`.
- `pipe` gives it to one command on standard input. `--check` first runs the
  same executable with the given argument and empty standard input, in the
  same directory and environment. A failed check leaves the ref available
  until its original expiry. On BoiteOS a pipe from a sandboxed thread runs
  the check and the recipient inside that thread's sandbox. The core selects
  the execution route from the thread's checkout. BoiteOS refuses an unknown
  checkout or a recipient directory on a different route. A host route
  requires an explicitly configured host project. The RPC accepts an array
  of check arguments.
- `write` sets `VAR=<value>` in an env file, preserving other lines and line
  endings. Every line that sets `VAR` gets the value, since loaders read the
  last one, each keeping its indent and `export`. The destination must be inside the conversation's folder, untracked
  by git and ignored unless `--allow-unignored` is explicit. Special characters
  are quoted for dotenv parsers. The destination file remains after delivery:
  it is a file the operation requested, not a Boite secret store.

Commands use `procs.spawnPiped`, run inside the conversation's folder, and
return output with the value masked. A `cwd` outside that folder is refused
with the folder to run from, and the hint to name a program or script
elsewhere by absolute path; the ref stays usable. Their default deadline is ten minutes,
an hour at most; a timed out command exits 124. Output is capped at 1 MB per
stream.

## Transport and card

Pending requests stay in the question dock above the composer, independently
of history paging. The timeline keeps only metadata and a receipt. The field
never becomes a composer draft.

Each connection is worth one of three words, which the core says in its answer
to `hello` (`link`) and holds to when a value comes:

| `link` | Who can read a value on its way | What the clients do |
| --- | --- | --- |
| `encrypted` | nobody: loopback, the tailnet, HTTPS up to the core's machine | take it |
| `private` | someone on the same private network | take it, and say so |
| `plain` | anybody on the way | offer no field; the card can only be declined |

`private` asks for two things. The socket comes from a private address (RFC
1918, unique local, link-local, loopback or the tailnet's range). And either the
page was opened over HTTPS, so that only the way from its proxy is plain, or the
`Host` is a private address or a local name, an `http://` page is of one as
well, and so is every client in `X-Forwarded-For`, or in `X-Real-IP` without it.
The address alone proves nothing: a container hears its visitors from the
internet by its gateway's. A group relay says the word of its client's own hop,
and the weaker of the two counts. A core too old to say the word takes a value
only where `secrets.list` answers `encrypted`. The rule is `linkOf` in `packages/core/src/server/peer.ts`
and `overheard` in `crates/core/src/server/sealed.rs`.

A forwarder on the core's machine (`systemd-socket-proxyd` on the tailnet
address, a proxy serving the HTTPS public address) hands over a loopback socket:
the core counts it as encrypted when the client dialled its tailnet address or
the HTTPS public address's name. Behind a page opened over `http://`, neither
name counts, since a proxy may serve the public one in plain as well: only a
page at the tailnet address does.

When the core listens on a private address only, that forwarder's socket comes
from the machine's own address instead of loopback. `encryptedLink`
(`packages/core/src/server/peer.ts`) takes the machine's addresses, read from
its interfaces at each upgrade, and treats such a peer as a forwarder: a TCP
handshake from an address this machine holds completes only here, since the
answer to it never leaves the machine. It counts on an HTTPS `Origin`, or on a
`Host` among the encrypted names that is neither loopback nor an address of
this machine other than its tailnet one: a plain relay on another port of such
an address forwards it from a LAN client too, the port aside, so a public
address of `https://<private address>` proves nothing there without an HTTPS
page. The tailnet address still does, since a client reaches it through
WireGuard only. The loopback branch keeps its rule, under which the public
address counts whatever it is. IPv6 link-local addresses are left out, since
another link can hold the same one. In the Docker image, a proxy on the host or
in another container reaches the core from the bridge, not from one of the
container's own addresses, so its link is `private` at best.

Agents can ask for and use refs only in their own conversation. Owners and
paired devices can read pending metadata and answer cards; the core refuses a
value over a `plain` link, whatever the client shows.

On a BoiteOS host, a pipe recipient runs through the checkout's registered
route. Both routes start the `os` launcher from the conversation's folder,
where the conversation's own agent starts, so osd lands the recipient where it
landed that agent: the same thread sandbox, or the host for a project the host
runs. Every BoiteOS pipe recipient starts behind a small `/bin/sh` gate: it
moves to the recipient's folder, prints `boite-secret-pipe ready <thread>`
(the BoiteOS thread it landed in, empty on the host) and waits for
`go <nonce>` on stdin before it execs the recipient. The core picks a fresh
random nonce per use and writes the go line and the value only after the ready
line; a launch that never starts gets nothing. When exec fails after the go (a
missing program, a script whose interpreter is missing), the gate's EXIT trap
prints `boite-secret-pipe <nonce> unstarted` and nothing else reaches stdout:
the core reports that the recipient never started and leaves the ref unspent.
A recipient that started cannot print that line without the nonce, so any exit
code it returns spends the ref. The gate's lines never reach the result.

An `os` launcher that does not know the delivery report flag
(`os agent exec: usage: ...`) is detected once per core: the pipe falls back to
plain `os agent exec --` behind the same gate, and later pipes take that route
directly. That route has no check of its own: osd would also run a folder in
no project on the host (`agents.outside_projects host`), so there the gate
must name a thread, and a host landing gets nothing until BoiteOS is updated. If `osd` rejects the protocol as too new before launch, Boite
names the component to update; the ref is not spent, so the same ref can
retry the original action, command, arguments and resolved working directory.
This also applies to a `--check` refusal.

## Migration from the project key store

Startup erases all legacy kept keys and transit copies without reading or
decrypting them. On Windows it deletes the sealed blob files, including
orphaned blobs it can enumerate. On macOS and Linux it deletes indexed entries
through the system tool; those backends cannot enumerate unindexed entries.
A failed deletion retains its cleanup metadata, logs a warning and retries
once a minute. An unavailable vault is never treated as successful deletion.
Legacy entries are never listed or usable, even while cleanup is pending.

The old `keep: true`, `replace: true` and project refs are refused. The legacy
`secrets.list` RPC remains compatible with older clients and always reports no
stored keys and memory-only storage. `boite secret list` now reads
`secrets.held`: the refs the conversation holds.

## Masking and limits

The core retains keyed hashes, not values, for masking every conversation's
text, thinking, tools, terminal (not only the one that asked: a subagent, a fork
or another thread that reads the file a `write` produced is masked the same), the agent's notices (also one written after
its turn ended), process command lines, logs and diagnostic exports. Hashes remain available after delivery until the core stops, so late
output is still masked. The exact and URL-encoded forms become `•••• (<NAME>)`.
Values shorter than eight bytes are not masked. Streamed chunks are masked
individually and completed messages are masked again; a value split across
chunks can appear while streaming, or when cut at an output limit.

Core-owned byte buffers are wiped. JavaScript strings from the received frame,
JSON parsing and environment blocks cannot be reliably zeroed and remain until
garbage collection. Memory-only storage does not protect against swap, crash
dumps or a compromised host.

The tunnel does not sandbox the receiving command. A shell can read a file it
was given, print an environment variable or transmit the value. Boite masks its
own recorded output, but tools that send a value to a model provider expose it
to that provider. Secret Drop does not erase a requested destination file or
control what the receiving command stores.
