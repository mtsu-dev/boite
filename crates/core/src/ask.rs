//! One question to a model, apart from any conversation: a title, an answer beside the work.
//!
//! The agent's own program answers, in an empty folder, with no tool, nothing of what the person set up, and nothing
//! kept. It ends with the answer, or as soon as nobody waits for one.

use crate::{
    App, accounts, agent, attachments,
    errand::{Errand, Said, patience},
    error::{Error, Result, refuse},
    gateway,
    turns::session::look::look,
};
use agents::{Codec, Command, Env, Event, Launch, Out, Outcome, Prompt, Protocol, Session};
use api::{AccountId, accounts::Account};
use host::Spec;
use std::{collections::VecDeque, fs, mem::take, time::Duration};
use tokio::time::timeout;

pub struct Question {
    pub account: AccountId,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub prompt: Prompt,
    pub limit: Duration,
}

/// How long Claude Code has to end by itself once it said what it was asked for.
const GOODBYE: Duration = Duration::from_secs(30);

/// The text of the answer, or in a sentence why there is none.
pub async fn ask(app: &'static App, asked: Question) -> Result<String> {
    let Question { account, model, effort, mut prompt, limit } = asked;
    let account = app.read(|view| view.get::<Account>(account))?;
    let provider = app.providers.get(&account.provider_id)?;
    if !provider.runnable()?.0.answers_bare() {
        refuse!(
            { "says": "ask-apart", "name": provider.name },
            "{} cannot answer a question apart from a conversation.",
            provider.name
        );
    }
    if provider.protocol == Some(Protocol::Dsh) {
        return gateway::dsh::ask(app, &provider, Question { account: account.id, model, effort, prompt, limit }).await;
    }
    let mut wanted = Session { model, effort, bare: true, ..Session::default() };
    let answer = async {
        loop {
            let mut agent = Apart::start(app, &account, wanted.clone())?;
            attachments::load(&mut prompt, agent.codec.widest())?;
            // An answer that nobody waits for any more is not worth its price.
            agent.agent.may_finish(None);
            agent.tell(Command::Prompt(prompt.clone()));
            match agent.answer().await {
                Err(why) if agent.lacks_model(&why) => {
                    (wanted.model, wanted.instead) = (None, Some(why.problem().message));
                }
                answer => return answer,
            }
        }
    };
    match timeout(limit, answer).await {
        Ok(answer) => answer,
        Err(_) => {
            let (name, seconds) = (&provider.name, limit.as_secs());
            refuse!(
                { "says": "ask-late", "name": name, "seconds": seconds },
                "{name} did not answer within {seconds} s."
            )
        }
    }
}

/// Starts the agent of an account, where nothing was said to it yet.
pub fn start(app: &'static App, account: &Account, wanted: Session) -> Result<(Protocol, Session, Errand)> {
    launch(app, account, outfit(app, account, wanted)?)
}

fn outfit(app: &'static App, account: &Account, wanted: Session) -> Result<(Protocol, Session, Env)> {
    // An agent looks at the project it starts in: this one has nothing to look at.
    let folder = app.dir.join("empty");
    fs::create_dir_all(&folder)?;
    let session = Session { cwd: folder.to_string_lossy().into_owned(), ..wanted };
    // A change, although it writes nothing in the journal: two accounts can share the files this prepares.
    app.write(|tx| accounts::outfit(app, tx, account, session))
}

/// The same with what was made ready for it.
fn launch(
    app: &'static App,
    account: &Account,
    (protocol, session, own): (Protocol, Session, Env),
) -> Result<(Protocol, Session, Errand)> {
    let Launch { program, args, env, .. } = protocol.launch(&session);
    let scratch = accounts::scratch(&session.quirks, session.home.as_deref());
    let env = [env, own].concat();
    let program = agent::on_host(app, program);
    let spec = Spec { program, args, env, cwd: session.cwd.clone(), scratch, ..Spec::default() };
    let mut errand = Errand::with(app, account.id, spec)?;
    // It renews a login as it starts, and may have answered before that is done.
    errand.may_finish((protocol == Protocol::Claude).then(|| patience(GOODBYE)));
    Ok((protocol, session, errand))
}

/// An agent of the protocol that signed somebody in, and what it answered when it was greeted.
pub type SignedIn = (Errand, String);

/// An agent the core speaks to for itself. It ends when this is dropped.
pub struct Apart {
    agent: Errand,
    protocol: Protocol,
    session: Session,
    codec: Box<dyn Codec>,
    out: Out,
    said: VecDeque<Event>,
    /// Its name, and the last thing it said on its error stream.
    name: String,
    complaint: String,
}

impl Apart {
    pub fn start(app: &'static App, account: &Account, wanted: Session) -> Result<Self> {
        let name = app.providers.get(&account.provider_id)?.name.clone();
        Ok(Self::with(name, start(app, account, wanted)?))
    }

    /// One in the folder, and with the rest, of a conversation.
    pub fn ready(app: &'static App, account: &Account, ready: (Protocol, Session, Env)) -> Result<Self> {
        let name = app.providers.get(&account.provider_id)?.name.clone();
        Ok(Self::with(name, launch(app, account, ready)?))
    }

    /// One that already runs. It was greeted there as it would be here.
    pub fn signed_in(app: &'static App, account: &Account, wanted: Session, (agent, hello): SignedIn) -> Result<Self> {
        let name = app.providers.get(&account.provider_id)?.name.clone();
        let (protocol, session, _) = outfit(app, account, wanted)?;
        let mut apart = Self::with(name, (protocol, session, agent));
        apart.out = Out::default();
        apart.codec.line(&hello, &mut apart.out);
        Ok(apart)
    }

    fn with(name: String, (protocol, session, agent): (Protocol, Session, Errand)) -> Self {
        let mut out = Out::default();
        let codec = protocol.open(&session, &mut out);
        Self { agent, protocol, session, codec, out, said: VecDeque::new(), name, complaint: String::new() }
    }

    pub fn tell(&mut self, command: Command) {
        self.codec.command(command, &mut self.out);
    }

    /// Lets it go, and waits until nothing of it writes any more. Gives what nobody heard of it.
    pub async fn over(mut self) -> VecDeque<Event> {
        for said in self.agent.over().await {
            if let Said::Line(line) = said {
                self.codec.line(&line, &mut self.out);
            }
        }
        self.said.extend(self.out.events);
        self.said
    }

    fn lacks_model(&self, why: &Error) -> bool {
        self.protocol.lacks_model(&self.session, &why.problem().message)
    }

    pub async fn next(&mut self) -> Result<Event> {
        loop {
            self.agent.write(take(&mut self.out.stdin));
            self.said.extend(self.out.events.drain(..));
            if let Some(event) = self.said.pop_front() {
                return Ok(event);
            }
            if let Some(wanted) = self.codec.looks() {
                self.codec.seen(look(self.session.home.as_deref(), &wanted), &mut self.out);
                continue;
            }
            let (wait, awaited) = (self.codec.waits(), self.codec.unanswered());
            let limit = awaited.as_ref().map_or(Duration::MAX, |(_, limit)| *limit);
            let said = match timeout(limit.min(wait.unwrap_or(Duration::MAX)), self.agent.next()).await {
                Ok(said) => said,
                Err(_) if wait.is_some_and(|wait| wait <= limit) => {
                    self.codec.woken(&mut self.out);
                    continue;
                }
                Err(_) if self.codec.late(&mut self.out) => continue,
                Err(_) => refuse!("{}.", awaited.map(|(what, _)| what).unwrap_or_default()),
            };
            match said {
                Said::Line(line) => self.codec.line(&line, &mut self.out),
                Said::Complaint(line) => self.complaint = line,
                Said::Ended { code: Some(code) } if !self.complaint.is_empty() => {
                    refuse!("{} exited with code {code}: {}", self.name, self.complaint)
                }
                Said::Ended { .. } => refuse!("{} ended before it answered. {}", self.name, self.complaint),
            }
        }
    }

    async fn answer(&mut self) -> Result<String> {
        let mut answer = String::new();
        loop {
            match self.next().await? {
                Event::Text(text) => answer += &text,
                Event::Ask(_) => {
                    refuse!(
                        { "says": "ask-acted", "name": self.name },
                        "{} wanted to act rather than answer.",
                        self.name
                    )
                }
                Event::Done(Outcome::Done) => return Ok(answer),
                Event::Done(Outcome::Stopped) => {
                    refuse!({ "says": "ask-stopped", "name": self.name }, "{} stopped before it answered.", self.name)
                }
                Event::Done(Outcome::Failed { message, .. }) => refuse!("{message}"),
                _ => {}
            }
        }
    }
}
