//! Fills a core with enough to look at: ten projects and forty conversations, eight of them at work, some that wait for
//! an answer, one that failed and one that its plan stopped, then a project that has one of each state (`states.rs`).
//! Its agent only repeats what it is told.
//!
//! ```sh
//! PATH=<folder>/bin:$PATH BOITE_ECHO=1 BOITE_ECHO_MODELS='small large' HOME=<folder> BOITE_DATA_DIR=<folder>/data target/debug/boite core --port 0 &
//! BOITE_SEED=<folder> cargo test -p boite-app --test seed -- --ignored
//! BOITE_DATA_DIR=<folder>/data target/debug/boite-app
//! ```

#[path = "seed/states.rs"]
mod states;

use api::{
    ThreadId, accounts, mochis, projects, pulls,
    threads::{self, CreateParams},
    turns::{self, StartParams, TurnStatus},
};
use client::Client;
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command, time::Duration};

/// How long one at work stays so, a word at a time.
const LONG: &str = "/slow 3600000\nThis one goes on.";

/// The projects, each with its conversations and what is said first in them.
const HOUSE: [(&str, &[(&str, &str)]); 10] = [
    (
        "cyclade",
        &[
            (
                "Empêcher les doubles réservations",
                "/tool a\n/tool b\n/think c\n/tool d\n/slow 3600000\nJe compare les deux.",
            ),
            ("Migrer les paiements", "/tool lire\n/allow pnpm audit --fix\nC'est fait."),
            ("Cartes hors ligne des stations isolées", "/tool mesurer\n/slow 3600000\nJe mesure encore."),
            ("Passer les tests à Vitest", "/tool lire\n/tool écrire\nLes douze pages sont traduites."),
            ("Accélérer la page d'accueil", "Voici un premier jet."),
            ("Traduire les courriels en allemand", "/tool lire\n/fail Le service ne répond plus."),
            ("Nettoyer les images orphelines", "/tool chercher\nIl y en avait 312."),
            ("Relire la politique de confidentialité", "Deux phrases sont à revoir."),
            ("Passer les tests en parallèle", "/tool lancer\nQuatre fois plus vite."),
        ],
    ),
    (
        "Mariage de juin",
        &[
            ("Comparer les trois traiteurs", "/ask Lequel des trois menus voulez-vous garder ?"),
            ("Relancer les invités sans réponse", "/tool placer\n/tool placer\nTout le monde est assis."),
            ("Plan de table", "Une navette toutes les vingt minutes."),
            ("Liste de musique", LONG),
        ],
    ),
    (
        "Gîte des Pins",
        &[
            ("Répondre aux avis de l'été", "/tool lire\nOnze réponses sont prêtes."),
            ("Refaire le livret d'accueil", LONG),
            ("Photos des chambres", "/allow mail gite@example.org\nEnvoyé."),
            ("Prix de la basse saison", "Dix pour cent de moins."),
        ],
    ),
    (
        "Épicerie Lune",
        &[
            ("Commande de la semaine", "/tool compter\nIl manque du café."),
            ("Étiquettes de prix imprimables", "/limit 5760000"),
            ("Facture du grossiste", "Elle est juste."),
            ("Vitrine de Noël", LONG),
        ],
    ),
    (
        "atlas",
        &[
            ("Importer les relevés du capteur", LONG),
            ("Carte des sentiers", "/tool tracer\nQuarante kilomètres."),
            ("Altitudes manquantes", "Trois points corrigés."),
            ("Export en PDF", "/tool écrire\nLe fichier est prêt."),
        ],
    ),
    (
        "boréal",
        &[
            ("Capteurs du toit", LONG),
            ("Courbe de janvier", "Elle est dans le dossier."),
            ("Alerte de gel", "Réglée à deux degrés."),
        ],
    ),
    (
        "Chorale",
        &[
            ("Partitions du printemps", "Douze morceaux."),
            ("Répétition du mardi", "/tool noter\nC'est noté."),
            ("Salle pour le concert", "Deux salles sont libres."),
        ],
    ),
    (
        "dépôt",
        &[
            ("Ranger les archives", "/tool ranger\nTout est classé."),
            ("Sauvegarde du soir", LONG),
            ("Droits des dossiers", "Rien d'anormal."),
        ],
    ),
    (
        "Jardin",
        &[
            ("Semis de mars", "Tomates et basilic."),
            ("Arrosage en août", "Un soir sur deux."),
            ("Taille des rosiers", "Après la floraison."),
        ],
    ),
    (
        "lexique",
        &[
            ("Mots de la marine", "Deux cents mots."),
            ("Doublons du dictionnaire", "/tool chercher\nNeuf doublons."),
            ("Accents oubliés", "/ask Faut-il aussi corriger les titres ?"),
        ],
    ),
];

/// `gh`, for the pull requests: it answers from files.
const GH: &str = "#!/bin/sh\ncd \"$(dirname \"$0\")\" || exit 1\nfor arg; do case \"$arg\" in number=*) what=\"${arg#number=}\";; esac; done\ncat \"$what.json\"\n";

/// The pull requests, by the title of their conversation.
const PULLS: [(&str, u32, &str, &str); 4] = [
    ("Migrer les paiements", 312, "OPEN", "FAILURE"),
    ("Cartes hors ligne des stations isolées", 318, "OPEN", "SUCCESS"),
    ("Accélérer la page d'accueil", 305, "MERGED", "SUCCESS"),
    ("Étiquettes de prix imprimables", 21, "OPEN", "SUCCESS"),
];

/// The `gh` of the core, which has the `bin` of this folder in its `PATH`.
fn github(folder: &Path) {
    let bin = folder.join("bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("gh"), GH).unwrap();
    assert!(Command::new("chmod").arg("+x").arg(bin.join("gh")).status().unwrap().success());
    for (title, number, state, checks) in PULLS {
        let run = json!({ "name": "test", "status": "COMPLETED", "conclusion": checks, "detailsUrl": "https://x/run" });
        let pull = json!({
            "number": number, "url": format!("https://github.com/o/r/pull/{number}"), "title": title, "state": state,
            "isDraft": false, "headRefName": format!("work-{number}"), "baseRefName": "main", "isCrossRepository": false,
            "headRepository": { "nameWithOwner": "o/r" }, "headRefOid": "aaaaaaaaaaaa", "mergeable": "MERGEABLE",
            "mergeStateStatus": "CLEAN", "updatedAt": "2026-12-01T10:00:00Z", "body": "",
            "count": { "totalCount": 0 },
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "first": { "totalCount": 1, "nodes": [run] } } } }] },
        });
        let found = json!({ "data": { "viewer": { "login": "ada" }, "repository": { "pullRequest": pull } } });
        fs::write(bin.join(format!("{number}.json")), found.to_string()).unwrap();
    }
}

fn read<T: serde::de::DeserializeOwned>(params: Value) -> T {
    serde_json::from_value(params).unwrap()
}

/// Three mochis: one that waits for an answer, one at work and one that rests.
async fn mochis(client: &Client, account: &accounts::Account) {
    let runs = json!({ "providerId": "echo", "accountId": account.id, "model": null, "effort": null, "permissionMode": "default" });
    for (name, prompt) in [("Pépin", LONG), ("Olive", "/ask Le jeudi ou le vendredi ?"), ("Nestor", "Tout est rangé.")]
    {
        let value = json!({ "name": name, "selection": runs, "status": "active" });
        let mochi = client.call::<mochis::Save>(&read(json!({ "value": value }))).await.unwrap().id;
        let opened = client.call::<mochis::Open>(&mochis::MochiParams { agent_id: mochi }).await.unwrap();
        // It says who it is first.
        rest(client, opened.thread_id).await;
        speak(client, opened.thread_id, prompt).await;
    }
}

async fn speak(client: &Client, thread: ThreadId, prompt: &str) {
    client.call::<turns::Start>(&read::<StartParams>(json!({ "threadId": thread, "prompt": prompt }))).await.unwrap();
}

/// Waits until its turn is over, so that the next conversation has another time.
async fn rest(client: &Client, thread: ThreadId) {
    for _ in 0..200 {
        let shown = client.call::<threads::Get>(&read(json!({ "threadId": thread, "limit": 1 }))).await.unwrap();
        let shown = shown.read().unwrap().shown;
        if shown.turns.iter().all(|turn| turn.status != TurnStatus::Running) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
#[ignore = "it fills the core of BOITE_SEED, for a person to look at"]
async fn a_house_to_look_at() {
    let folder = std::env::var("BOITE_SEED").expect("BOITE_SEED is the folder of a core made for this");
    let folder = Path::new(&folder);
    let core: Value = serde_json::from_slice(&fs::read(folder.join("data/core.json")).unwrap()).unwrap();
    let address = format!("http://{}:{}", core["host"].as_str().unwrap(), core["port"]);
    let (client, _, _events) = Client::connect(&address, core["token"].as_str().unwrap(), "seed").await.unwrap();
    let accounts = client.call::<accounts::List>(&api::Empty {}).await.unwrap();
    let account = accounts.iter().find(|account| account.provider_id == "echo").unwrap();
    github(folder);
    mochis(&client, account).await;
    let mut titles = vec![];
    for (name, conversations) in HOUSE.iter().rev() {
        let path = folder.join("projets").join(name);
        fs::create_dir_all(&path).unwrap();
        let params = projects::AddParams { path: path.display().to_string(), name: Some((*name).into()) };
        let project = client.call::<projects::Add>(&params).await.unwrap().id;
        for (title, prompt) in conversations.iter().rev() {
            let params: CreateParams =
                read(json!({ "projectId": project, "providerId": "echo", "accountId": account.id, "title": title }));
            let thread = client.call::<threads::Create>(&params).await.unwrap().read().unwrap().id;
            if let Some((_, number, ..)) = PULLS.iter().find(|(of, ..)| of == title) {
                let url = format!("https://github.com/o/r/pull/{number}");
                client.call::<pulls::Link>(&read(json!({ "threadId": thread, "url": url }))).await.unwrap();
                if *number == 312 {
                    client.call::<pulls::Watch>(&read(json!({ "threadId": thread }))).await.unwrap();
                }
            }
            speak(&client, thread, prompt).await;
            titles.push((thread, *title));
            if !["/slow", "/ask", "/allow"].iter().any(|word| prompt.contains(word)) {
                rest(&client, thread).await;
            }
        }
    }
    titles.extend(states::all(&client, folder, account).await);
    // The agent has named each by its first words meanwhile.
    for (thread, title) in titles {
        client.call::<threads::Update>(&read(json!({ "threadId": thread, "title": title }))).await.unwrap();
    }
}
