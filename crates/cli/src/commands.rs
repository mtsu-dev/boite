//! The commands an agent and its owner type. A new one is a function in the file of its family, its line in
//! [`COMMANDS`], and what there is to say of it in `help/usage.txt`.

use crate::{
    args::{Args, Usage, wrong},
    ask,
    boite::{Boite, Said},
    browser, council, delegate, design, desktop, device, help, logs, mcp, mochi, msys, operator, panel_apps, pending,
    place, plugins, projects, pulls,
    reach::{Reach, reach},
    report, route, secrets, send, server, settings, show, state, talk, thread, threads, todos, transcripts, view,
    window, workflow,
};
use anyhow::{Error, Result, anyhow};
use api::plugins::BUILT_IN;
use boite_core::{COMMAND_NAMED, is_command_name};
use futures_util::future::BoxFuture;
use serde_json::json;
use std::{
    io::{self, Write},
    process::ExitCode,
};

type Run = fn(Boite) -> BoxFuture<'static, Result<Said>>;

struct Command {
    /// The words that call it. `a|b` is either.
    words: &'static str,
    run: Run,
}

macro_rules! commands {
    ($($words:literal $run:path;)+) => {
        &[$(Command { words: $words, run: |boite| Box::pin($run(boite)) }),+]
    };
}

const COMMANDS: &[Command] = commands! {
    "where" place::here;
    "status" place::status;
    "state" state::state;
    "projects" projects::list;
    "projects add" projects::add;
    "projects archive" projects::archive;
    "projects unarchive" projects::unarchive;
    "projects remove" projects::remove;
    "projects recoveries" projects::recoveries;
    "projects cleanup" projects::cleanup;
    "projects categories|category" projects::categories;
    "projects category add" projects::add_category;
    "projects category rename" projects::rename_category;
    "projects category remove" projects::remove_category;
    "projects category order" projects::order_categories;
    "projects category set" projects::set_category;
    "projects category clear" projects::clear_category;
    "threads" threads::list;
    "threads list" threads::list;
    "threads send" talk::send;
    "threads reply" talk::reply;
    "threads inbox" talk::inbox;
    "threads contacts" talk::contacts;
    "threads ask" talk::ask;
    "threads read" threads::read;
    "threads find|search" talk::find;
    "threads log" talk::log;
    "threads wait" talk::wait;
    "threads job-wake" threads::job_wake;
    "contacts" operator::see;
    "contacts view|list" operator::see;
    "contacts chat" operator::chat;
    "contacts reply" operator::reply;
    "contacts work" operator::work;
    "contacts forward" operator::forward;
    "contacts connect" operator::connect;
    "contacts start" operator::start;
    "contacts share" operator::share;
    "contacts ask-owner" operator::ask_owner;
    "contacts refuse" operator::refuse;
    "contacts cut" operator::cut;
    "contacts deliver" operator::deliver;
    "contacts block" operator::block;
    "thread new" route::new;
    "thread model" route::model;
    "thread move" route::go;
    "thread propose-move" route::propose_move;
    "thread show" threads::show;
    "thread send" thread::send;
    "thread stop" thread::stop;
    "thread done" thread::done;
    "thread archive" thread::archive;
    "thread unarchive" thread::unarchive;
    "thread remove" thread::remove;
    "thread rename|title" thread::rename;
    "thread deleted" thread::deleted;
    "thread restore" thread::restore;
    "thread recover" thread::recover;
    "questions" pending::questions;
    "answer" pending::answer;
    "permissions" pending::permissions;
    "allow" pending::allow;
    "deny" pending::deny;
    "delegate models" delegate::models;
    "delegate spawn" delegate::spawn;
    "delegate council" council::start;
    "delegate council again" council::again;
    "delegate council table" council::table;
    "delegate debate" delegate::debate;
    "delegate list|status" delegate::list;
    "delegate send" delegate::send;
    "delegate stop" delegate::stop;
    "delegate resume" delegate::resume;
    "delegate wait" delegate::wait;
    "delegate result" delegate::result;
    "delegate profiles" delegate::profiles;
    "workflow check" workflow::check;
    "workflow run" workflow::run;
    "workflow templates" workflow::templates;
    "workflow save" workflow::save;
    "workflow start" workflow::start;
    "workflow list" workflow::list;
    "workflow show|status" workflow::show;
    "workflow extend" workflow::extend;
    "workflow edit" workflow::edit;
    "workflow skip" workflow::skip;
    "workflow continue" workflow::go_on;
    "workflow pause" workflow::pause;
    "workflow resume" workflow::resume;
    "workflow stop" workflow::stop;
    "workflow retry" workflow::retry;
    "workflow output" workflow::output;
    "send" send::send;
    "ask" ask::ask;
    "ask list" ask::list;
    "show" show::file;
    "diff" show::diff;
    "browse" show::browse;
    "open" show::open;
    "attach" show::attach;
    "proof" show::proof;
    "view" view::view;
    "view check" view::check;
    "view example" view::example;
    "preview" view::preview;
    "preview-close" view::close;
    "app list" panel_apps::list;
    "app read" panel_apps::read;
    "app create" panel_apps::create;
    "app update" panel_apps::update;
    "app restore" panel_apps::restore;
    "app save" panel_apps::save;
    "app open" panel_apps::open;
    "app pin" panel_apps::pin;
    "app unpin" panel_apps::unpin;
    "app request" panel_apps::request;
    "app allow" panel_apps::allow;
    "app revoke" panel_apps::revoke;
    "app remove" panel_apps::remove;
    "design list" design::list;
    "design create" design::create;
    "design open" design::open;
    "design inspect" design::inspect;
    "design frame add" design::add_frame;
    "design frame link" design::link;
    "design frame remove" design::remove_frame;
    "design import" design::import;
    "design extract" design::extract;
    "design resolve" design::resolve;
    "design delete" design::delete;
    "browser" browser::browser;
    "desktop" desktop::desktop;
    "device" device::list;
    "device list" device::list;
    "device open" device::open;
    "device screenshot" device::screenshot;
    "device tap" device::tap;
    "device swipe" device::swipe;
    "device type" device::text;
    "device key" device::key;
    "device close" device::close;
    "window" window::list;
    "window list" window::list;
    "window screenshot" window::screenshot;
    "window clip" window::clip;
    "window watch" window::watch;
    "window close" window::close;
    "pr" pulls::list;
    "pr list" pulls::list;
    "pr refresh" pulls::refresh;
    "pr link" pulls::link;
    "pr unlink" pulls::unlink;
    "pr watch" pulls::watch;
    "pr unwatch" pulls::unwatch;
    "pr review" pulls::review;
    "secret list" secrets::list;
    "secret ask" secrets::ask;
    "secret write" secrets::write;
    "secret run" secrets::run;
    "secret pipe" secrets::pipe;
    "secret revoke" secrets::revoke;
    "task list" todos::tasks;
    "task add" todos::add_task;
    "task start" todos::start;
    "task done" todos::done;
    "task remove" todos::remove;
    "task clear" todos::clear;
    "todo list" todos::list;
    "todo add" todos::add;
    "todo claim" todos::claim;
    "settings" settings::list;
    "settings request" settings::request;
    "settings open" settings::open;
    "settings mochi" settings::mochi;
    "settings mochi request" settings::request_mochi;
    "settings mochi picture" settings::picture;
    "doctor" logs::doctor;
    "logs" logs::list;
    "logs list" logs::list;
    "logs problems" logs::problems;
    "logs export" logs::export;
    "issue draft" logs::draft;
    "issue submit" logs::submit;
    "report" report::report;
    "incidents" report::list;
    "incidents list" report::list;
    "incidents show" report::show;
    "incidents take" report::take;
    "incidents release" report::release;
    "incidents resolve" report::resolve;
    "incidents reopen" report::reopen;
    "incidents note" report::note;
    "transcripts" transcripts::list;
    "transcripts list" transcripts::list;
    "transcripts failures" transcripts::failures;
    "transcripts read" transcripts::read;
    "mochi memory" mochi::memory;
    "mochi remember" mochi::remember;
    "mochi recall" mochi::recall;
    "mochi open" mochi::open::list;
    "mochi open add" mochi::open::add;
    "mochi open update" mochi::open::update;
    "mochi open close" mochi::open::close;
    "mochi routines" mochi::routines;
    "mochi schedule" mochi::schedule;
    "mochi unschedule" mochi::unschedule;
    "mochi triggers" mochi::triggers::list;
    "mochi trigger" mochi::triggers::save;
    "mochi untrigger" mochi::triggers::remove;
    "mochi trigger-test" mochi::triggers::test;
    "mochi mail" mochi::mail::list;
    "mochi mail models" mochi::mail::models;
    "mochi mail plan" mochi::mail::plan;
    "mochi mail client" mochi::mail::client;
    "mochi mail connect" mochi::mail::connect;
    "mochi mail disconnect" mochi::mail::disconnect;
    "mochi checkpoints" mochi::checkpoints;
    "mochi tidy" mochi::open::tidy;
    "mochi tidy undo" mochi::open::undo;
    "mochi watch" mochi::watch;
    "mochi unwatch" mochi::unwatch;
    "mochi notice" mochi::notice;
    "mochi new-session" mochi::new_session;
    "settings mochi create" settings::create;
    "mochi event" mochi::event;
    "plugin add" plugins::add;
    "plugin dev" plugins::dev;
    "server" server::check;
    "server check" server::check;
    "server update" server::update;
    "server cancel" server::cancel;
    "server channel" server::channel;
    "journal-check" server::journal;
    "mcp" mcp::run;
};

/// The families whose second word is always one of their actions: what is said when it is missing, and when it is none.
const ACTIONS: &[(&str, &str, &str)] = &[
    ("app", "", "unknown app action {}"),
    ("contacts", "", CONTACTS),
    ("delegate", delegate::NEEDS, delegate::EXPECTS),
    ("design", "", "design: unknown action {}. Run 'boite design help'."),
    ("device", "", "boite device <command> [args] [--json]"),
    ("incidents", "", "incidents: unknown action {}; list, show, take, release, resolve, reopen or note"),
    ("issue", ISSUE, ISSUE),
    ("logs", "", "logs expects list, problems, export or help, got {}"),
    ("mochi", "", MOCHI),
    ("plugin", "plugin: unknown action (none); expected add or dev", "plugin: unknown action {}; expected add or dev"),
    ("pr", "", "pr expects list, refresh, link <url>, unlink <url>, watch [<url|number>] or unwatch [<url|number>]"),
    ("projects", "", "projects: unknown action {}"),
    ("secret", "", "boite secret: unknown action {}; expected list, ask, write, run, pipe or revoke"),
    ("server", "", "server expects check, update, cancel or channel"),
    ("task", "task needs list, add, start, done, remove or clear", "task: unknown action {}"),
    ("thread", "thread needs model, move, propose-move or new", "thread: unknown action {}"),
    ("threads", "", "threads expects list, find, read, send, reply, log, wait, inbox, contacts or ask"),
    ("todo", "todo needs list, add or claim", "todo: unknown action {}"),
    ("transcripts", "", "unknown transcripts action {}; boite transcripts help lists them"),
    ("window", "", "unknown window command {}"),
    ("workflow", "", "workflow: unknown action {}"),
];
const CONTACTS: &str = "contacts expects chat, reply, work, forward, connect, start, share, ask-owner, refuse, cut, \
                        deliver, block or help";
const ISSUE: &str = "issue expects draft or submit; boite logs help shows the flags";
const MOCHI: &str = "mochi expects memory, remember, recall, open, tidy, routines, checkpoints, triggers, trigger, \
                     untrigger, trigger-test, mail, notice, schedule, unschedule, watch, unwatch or new-session; boite \
                     mochi help lists them";

pub fn run(typed: Vec<String>) -> ExitCode {
    let (args, read) = Args::read(msys::undone(typed));
    let (words, is_json) = (args.words.clone(), args.has("--json"));
    let read =
        read.map_err(|error| if words.first().is_some_and(|word| word == "design") { plain(error) } else { error });
    let (output, errors, code) = match read.and_then(|()| answer(args).map_err(|error| of_its_family(error, &words))) {
        Ok(Said { value, errors, code, .. }) if is_json => (format!("{value}\n"), errors, code),
        Ok(Said { output, errors, code, .. }) => (output, errors, code),
        Err(error) => match error.downcast_ref::<Usage>() {
            Some(usage) => (String::new(), told(usage, &words), 2),
            None => (String::new(), format!("error: {error:#}\n"), 1),
        },
    };
    // Whoever reads may have had enough, as `head` does.
    let _ = io::stdout().write_all(output.as_bytes());
    let _ = io::stderr().write_all(errors.as_bytes());
    // Some systems keep only the last byte of it: none of those of a failure may look like a success.
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// These two read their words themselves: one that is wrong is an ordinary error, without how the command is written.
fn of_its_family(error: Error, words: &[String]) -> Error {
    let is_theirs = match words {
        [family, ..] if family == "design" => true,
        [family, action, ..] => family == "mochi" && action != "event",
        _ => false,
    };
    if is_theirs { plain(error) } else { error }
}

fn plain(error: Error) -> Error {
    if error.is::<Usage>() { anyhow!("{error}") } else { error }
}

fn told(Usage { message, is_whole }: &Usage, words: &[String]) -> String {
    let message = message.lines().next().map(|line| format!("{line}\n")).unwrap_or_default();
    if *is_whole || message.starts_with("usage: ") { message } else { message + &help::hint(words) }
}

fn answer(mut args: Args) -> Result<Said> {
    if let Some(words) = args.help() {
        let text = match &words[..] {
            [family] if family == "desktop" => help_of_desktops(&args)?,
            words => help::about(words)?,
        };
        let said = Said::new([text.clone()], &json!({ "help": text }))?;
        // All of it is no answer to anything: a script that forgot its command must not take it for one.
        let is_all = words.is_empty() && !args.has("--json");
        return Ok(if is_all { Said { errors: said.output, output: String::new(), ..said } } else { said });
    }
    if args.words.is_empty() {
        return Err(wrong(""));
    }
    let (run, length): (Run, _) = match is_plugins(&args.words[0]) {
        // No plugin has such a command, and nobody needs a core to know it.
        true if !is_command_name(&args.words[0]) => return Err(help::unknown(&args.words[0], COMMAND_NAMED)),
        true => (|boite| Box::pin(plugins::run(boite)), 1),
        false => find(args.naming()).map(|(command, length)| (command.run, length))?,
    };
    let called = args.take_words(length);
    runtime()?.block_on(async {
        let Reach { client, principal, is_agent, thread } =
            reach(&args, &called).await.map_err(|error| help::guessed(&called).unwrap_or(error))?;
        let agent = thread.filter(|_| is_agent);
        let open = client.clone();
        let said = run(Boite { args, client, called, principal, agent, thread }).await;
        open.close().await;
        said
    })
}

fn runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread().enable_all().build()
}

/// Only the core knows what drives the programs of a conversation. Without one, it is what usually does.
fn help_of_desktops(args: &Args) -> Result<String> {
    let text = runtime()?.block_on(async {
        let Ok(reached) = reach(args, "desktop").await else { return desktop::HELP };
        let text = desktop::help(&reached).await;
        reached.client.close().await;
        text
    });
    Ok(text.trim_end().into())
}

/// The command whose words come first, the longest that does, and how many they are.
fn find(typed: &[String]) -> Result<(&'static Command, usize)> {
    let is_typed = |command: &&Command| {
        let mut words = command.words.split(' ').enumerate();
        words.all(|(at, word)| typed.get(at).is_some_and(|typed| word.split('|').any(|word| word == typed)))
    };
    let length = |command: &Command| command.words.split(' ').count();
    let found = COMMANDS.iter().filter(is_typed).max_by_key(|command| length(command));
    let (family, action) = (typed[0].as_str(), typed.get(1));
    let actions = ACTIONS.iter().find(|(name, ..)| *name == family);
    match (found, actions, action) {
        (Some(command), Some((_, _, unknown)), Some(action)) if length(command) == 1 => Err(no_such(unknown, action)),
        (Some(command), ..) => Ok((command, length(command))),
        (None, Some((_, _, unknown)), Some(action)) => Err(no_such(unknown, action)),
        (None, Some((_, missing, _)), None) => Err(wrong(*missing)),
        (None, None, _) => Err(help::unknown(family, "")),
    }
}

fn no_such(told: &str, action: &str) -> Error {
    wrong(told.replace("{}", action))
}

/// Whether a first word is Boite's own.
pub fn is_ours(word: &str) -> bool {
    BUILT_IN.contains(&word)
}

/// Whether it is the command of a plugin, which reads all that follows it.
pub fn is_plugins(word: &str) -> bool {
    !word.is_empty() && !word.starts_with('-') && !is_ours(word)
}

/// Whether it runs, tells of itself, or is the name of a whole family.
#[cfg(test)]
pub fn is_command(typed: &[String]) -> bool {
    let is_family = |command: &Command| typed.len() == 1 && command.words.split(' ').next() == Some(&*typed[0]);
    let (args, _) = Args::read(typed.to_vec());
    find(typed).or_else(|_| find(&args.words)).is_ok() || args.help().is_some() || COMMANDS.iter().any(is_family)
}

#[cfg(test)]
mod tests {
    use super::{COMMANDS, is_command, is_ours};
    use boite_core::guide::{INCIDENTS, Words, names};

    /// The skills that come with Boite.
    const SKILLS: &str = include_str!("../../../packages/core/src/builtin-skills.ts");

    #[test]
    fn no_plugin_takes_a_word_of_ours() {
        let words = COMMANDS.iter().map(|command| command.words.split(' ').next().unwrap());
        assert!(words.clone().all(is_ours), "{:?}", words.filter(|word| !is_ours(word)).collect::<Vec<_>>());
    }

    #[test]
    fn an_agent_is_told_only_of_commands_that_exist() {
        let words = Words::default();
        let told = names().map(|name| words.get(name)).chain([INCIDENTS, SKILLS]);
        for told in told.flat_map(|text| text.split(['`', '\n'])).filter_map(|told| told.strip_prefix("boite ")) {
            let line = told.split(" # ").next().unwrap_or(told).trim_end_matches('\\').trim_end();
            // What stands between brackets may be left out.
            let line = line.split(" [").next().unwrap_or(line);
            // A line may tell of three commands: `secret write|run|pipe <ref>`.
            let nth = |nth: usize| {
                let words = line.split(' ').map(|word| word.trim_start_matches('['));
                words.map(|word| word.split('|').take(nth + 1).last().unwrap_or(word).into()).collect()
            };
            let three: [Vec<String>; 3] = [nth(0), nth(1), nth(2)];
            let is_known = line == "help" || line.starts_with(['<', '[']);
            let is_family = |(family, actions): (&str, &str)| {
                let mut actions = actions.split('|').map(|action| action.split([' ', ']']).next().unwrap_or(action));
                actions.all(|action| is_command(&[family.into(), action.into()]))
            };
            // `incidents [show <n>|take <n>]`: a command, and what it does with more.
            let is_known = is_known || line.split_once(" [").is_some_and(is_family);
            assert!(is_known || three.iter().all(|words| is_command(words)), "boite {told}");
        }
    }
}
