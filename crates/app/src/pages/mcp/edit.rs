//! The form of a server: a new one, one that is there, or one that many have, which asks only what is left to fill in.

use super::{
    ADD_CUSTOM, GONE,
    entry::{self, Entry, typed},
    told,
};
use crate::{
    app::Order,
    form::{Field, Form, button, button_wide},
    sheet::Look,
    texts::{ADD_VARIABLE, ALL_PROJECTS, ARGS, ARGS_HINT, CANCEL, COMMAND, EDIT_ONE, FILL_IN, PLAIN_LINK, SAVE, Text},
    words::Words,
};
use api::{
    ProjectId,
    core::Overheard,
    mcp::{self, Listed, OAuth, Preset, Save, SaveParams, Scope, Server, Target, Transport, Values, Way},
};

const ADD_ONE: Text = Text("Add {}", "Ajouter {}");
const NAME: Text = Text("Server name", "Nom du serveur");
const TRANSPORT: Text = Text("Transport", "Transport");
const URL: Text = Text("Server URL", "URL du serveur");
const ENV: Text = Text("Environment variables", "Variables d'environnement");
const HEADERS: Text = Text("HTTP headers", "En-têtes HTTP");
const ADD_HEADER: Text = Text("Add header", "Ajouter un en-tête");
const WHERE: Text = Text("Available in", "Disponible dans");
const CHOSEN: Text = Text("Selected projects", "Projets sélectionnés");
const NO_PROJECT: Text = Text(
    "Open a project on this machine to select it here.",
    "Ouvrez un projet sur cette machine pour le sélectionner ici.",
);
const MORE: Text = Text("Connection settings", "Réglages de connexion");
const SIGNS_IN: Text = Text("Sign in with OAuth", "Se connecter avec OAuth");
const SIGNS_IN_HINT: Text = Text(
    "Boite opens the server's sign-in page and keeps the token itself. You add no Authorization header.",
    "Boite ouvre la page de connexion du serveur et garde le jeton lui-même. Vous n'ajoutez aucun en-tête Authorization.",
);
const MOVED: Text = Text(
    "Saving clears the previous address's secret headers. Enter the credentials for the new address.",
    "L'enregistrement efface les en-têtes secrets de l'ancienne adresse. Saisissez ceux de la nouvelle adresse.",
);
const NO_ADDRESS: Text = Text(
    "{} must be a full address, such as https://example.com/mcp.",
    "{} doit être une adresse complète, comme https://example.com/mcp.",
);

#[derive(Default)]
pub struct Edit {
    id: Option<String>,
    /// What is left to fill in, until the person asks for all of it.
    preset: Option<Preset>,
    name: String,
    is_http: bool,
    command: String,
    args: String,
    url: String,
    oauth: Option<OAuth>,
    /// What each field of the preset adds to the arguments.
    added: String,
    env: Vec<Entry>,
    headers: Vec<Entry>,
    /// The projects that have it, or all of them.
    projects: Option<Vec<ProjectId>>,
    /// Why it was not sent.
    refused: Option<String>,
    /// The secrets that the core has, of the variables and of the headers.
    saved: (Vec<String>, Vec<String>),
    /// Where those of the headers go.
    before: String,
    pub sent: bool,
}

impl Edit {
    pub fn of(server: &Server) -> Self {
        let entries = |shown: &Values, secret: &[String]| {
            let shown = shown.iter().map(|(key, value)| Entry { value: value.clone(), ..Entry::shown(key) });
            let secret = secret.iter().map(|key| Entry { secret: true, saved: Some(key.clone()), ..Entry::shown(key) });
            shown.chain(secret).collect()
        };
        let mut edit = Self { id: Some(server.id.clone()), name: server.name.clone(), ..Self::default() };
        edit.reach(&server.way);
        edit.env = entries(&server.env, &server.secret_env_keys);
        edit.headers = entries(&server.headers, &server.secret_header_keys);
        edit.saved = (server.secret_env_keys.clone(), server.secret_header_keys.clone());
        edit.before = edit.url.clone();
        edit.projects = (server.scope == Scope::Projects).then(|| server.project_ids.clone());
        edit
    }

    /// Under a name that no other server has.
    pub fn from(preset: &Preset, all: &Listed) -> Self {
        let is_free = |name: &String| all.servers.iter().all(|server| server.name != *name);
        let mut names = (1..).map(|nth| if nth == 1 { preset.name.clone() } else { format!("{} {nth}", preset.name) });
        let mut edit = Self { name: names.find(is_free).unwrap_or_default(), ..Self::default() };
        edit.reach(&preset.way);
        for field in &preset.fields {
            let entry = Entry { secret: true, prefix: field.prefix.clone(), ..Entry::shown(&field.key) };
            match field.target {
                Target::Arg => {}
                Target::Env => edit.env.push(entry),
                Target::Header => edit.headers.push(entry),
            }
        }
        edit.preset = Some(preset.clone());
        edit
    }

    fn reach(&mut self, way: &Way) {
        match way.clone() {
            Way::Stdio { command, args } => (self.command, self.args) = (command, args.join("\n")),
            Way::Http { url, oauth } => (self.is_http, self.url, self.oauth) = (true, url, oauth),
        }
    }

    pub const fn is_new(&self) -> bool {
        self.id.is_none()
    }

    /// Draws it. Says whether the person is done with it.
    pub fn show(&mut self, form: &mut Form, all: &Listed) -> bool {
        let words = form.view.set.words;
        let title = match (&self.id, &self.preset) {
            (Some(_), _) => words.fill(EDIT_ONE, &self.name),
            (None, Some(_)) => words.fill(ADD_ONE, &self.name),
            (None, None) => words.say(ADD_CUSTOM).into(),
        };
        let mut done = false;
        form.card(&title, |form| {
            match self.preset.clone() {
                Some(preset) => self.asked(form, &preset),
                None => self.whole(form),
            }
            self.scope(form);
            done = self.end(form, all);
        });
        done
    }

    /// What a server that many have asks for.
    fn asked(&mut self, form: &mut Form, preset: &Preset) {
        let (words, muted) = (form.view.set.words, form.view.set.theme.muted);
        if let Some(needs) = told::needs(words, preset) {
            form.note(&needs, muted);
        }
        for field in &preset.fields {
            let name = told::field(words, preset, field);
            let hint = field.prefix.as_ref().map(|prefix| told::pasted(words, prefix)).unwrap_or_default();
            let all = if field.target == Target::Env { &mut self.env } else { &mut self.headers };
            let look = Field { wide: 380.0, hint: &hint, ..Field::default() };
            match all.iter_mut().find(|entry| entry.key == field.key) {
                Some(entry) if field.target != Target::Arg => {
                    typed(form, name, "", &mut entry.value, Field { secret: true, ..look });
                }
                _ => typed(form, name, "", &mut self.added, look),
            }
        }
        if form.button("", "", words.say(MORE), Look::Bare) {
            let added = std::mem::take(&mut self.added);
            self.args =
                [&*self.args, &*added].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n");
            self.preset = None;
            form.written.clear();
        }
    }

    fn whole(&mut self, form: &mut Form) {
        let words = form.view.set.words;
        let wide = Field { wide: 420.0, ..Field::default() };
        typed(form, words.say(NAME), "", &mut self.name, wide);
        let ways = [(false, "stdio".to_string()), (true, "HTTP".to_string())];
        self.is_http = form.pick(words.say(TRANSPORT), "", &ways, self.is_http).unwrap_or(self.is_http);
        if self.is_http {
            typed(form, words.say(URL), "", &mut self.url, Field { hint: "https://", ..wide });
            if !self.saved.1.is_empty() && origin(&self.url) != origin(&self.before) {
                form.note(words.say(MOVED), form.view.set.theme.danger);
            }
            if form.switch(words.say(SIGNS_IN), words.say(SIGNS_IN_HINT), self.oauth.is_some()) {
                self.oauth = if self.oauth.is_some() { None } else { Some(OAuth::default()) };
            }
        } else {
            typed(form, words.say(COMMAND), "", &mut self.command, wide);
            let args = form.prose(words.say(ARGS), "", &self.args, words.say(ARGS_HINT));
            if let Some(args) = args.or_else(|| form.held(words.say(ARGS)).map(Into::into)) {
                self.args = args;
            }
        }
        let (title, more) = if self.is_http { (HEADERS, ADD_HEADER) } else { (ENV, ADD_VARIABLE) };
        if form.button(words.say(title), "", words.say(more), Look::Outline) {
            self.entries().push(Entry::default());
        }
        let mut out = None;
        for (nth, entry) in self.entries().iter_mut().enumerate() {
            if entry.show(form, nth) {
                out = Some(nth);
            }
        }
        if let Some(nth) = out {
            self.entries().remove(nth);
            // The fields are named by their place.
            form.written.clear();
        }
    }

    fn entries(&mut self) -> &mut Vec<Entry> {
        if self.is_http { &mut self.headers } else { &mut self.env }
    }

    /// The projects that have it.
    fn scope(&mut self, form: &mut Form) {
        let (words, store) = (form.view.set.words, form.view.store);
        let ways = [(true, words.say(ALL_PROJECTS).to_string()), (false, words.say(CHOSEN).to_string())];
        if let Some(everywhere) = form.pick(words.say(WHERE), "", &ways, self.projects.is_none()) {
            self.projects = (!everywhere).then(Vec::new);
        }
        let Some(chosen) = &mut self.projects else {
            return;
        };
        if store.projects.is_empty() {
            form.note(words.say(NO_PROJECT), form.view.set.theme.muted);
        }
        let known = store.projects.iter().map(|project| (project.id, &*project.name));
        let gone: Vec<_> = chosen.iter().filter(|id| store.project(**id).is_none()).copied().collect();
        for (id, name) in known.chain(gone.into_iter().map(|id| (id, words.say(GONE)))) {
            let on = chosen.contains(&id);
            let mut flips = false;
            form.part(id, true, |form| flips = form.switch(name, "", on));
            match (flips, on) {
                (true, true) => chosen.retain(|one| *one != id),
                (true, false) => chosen.push(id),
                (false, _) => {}
            }
        }
    }

    /// Why it cannot be saved, and the two buttons.
    fn end(&mut self, form: &mut Form, all: &Listed) -> bool {
        let (set, words) = (form.view.set, form.view.set.words);
        let has_secret = self.env.iter().chain(&self.headers).any(|entry| entry.secret);
        // An older core only says whether nobody can read it, and takes a credential only then.
        let link = form.view.store.link.unwrap_or(if all.encrypted { Overheard::Never } else { Overheard::Anywhere });
        if has_secret {
            form.overheard(Some(link), true);
        }
        let refused = form.view.store.facts.of::<Save>().and_then(Result::err).filter(|_| self.sent);
        if let Some(problem) = refused.or(self.refused.as_deref()) {
            form.note(problem, set.theme.danger);
        }
        let sizes = [button_wide(set, words.say(CANCEL)), button_wide(set, words.say(SAVE))];
        let place = form.line("", "", sizes[0] + sizes[1] + 8.0);
        let (cancel, save) = place.split_left_right_at_x(place.left() + sizes[0]);
        let is_done = button(form.ui, set, cancel, ("", words.say(CANCEL)), Look::Outline);
        if button(form.ui, set, save.with_min_x(save.left() + 8.0), ("", words.say(SAVE)), Look::Primary) {
            let tells = |params: &SaveParams| {
                params.secret_env.values().chain(params.secret_headers.values()).any(Option::is_some)
            };
            match self.params(words) {
                Ok(params) if link == Overheard::Anywhere && tells(&params) => {
                    (self.refused, self.sent) = (Some(words.say(PLAIN_LINK).into()), false);
                }
                Ok(params) => {
                    (self.refused, self.sent) = (None, true);
                    form.orders.push(Order::Unlearn(|facts| facts.forget::<Save>()));
                    form.orders.push(Order::learn::<Save>(params));
                }
                Err(problem) => (self.refused, self.sent) = (Some(problem), false),
            }
        }
        is_done
    }

    /// What the core is asked to keep, or what is missing.
    fn params(&self, words: &Words) -> Result<SaveParams, String> {
        if let Some(name) = self.lacks(words) {
            return Err(words.fill(FILL_IN, name));
        }
        let (is_http, url) = (self.is_http, self.url.trim());
        if is_http && !url.starts_with("http://") && !url.starts_with("https://") {
            return Err(words.fill(NO_ADDRESS, words.say(URL)));
        }
        let args = self.args.lines().chain(self.added.lines()).filter(|line| !line.trim().is_empty());
        let (env, headers): (&[_], &[_]) = if self.is_http { (&[], &self.headers) } else { (&self.env, &[]) };
        let (env, secret_env) = entry::values(env, &self.saved.0, !cfg!(windows)).map_err(|why| words.say(why))?;
        let (headers, secret_headers) = entry::values(headers, &self.saved.1, false).map_err(|why| words.say(why))?;
        Ok(SaveParams {
            id: self.id.clone(),
            name: self.name.trim().into(),
            transport: if is_http { Transport::Http } else { Transport::Stdio },
            command: (!is_http).then(|| self.command.trim().into()),
            args: (!is_http).then(|| args.map(Into::into).collect()),
            url: is_http.then(|| url.into()),
            oauth: self.oauth.clone().filter(|_| is_http),
            // One that is there stays as it is.
            enabled: self.id.is_none().then_some(true),
            scope: if self.projects.is_some() { Scope::Projects } else { Scope::Global },
            project_ids: self.projects.iter().flatten().map(ToString::to_string).collect(),
            env,
            headers,
            secret_env,
            secret_headers,
        })
    }

    /// The first field that is empty and may not be.
    fn lacks(&self, words: &Words) -> Option<&'static str> {
        if self.name.trim().is_empty() {
            return Some(words.say(NAME));
        }
        if !self.is_http && self.command.trim().is_empty() {
            return Some(words.say(COMMAND));
        }
        let entries = if self.is_http { &self.headers } else { &self.env };
        if entries.iter().any(|entry| entry.key.trim().is_empty() && !entry.value.is_empty()) {
            return Some(words.say(entry::KEY));
        }
        let preset = self.preset.as_ref()?;
        let is_empty = |field: &mcp::Field| match field.target {
            Target::Arg => self.added.trim().is_empty(),
            Target::Env => self.env.iter().any(|one| one.key == field.key && one.value.trim().is_empty()),
            Target::Header => self.headers.iter().any(|one| one.key == field.key && one.value.trim().is_empty()),
        };
        let field = preset.fields.iter().find(|field| field.required && is_empty(field))?;
        Some(told::field(words, preset, field))
    }
}

/// The machine of an address.
fn origin(url: &str) -> Vec<&str> {
    url.trim().split('/').take(3).collect()
}
