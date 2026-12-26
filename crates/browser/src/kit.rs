//! The script that reads a page (`page.js`) and acts in it (`act.js`), called in a frame: in a world of its own, which the page cannot see.

use crate::{
    tab::Page,
    wire::{PATIENCE, Session},
};
use anyhow::{Context, Result, anyhow, bail};
use api::rules::some;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{sync::watch, time::timeout};

const KIT: &str = concat!(include_str!("page.js"), include_str!("act.js"));
/// A document between two pages holds a question: whoever asks learns soon that nothing is there yet.
const ANSWERS_WITHIN: Duration = Duration::from_secs(8);
/// A page that is not busy says so within this.
pub(crate) const IDLES_WITHIN: Duration = Duration::from_secs(1);
const WORLD: &str = "boite";

/// A document the script reads by itself: the page, or a frame in it of another site.
#[derive(Clone)]
pub struct Frame {
    /// The page's own, or another when the frame has its own process.
    pub session: Session,
    pub id: String,
    /// None for the page. The refs of the others begin at so many thousands: a ref says which document it is of.
    pub number: u32,
    /// What shows it, by the number of the frame that has it and the ref it has there.
    pub shown_in: Option<(u32, String)>,
    pub(crate) page: watch::Receiver<Page>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Evaluated {
    result: Remote,
    exception_details: Option<Exception>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Remote {
    pub object_id: Option<String>,
    /// None for `undefined`, which `null` is not.
    #[serde(deserialize_with = "some")]
    value: Option<Value>,
    description: Option<String>,
}

#[derive(Deserialize)]
struct Exception {
    text: String,
    exception: Option<Remote>,
}

impl Evaluated {
    /// What the script gave, or the sentence it threw.
    pub fn read(self) -> Result<Remote> {
        let Some(thrown) = self.exception_details else { return Ok(self.result) };
        let said = thrown.exception.unwrap_or_default();
        let said = said.description.or_else(|| Some(said.value?.to_string())).unwrap_or(thrown.text);
        bail!("{}", said.lines().next().unwrap_or_default().trim_start_matches("Error: "))
    }
}

impl Remote {
    pub fn value(self) -> Value {
        self.given().unwrap_or_default()
    }

    /// The same, but none for `undefined`.
    pub fn given(self) -> Option<Value> {
        // A number such as `NaN` has no value, only what it is written as.
        self.value.or(self.description.map(Value::from))
    }
}

impl Frame {
    async fn evaluate(&self, call: &str, args: &[Value], by_value: bool) -> Result<Remote> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct World {
            execution_context_id: i64,
        }
        let args: Vec<_> = args.iter().map(Value::to_string).collect();
        let expression = format!("boite.{call}({})", args.join(","));
        let world = json!({ "frameId": self.id, "worldName": WORLD });
        let world: World = self.session.ask("Page.createIsolatedWorld", world).await?;
        let mut asked = json!({
            "expression": expression, "contextId": world.execution_context_id, "awaitPromise": true,
            // What the page does at once when it is acted in can last for ever.
            "returnByValue": by_value, "timeout": ANSWERS_WITHIN.as_secs() * 1000,
        });
        let told: Evaluated = self.session.wait("Runtime.evaluate", asked.clone()).await?;
        let told = told.read();
        // The first call in this document.
        if told.as_ref().is_err_and(|error| error.to_string().contains("boite is not defined")) {
            asked["expression"] = KIT.into();
            self.session.ask::<Evaluated>("Runtime.evaluate", asked.clone()).await?.read()?;
            asked["expression"] = expression.into();
            return self.session.wait::<Evaluated>("Runtime.evaluate", asked).await?.read();
        }
        told
    }

    /// Calls a function of the script.
    pub async fn call<T: DeserializeOwned>(&self, function: &str, args: &[Value]) -> Result<T> {
        let asked = async {
            match self.once(function, args).await {
                // The document went away between its world and the question: the next one has a world too.
                Err(error) if moved(&error) => self.once(function, args).await,
                answer => answer,
            }
        };
        self.soon(asked).await
    }

    /// The same for as long as it takes, in the document that is there.
    pub async fn once<T: DeserializeOwned>(&self, function: &str, args: &[Value]) -> Result<T> {
        let answer = self.evaluate(function, args, true).await?.value();
        api::from_value(&answer).with_context(|| format!("the page answered {function} in another way"))
    }

    /// The element itself, for an order of the browser that takes one.
    pub async fn element(&self, target: &str) -> Result<String> {
        let found = self.soon(self.evaluate("element", &[target.into()], false)).await?;
        found.object_id.ok_or_else(|| anyhow!("{target} is no element"))
    }

    /// What a page that is not busy answers at once.
    pub async fn soon<T>(&self, asked: impl Future<Output = Result<T>>) -> Result<T> {
        if let Ok(answer) = timeout(ANSWERS_WITHIN, asked).await {
            return answer;
        }
        let frame = self.clone();
        host::task::spawn(async move { frame.frees(PATIENCE - ANSWERS_WITHIN).await });
        let (within, most) = (ANSWERS_WITHIN.as_secs(), PATIENCE.as_secs());
        if self.is_there() {
            bail!(
                "the page did not answer within {within} s: a script of its own keeps it busy, and is stopped if that \
                 lasts {most} s; try again then"
            );
        }
        bail!(
            "the page did not answer within {within} s; it may still be loading: wait --load domcontentloaded, then \
             try again"
        )
    }

    /// Stops what the page runs when it answers nobody for that long: it would not before somebody closes it.
    pub async fn frees(&self, patience: Duration) {
        let idles = self.session.wait::<Value>("Runtime.evaluate", json!({ "expression": "0" }));
        if self.is_there() && timeout(patience, idles).await.is_err() && self.is_there() {
            drop(self.session.send("Runtime.terminateExecution", json!({})));
        }
    }

    /// Whether it is a document that loaded. One on its way to another holds every question too, and what is stopped
    /// then is the first script of the next one.
    fn is_there(&self) -> bool {
        let page = self.page.borrow();
        page.loaded && !page.starting
    }
}

/// What a script gives. One that never ends holds its page, which would answer nobody any more, not even an address.
pub async fn given(session: &Session, asked: Value) -> Result<Evaluated> {
    if let Ok(answer) = timeout(PATIENCE, session.wait("Runtime.evaluate", asked)).await {
        return answer;
    }
    let within = PATIENCE.as_secs();
    let idles = session.wait::<Value>("Runtime.evaluate", json!({ "expression": "0" }));
    if timeout(IDLES_WITHIN, idles).await.is_ok() {
        bail!("the script gave nothing within {within} s");
    }
    // Only then: it ends whatever runs, which can be a script of the page.
    drop(session.send("Runtime.terminateExecution", json!({})));
    bail!("the script kept its page busy for {within} s and was stopped")
}

/// Whether an order failed because the document it was for has been replaced.
pub fn moved(error: &anyhow::Error) -> bool {
    let said = format!("{error:#}");
    let gone = ["context was destroyed", "Cannot find context", "navigated or closed", "No frame for given id"];
    gone.iter().any(|gone| said.contains(gone))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Wire;
    use std::iter::from_fn;
    use tokio::sync::mpsc::unbounded_channel;

    #[tokio::test(start_paused = true)]
    async fn a_script_is_stopped_when_its_page_answers_nobody() {
        for (idles, said) in
            [(true, "gave nothing within 30 s"), (false, "kept its page busy for 30 s and was stopped")]
        {
            let (orders, mut ordered) = unbounded_channel::<String>();
            let (session, _events) = Wire::new(orders).session("view");
            let page = async {
                while let Some(order) = ordered.recv().await {
                    let order: Value = serde_json::from_str(&order).unwrap();
                    if idles && order["params"]["expression"] == "0" {
                        session.hear(&json!({ "id": order["id"], "result": {} }).to_string());
                    }
                }
            };
            let refused = tokio::select! {
                given = given(&session, json!({ "expression": "for(;;){}" })) => given.err().unwrap().to_string(),
                () = page => panic!("the browser is gone"),
            };
            assert_eq!(refused, format!("the script {said}"));
            let is_stopped =
                from_fn(|| ordered.try_recv().ok()).any(|order| order.contains("Runtime.terminateExecution"));
            assert_eq!(is_stopped, !idles);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_page_that_holds_itself_is_freed_once_it_answered_nobody_for_long() {
        for (loaded, starting, said) in [
            (true, false, "a script of its own keeps it busy"),
            (true, true, "it may still be loading"),
            (false, false, "it may still be loading"),
        ] {
            let (orders, mut ordered) = unbounded_channel::<String>();
            let (session, _events) = Wire::new(orders).session("view");
            let page = watch::Sender::new(Page { loaded, starting, ..Page::default() });
            let frame = Frame { session, id: "view".into(), number: 0, shown_in: None, page: page.subscribe() };
            let refused = frame.call::<String>("get", &["title".into()]).await.unwrap_err().to_string();
            assert!(refused.contains(said), "{refused}");
            let mut stopped = || from_fn(|| ordered.try_recv().ok()).any(|order| order.contains("terminateExecution"));
            assert!(!stopped());
            tokio::time::sleep(PATIENCE).await;
            assert_eq!(stopped(), loaded && !starting);
        }
    }
}
