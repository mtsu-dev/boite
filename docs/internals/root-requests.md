# BoiteOS root requests

On BoiteOS an agent in a thread can ask to run one command as root with
`os root -- <command>`. BoiteOS holds the request until the owner allows or
denies that exact command on a card in the conversation. Owner:
`packages/core/src/boiteos/root-requests.ts`.

The feature is off in BoiteOS by default (`root.enabled` in
`/etc/boiteos/osd.json`). BoiteOS's daemon README documents the command, its
settings and how the allowed command runs.

## The socket contract

The core connects to `/run/boiteos/agents.sock` (`BOITEOS_AGENTS_SOCKET`
overrides it) and sends one line, `{"op":"root","root":{"do":"watch"}}`.
Only the account the core runs as reaches that socket, so an agent in a
thread cannot answer its own request. The Rust core keeps that connection, and
the one of the [screens](screens.md) on the same socket, in
`crates/core/src/boiteos.rs`.

- osd answers `{"watching":{"held":n}}`, then one `ask` line per request it
  holds, those already waiting first:
  `{"ask":{"id":"r12","boite_thread":"thr_...","thread":"...","argv":[...],"cwd":"/","cwd_shared":false,"timeout_secs":600,"at":...}}`.
  `boite_thread` is the `BOITE_THREAD_ID` of the agent session the core
  started, read by osd from its own record, never from the sandbox.
  `cwd` is the folder resolved through its links; `cwd_shared` says another
  account than root can change it or a folder above it.
- The core answers `{"answer":{"id":"r12","allow":true}}` once the owner
  decides.
- `{"settled":{"id":"r12","outcome":"..."}}` says how each request ended:
  `allowed`, `refused`, `expired` (no answer within `root.ask_secs`) or
  `left` (the agent stopped waiting).
- A first line other than `watching` means an osd without root requests:
  the core logs `root.unsupported` and tries again ten minutes later.

## The card

Each `ask` becomes a permission request with the tool name `RootCommand`
(`ROOT_COMMAND_TOOL`), drawn in its own assistant message in the thread's
running turn, or under its last turn. Its input carries the command as a
shell line, the argv, the folder, the time limit and the BoiteOS thread.

- A word holding anything outside printable ASCII (a line break, a control,
  a bidi, zero-width or variation character, a tag, another space, a letter
  that looks like an ASCII one) is written as bash's `$'...'` with each of them
  escaped (`\xHH`, `\uHHHH`, `\UHHHHHHHH`), so the card shows the whole
  command and bash reads back the same characters.
- A folder another account can change is said first on the card: what it
  holds may differ when the command runs. The card shows that reason whole,
  never cut to three lines.

- It is answered once. `permissions.answer` refuses `always` for it, and the
  card offers only Deny and Allow once.
- In the app, only its card allows it, since only the card shows the folder and its
  warning whole. The pill above the composer offers Deny and Show, the
  Activity row turns to Review, and Enter in an empty composer leaves it
  waiting; Escape still denies it (`allowedOnItsCard` in
  `packages/ui/src/lib/permission-choice.ts`).
- A script does not allow it: `boite allow` with nobody at a terminal is
  refused and the card keeps waiting, while `boite deny` works
  ([a script is not the owner](cli.md#a-script-is-not-the-owner)). The owner
  can type `boite allow` in a terminal.
- Nor does a plugin, `questions.write` included: it may only deny. One that
  holds the owner token (a schema 1 desktop app) or the token of a paired device
  is known by the name `plugin` in its `hello`.
- No permission mode answers it, No limits included: a mode change leaves it
  waiting.
- A council member, a pass run apart and a conversation that runs no tool
  deny it without a card, as for any other tool.
- A thread this core does not know draws nothing and gets no answer: another
  core on the machine may hold it, and osd expires it otherwise.
- A thread that is archived, moved to another machine or has no turn is
  refused at once.
- `settled` with `expired` or `left`, a lost connection or Boite closing
  closes the card as unanswered. osd sends what it still holds again on the
  next connection, which draws a new card.
- A paired phone answers it like any permission card. An agent cannot:
  `permissions.answer` is not an agent method.

## Limits

An agent running on the host as the core's own account could connect to the
socket and answer for the owner. Keep such host sessions off a machine where
`root.enabled` is on. The command adds no barrier to a machine already
reachable as root another way, such as SSH.
