# What stays in the old journal

The Rust core [takes over](rust.md#taking-over) the folder of the Boite before
it. This page names all of `journal.db` (schema version 55, 75 tables) that its
import does not read, with the reason why nobody misses it. What it does read is
in `crates/core/src/import/`; each statement stands next to what it fills. A row
that should come and cannot be read is another matter: that is a line in the log
(`import: ... stays there: ...`), and the last line counts them.

Whoever adds a table, a column or a setting to the old core while both are in
use adds it to the import or to this page.

## Tables

| Table | Why it may stay |
| --- | --- |
| `messages_fts*`, `messages_fts_infix*`, `message_search_keys` | the index of the search: this core indexes what comes in |
| `message_uploads`, `native_agent_messages` | which messages have a file, or are of an agent of the provider: found again in the messages |
| `media_displays`, `media_previews`, `project_icons` | smaller pictures, made again when they are shown |
| `usage_slots` | sums per quarter of an hour: counted again from the turns |
| `composer_deliveries`, `workflow_requests` | answers to a request that is sent twice. For a day the turns themselves say which prompts came (`turn_requests` is read) |
| `agent_requests` | the same for what an agent asks, for the calls of a webhook, and for the mails that were told. One that repeats a request over the update has it done again: that Boite only kept a sum of its name. Which mails were told is read from `agents:mail-state:` |
| `coordination_wakes` | how often letters woke a conversation this hour: the count begins at zero |
| `kept_processes` | what the keeper held. All of it is ended before this core serves |
| `processes`, `command_lines` | the trace of programs that are gone, which that Boite forgot by itself after a time |
| `teams`, `team_*` | teams of mochis: the last versions of that Boite neither read nor wrote them |
| `contact_handoffs` | which messages another machine of the group had already copied when it asked for them: their own status (`sending`) says it too |
| `shared_project_policy` | a sum of what was open to a contact as its association was last looked at: this core keeps that itself, from what is open when it starts |
| `shared_board_*` | the shared boards, which that Boite had already taken away. No job of theirs begins |

`events` gives only when that Boite was last at work and which programs were
ended for their memory. All else in it is a trail of what the other tables say.

## Columns

| Column | Why it may stay |
| --- | --- |
| `turns.agent_totals` | the running sum of a session, from which the usage of the next turn was taken off. The first turn here opens the session again and starts from its own first report |
| `turns.waiting_since` | since when a running turn waits for a person: that turn is cut, and the next one waits anew |
| `threads.branch_naming_pending` | the branch keeps the name that it has |
| `turn_requests.message_id`, `.fingerprint` | the message is found by its turn, and the words are compared themselves |
| `coordination_letters.request_id`, `.fingerprint`, `delegation_messages.sender_id`, `.fingerprint`, `delegated_agents.fingerprint`, `debates.request_id`, `.fingerprint`, `.version` | they tell a repeated request from a new one, or say again what `data` says |
| `debates.salon_thread_id`, `debate_posts.turn_id`, `.vote` | the same as in `data` |
| `part_blobs.preview`, `.chars`, `.digest` | made again from the whole |

## Settings

Those of a conversation, whose key ends with its id:

| Key | Why it may stay |
| --- | --- |
| `spawns:`, `bot-spawns:`, `group-spawns:` | which request started which conversation, for repeats. The one thing that nothing else says, that a conversation works for a contact, is read |
| `brain-sent:`, `coordination-sent:` | what its session was already told. It is told once more, in a session that goes on |
| `activity-choice:`, `activity-composer-follow-up:` | the model that a goal was typed with, and which prompt it came from. A goal goes on with the model of its conversation |
| `background-loss-hold:` | a stop held the notice of lost work back. That turn was stopped, so nothing here goes on by itself either |
| `background-loss:` with a `retryFingerprint` | the person had cut that prompt out again |
| `delegation-composer-result:`, `delegation-follow-up-end:`, `delegation-episode:`, `delegation-turns:` | how much a team may still start for one request, and whose result was on the way: counted anew, and a result that was never told is told |
| `delegation-retiring:` | a child that was done and only waited for its watches: this core sees the same by itself |
| `delegation-restart-cut` | `restart-handoff` names the same turns, and is read |
| `remote-retiring:` | children on another machine that it had never named, of a parent that is deleted. They end there by themselves, and stay in the list there |
| `remote-delegation-reports:` | what the other machine was to hear: it hears how the child stands now |
| `history-start:` | read for the conversation of a mochi, which is the only one that has more than one beginning |
| `merged-pr-archive:` | read, but for `generation`, `binding` and `reason`: they guard a question that was on its way |
| `deferred-answers:` | read, but for `consumed` and `idleTurn`, which say when it was to be sent |
| `session-totals:` | as `turns.agent_totals` |
| `turn-user-stop-result:` | what a stop was to report, until its turn is closed |
| `auto-continues`, `limit-resumes` | older names of `resumes`, which that Boite had moved |
| `shared-publication:` | the files that a conversation which works for a contact gave out, for a repeat: here it gives out none |
| `thread-erase:` | a conversation that left the trash while its words were still being erased, a slice at a time. No list and no trash names it any more, so nothing of it is read |
| `opencode-db:` | under which accounts a child had a database of its own: it has the same name here, and is looked for under each of them when the child is erased |

Those of the mochis:

| Key | Why it may stay |
| --- | --- |
| `agents:apart-run:`, `agents:tidy-run:`, `agents:keeper:` | a pass that was under way ends: its conversation is put away and is not taken up. What it had been told goes back to the mochi, which is read |
| `agents:memory-pass:` | what the last pass did, shown beside the next one |
| `agents:budget-noted:` | that the thread says already why nothing wakes the mochi today: it may say so twice on the day of the update |
| `agents:morning-offer:`, `agents:own-prompt:` | that a mochi was told once of something that was new in that Boite: this one does not tell it |
| `agents:context:` | which of its notes its session has read: it is given all of them once more |
| `agents:pace:` | read, but for `wakes`: what a turn was told that ran as that Boite ended. That turn is taken up with all of it in its prompt |
| `agents:stall:` | since when a conversation is silent: seen again in what it said last |
| `agents:trigger-anchor:` | where the folder of a watched project really was: each system writes that in its own way, so the watch starts from where it is now |
| `agents:merging:`, `agents:move-placing:`, `agents:moved-in-parts:` | folders and pieces of what was cut half way. Nothing of it was in use |
| `agents:merged-into:` | follows from `agents:merge:`, which is read |
| `agents:moved-out:` | the receipt of a mochi that has left, for a request that is sent twice |
| `agents:moving-out:` | read for the log alone: it names a mochi that was sent and never confirmed, which may live at both ends |
| `agents:migrated:*`, `agents:memories-archived:`, `agents:attachments:`, `agents:checkpoint:`, `steward:` | steps that older versions took once, and what they left of the first mochis |
| `group-bots:outbox:` with the `kind` `row` | how a conversation stands, for a mochi of another machine: all of them are said again |

Those of contacts and the group:

| Key | Why it may stay |
| --- | --- |
| `contacts:held-told`, `contacts:relayed-pending` | what the other machines of the group were yet to be sent: all of it is sent to them when they are visited |
| `contacts:mailbox-asks`, `contacts:move-commits`, `contacts:source-routes` | receipts, and the way that the last letter took |
| `contacts:last-grant` | when something was last opened to a contact, so that no two such moments are the same: the clock is past it |
| `group:session-addresses`, `group:spent` | where a device came from, and one-time keys that are good for minutes |

Those of the machine:

| Key | Why it may stay |
| --- | --- |
| `model-catalog:`, `mcp-tools:`, `mcp-manifest:`, `subscription-proxy-opencode-models` | lists that are asked for again |
| `account-login-revision:`, `subscription-proxy-key-revision` | names for "the login changed", which mean nothing to another core |
| `agent-updates-waiting` | an update of an agent that waited for a turn: it is offered again |
| `native-late-usage` | what a program used after its turn, counted until it ended with that Boite |
| `checkout-removal:`, `checkout-recoveries` | an index of the folders `.boite-removing-*`, which are found by their name |
| `draftReservationOwnership` | the worktree of a draft that was cut in the making: it stays on the disk |
| `checkpoints:stored-through`, `events:trail-pruned-through`, `message-search:*`, `processes:pruned-*`, `part-blobs:*`, `processes:interned-through`, `storage-cleanup` | how far that Boite was with tidying its own journal |

## Files

Accounts, attachments, checkpoints, `packed/`, the folders of the mochis and
those of the agents stay where they are and go on being used. What was left half
done by that Boite is finished here: `providers/*.json.removing` (an agent that
was being taken off) and the secrets of an MCP server that was being saved.
