//! One conversation for each way one can stand, in a project of its own that is a repository.

use super::{read, rest, speak};
use api::{
    ProjectId, ThreadId, Time, accounts, projects,
    threads::{self, CreateParams},
    todos, turns,
};
use client::Client;
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

const NAME: &str = "Vélos en ville";

/// All that an answer can hold.
const RICH: &str = "/think Les stations sans borne ne répondent pas toutes. Je regarde d'abord lesquelles.
/tool lire les stations
/tool compter les bornes
/show diff
/show doc
/show image
# Les stations du centre

La carte lit **quarante stations** et en montre *trente-huit*. Les deux autres n'ont pas de coordonnées, voir
[le relevé](https://example.org/releve) et `src/app.ts`.

## Ce qui change

1. La page attend la carte avant de dessiner.
2. Une station fermée reste en gris.
   - Elle garde son nom.
   - Elle dit quand elle rouvre.

| Station | Bornes | État |
| --- | ---: | --- |
| Gare du Nord | 24 | ouverte |
| Place des Fêtes | 18 | fermée jusqu'en mars |
| Quai de la Loire | 31 | ouverte |

```ts
export function ouvertes(stations: Station[]) {
  return stations.filter((une) => une.bornes > 0);
}
```

> Les horaires viennent de la ville, pas de nous.

### Ce qui reste

- [x] La carte
- [ ] La recherche";

fn git(path: &Path, args: &[&str]) {
    let who = ["-c", "user.name=Ada", "-c", "user.email=ada@example.org"];
    assert!(Command::new("git").arg("-C").arg(path).args(who).args(args).output().unwrap().status.success());
}

/// The folder of the project, with a commit and something that is not in one.
fn repository(path: &Path) {
    fs::create_dir_all(path.join("src")).unwrap();
    fs::write(path.join("README.md"), "# Vélos en ville\n\nLa carte des stations.\n").unwrap();
    fs::write(path.join("src/app.ts"), "export function boot() {\n  return start();\n}\n").unwrap();
    git(path, &["init", "-b", "main"]);
    git(path, &["add", "."]);
    git(path, &["commit", "-m", "La carte"]);
    git(path, &["branch", "stations-fermees"]);
    fs::write(path.join("src/app.ts"), "export function boot() {\n  return start({ warm: true });\n}\n").unwrap();
    fs::write(path.join("src/carte.ts"), "export const carte = [];\n").unwrap();
}

struct House<'a> {
    client: &'a Client,
    project: ProjectId,
    account: &'a accounts::Account,
}

impl House<'_> {
    async fn thread(&self, title: &str, more: Value) -> ThreadId {
        let mut params =
            json!({ "projectId": self.project, "providerId": "echo", "accountId": self.account.id, "title": title });
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        self.client.call::<threads::Create>(&read::<CreateParams>(params)).await.unwrap().read().unwrap().id
    }

    /// One that has said all this, a prompt after the other.
    async fn said(&self, title: &str, prompts: &[&str]) -> ThreadId {
        let id = self.thread(title, json!({})).await;
        for prompt in prompts {
            speak(self.client, id, prompt).await;
            rest(self.client, id).await;
        }
        id
    }

    /// One whose last prompt goes on.
    async fn at_work(&self, title: &str, prompts: &[&str], last: &str) -> ThreadId {
        let id = self.said(title, prompts).await;
        speak(self.client, id, last).await;
        id
    }

    async fn queue(&self, thread: ThreadId, prompt: &str) {
        let params = json!({ "threadId": thread, "prompt": prompt, "clientRequestId": prompt });
        self.client.call::<api::composer::Enqueue>(&read(params)).await.unwrap();
    }
}

/// Gives the title of each, which the agent changes after its first answer.
pub async fn all(client: &Client, folder: &Path, account: &accounts::Account) -> Vec<(ThreadId, &'static str)> {
    let path = folder.join("projets").join(NAME);
    repository(&path);
    let params = projects::AddParams { path: path.display().to_string(), name: Some(NAME.into()) };
    let project = client.call::<projects::Add>(&params).await.unwrap().id;
    let house = House { client, project, account };
    let mut made = vec![];
    let mut named = |id, title| made.push((id, title));

    let old = "Un ancien relevé";
    let id = house.said(old, &["Rien à garder."]).await;
    client.call::<threads::Archive>(&read(json!({ "threadId": id }))).await.unwrap();
    named(id, old);
    for done in ["Choisir la police des cartes", "Renommer les stations"] {
        let id = house.said(done, &["C'est fait."]).await;
        client.call::<threads::Archive>(&read(json!({ "threadId": id, "onlyIfIdle": true }))).await.unwrap();
        named(id, done);
    }

    let stopped = "Mesurer les trajets";
    let id = house.at_work(stopped, &[], "/slow 200\n/tool mesurer\nJe mesure un trajet après l'autre.").await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    client.call::<turns::Stop>(&read(json!({ "threadId": id }))).await.unwrap();
    rest(client, id).await;
    named(id, stopped);

    let failed = "Lire les horaires de la ville";
    named(
        house.said(failed, &["/tool lire\nLa page répond.", "/tool lire\n/fail Le service ne répond plus."]).await,
        failed,
    );

    let snoozed = "Relancer la mairie";
    let id = house.said(snoozed, &["Le courrier est prêt."]).await;
    let until = Time(Time::now().0 + 86_400_000);
    client.call::<threads::Snooze>(&read(json!({ "threadId": id, "until": until }))).await.unwrap();
    named(id, snoozed);

    let away = "Stations fermées en gris";
    let id = house.thread(away, json!({ "worktree": { "branch": "gris" } })).await;
    speak(client, id, "/tool peindre\nElles sont grises.").await;
    rest(client, id).await;
    named(id, away);

    let choice = "Forme des étiquettes";
    named(house.at_work(choice, &[], "/tool regarder\n/choose").await, choice);
    let permit = "Publier la carte";
    named(house.at_work(permit, &[], "/allow npm publish --access public\nPubliée.").await, permit);

    let team = "Compter les vélos";
    let crew = "/run boite delegate spawn /ask Faut-il compter aussi les vélos en panne ? --title Gare
/run boite delegate spawn [sleep:3600000] Trente et un. --title Quai
/run boite delegate spawn Dix-huit vélos. --title Place
/slow 3600000
J'attends les trois comptes.";
    named(house.at_work(team, &[], crew).await, team);

    let busy = "Dessiner la carte des stations";
    let id = house.at_work(busy, &["Par où commencer ?", RICH], "/tasks Lire les stations; Dessiner la carte; Écrire la légende\n/tool lire\n/think Je place les noms.\n/slow 3600000\nJe dessine encore.").await;
    house.queue(id, "Ajoute la légende en bas à droite").await;
    house.queue(id, "Puis vérifie en mode sombre").await;
    named(id, busy);

    let rich = "Comprendre la page des stations";
    let id = house
        .said(
            rich,
            &[
                "Bonjour, que fait cette page ?",
                RICH,
                "/compact\nJe reprends.",
                "/think Deux idées.\n/tool chercher\n/tool lire\nIl reste la recherche.",
            ],
        )
        .await;
    client.call::<threads::Pin>(&read(json!({ "threadId": id }))).await.unwrap();
    for text in ["Écrire la recherche", "Relire les couleurs"] {
        client.call::<todos::Add>(&read(json!({ "threadId": id, "text": text }))).await.unwrap();
    }
    named(id, rich);
    made
}
