//! A council starts: who sits on it, or why it cannot be. A member is what was asked for or there is no council, as
//! three models must not quietly become two of the same. Only a default one can leave its place, and a warning says so.

use super::{advance, perform, words};
use crate::{
    App,
    error::{Error, Result, refuse},
    messages, moves,
    providers::models,
    router::Ctx,
    store::{Db, Tx, View},
    team::{self, For, Ready, Wanted},
    threads, turns,
    workflows::Request,
};
use api::{
    CouncilId, MessageId, ThreadId,
    accounts::Account,
    council::{Council, LONGEST, MEMBERS, Member, REQUEST, ROLE, ReadOnly, StartParams, Status},
    messages::{Head, MessageState, Part, Role},
    providers::Model,
    team::{ModelChoice, Models},
    threads::{PermissionMode, Thread, TitleSource},
};
use serde_json::json;

/// One of the best of each agent. Nothing in the lists of models says which one that is. One that its agent no longer
/// lists leaves its place to [`taker`].
const DEFAULT: [&str; 3] = ["claude/claude-opus-5-6", "codex/gpt-6.3-astra:medium", "antigravity/gemini-4-neon"];
const EFFORT: &str = "xhigh";
/// The levels that agents have in common, from the least.
const EFFORTS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];
const MINUTES: u32 = 30;

/// What was asked for, once it makes sense.
struct Asked {
    request: String,
    models: Vec<String>,
    /// Whether somebody chose those.
    named: bool,
    effort: Option<String>,
    /// One per model.
    roles: Vec<Option<String>>,
    minutes: u32,
}

impl Asked {
    /// The name of a member in a refusal.
    fn what(&self, at: usize) -> String {
        if self.named { format!("models[{at}]") } else { format!("default member {}", self.models[at]) }
    }

    fn never(&self, at: usize, why: &str) -> Error {
        let hint = if self.named { "A council member is never replaced" } else { "Name the members with --models" };
        Error::Invalid(format!("{}: {why}. {hint}.", self.what(at)))
    }
}

/// Who will sit, and what each of them is born with.
struct Seats {
    members: Vec<(Member, Ready)>,
    warnings: Vec<String>,
}

pub async fn start(ctx: Ctx, asked: StartParams) -> Result<Council> {
    let (app, thread) = (ctx.app, asked.thread_id);
    let request = asked.request_id.clone();
    let asked = read(asked)?;
    let said = json!([asked.request, asked.models, asked.effort, asked.roles, asked.minutes]);
    let request = request.map(|name| Request::new(thread, &name, &said)).transpose()?;
    let before = |db: &Db| match &request {
        Some(request) => request.before(db)?.map(|made| super::find(db, &made)).transpose(),
        None => Ok(None),
    };
    if let Some(council) = app.read(|view| before(view))? {
        return Ok(council);
    }
    let parent = app.read(|view| may_start(view, thread))?;
    let seats = seats(app, &parent, &asked).await?;
    app.write_for(ctx.caller, Some(ctx.client), |tx| {
        // The same request may have come twice at once.
        if let Some(council) = before(tx)? {
            return Ok(council);
        }
        let council = open(tx, &may_start(tx, thread)?, asked, seats)?;
        if let Some(request) = &request {
            request.remember(tx, council.id)?;
        }
        Ok(council)
    })
}

/// The words of somebody, if there are some and not too many.
pub fn text(field: &str, text: &str, most: usize) -> Result<String> {
    let text = text.trim();
    match text.chars().count() {
        0 => Err(Error::Invalid(format!("{field}: expected a non-empty string"))),
        count if count > most => Err(Error::Invalid(format!("{field}: {count} characters; the limit is {most}"))),
        _ => Ok(text.into()),
    }
}

/// The start of a text, on one line.
pub fn topic(text: &str, most: usize) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

fn read(asked: StartParams) -> Result<Asked> {
    let request = text("request", &asked.request, REQUEST)?;
    let named = asked.models.is_some();
    let models = asked.models.unwrap_or_else(|| DEFAULT.map(String::from).into());
    let models: Vec<_> = models.iter().map(|model| model.trim().to_string()).collect();
    if !MEMBERS.contains(&models.len()) {
        let (least, most) = (MEMBERS.start(), MEMBERS.end());
        return Err(Error::Invalid(format!("models: expected {least} to {most} members, got {}", models.len())));
    }
    let mut roles = vec![None; models.len()];
    for (name, role) in asked.roles.unwrap_or_default() {
        let Some(at) = models.iter().position(|model| model.eq_ignore_ascii_case(name.trim())) else {
            let members = models.join(", ");
            return Err(Error::Invalid(format!("roles: {name} is not a member; the members are {members}")));
        };
        roles[at] = Some(text(&format!("roles.{name}"), &role, ROLE)?);
    }
    let minutes = asked.timeout_minutes.unwrap_or(MINUTES);
    if !(1..=LONGEST).contains(&minutes) {
        return Err(Error::Invalid(format!("timeoutMinutes: expected a whole number from 1 to {LONGEST}")));
    }
    let effort = asked.effort.map(|effort| effort.trim().to_string()).filter(|effort| !effort.is_empty());
    Ok(Asked { request, models, named, effort, roles, minutes })
}

fn may_start(db: &Db, thread: ThreadId) -> Result<Thread> {
    let thread = db.get::<Thread>(thread)?;
    if thread.council_id.is_some() {
        refuse!("a council salon cannot start a council");
    }
    if team::is_child(db, &thread)? {
        refuse!("a subagent cannot start a council; ask its parent");
    }
    may_ask(db, &thread, "a council")?;
    Ok(thread)
}

/// Refuses `what` to a conversation whose agent could not read the answers.
pub fn may_ask(db: &Db, parent: &Thread, what: &str) -> Result<()> {
    if parent.archived {
        refuse!("the thread that asks for {what} is archived");
    }
    moves::refuse_locked(parent)?;
    if !team::is_on(db, parent.id)? {
        refuse!("{}", team::OFF);
    }
    if team::paused(db, parent.id)?.is_some() {
        refuse!("this conversation's subagents are paused; resume them before {what}");
    }
    Ok(())
}

/// The model that a member is asked for, and the effort if the name says one. The name of a model may hold a colon.
fn split<'a>(known: &Models, asked: &'a str) -> (&'a str, Option<&'a str>) {
    match asked.rsplit_once(':') {
        Some((model, effort)) if !effort.is_empty() && !effort.contains('/') && find(known, asked).is_none() => {
            (model, Some(effort))
        }
        _ => (asked, None),
    }
}

fn label(choice: &ModelChoice) -> String {
    format!("{}/{}", choice.provider_id, choice.model)
}

fn find<'a>(known: &'a Models, route: &str) -> Option<&'a ModelChoice> {
    known.all().find(|choice| label(choice).eq_ignore_ascii_case(route))
}

/// The model that sits for a default one: itself, else the newest of its line, else the one its agent starts on, else
/// the first. `None` when the agent names none, as `default` says nothing of what would sit.
fn taker<'a>(model: &str, listed: &'a [Model]) -> Option<&'a str> {
    let is_named = |known: &&Model| !["default", "auto"].iter().any(|bare| known.id.eq_ignore_ascii_case(bare));
    let named: Vec<_> = listed.iter().filter(is_named).collect();
    let current: Vec<_> = named.iter().copied().filter(|known| !known.legacy).collect();
    let of = |models: &[&'a Model]| {
        let same = models.iter().find(|known| known.id.eq_ignore_ascii_case(model)).map(|known| &*known.id);
        same.or_else(|| models::newest(models.iter().copied(), |id| line(id) == line(model)))
    };
    let start = named.iter().find(|known| known.default).or(current.first());
    of(&current).or_else(|| of(&named)).or(start.map(|known| &*known.id))
}

/// The name of a model without its version: `claude-opus-5-6` and `claude-opus-6` are of one line.
fn line(id: &str) -> String {
    let is_number =
        |word: &str| word.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    id.to_lowercase().split('-').filter(|word| !is_number(word)).collect::<Vec<_>>().join("-")
}

/// The route that a default member runs on, of what its agent lists now.
fn placed(view: &View, known: &Models, route: &str) -> Result<String> {
    let Some((id, model)) = route.split_once('/') else { return Ok(route.into()) };
    let Some(one) = known.all().find(|choice| choice.provider_id == id) else { return Ok(route.into()) };
    let listed = models::offered(view, &*view.app.providers.get(id)?, one.account_id)?.unwrap_or_default();
    Ok(taker(model, &listed).map_or(route.into(), |model| format!("{id}/{model}")))
}

/// Why no model has this name.
fn missing(known: &Models, route: &str) -> String {
    let Some((provider, _)) = route.split_once('/') else {
        return format!("{route} is not a provider/model of boite delegate models");
    };
    if let Some(away) = known.unavailable.iter().find(|away| away.provider_id == provider) {
        return format!("{provider}: {}", away.reason);
    }
    let own: Vec<_> = known.choices.iter().filter(|choice| choice.provider_id == provider).map(label).collect();
    if own.is_empty() {
        return format!("{provider}: not installed");
    }
    format!("{provider} does not offer {route}; it has {}", own.join(", "))
}

/// The strongest level of a model that is not above the one asked, if they can be compared.
fn nearest(levels: &[String], asked: &str) -> Option<String> {
    let strength = |level: &str| EFFORTS.iter().position(|known| *known == level);
    let limit = strength(asked)?;
    let below = levels.iter().filter_map(|level| Some((strength(level).filter(|at| *at <= limit)?, level)));
    below.max_by_key(|(at, _)| *at).map(|(_, level)| level.clone())
}

async fn seats(app: &'static App, parent: &Thread, asked: &Asked) -> Result<Seats> {
    let has_all = |known: &Models| asked.models.iter().all(|name| find(known, split(known, name).0).is_some());
    let known = team::known(app, parent, has_all).await?;
    let (mut members, mut warnings) = (Vec::<(Member, Ready)>::new(), vec![]);
    for at in 0..asked.models.len() {
        let (member, wanted) = seat(app, &known, asked, at, &mut warnings)?;
        let route = |member: &Member| (member.provider_id.clone(), member.model.clone(), member.effort.clone());
        if let Some(other) = members.iter().position(|(other, _)| route(other) == route(&member)) {
            let level = member.effort.map(|effort| format!(" at {effort}")).unwrap_or_default();
            return Err(Error::Invalid(format!(
                "{}: {}/{}{level} is already models[{other}]; the same model sits twice only at two efforts",
                asked.what(at),
                member.provider_id,
                member.model
            )));
        }
        let ready = team::prepare(app, parent, wanted).await;
        members.push((member, ready.map_err(|error| asked.never(at, &error.problem().message))?));
    }
    let names = words::names(&members.iter().map(|(member, _)| member.name.clone()).collect::<Vec<_>>());
    for (((member, _), name), handle) in members.iter_mut().zip(&names).zip(words::handles(&names)) {
        (member.name, member.handle) = (name.clone(), handle);
        warnings.extend(warning(member));
    }
    Ok(Seats { members, warnings })
}

/// The member that was asked for at this place, and what its conversation needs.
fn seat(
    app: &'static App,
    known: &Models,
    asked: &Asked,
    at: usize,
    warnings: &mut Vec<String>,
) -> Result<(Member, Wanted)> {
    let (route, mut own) = split(known, &asked.models[at]);
    let (mut seat, mut shared) = (route.to_string(), asked.effort.as_deref());
    if !asked.named {
        seat = app.read(|view| placed(view, known, route))?;
        // Nobody asked for the level of a default one: it goes as far as the model that sits.
        shared = own.take().or(shared);
    }
    let choice = find(known, &seat).ok_or_else(|| asked.never(at, &missing(known, route)))?;
    if !seat.eq_ignore_ascii_case(route) {
        warnings.push(format!("{route} is not offered here, so {} takes its seat.", choice.name));
    }
    let effort = effort(choice, own, shared, warnings)
        .map_err(|why| Error::Invalid(format!("{}: {why}. Nothing was started.", asked.what(at))))?;
    let provider = app.providers.get(&choice.provider_id)?;
    let (read_only, mode) = match (provider.can("planMode"), provider.can("approvals")) {
        (true, _) => (ReadOnly::Native, PermissionMode::Plan),
        (false, true) => (ReadOnly::Approvals, PermissionMode::Default),
        (false, false) => (ReadOnly::None, PermissionMode::Default),
    };
    let wanted = Wanted {
        model: Some(label(choice)),
        effort: effort.clone().filter(|_| !choice.efforts.is_empty()),
        mode: Some(mode),
        ..Wanted::default()
    };
    let member = Member {
        id: format!("p{}", at + 1),
        name: choice.name.clone(),
        handle: String::new(),
        provider_id: choice.provider_id.clone(),
        model: choice.model.clone(),
        effort,
        role: asked.roles[at].clone(),
        thread_id: None,
        read_only,
        absent: vec![],
        pending: false,
        scores: vec![],
    };
    Ok((member, wanted))
}

/// The level that a member runs at: its `own` exactly, or the one of all as far as its model goes.
fn effort(
    choice: &ModelChoice,
    own: Option<&str>,
    shared: Option<&str>,
    warnings: &mut Vec<String>,
) -> std::result::Result<Option<String>, String> {
    let levels = &choice.efforts;
    if let Some(own) = own {
        return match levels.iter().any(|level| level == own) {
            true => Ok(Some(own.into())),
            false if levels.is_empty() => {
                Err(format!("{} takes no effort level; name it without :{own}", label(choice)))
            }
            false => Err(format!("{} has no {own} effort; its levels are {}", label(choice), levels.join(", "))),
        };
    }
    let asked = shared.unwrap_or(EFFORT);
    if levels.iter().any(|level| level == asked) {
        return Ok(Some(asked.into()));
    }
    let level = nearest(levels, asked).or_else(|| choice.default_effort.clone());
    if !levels.is_empty() || shared.is_some() {
        let at = level.as_deref().unwrap_or("its default");
        warnings.push(format!("{} has no {asked} effort, so it runs at {at}.", choice.name));
    }
    Ok(level)
}

/// What keeps a member read-only, when that is less than a mode of its own.
fn warning(member: &Member) -> Option<String> {
    let name = &member.name;
    match member.read_only {
        ReadOnly::Native if member.provider_id.starts_with("opencode") => Some(format!(
            "{name} runs in OpenCode's plan mode, which refuses edits and allows commands: only its instructions keep \
             those read-only."
        )),
        ReadOnly::Native => None,
        ReadOnly::Approvals => Some(format!("{name} has no read-only mode: Boite refuses every permission it asks.")),
        ReadOnly::None => Some(format!("{name} has no read-only mode and asks no permission: it could change files.")),
    }
}

/// The council, its salon and its members, and their first round, in one change.
fn open(tx: &mut Tx, parent: &Thread, asked: Asked, seats: Seats) -> Result<Council> {
    let (id, now) = (CouncilId::new(), tx.now);
    let account = tx.get::<Account>(parent.account_id)?;
    let salon = Thread {
        parent_thread_id: Some(parent.id),
        council_id: Some(id),
        title: format!("Council · {}", topic(&asked.request, 100)),
        title_source: TitleSource::User,
        model: parent.model.clone(),
        effort: parent.effort.clone(),
        permission_mode: PermissionMode::Plan,
        incognito_parent: parent.incognito,
        ..threads::blank(now, &account, parent.cwd.clone())
    };
    threads::open_new(tx, &salon)?;
    let mut members = vec![];
    for (member, ready) in seats.members {
        let title = topic(&format!("Council · {} · {}", member.name, topic(&asked.request, 60)), 120);
        let child = team::born(tx, parent, ready, title, asked.request.clone(), For::Council(id))?;
        members.push(Member { thread_id: Some(child.id), ..member });
    }
    card(tx, parent, id, &asked.request)?;
    let mut council = Council {
        id,
        request: asked.request,
        parent_thread_id: parent.id,
        salon_thread_id: salon.id,
        round: 0,
        rounds_done: 0,
        status: Status::Running,
        members,
        timeout_minutes: asked.minutes,
        note: None,
        delivered: false,
        round_deadline: None,
        warnings: seats.warnings,
        created_at: now,
        updated_at: now,
        finished_at: None,
        version: 0,
    };
    let acts = advance::begin(&mut council, now);
    perform(tx, &mut council, acts, None)
}

/// Shows a council where it was started.
fn card(tx: &mut Tx, parent: &Thread, council_id: CouncilId, request: &str) -> Result<()> {
    let Some(turn) = turns::shown_last(tx, parent.id)? else { return Ok(()) };
    let (id, role, state) = (MessageId::new(), Role::Assistant, MessageState::Complete);
    let head = Head { id, thread_id: parent.id, turn_id: turn.id, role, state, created_at: tx.now };
    messages::publish(tx, head, &[Part::Council { council_id, topic: topic(request, 300) }]).map(drop)
}

#[cfg(test)]
mod tests {
    use super::{effort, missing, split, taker};
    use api::{
        AccountId,
        providers::Model,
        team::{ModelChoice, Models, Unavailable},
    };

    fn choice(provider: &str, model: &str, efforts: &str) -> ModelChoice {
        ModelChoice {
            provider_id: provider.into(),
            provider_name: provider.into(),
            account_id: AccountId::new(),
            model: model.into(),
            name: model.into(),
            efforts: efforts.split_whitespace().map(String::from).collect(),
            default_effort: None,
            speeds: vec![],
            current: false,
        }
    }

    #[test]
    fn a_member_is_the_very_model_that_was_asked_for() {
        let choices = vec![choice("claude", "opus", ""), choice("codex", "gpt", ""), choice("codex", "gpt:free", "")];
        let unavailable = vec![Unavailable { provider_id: "muse".into(), reason: "no logged-in account".into() }];
        let known = Models { any_model: true, choices, older: vec![], unavailable };
        for (asked, expected) in [
            ("claude/opus", ("claude/opus", None)),
            ("claude/opus:max", ("claude/opus", Some("max"))),
            // A colon may be in the name of a model.
            ("codex/gpt:free", ("codex/gpt:free", None)),
            ("codex/gpt:free:low", ("codex/gpt:free", Some("low"))),
        ] {
            assert_eq!(split(&known, asked), expected, "{asked}");
        }
        for (asked, expected) in [
            ("claude/opu", "claude does not offer claude/opu; it has claude/opus"),
            ("muse/one", "muse: no logged-in account"),
            ("grok/one", "grok: not installed"),
            ("opus", "opus is not a provider/model of boite delegate models"),
        ] {
            assert_eq!(missing(&known, asked), expected);
        }
    }

    #[test]
    fn a_default_member_leaves_its_place_to_the_newest_of_its_line() {
        // An older one has a `-` before its name, and the one its agent starts on a `*`.
        for (listed, expected) in [
            ("claude-opus-9 claude-opus-5-6", Some("claude-opus-5-6")),
            ("claude-opus-5-5 claude-opus-9 claude-opus-10[1m] claude-sonnet-11", Some("claude-opus-9")),
            ("-claude-opus-5-6 claude-opus-9", Some("claude-opus-9")),
            ("-claude-opus-5-6 claude-sonnet-9", Some("claude-opus-5-6")),
            ("claude-haiku-9 *claude-sonnet-9", Some("claude-sonnet-9")),
            ("-claude-haiku-4 claude-sonnet-9", Some("claude-sonnet-9")),
            ("*default auto", None),
            ("", None),
        ] {
            let model = |word: &str| Model {
                id: word.trim_start_matches(['-', '*']).into(),
                legacy: word.starts_with('-'),
                default: word.starts_with('*'),
                ..Model::default()
            };
            let models: Vec<_> = listed.split_whitespace().map(model).collect();
            assert_eq!(taker("claude-opus-5-6", &models), expected, "{listed}");
        }
        let one = |id: &str| [Model { id: id.into(), ..Model::default() }];
        assert_eq!(taker("gemini-4-neon", &one("Gemini-4-Neon")), Some("Gemini-4-Neon"));
    }

    #[test]
    fn an_effort_is_its_own_or_as_much_of_the_one_of_all_as_there_is() {
        for (levels, own, shared, expected, warns) in [
            ("low high max", Some("max"), None, Ok(Some("max")), false),
            ("low high", Some("max"), None, Err("e/m has no max effort; its levels are low, high"), false),
            ("", Some("max"), None, Err("e/m takes no effort level; name it without :max"), false),
            ("low high max", None, None, Ok(Some("high")), true),
            ("low high xhigh", None, None, Ok(Some("xhigh")), false),
            ("fast", None, Some("high"), Ok(None), true),
            // Nobody asked for one, and there is none to have.
            ("", None, None, Ok(None), false),
            ("", None, Some("high"), Ok(None), true),
        ] {
            let mut warnings = vec![];
            let found = effort(&choice("e", "m", levels), own, shared, &mut warnings);
            assert_eq!(found.as_ref().map(Option::as_deref).map_err(String::as_str), expected, "{levels} {own:?}");
            assert_eq!(!warnings.is_empty(), warns, "{levels} {warnings:?}");
        }
    }
}
