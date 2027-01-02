# Technical reference

These pages describe how Boite is built: contracts, protocols, storage, limits
and the reasons behind them. They are written for contributors and for agents
working on the code. To learn how to use Boite, read the [user guide](../README.md).

The core that ships is [the Rust one](rust.md), in `crates/`. Many pages were
written for the TypeScript core before it: a path under `packages/core`, a
`BOITE_*` limit or a number of a test there is of that core, which stays in the
repository as the way back and is packed by no build. What such a page says of the
contract, of the clients and of what a person sees holds for both. Where a part is
in `crates/`, and what it does otherwise, is in [the Rust core](rust.md), a
heading for each: [turns](rust.md#a-turn), [processes](rust.md#what-agents-may-not-do-to-the-machine),
[agents](rust.md#the-programs-of-the-agents), [accounts](rust.md#the-accounts-of-the-agents),
[mochis](rust.md#a-mochi), [groups](rust.md#several-machines),
[contacts](rust.md#somebody-elses-boite), [the journal](rust.md#the-journal),
[updates](rust.md#the-next-boite), [the browser](rust.md#the-browser),
[desktops](rust.md#windows-and-the-desktop), [phones](rust.md#phones-and-tablets),
[dictation](rust.md#dictation), [plugins](rust.md#what-people-add).

## Setup and accounts

- [Install and update the desktop app](updates.md): downloads, stable and nightly channels, and restarting.
- [Announcements](announcements.md): the team's message file, its format and limits, how a core reads it and how to publish.
- [The tour](onboarding.md): first launch, language, appearance and workspace choices.
- [Accounts](accounts.md): agent sign-ins and isolated accounts on the machine running them.
- [MCP servers](mcp.md): registry, credentials, proxy transports and provider wiring.
- [Phone access](phone.md): pairing, mobile navigation, permissions and offline behavior.
- [Native Android app](android-native.md): the Tauri client in `apps/mobile`, built for Play and phones without Google services.
- [Headless server](server.md): run a core with Docker or without the desktop app.
- [Android server](android-server.md): host a core and agents on a phone with Termux and the separate Boite Server app.
- [Experiments](experiments.md): stages, and switches for unfinished features in Nightly and source builds; one today, the new thread background.
- [Incidents](incidents.md): the private incident register per project, `boite report`, `!123` mentions and who may read what (experiment `incidents`).

## Conversations and tools

- [Drafts](drafts.md): conversations without a project, each with a folder in Documents/Boite.
- [Model switching](model-switching.md): change models and providers in one conversation.
- [Context](context.md): usage, compaction, queued prompts, goals, loops and side questions.
- [Subagents](delegation.md): delegate to child conversations, steer them and follow their results.
- [Workflows](workflows.md): plans of delegated steps, conditions, templates and the graph.
- [The council](council.md): read-only reviews by several models, each alone with a score, the salon and the table of rounds, in any project, with or without git.
- [The right panel](panel.md): browser, changes, files, tasks and trace beside the chat.
- [The agent's browser](browser.md): headless browser commands and watching a page from any device.
- [Devices](devices.md): simulators, emulators and connected Android devices; live video is an owner setting, off by default.
- [Screens](screens.md): the game or program an agent runs on BoiteOS, live, and the person who takes its mouse and keyboard.
- [Windows](windows.md): desktop-window captures and the Window panel, with the owner's consent.
- [Discord rich presence](presence.md): "Playing Boite" in Discord and the clients that read its socket, off by default with its switch in General.
- [Virtual desktop](desktop.md): a private Linux desktop in memory where an agent runs GUI apps and drives them through their accessibility tree.
- [Chat files and previews](chat-files.md): attachments, file links, inline previews and pages drawn in an answer.
- [Diagrams and formulas](diagrams-and-formulas.md): Mermaid and LaTeX in messages.
- [Experimental view kit](view-kit.md): an opt-in composition prototype and remaining authoring, runtime and publication improvements.
- [The thread terminal](terminal.md): shells under the chat and interactive sign-ins.
- [Goals and loops](context.md#pending-prompts-goals-and-loops) and their continuation across turns.
- [Usage](usage.md): tokens, API estimates, subscription limits and quota alerts.
- [Whip tally](whips.md): every crack of the Whip per day, conversation and model, and today's count in the rich presence.
- [Prompt cache timer](prompt-cache.md): cache-lifetime estimates and their limits.
- [Voice dictation](voice.md): local Whisper, API transcription and microphone access.
- [Secrets](secrets.md): key-request cards, project secrets, vault storage and masking limits.
- [Keyboard shortcuts](keybindings.md): defaults and customization.
- [Pointer interactions](interactions.md): edge scrollbars and loading a thread on press.
- [Titles](titles.md): automatic and manual conversation titles.
- [Session import](imports.md): import of a Claude Code conversation.
- [Conversation storage](transcripts.md): the one choice, the compact archive format, its index and how agents read it.
- [Agent updates](agent-updates.md): CLI update notices, automatic updates and remote machines.
- [Diagnostics](diagnostics.md): logs, anonymized exports and problem reports.

## Machines and mochis

- [Machines](machines.md): connect cores, switch between them and keep each thread on its owning machine.
- [Groups](groups.md): one owner's machines and devices, invitations, addresses and trust.
- [Contacts](contacts.md): collaboration with another owner on explicitly shared projects.
- [Agent coordination](coordination.md): messages between threads and machines, discussions and permissions.
- [Mochis](mochis.md): persistent agents with their own identity, thread, memory, desk and routines.
- [Agent brain](brain.md): shared instructions, skill discovery and Git synchronization.
- [Boite instructions](boite-instructions.md): the text Boite adds to agents, block ids, the owner's edits and when they apply.
- [Agent hooks](hooks.md): hooks on each account and what they blocked.
- [Plugins](plugins.md): install recommended plugins or a Git URL, and write your own.
- [Task manager](trace.md#agent-task-manager): CPU, GPU, memory and storage across connected machines.
- [BoiteOS job wakes](job-wakes.md): `boite threads job-wake`, the turn a BoiteOS job's end opens, its holds and its journal.
- [BoiteOS root requests](root-requests.md): `os root`, the card that holds one root command until the owner answers, and the agents socket it reads.
- [Restart handoff](restart-handoff.md): how the TypeScript core stops running agents and resumes them. The Rust core leaves them to its host ([a turn](rust.md#a-turn)).
- [Keeper](keeper.md): the process of the TypeScript core that keeps shells and agent pipes through a restart. The host of the Rust core keeps every process ([a turn](rust.md#a-turn)).

## Building and contributing

- [Contributing](../../CONTRIBUTING.md): bug fixes only, the rules for a pull request and the checks.
- [Build from source](building.md): prerequisites on Linux, macOS and Windows, the build, its bundles and common failures.
- [Development](development.md): local runs, test fixtures and captures.
- [Adding an RPC method](development.md#adding-an-rpc-method): contracts, permissions and real/fake parity.
- [Architecture](architecture.md): the host, the core, the shell and the clients, and how the TypeScript core is made.
- [The Rust core](rust.md): the core that ships. The map of `crates/`, how a request, a change and a turn go through it, and the rules its code follows.
- [What stays in the old journal](taking-over.md): the tables, columns and settings of `journal.db` that the Rust core does not read, and why each may stay there.
- [State machines](state-machines.md): every machine's states, invariants and transitions, and the invalid ones an audit found reachable.
- [Providers](providers.md): descriptors, protocols and supported capabilities, including experimental providers.
- [Context modes](context-modes.md): instruction, guide, hook and tool isolation, with provider-specific support.
- [The `boite` CLI](cli.md): commands an agent uses to reach its thread and panel.
- [Process tracing](trace.md): process ownership, resource protection and platform limits.
- [Platform readiness](portability.md): Linux and macOS installation checks and remaining desktop gaps.
- [Performance](performance.md): payloads, startup behavior and dated benchmark results.
- [Project icons](project-icons.md): image discovery, bounds and delivery to clients.
- [Language](language.md): translation catalogs and adding a language.
- [Analytics](analytics.md): telemetry consent, collected fields and data controls.
- [Admin policy](enterprise.md): the machine-wide file that locks updates, providers, analytics and network features.
- [Network flows](network.md): every outbound connection, what it sends and the policy key that blocks it.
- [CI](ci.md): checks, caches, nightly builds and image publication.
- [Releasing](releasing.md): artifacts, signing, channels and versioning.
- [Release reports](../releases/2.0.0-beta.1.md): the first beta's historical scope and measurements.
- [Repository rules](../../AGENTS.md): boundaries contributors must preserve.
