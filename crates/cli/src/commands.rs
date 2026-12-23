//! The commands an agent and its owner type. A new one is a function in the file of its family, and its line in
//! [`COMMANDS`], which also is the help.

use crate::{
    args::Args,
    ask,
    boite::{Boite, Said},
    browser, contacts, council, delegate, design, desktop, device, logs, mcp, mochi, owner, panel_apps, place, plugins,
    projects, pulls, report, resident, secrets, settings, show, state, talk, threads, todos, transcripts, view, window,
    workflow,
};
use anyhow::{Context, Result, anyhow, bail};
use api::{ThreadId, agent::env as names};
use client::Client;
use futures_util::future::BoxFuture;
use std::{
    env,
    io::{self, Write},
    path::Path,
    process::ExitCode,
};

pub struct Command {
    /// The words that call it. `a|b` is either.
    words: &'static str,
    /// What follows them, and what it does.
    takes: &'static str,
    does: &'static str,
    options: &'static [&'static str],
    run: fn(Boite) -> BoxFuture<'static, Result<Said>>,
}

macro_rules! commands {
    ($($words:literal $takes:literal [$($option:literal)*] $run:path, $does:literal;)+) => {
        &[$(Command { words: $words, takes: $takes, does: $does, options: &[$($option),*], run: |boite| Box::pin($run(boite)) }),+]
    };
}

const COMMANDS: &[Command] = commands! {
    "where" "" [] place::here, "this thread: project, folder, branch, agent";
    "projects" "" [] projects::list, "the projects of the user";
    "projects add" "<folder> [--name <n>]" ["--name"] projects::add, "make a folder a project";
    "projects categories" "" [] projects::categories, "how the user groups the projects";
    "projects category add" "<name>" [] projects::add_category, "make a category";
    "projects category rename" "<category> <name>" [] projects::rename_category, "give one another name";
    "projects category remove" "<category>" [] projects::remove_category, "drop one; its projects stay, in none";
    "projects category order" "<category>..." [] projects::order_categories, "put these first, in this order";
    "projects category set" "<project> <category>" [] projects::set_category, "put a project in a category";
    "projects category clear" "<project>" [] projects::clear_category, "take a project out of its category";
    "threads" "[list] [--project <p>] [--machine <m>] [--archived]" ["--project" "--machine" "--archived"] threads::list, "the threads you can reach, the last to move first; --archived lists those put away";
    "threads read" "<id> [--last <n>] [--before <ms>] [--entry <id> [--offset <n>] [--tool <id>]]" ["--last" "--before" "--entry" "--offset" "--tool"] threads::read, "what was said in a thread, or the rest of one entry";
    "threads find|search" "<words> [--machine <m>]" ["--machine"] talk::find, "the threads that have these words in their title, their project or what was said";
    "threads log" "<id>" [] talk::log, "what you and that thread wrote to each other";
    "threads wait" "[id] [--timeout <seconds>]" ["--timeout"] talk::wait, "the next message, from that thread or from any";
    "threads contacts" "" [] contacts::list, "the contacts of the user: other people's Boites, what they opened to you and the threads there you are in touch with";
    "threads ask" "<text> [--contact <name>] [--to <contact>/<thread-id>] [--new|--share] [--wait [--timeout <seconds>]]" ["--contact" "--to" "--new" "--share" "--wait" "--timeout"] contacts::ask, "ask a contact for a thread to work with, a new one, or a project";
    "threads job-wake" "<thread-id> <job-id>" [] threads::job_wake, "tell a thread that a BoiteOS job it started ended, with what it says on standard input (owner only)";
    "thread new" "<project> <prompt> [--title <t>] [--worktree] [--machine <name>] [--request-id <id>] [--model <provider/model>] [--effort <level>] [--speed <tier>] [--context light|neutral] [--keep|--drop <part,part>] [--tools <Tool,Tool>] [--rules <text>|--rules-file <path>]"
        ["--title" "--worktree" "--machine" "--request-id" "--model" "--effort" "--speed" "--context" "--keep" "--drop" "--tools" "--rules" "--rules-file"]
        threads::new, "start an independent thread; its first answer comes back to you as a message";
    "thread show" "<id>" [] threads::show, "state, questions, permissions and last answer; for an agent, of a thread its mochi leads";
    "thread send" "<id> <text> [--request-id <id>]" ["--request-id"] threads::send, "say something in a thread, after what waits there";
    "thread rename|title" "<id> <title>" [] threads::rename, "give a thread another title; for an agent, one its mochi leads";
    "thread done" "[<id>] [--now]" ["--now"] threads::done, "put a thread that is not at work in Done; yours when this turn ends and the user has read the answer";
    "thread unarchive" "<id>" [] talk::unarchive, "reopen a thread that was put away, without a message to it";
    "thread archive" "<id>" [] resident::archive, "put a thread away, for a mochi that leads it";
    "thread stop" "<id>" [] resident::stop, "stop what goes on in a thread, for a mochi that leads it";
    "thread recover" "<id> check|worktree|folder <project>" [] resident::recover, "give a thread whose folder is gone another one, for a mochi that leads it";
    "answer" "<thread-id> <question-id> <option or text ...> [--skip]" ["--skip"] resident::answer, "answer a question of a thread its mochi leads, or skip it";
    "thread model" "[<provider/model>] [--effort <level>] [--account <id>] [--thread <id>] [--now]" ["--effort" "--account" "--now"] talk::model, "what a thread runs on, or a switch from its next turn; --now for a subagent";
    "thread move" "<project>" [] talk::go, "go on with this thread in another project once this turn is over (name, id or folder)";
    "thread propose-move" "<reason>" [] talk::propose_move, "ask to go on with this thread on another machine; the user chooses which";
    "delegate models" "[--machine <name>] [--refresh]" ["--machine" "--refresh"] delegate::models, "the models, reasoning levels and speeds a subagent can use";
    "delegate spawn" "<brief> [--model <provider/model>] [--effort <level>] [--speed <tier>] [--profile <id>] [--title <t>] [--worktree] [--context light|neutral] [--keep|--drop <part,part>] [--tools <Tool,Tool>] [--rules <text>|--rules-file <path>] [--machine <name> [--project <name>]] [--request-id <id>]"
        ["--machine" "--project" "--model" "--effort" "--speed" "--profile" "--title" "--worktree" "--context" "--keep" "--drop" "--tools" "--rules" "--rules-file" "--request-id"]
        delegate::spawn, "give a subagent a bounded job and get its result as a message";
    "delegate council" "<request>|--request-file <path> [--models <provider/model>[:<effort>],...] [--effort <level>] [--role <member>=<text>]... [--timeout <minutes>] [--request-id <id>]"
        ["--request-file" "--models" "--effort" "--role" "--timeout" "--request-id"]
        council::start, "several models review one request alone and read-only, each with a score";
    "delegate council again" "<council-id> [what changed] [--send-changes] [--request-file <path>] [--request-id <id>]"
        ["--send-changes" "--request-file" "--request-id"] council::again, "one more round of the same members, from zero";
    "delegate council table" "<council-id>" [] council::table, "the scores of its rounds, as Markdown";
    "delegate list|status" "[--details]" ["--details"] delegate::list, "every subagent, workflow and council: state, model, time";
    "delegate send" "<thread-id> <text> [--request-id <id>]" ["--request-id"] delegate::send, "write to a subagent or to your parent";
    "delegate stop" "[thread-id|council-id]" [] delegate::stop, "stop one subagent or council, or all of them and pause the team";
    "delegate resume" "[thread-id]" [] delegate::resume, "continue stopped subagents, or one";
    "delegate wait" "[thread-id] [--timeout <seconds>]" ["--timeout"] delegate::wait, "block until subagents finish or one asks something";
    "delegate result" "<thread-id> <turn> [offset] [--limit <characters>]" ["--limit"] delegate::result, "a page of what a subagent answered";
    "delegate profiles" "" [] delegate::profiles, "the owner's named routes";
    "workflow" "[help]" [] workflow::help, "the plan format, with an example";
    "workflow check" "<plan>" [] workflow::check, "validate a JSON plan (file or inline)";
    "workflow run" "<plan> [--request-id <id>]" ["--request-id"] workflow::run, "start a JSON plan (file or inline)";
    "workflow templates" "" [] workflow::templates, "the plans kept for this project";
    "workflow save" "<name> <plan|run-id>" [] workflow::save, "keep a JSON plan for this project (file, inline, or that of a run)";
    "workflow start" "<template> [--request-id <id>]" ["--request-id"] workflow::start, "run a plan that was kept, by its name or id";
    "workflow list" "" [] workflow::list, "runs of this thread";
    "workflow show|status" "<run-id> [<step-or-execution>|--details]" ["--details"] workflow::show, "each step's state, or one result, or everything";
    "workflow extend" "<run-id> <steps> [--request-id <id>]" ["--request-id"] workflow::extend, "add steps to a run that is not over";
    "workflow edit" "<run-id> <step> [--request-id <id>]" ["--request-id"] workflow::edit, "change a step that has not started";
    "workflow skip" "<run-id> <step>" [] workflow::skip, "leave out a step that has not started";
    "workflow continue" "<run-id> [step]" [] workflow::go_on, "let the steps after a checkpoint start";
    "workflow pause" "<run-id>" [] workflow::pause, "start no more steps; those at work finish";
    "workflow resume" "<run-id>" [] workflow::resume, "go on after a pause";
    "workflow stop" "<run-id>" [] workflow::stop, "end a run and all its steps";
    "workflow retry" "<run-id> [step]" [] workflow::retry, "run again what failed, of one step or of all";
    "workflow output" "<json>" [] workflow::output, "a step's structured result, checked on the spot";
    "send" "<to> <text> [--wait] [--timeout <seconds>] [--request-id <id>]" ["--wait" "--timeout" "--request-id"] delegate::send, "write to a thread you can reach, to a subagent, to your parent, or to whoever wrote a message";
    "ask" "<question> [option ...] [--multiple] [--open <url>], or for a mochi <title> <line> ... --decide --not-done <text> [--review diff[:<path>]|<file>[:line]|<url>]"
        ["--multiple" "--open" "--decide" "--not-done" "--review"] ask::ask, "ask while you work: the answer arrives as a message; --open adds a button for a sign-in in your browser; --decide shows exactly what goes, and waits for a Go";
    "ask list" "" [] ask::list, "the questions of this thread that wait";
    "show" "<file>[:line]" [] show::file, "open a file in the panel, at a line";
    "diff" "[file]" [] show::diff, "open the changes, or one file's diff";
    "browse" "<url>" [] show::browse, "open a url in a new tab of this conversation's browser";
    "open" "trace|tasks|files|workflow|design [folder|run-id|slug]" [] show::open, "open another page of the panel";
    "attach" "<file>" [] show::attach, "publish a file in chat, up to 512 MB";
    "proof" "<output-line> <unchecked> [capture]" [] show::proof, "publish the newest command output holding that line";
    "view" "<file.html> [--title <t>]" ["--title"] view::view, "draw a page in your answer; `boite view help` first";
    "view check" "<file.html> [--script <file.js>] [--scheme dark|light]" ["--script" "--scheme"] view::check, "load a page unseen: its errors, and pictures of it";
    "view help" "" [] view::help, "how to write a page";
    "view example" "" [] view::example, "a page to start from";
    "preview" "<file.html>" [] view::preview, "open a page of the project, with the files beside it, in the panel";
    "preview-close" "<file.html>" [] view::close, "close that page";
    "app" "[help]" [] panel_apps::help, "HTML pages of yours in the panel (Settings > Experiments > Panel apps): these lines, and what such a page can do";
    "app list" "" [] panel_apps::list, "the apps this thread maintains, and their versions";
    "app read" "<id>" [] panel_apps::read, "the HTML, the mission, the state and the sources of one";
    "app create" "<name> <file.html|-> --mission <text> [--state <json>]" ["--mission" "--state"] panel_apps::create, "publish one in this conversation";
    "app update" "<id> [file.html|-] --version <N> [--name <name>] [--mission <text>]" ["--version" "--name" "--mission"] panel_apps::update, "publish its next version";
    "app restore" "<id> <old-version> --version <N>" ["--version"] panel_apps::restore, "copy an earlier version into a new one";
    "app save" "<id> --state <json> --version <N> --state-version <S>" ["--state" "--version" "--state-version"] panel_apps::save, "write its state";
    "app open" "<id>" [] panel_apps::open, "show its tab";
    "app pin" "<id>" [] panel_apps::pin, "show it in the other conversations of the project too";
    "app unpin" "<id>" [] panel_apps::unpin, "show it here only";
    "app request" "<id> thread|file <relative-path>|https <url>" [] panel_apps::request, "ask the owner for a source: the status of this thread, a file of the project, or public JSON";
    "app revoke" "<id> <source-id>" [] panel_apps::revoke, "disconnect a source";
    "app remove" "<id> --version <N>" ["--version"] panel_apps::remove, "remove one, with its state";
    "design" "[help]" [] design::help, "these lines, and where the files are";
    "design list" "" [] design::list, "the designs of this project";
    "design create" "<title> [--slug <s>] [--from-project]" ["--slug" "--from-project"] design::create, "start one, with the colors and sizes of the project if you say so";
    "design open" "[slug] [--frame <id>]" ["--frame"] design::open, "open the canvas in the panel";
    "design inspect" "<slug>" [] design::inspect, "its frames, its controls and the pins that wait";
    "design frame add" "<slug> <id> [title] [--file <page.html>] [--width <n>] [--height <n>] [--device desktop|tablet|mobile|none]" ["--title" "--file" "--width" "--height" "--device"] design::add_frame, "add a page to the canvas, or change one";
    "design frame link" "<slug> <from> <to> [--label <text>]" ["--label"] design::link, "draw an arrow between two pages";
    "design frame remove" "<slug> <id>" [] design::remove_frame, "take a page away";
    "design import" "<file> [--slug <s>] [--title <t>]" ["--slug" "--title"] design::import, "make one of an HTML page, an SVG or a picture";
    "design extract" "[slug] [--slug <s>]" ["--slug"] design::extract, "read the CSS variables of the project, into a design if you name it";
    "design resolve" "<slug> <pin> [--reopen]" ["--reopen"] design::resolve, "settle what was said of a page";
    "design delete" "<slug>" [] design::delete, "remove one with its files (owner only)";
    "browser" "<command>" [] browser::browser, "the web browser of this thread: boite browser help says how";
    "desktop" "<command>" [] desktop::desktop, "a screen of its own for GUI apps: boite desktop help says how";
    "device" "[list]" [] device::list, "the emulators, simulators and phones of this machine: boite device help says how to drive one";
    "device open" "[device-id] [--platform android|ios] [--timeout <seconds>]" ["--platform" "--timeout"] device::open, "start one if it has to, and show it live in the Device panel";
    "device screenshot" "[device-id] [--output <file.png>]" ["--output"] device::screenshot, "its screen, as a PNG";
    "device tap" "<x> <y> [device-id]" [] device::tap, "tap at a pixel of its screen";
    "device swipe" "<x1> <y1> <x2> <y2> [ms] [device-id]" [] device::swipe, "swipe from one to another";
    "device type" "<text> [device-id]" [] device::text, "type a text";
    "device key" "<key> [device-id]" [] device::key, "press back, home, recents, enter or another key";
    "device close" "[device-id] [--shutdown]" ["--shutdown"] device::close, "take it out of the panel; --shutdown powers it off";
    "window" "[list]" [] window::list, "the windows open on this machine; titles only of apps this project allows";
    "window screenshot" "--id|--process|--title <which> [--output <file.png>] [--max <px>] [--crop <x,y,w,h>]" ["--id" "--process" "--title" "--output" "--max" "--crop"] window::screenshot, "a picture of one, once the user allows its app: boite window help says how";
    "window clip" "--id|--process|--title <which> --seconds <s> [--fps <n>] [--output <file.png>] [--max <px>]" ["--id" "--process" "--title" "--seconds" "--fps" "--output" "--max"] window::clip, "several pictures over a few seconds, on one sheet";
    "window watch" "--id|--process|--title <which>" ["--id" "--process" "--title"] window::watch, "show one live in the Window panel";
    "window close" "" [] window::close, "empty the Window panel";
    "pr" "[list|refresh]" [] pulls::list, "the linked pull requests of this thread, read again with refresh";
    "pr link" "<url>" [] pulls::link, "attach a pull request; does not change GitHub";
    "pr unlink" "<url>" [] pulls::unlink, "detach one; does not change GitHub";
    "pr watch" "[url|number]" [] pulls::watch, "wake on checks, reviews, comments, conflicts or queue removal; end your turn";
    "pr unwatch" "[url|number]" [] pulls::unwatch, "stop one watch, or all of this thread";
    "pr review" "<url>" [] pulls::review, "checks, comments and reviews of a linked one (owner only)";
    "secret list" "" [] secrets::list, "the keys this thread holds: reference, name, how long";
    "secret ask" "<NAME> --why <reason> [--placeholder <example>] [--timeout <minutes>] [--request-id <id>]" ["--why" "--placeholder" "--timeout" "--request-id"] secrets::ask, "ask the user for a key on a card and wait: saved <ref>, declined, cancelled or timed_out";
    "secret write" "<ref> --env-file <path> --key <VAR> [--allow-unignored]" ["--env-file" "--key" "--allow-unignored"] secrets::write, "put VAR=<value> in a file of this thread that git ignores";
    "secret run" "<ref> --as <VAR> -- <command> [args...]" ["--as"] secrets::run, "run a command with the value in the variable VAR; what it prints is masked";
    "secret pipe" "<ref> [--check <arg>] -- <command> [args...]" ["--check"] secrets::pipe, "run a command that reads the value; --check runs it with <arg> and nothing to read first";
    "secret revoke" "<ref>" [] secrets::revoke, "erase a key once you no longer need it";
    "task" "[list]" [] todos::tasks, "your task list";
    "task add" "<text>" [] todos::add_task, "add a task (id t1, t2, ...)";
    "task start" "<id>" [] todos::start, "you work on it now";
    "task done" "<id>" [] todos::done, "it is done";
    "task remove" "<id>" [] todos::remove, "drop a task";
    "task clear" "" [] todos::clear, "drop every task";
    "todo" "[list]" [] todos::list, "the cards of this project";
    "todo add" "<text>" [] todos::add, "add a card for the user";
    "todo claim" "<id>" [] todos::claim, "mark a card finished, awaiting the user";
    "settings" "[key|page]" [] settings::list, "the settings of Boite and their values: for an agent, those it may ask about";
    "settings request" "<key> <value> --why <reason> [--machine <name>]" ["--why" "--machine"] settings::request, "ask the user to change one on a card: the outcome arrives as a message";
    "settings open" "<page>[#card] --why <reason>" ["--why"] settings::open, "point the user at a page of the settings";
    "settings mochi" "[key] [--mochi <name>]" ["--mochi"] mochi::settings, "the settings of a mochi, yours without --mochi";
    "settings mochi request" "<key> <value> --why <reason> [--mochi <name>]" ["--why" "--mochi"] mochi::request, "ask the user to change one on a card: the outcome arrives as a message";
    "settings mochi picture" "<image> [--mochi <name>]" ["--mochi"] mochi::picture, "give a mochi a face, at once";
    "doctor" "" [] logs::doctor, "how this computer stands: its agents, their versions, and whether it is kept awake (owner only)";
    "logs" "[list] [--min-level <l>] [--since <30m|2h|1d>] [--search <text>] [--origin core|shell|ui] [--limit <n>] [--mine] [--level <l>] [--turn <id>] [--anonymize]" ["--min-level" "--since" "--search" "--origin" "--limit" "--mine" "--level" "--turn" "--anonymize"] logs::list, "what Boite says of itself, the oldest first; --mine is for an agent, --level, --turn and --anonymize for the owner";
    "logs problems" "[--since <1d>]" ["--since"] logs::problems, "warnings and errors, one line for each kind, and the threads they are about";
    "logs export" "[--out <file>] [--since <1d>] [--focus <thread>]" ["--out" "--since" "--focus"] logs::export, "one file a developer can read, without what is personal";
    "journal-check" "[<table> <rowid>] [--limit <n>]" ["--limit"] logs::check, "rows of the journal that do not fit together, a page at a time; nothing is repaired (owner only)";
    "issue draft" "--title <t> --description <text>|--description-file <file> [--no-logs]" ["--title" "--description" "--description-file" "--no-logs"] logs::draft, "an issue about Boite, not sent";
    "issue submit" "--title <t> --description <text>|--description-file <file> [--no-logs]" ["--title" "--description" "--description-file" "--no-logs"] logs::submit, "make it on GitHub (owner only)";
    "report" "<title> [--body <text>] [--priority P0..P3] [--tag <a,b>] [--fingerprint <key>] [--project <id>]" ["--body" "--priority" "--tag" "--fingerprint" "--project"] report::report, "write down what broke in this project; the same title or fingerprint again adds to it";
    "incidents" "[list] [--status open,in_progress,resolved] [--query <words>] [--tag <a,b>] [--project <id>]" ["--status" "--query" "--tag" "--project"] report::list, "what went wrong in this project";
    "incidents show" "<n>" ["--project"] report::show, "one of them, and all that happened to it";
    "incidents take" "<n>" ["--project"] report::take, "you work on it now";
    "incidents release" "<n>" ["--project"] report::release, "you do not any more";
    "incidents resolve" "<n> --why <text>" ["--why" "--project"] report::resolve, "it is over: what was done or found";
    "incidents reopen" "<n> --why <text>" ["--why" "--project"] report::reopen, "it is not over: why";
    "incidents note" "<n> --why <text>" ["--why" "--project"] report::note, "add a note";
    "transcripts" "[list] [--query <words>] [--limit <n>]" ["--query" "--limit"] transcripts::list, "the old conversations that were packed, the last to move first";
    "transcripts failures" "[conversation] [--query <words>] [--limit <n>]" ["--query" "--limit"] transcripts::failures, "what went wrong in them: failed tools, turns and requests, with the line to read from";
    "transcripts read" "<conversation> [--session <id>] [--after <line>] [--kinds <a,b>] [--query <words>] [--limit <n>]"
        ["--session" "--after" "--kinds" "--query" "--limit"] transcripts::read, "their records, one JSON a line, each with its number";
    "mochi memory" "[--domain <notebook>]" ["--domain"] mochi::memory, "your memory and the names of your notebooks, or one of them";
    "mochi remember" "<fact> [--domain <notebook>] [--about <subject>] [--section <title>] [--replace <start of a line>]"
        ["--domain" "--about" "--section" "--replace"] mochi::remember, "note a fact in your memory, or in a notebook";
    "mochi recall" "<words> [--limit <n>]" ["--limit"] mochi::recall, "find words in your notebooks, older notes, earlier conversations and desk";
    "mochi open" "[--waiting]" ["--waiting"] mochi::open, "what is in progress or waits, or only what waits for the user";
    "mochi open add" "<text> [--waits user|other] [--due <day>] [--blocked <by what>] [--see <pointer>]"
        ["--waits" "--due" "--blocked" "--see"] mochi::add_item, "put an item on your open list";
    "mochi open update" "<id> [text] [--waits user|other|none] [--due <day>|none] [--blocked <by what>|none] [--see <pointer>|none]"
        ["--waits" "--due" "--blocked" "--see"] mochi::update_item, "change an item";
    "mochi open close" "<id> [how]" [] mochi::close_item, "an item is done: it moves to memories-archive.md";
    "mochi routines" "" [] mochi::routines, "your routines";
    "mochi schedule" "<json>" [] mochi::schedule, "make a routine, or change the fields given of the one whose id is given";
    "mochi unschedule" "<routine-id>" [] mochi::unschedule, "remove a routine";
    "mochi triggers" "" [] mochi::triggers::list, "what wakes you from outside: files, pull requests, incidents, mail, webhooks";
    "mochi trigger" "<json>" [] mochi::triggers::save, "make a trigger (name, prompt, source, enabled, cooldownSeconds), or change the fields given of the one whose id is given";
    "mochi untrigger" "<trigger-id>" [] mochi::triggers::remove, "remove a trigger";
    "mochi trigger-test" "<trigger-id>" [] mochi::triggers::test, "wake you once with a sample event";
    "mochi mail" "[list|help]" [] mochi::mail::list, "your mailboxes: id, Gmail connector, status, the mails set aside and those that Google withholds";
    "mochi mail models" "" [] mochi::mail::models, "the models that may sort your mail, the small ones first";
    "mochi mail plan" "<json>" [] mochi::mail::plan, "ask the user for a Mail trigger, on a card that says what you make: name, prompt, filter (all or no-bulk), cooldownSeconds, triage ({providerId,accountId,model} of mail models)";
    "mochi mail client" "<mailbox-id> [<download-id>]" [] mochi::mail::client, "after a Go that creates the client: the redirect address to register on it, or with the file that the browser downloaded, hand it to Boite, which reads and deletes it";
    "mochi mail connect" "<mailbox-id>" [] mochi::mail::connect, "ask the user to sign in on the page of Google; connected at once when the plan showed that somebody is";
    "mochi mail disconnect" "<mailbox-id>" [] mochi::mail::disconnect, "stop reading a mailbox; its Gmail connector stays signed in, which MCP Servers undoes";
    "mochi checkpoints" "[routine-id]" [] mochi::checkpoints, "what your routines run apart left at their last run, or one of them";
    "mochi tidy" "" [] mochi::tidy, "what the last nights did to your memory";
    "mochi tidy undo" "[time] [--force]" ["--force"] mochi::undo_tidy, "put the files of one night back as they were";
    "mochi watch" "<thread-id>" [] mochi::watch, "put a thread on your desk";
    "mochi unwatch" "<thread-id>" [] mochi::unwatch, "take a thread off your desk";
    "mochi notice" "<text> [--access <name>]" ["--access"] mochi::notice, "leave a note for the outside agents that reach you, and wake them";
    "mochi new-session" "[--note <what to carry over>]" ["--note"] mochi::new_session, "start a fresh conversation once this turn ends";
    "settings mochi create" "<name> [--domain <what for>] [--instructions <text>] [--model <provider/model>] [--effort <level>]"
        ["--domain" "--instructions" "--model" "--effort"] mochi::create, "ask the user to create a mochi";
    "mcp" "" [] mcp::run, "some of these commands as the tools of an MCP server on standard input and output, for an agent";
    "plugin add" "<url> [--ref <branch, tag or commit>] --why <reason>" ["--ref" "--why"] plugins::add, "ask the user to install a plugin, on a card that shows them its repository";
    "plugin dev" "<folder> | --remove <id>" ["--remove"] plugins::dev, "run a plugin from the folder you write it in: an edit counts at once";
    "state" "[settings [page|key]|limits|machines|updates|inbox|tasks|version|route]" [] state::read, "what the user sees in Boite, read-only";
};

type Help = (&'static str, fn() -> String);

/// The families whose help is more than a line for each command.
const HELPS: &[Help] = &[
    ("browser", || browser::HELP.into()),
    ("desktop", || desktop::HELP.into()),
    ("device", device::help),
    ("window", || window::HELP.into()),
    ("workflow", || workflow::HELP.into()),
];

pub fn run(typed: Vec<String>) -> ExitCode {
    let answered = match typed.split_first() {
        // Its words are its own: an option there is not one of ours.
        Some((name, args)) if plugins::is_name(name) => of_plugin(name, args).map(|said| (said, false)),
        // An agent may still know it, with options that no command has any more.
        Some((family, args)) if family == "delegate" && args.first().is_some_and(|action| action == "debate") => {
            Err(anyhow!("boite delegate debate was replaced by boite delegate council <request>; boite delegate help"))
        }
        _ => Args::read(desktop::sort(browser::sort(typed))).and_then(|args| {
            let json = args.has("--json");
            Ok((answer(args)?, json))
        }),
    };
    let (output, errors, code) = match answered {
        Ok((Said { value, code, .. }, true)) => (format!("{value}\n"), String::new(), code),
        Ok((Said { output, errors, code, .. }, false)) => (output, errors, code),
        Err(error) => (String::new(), format!("error: {error:#}\n"), 1),
    };
    // Whoever reads may have had enough, as `head` does.
    let _ = io::stdout().write_all(output.as_bytes());
    let _ = io::stderr().write_all(errors.as_bytes());
    // Some systems keep only the last byte of it: none of those of a failure may look like a success.
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

fn answer(mut args: Args) -> Result<Said> {
    if args.words.first().is_none_or(|word| word == "help") {
        let text = help(args.words.get(1).map(String::as_str))?;
        return Said::new([text.clone()], &serde_json::json!({ "help": text }));
    }
    // Only the core knows what drives the programs.
    if args.words == ["desktop", "help"] {
        let text = runtime()?.block_on(async {
            match connect(&args).await {
                Ok((client, agent)) => desktop::help(&Boite { args, client, agent }).await,
                Err(_) => desktop::HELP,
            }
        });
        return Said::new([text.into()], &serde_json::json!({ "help": text }));
    }
    // `mochi mail help` has a page of its own, unlike the rest of its family.
    if args.words == ["mochi", "mail", "help"] {
        let text = help(Some("mochi mail"))?;
        return Said::new([text.clone()], &serde_json::json!({ "help": text }));
    }
    let family = match &args.words[..] {
        [family, word] if word == "help" => Some(family),
        // It does nothing by itself.
        [family] if family == "workflow" => Some(family),
        _ => None,
    };
    if let Some(family) = family
        && let Some((_, text)) = HELPS.iter().find(|(name, _)| name == family)
    {
        let text = text();
        return Said::new([text.clone()], &serde_json::json!({ "help": text }));
    }
    let (command, length) = find(args.named())?;
    let usage = || format!("usage: boite {} {}", command.words, command.takes);
    args.only(command.options).with_context(usage)?;
    args.words.drain(..length);
    runtime()?.block_on(async {
        let (client, agent) = connect(&args).await?;
        (command.run)(Boite { args, client, agent }).await
    })
}

fn of_plugin(name: &str, args: &[String]) -> Result<Said> {
    runtime()?.block_on(async {
        let (client, agent) = connect(&Args::default()).await?;
        plugins::run(client, agent, name.into(), args.to_vec()).await
    })
}

fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread().enable_all().build()
}

/// The command whose words come first, the longest that does, and how many they are.
fn find(typed: &[String]) -> Result<(&'static Command, usize)> {
    let is_typed = |command: &&Command| {
        command
            .words
            .split(' ')
            .enumerate()
            .all(|(at, word)| typed.get(at).is_some_and(|typed| word.split('|').any(|word| word == typed)))
    };
    let length = |command: &&Command| command.words.split(' ').count();
    let found = COMMANDS.iter().filter(is_typed).max_by_key(length);
    found.map(|command| (command, length(&command))).with_context(|| match help(Some(&typed[0])) {
        Ok(family) => format!("unknown command {}\n{family}", typed.join(" ")),
        Err(error) => format!("{error}: boite help lists them"),
    })
}

/// All commands, or those that begin with these words.
pub fn help(family: Option<&str>) -> Result<String> {
    let shown = COMMANDS.iter().filter(|command| {
        family.is_none_or(|family| {
            command.words.strip_prefix(family).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        })
    });
    let lines: Vec<_> = shown
        .map(|Command { words, takes, does, .. }| format!("  {}\n      {does}", format!("{words} {takes}").trim_end()))
        .collect();
    if lines.is_empty() {
        bail!("unknown command {}", family.unwrap_or_default());
    }
    let options = "  --json             the raw answer\n  --thread <id>      the thread an owner speaks about\n  --data-dir <dir>   the core of that folder";
    Ok(format!("Usage: boite <command>\n\n{}\n\n{options}", lines.join("\n")))
}

/// The core this process belongs to when an agent runs it, else the one of the data folder, as its owner.
async fn connect(args: &Args) -> Result<(Client, Option<ThreadId>)> {
    let given = |name| env::var(name).ok().filter(|value| !value.is_empty());
    if let (Some(url), Some(token), Some(thread)) = (given(names::URL), given(names::TOKEN), given(names::THREAD)) {
        if args.has("--data-dir") {
            bail!("an agent speaks to its own core: --data-dir is for the owner");
        }
        let (client, ..) = Client::connect(&url, &token, "cli").await?;
        return Ok((client, Some(thread.parse().map_err(|error| anyhow!("{}: {error}", names::THREAD))?)));
    }
    let folder = client::folder::data(args.text("--data-dir").map(Path::new), false)?;
    let client = owner::connect(&folder).await?;
    Ok((client, None))
}

#[cfg(test)]
mod tests {
    use super::{COMMANDS, find};
    use api::plugins::BUILT_IN;
    use boite_core::guide::{INCIDENTS, INSTRUCTIONS, OF_MOCHI, OWN, TALK};

    #[test]
    fn no_plugin_takes_a_word_of_ours() {
        for command in COMMANDS {
            for word in command.words.split(' ').next().unwrap_or_default().split('|') {
                assert!(BUILT_IN.contains(&word), "{word} is not in the list");
            }
        }
    }

    #[test]
    fn an_agent_is_told_only_of_commands_that_exist() {
        // Those of others are named before they are there.
        let own = |told: &&str| told.starts_with("mochi ") || told.starts_with("settings mochi ");
        let named = |guide: &'static str| guide.split('`').filter_map(|told| told.strip_prefix("boite "));
        let all = [INSTRUCTIONS, INCIDENTS, OWN, TALK].into_iter().flat_map(named);
        for told in all.chain(named(OF_MOCHI).filter(own)) {
            // A line may tell of two commands: `mochi watch|unwatch <thread-id>`.
            let nth = |nth| told.split(' ').map(|word| word.split('|').nth(nth).unwrap_or(word).into()).collect();
            let two: [Vec<String>; 2] = [nth(0), nth(1)];
            assert!(told == "help" || two.iter().all(|words| find(words).is_ok()), "boite {told}");
        }
    }
}
