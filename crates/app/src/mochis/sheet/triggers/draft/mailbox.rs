//! The mailbox in the form of a trigger: its sign-in, the client of Google that a person made for Boite, which of its
//! mails count, and the model that reads each first.

use crate::{
    app::Order,
    facts::Mark,
    form::{Field, Form, button, button_wide, sure_button, sure_wide},
    mochis::{
        Here,
        sheet::{
            beside,
            triggers::mail::{self, Going},
        },
    },
    pages::{mcp::typed, policy::lock},
    sheet::Look,
    texts::{CANCEL, COPY, DISCONNECT, RETRY, SIGN_IN_PAGE, Text},
};
use api::{
    ById, MailboxId, TriggerId,
    core::Overheard,
    mails::{Access, Disconnect, DisconnectParams, Filter, Mailbox, Models, ModelsKnown, ModelsParams, Pasted, Sorter},
    mcp::{self, SignIn, SignInState},
    policy::Rule,
    triggers::Source,
};

pub const SAVE_WAITS: Text = Text(
    "Connect the mailbox first: Save waits for it.",
    "Connectez d'abord la boîte mail\u{a0}: Enregistrer l'attend.",
);
const MAILBOX: Text = Text("Mailbox", "Boîte");
const STOPS: Text = Text(
    "Its Mail triggers stop waking the mochi until you connect it again. The Gmail connector stays signed in, in MCP Servers.",
    "Les déclencheurs Mail de cette boîte ne réveilleront plus le mochi tant que vous ne l'aurez pas reconnectée. Le connecteur Gmail reste connecté dans Serveurs MCP.",
);
const SIGN_IN: Text = Text(
    "Read through the Gmail server in Settings > MCP Servers, read-only: no sending, deleting or labels. You sign in on Google's page; the mochi never sees your password.",
    "Boite lit les mails via le serveur Gmail de Réglages > Serveurs MCP, en lecture seule\u{a0}: pas d'envoi, de suppression ni de modification des libellés. Vous vous connectez sur la page de Google. Le mochi ne voit jamais votre mot de passe.",
);
const OPENED: Text =
    Text("Finish on Google's page, in your browser.", "Terminez sur la page de Google, dans votre navigateur.");
const CLIENT: Text = Text(
    "Boite ships no Google client of its own. Paste the Web application client you created in Google's console, or ask the mochi to set it all up. It is the same client as the Gmail server's in Connectors and Settings > MCP Servers: enter it once, in either place.",
    "Boite ne fournit pas de client Google. Collez le client OAuth de type «\u{a0}Application Web\u{a0}» créé dans la console Google, ou demandez au mochi de tout configurer. C'est le même client que celui du serveur Gmail dans Connecteurs et Réglages > Serveurs MCP\u{a0}: saisissez-le une fois, à l'un ou l'autre endroit.",
);
const REDIRECT: Text =
    Text("Authorized redirect URI to add to the client", "URI de redirection autorisé à ajouter au client");
const CLIENT_ID: Text = Text("Client ID", "ID client");
const CLIENT_SECRET: Text = Text("Client secret", "Code secret du client");
const WRONG_ID: Text = Text(
    "Enter the client ID Google shows: it ends in .apps.googleusercontent.com.",
    "Saisissez l'identifiant client affiché par Google\u{a0}: il se termine par .apps.googleusercontent.com.",
);
const WRONG_SECRET: Text = Text(
    "Enter the client secret Google shows with this client ID.",
    "Saisissez le code secret affiché par Google avec cet identifiant client.",
);
const FILTER: Text = Text("Which mails", "Quels mails");
const FILTER_HINT: Text = Text(
    "Gmail files most newsletters under Promotions; one it files elsewhere still comes, and a sort can set it aside.",
    "Gmail classe la plupart des newsletters dans l'onglet Promotions. Celles que Gmail classe ailleurs arrivent quand même. Le tri peut les écarter.",
);
const SORT: Text = Text("Sorting", "Tri");
const SORT_MODEL: Text = Text("Sorting model", "Modèle de tri");
const SORT_HINT: Text = Text(
    "One call per mail, with no tools, memory or projects: it only says whether the mail wakes the mochi. In doubt or on failure, the mail wakes it. Each sort counts in its daily budget.",
    "Un appel par mail, sans outil, mémoire ni projet\u{a0}: il dit seulement si le mail réveille le mochi. Dans le doute ou en cas d'échec, le mail le réveille. Chaque tri compte dans son budget du jour.",
);
const LISTING: Text = Text("Listing the models", "Chargement de la liste des modèles");
const NO_LIST: Text = Text("The models could not be listed.", "Impossible de charger la liste des modèles.");
const NO_MODEL: Text =
    Text("This mochi may run no model for a sort.", "Ce mochi ne peut utiliser aucun modèle pour trier.");

pub struct Mail {
    began: (Option<MailboxId>, Filter, Option<Sorter>),
    mailbox: Option<MailboxId>,
    filter: Filter,
    sorts: bool,
    sorter: Option<Sorter>,
    /// The list of the models, asked for once a model is to sort.
    models: Option<Mark>,
    /// Boite has no client for Google: the person enters theirs.
    pub asks_client: bool,
    client: (String, String),
    /// Why the core refused that client, or the sign-in.
    refused: Option<(String, (String, String))>,
}

impl Mail {
    pub const fn new() -> Self {
        Self {
            began: (None, Filter::NoBulk, None),
            mailbox: None,
            filter: Filter::NoBulk,
            sorts: false,
            sorter: None,
            models: None,
            asks_client: false,
            client: (String::new(), String::new()),
            refused: None,
        }
    }

    pub fn of(mailbox: MailboxId, filter: Filter, sorter: Option<Sorter>) -> Self {
        let began = (Some(mailbox), filter, sorter.clone());
        Self { began, mailbox: Some(mailbox), filter, sorts: sorter.is_some(), sorter, ..Self::new() }
    }

    pub fn is_written(&self) -> bool {
        let (mailbox, filter, sorter) = &self.began;
        let same = mailbox.is_none_or(|mailbox| self.mailbox == Some(mailbox)) && self.filter == *filter;
        !same || self.sorts != sorter.is_some() || self.sorts && self.sorter != *sorter || self.has_client()
    }

    fn has_client(&self) -> bool {
        !self.client.0.trim().is_empty() || !self.client.1.trim().is_empty()
    }

    /// The mailbox that was chosen, or the first that is read.
    pub fn chosen<'a>(&self, here: &Here<'a>) -> Option<&'a Mailbox> {
        let own = || here.known.mailboxes.iter().filter(|mailbox| mailbox.agent_id == here.profile.id);
        if let Some(chosen) = self.mailbox {
            return own().find(|mailbox| mailbox.id == chosen);
        }
        own().find(|mailbox| mailbox.status == Access::Connected).or_else(|| own().next())
    }

    pub fn source(&self, here: &Here) -> Option<Source> {
        let mailbox = self.chosen(here)?;
        // A client that was typed and not sent would be lost.
        if mailbox.status != Access::Connected && self.has_client() || self.sorts && self.sorter.is_none() {
            return None;
        }
        let triage = self.sorter.clone().filter(|_| self.sorts);
        Some(Source::Mail { mailbox_id: mailbox.id, filter: self.filter, triage })
    }

    pub fn linked(&mut self, mailbox: MailboxId) {
        self.mailbox = Some(mailbox);
        (self.asks_client, self.refused) = (false, None);
        self.client = <_>::default();
    }

    pub fn refused(&mut self, why: String) {
        // The first time only says that a client is needed.
        let first = why.starts_with("client") && !self.asks_client;
        self.asks_client |= why.starts_with("client");
        self.refused = (!first).then(|| (why, self.client.clone()));
    }

    pub fn forget(&mut self, form: &mut Form) {
        let words = form.view.set.words;
        [CLIENT_ID, CLIENT_SECRET].into_iter().for_each(|name| form.forget(words.say(name)));
    }

    pub fn show(&mut self, form: &mut Form, here: &Here, (of, going): (Option<TriggerId>, &mut Option<Going>)) {
        let (words, theme) = (form.view.set.words, form.view.set.theme);
        let mailbox = self.chosen(here);
        let server = mailbox.and_then(|mailbox| mailbox.server_id.as_ref());
        let sign = form.view.store.signs.iter().find(|sign| Some(&sign.id) == server);
        let pending = sign.filter(|sign| sign.state == SignInState::Pending && mail::is_down(mailbox));
        let own = here.known.mailboxes.iter().filter(|mailbox| mailbox.agent_id == here.profile.id);
        let own: Vec<_> = own.map(|mailbox| (Some(mailbox.id), mail::label(words, Some(mailbox)))).collect();
        if own.len() > 1
            && let Some(chosen) = form.menu(words.say(MAILBOX), "", &own, mailbox.map(|mailbox| mailbox.id))
        {
            self.mailbox = chosen;
        }
        let asks = (self.asks_client || sign.is_some_and(|sign| sign.needs_client == Some(true)))
            && mail::is_down(mailbox)
            && pending.is_none();
        form.part("mailbox", true, |form| match pending {
            Some(sign) => waits(form, mailbox, sign),
            None => self.sign_in(form, here, (of, mailbox, asks), going),
        });
        if mailbox.is_some_and(|mailbox| mailbox.status == Access::Lost) {
            form.remark(words.say(mail::LOST), theme.danger);
        }
        if asks {
            self.pasted(form, sign);
        }
        self.wrong(form);
        self.sorting(form, here);
    }

    /// The mailbox and what can be done about its sign-in.
    fn sign_in(
        &mut self,
        form: &mut Form,
        here: &Here,
        (of, mailbox, asks): (Option<TriggerId>, Option<&Mailbox>, bool),
        going: &mut Option<Going>,
    ) {
        let (set, words) = (form.view.set, form.view.set.words);
        let name = words.say(MAILBOX);
        let label = mail::label(words, mailbox);
        if let Some(mailbox) = mailbox.filter(|mailbox| mailbox.status == Access::Connected) {
            let what = (name, words.say(DISCONNECT));
            if form.is_asked(what) {
                form.remark(words.say(STOPS), set.theme.foreground);
            }
            form.about(words.say(SIGN_IN));
            let rect = form.told(name, "", &label, sure_wide(form.ui, set, what));
            if sure_button(form.ui, set, rect, what) {
                let params = DisconnectParams { mailbox_id: mailbox.id, thread_id: None };
                form.orders.push(Order::tell::<Disconnect>(params));
            }
            return;
        }
        let does = words.say(mail::does(mailbox));
        form.about(words.say(SIGN_IN));
        form.lock(lock(&form.view, &[Rule::MailTriggers, Rule::Mcp]));
        let rect = form.told(name, "", &label, button_wide(set, does));
        let client = (self.client.0.trim(), self.client.1.trim());
        let may = form.view.store.link != Some(Overheard::Anywhere);
        let is_ready = going.is_none() && (!asks || may && !client.0.is_empty() && !client.1.is_empty());
        if !is_ready {
            form.ui.disable();
        }
        if button(form.ui, set, rect, (name, does), if asks { Look::Outline } else { Look::Primary }) && is_ready {
            let pasted = asks.then(|| Pasted { client_id: client.0.into(), client_secret: client.1.into() });
            self.refused = None;
            let whose = (of, here.profile.id);
            *going = Some(mail::begin(form, whose, mailbox.map(|mailbox| mailbox.id), pasted));
        }
    }

    /// The client of Google that the person made.
    fn pasted(&mut self, form: &mut Form, sign: Option<&SignIn>) {
        let (words, theme) = (form.view.set.words, form.view.set.theme);
        self.asks_client = true;
        form.remark(words.say(CLIENT), theme.muted);
        if let Some(address) = sign.and_then(|sign| sign.redirect_uri.as_ref())
            && form.does(words.say(REDIRECT), address, words.say(COPY))
        {
            form.orders.push(Order::Copy(address.clone()));
        }
        let look = Field { wide: 380.0, ..Field::default() };
        typed(form, words.say(CLIENT_ID), "", &mut self.client.0, look);
        typed(form, words.say(CLIENT_SECRET), "", &mut self.client.1, Field { secret: true, ..look });
        form.overheard(form.view.store.link, true);
    }

    /// Why the last sign-in did not begin, until the client is another.
    fn wrong(&mut self, form: &mut Form) {
        let words = form.view.set.words;
        self.refused.take_if(|(_, client)| *client != self.client);
        let Some((why, _)) = &self.refused else { return };
        let said = if why.starts_with("client.clientId:") {
            words.say(WRONG_ID).into()
        } else if why.starts_with("client.clientSecret:") {
            words.say(WRONG_SECRET).into()
        } else {
            words.kept(why.strip_prefix("client: ").unwrap_or(why))
        };
        form.remark(&said, form.view.set.theme.danger);
    }

    /// Which mails wake the mochi, and whether a model reads them first.
    fn sorting(&mut self, form: &mut Form, here: &Here) {
        let words = form.view.set.words;
        let all = [
            (Filter::All, words.say(Text("All", "Tous"))),
            (
                Filter::NoBulk,
                words.say(Text("All but Gmail's Promotions", "Tous sauf ceux de l'onglet Promotions de Gmail")),
            ),
        ];
        let all = all.map(|(filter, name)| (filter, name.to_string()));
        if self.filter == Filter::NoBulk {
            form.about(words.say(FILTER_HINT));
        }
        self.filter = form.menu(words.say(FILTER), "", &all, self.filter).unwrap_or(self.filter);
        let ways = [
            (false, words.say(Text("Each mail wakes the mochi", "Chaque mail réveille le mochi"))),
            (true, words.say(Text("A small model sorts first", "Un petit modèle trie d'abord"))),
        ];
        let ways = ways.map(|(sorts, name)| (sorts, name.to_string()));
        self.sorts = form.menu(words.say(SORT), "", &ways, self.sorts).unwrap_or(self.sorts);
        if self.sorts {
            self.sorter(form, here);
        }
    }

    fn sorter(&mut self, form: &mut Form, here: &Here) {
        let (words, theme) = (form.view.set.words, form.view.set.theme);
        let mark = *self.models.get_or_insert_with(|| {
            let mark = Mark::next();
            let params = ModelsParams { thread_id: None, agent_id: Some(here.profile.id) };
            form.orders.push(Order::learn_to::<Models>(mark, params));
            mark
        });
        let models = match form.view.store.facts.to::<Models>(mark) {
            None => return form.remark(words.say(LISTING), theme.muted),
            Some(Err(why)) => {
                if form.button(words.say(NO_LIST), &words.kept(why), words.say(RETRY), Look::Outline) {
                    self.models = None;
                }
                return;
            }
            Some(Ok(ModelsKnown { models })) if models.is_empty() => {
                return form.remark(words.say(NO_MODEL), theme.danger);
            }
            Some(Ok(ModelsKnown { models })) => models,
        };
        let sorter = self.sorter.get_or_insert_with(|| models[0].model.clone());
        let at = models.iter().position(|one| one.model == *sorter).unwrap_or(models.len());
        let several = models.iter().any(|one| one.model.account_id != models[0].model.account_id);
        let accounts = &form.view.store.accounts;
        let mut all = Vec::new();
        for (nth, one) in models.iter().enumerate() {
            let account = accounts.iter().find(|account| several && account.id == one.model.account_id);
            let account = account.map(|account| format!(" · {}", words.account(&account.label)));
            all.push((nth, format!("{}{}", one.name, account.unwrap_or_default())));
        }
        // One that is gone stays named.
        if at == models.len() {
            all.push((at, sorter.model.clone()));
        }
        form.about(words.say(SORT_HINT));
        if let Some(one) = form.menu(words.say(SORT_MODEL), "", &all, at).and_then(|nth| models.get(nth)) {
            *sorter = one.model.clone();
        }
    }
}

/// The page of Google is open: the way back to it, and out of it.
fn waits(form: &mut Form, mailbox: Option<&Mailbox>, sign: &SignIn) {
    let (set, words) = (form.view.set, form.view.set.words);
    let (page, cancel) = (words.say(SIGN_IN_PAGE), words.say(CANCEL));
    let wide = [button_wide(set, cancel), button_wide(set, page)];
    let about = format!("{}\n{}", mail::label(words, mailbox), words.say(OPENED));
    let rect = form.told(words.say(MAILBOX), "", &about, wide.iter().sum::<f32>() + 8.0);
    let places = beside(rect, &wide);
    if button(form.ui, set, places[0], ("mailbox", cancel), Look::Bare) {
        form.orders.push(Order::sign::<mcp::Disconnect>(ById { id: sign.id.clone() }));
    }
    if let Some(url) = sign.url.as_ref().filter(|url| url.starts_with("http"))
        && button(form.ui, set, places[1], ("mailbox", page), Look::Primary)
    {
        form.orders.push(Order::Visit(url.clone()));
    }
}
