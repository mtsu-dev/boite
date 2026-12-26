//! What an action does to an element: where the pointer goes for it, what is in its way, what it is left with.

use crate::{
    input::{bits, name_of},
    kit::Frame,
    snapshot::FRAMES,
    tab::Tab,
};
use anyhow::{Context, Result, bail};
use api::browser::{Button, Click};
use futures_util::future::join_all;
use serde::Deserialize;
use serde_json::json;
use std::time::{Duration, Instant};
use tokio::time::{sleep, timeout};

/// A page can hold many that are busy or half gone, and a target is in none of those.
pub(crate) const FRAME_ANSWERS: Duration = Duration::from_secs(1);
/// A frame that was only just drawn does not get the pointer yet.
const DRAWN_WITHIN: Duration = Duration::from_secs(2);
const A_FRAME: Duration = Duration::from_millis(16);
/// A control that answers a click a moment after it.
const ANSWERS: Duration = Duration::from_millis(30);
/// A list draws its options once it is open.
const OPENS_WITHIN: Duration = Duration::from_secs(2);
const LOOKS_AGAIN: Duration = Duration::from_millis(50);

/// A place in a document, and what is drawn over the element there.
#[derive(Clone, Deserialize)]
struct Spot {
    x: f64,
    y: f64,
    over: Option<String>,
}

/// An option of a list that a page builds itself.
#[derive(Deserialize)]
struct Pick {
    r#ref: String,
    name: String,
    chosen: bool,
    disabled: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Choices {
    /// `native`, `combobox` or `listbox`.
    is: String,
    /// Takes several values.
    many: bool,
    /// Whether the page says which list is its own.
    tied: bool,
    open: bool,
    count: usize,
    names: Vec<String>,
    picks: Vec<Option<Pick>>,
}

/// The number of a ref, as `@e12`.
fn number_of(target: &str) -> Option<u32> {
    target.trim().trim_start_matches('@').strip_prefix('e')?.parse().ok()
}

pub(crate) fn is_ref(target: &str) -> bool {
    number_of(target).is_some()
}

impl Tab {
    pub(crate) fn main(&self) -> Frame {
        self.frames.lock()[0].clone()
    }

    /// The document that has a target: the one that a ref names, else the page, else a frame in it.
    pub(crate) async fn frame_of(&self, target: &str) -> Result<Frame> {
        if let Some(number) = number_of(target) {
            return self.frame_named(target, number);
        }
        let mut holders = if target.is_empty() { vec![] } else { self.holders(target).await? };
        if holders.len() > 1 && !target.starts_with("text=") {
            let matched: usize = holders.iter().map(|(_, count)| count).sum();
            bail!(
                "selector must match exactly one element; matched {matched} in {} frames. Use @eN from snapshot",
                holders.len()
            );
        }
        // What nobody has, the page says is not there.
        Ok(if holders.is_empty() { self.main() } else { holders.swap_remove(0).0 })
    }

    /// The documents where a target is, and how many of it each has. The page comes first, and alone where it has it.
    pub(crate) async fn holders(&self, target: &str) -> Result<Vec<(Frame, usize)>> {
        let main = self.main();
        let count: usize = main.call("holds", &[target.into(), 0.into()]).await?;
        if count > 0 {
            return Ok(vec![(main, count)]);
        }
        let holds = |frame: Frame| async move {
            let asked = [target.into(), frame.number.into()];
            // One that does not answer has nothing for anybody.
            let count = timeout(FRAME_ANSWERS, frame.call::<usize>("holds", &asked)).await.ok()?.ok()?;
            (count > 0).then_some((frame, count))
        };
        Ok(join_all(self.others().await.into_iter().map(holds)).await.into_iter().flatten().collect())
    }

    /// The frames that have to be asked each on its own, those of the page first. Those beside one another are asked at
    /// the same time, so the ones that hang take no more time than one does.
    pub(crate) async fn others(&self) -> Vec<Frame> {
        let shown = |frame: Frame| async move {
            let shows = timeout(FRAME_ANSWERS, frame.call::<Vec<String>>("closed", &[frame.number.into()])).await;
            let shows = shows.into_iter().flatten().flatten().collect::<Vec<_>>();
            let inner = shows.iter().map(|shows| timeout(FRAME_ANSWERS, self.shown_by(&frame, shows)));
            // One that left meanwhile hides no other.
            join_all(inner).await.into_iter().flatten().flatten().collect::<Vec<_>>()
        };
        let (mut frames, mut last) = (vec![], vec![self.main()]);
        while !last.is_empty() {
            last = join_all(last.into_iter().map(&shown)).await.into_iter().flatten().collect();
            last.truncate(FRAMES as usize - frames.len());
            frames.extend(last.iter().cloned());
        }
        frames
    }

    fn frame_named(&self, target: &str, named: u32) -> Result<Frame> {
        // As `page.js` numbers them.
        let number = match named / 10_000_000 {
            0 => named / 10_000,
            far => far - 1,
        };
        if number == 0 {
            self.of_this_page(target)?;
        }
        let frames = self.frames.lock();
        let found = frames.iter().find(|frame| frame.number == number);
        found
            .cloned()
            .with_context(|| format!("ref {target} is inside a frame that changed or is gone; take a new snapshot"))
    }

    /// The frames of other sites around one, from the outside in: each with the element there that shows the next.
    fn around(&self, frame: &Frame) -> Result<Vec<(Frame, String)>> {
        let (mut around, frames) = (vec![], self.frames.lock());
        let mut shown_in = frame.shown_in.clone();
        while let Some((number, shown)) = shown_in {
            let outer = frames.iter().find(|frame| frame.number == number).context("the frame left the page")?;
            shown_in = outer.shown_in.clone();
            around.insert(0, (outer.clone(), shown));
        }
        Ok(around)
    }

    /// Where a target is in the page.
    async fn spot(&self, frame: &Frame, target: &str, doing: &str, force: bool) -> Result<Spot> {
        let around = self.around(frame)?;
        for (outer, shown) in &around {
            outer.call::<()>("reveal", &[json!(shown), json!("nearest")]).await?;
        }
        let asked = [json!(target), json!({ "doing": doing, "force": force })];
        let mut spot: Spot = frame.call("point", &asked).await?;
        for (outer, shown) in around.iter().rev() {
            let out: Spot = outer.call("through", &[json!(shown), spot.x.into(), spot.y.into()]).await?;
            spot = Spot { over: spot.over.or(out.over), ..out };
        }
        Ok(spot)
    }

    /// Moves the pointer onto a target, and returns once the target felt it.
    async fn meet(&self, frame: &Frame, target: &str, at: &Spot, held: u32) -> Result<()> {
        let around = self.around(frame)?;
        frame.call::<()>("awaited", &[target.into()]).await?;
        self.approach(at.x, at.y).await?;
        let end = Instant::now() + DRAWN_WITHIN;
        let met = async {
            loop {
                self.mouse("mouseMoved", at.x, at.y, json!({ "modifiers": held })).await?;
                let mut inner = Some(at.clone());
                for (outer, shown) in &around {
                    let Some(spot) = inner else { break };
                    inner = outer.call("into", &[json!(shown), spot.x.into(), spot.y.into()]).await?;
                }
                if let Some(spot) = inner
                    && frame.call("met", &[spot.x.into(), spot.y.into()]).await?
                {
                    return Ok(());
                }
                if Instant::now() >= end {
                    bail!(
                        "the element did not receive native pointer movement; wait for the page to finish drawing, then \
                         try again"
                    );
                }
                // Each turn moves the pointer again: nothing says when a frame begins to get it.
                sleep(A_FRAME).await;
            }
        };
        let met = met.await;
        let _ = frame.call::<()>("unwatch", &[]).await;
        met
    }

    /// Clicks, as `command` says it. A note says that no pointer did.
    pub(crate) async fn click_on(&self, click: &Click, command: &str) -> Result<Option<String>> {
        let (target, button) = (&click.selector, click.button.unwrap_or_default());
        let (count, held) = (click.count.unwrap_or(1), bits(&click.modifiers));
        let frame = self.frame_of(target).await?;
        let spot = self.spot(&frame, target, "clicked", click.force).await?;
        let Some(over) = &spot.over else {
            self.meet(&frame, target, &spot, held).await?;
            self.click(spot.x, spot.y, button, 1..=count, held).await?;
            return Ok(None);
        };
        if !click.force {
            bail!(
                "{target} is covered by {over}: a click there would reach that instead; nothing was clicked. Close or \
                 accept what covers it first, or {command} --force to click it through the DOM"
            );
        }
        let number = match button {
            Button::Left => 0,
            Button::Middle => 1,
            Button::Right => 2,
            // Only the browser goes back and forward by a button.
            Button::Back | Button::Forward => {
                let name = name_of(button).0;
                bail!(
                    "{target} is covered by {over} and a click through the DOM cannot press the {name} button; nothing \
                     was clicked. Use {name} to move through the tab's history"
                );
            }
        };
        let press = json!({ "count": count, "button": number, "held": held });
        frame.call::<()>("press", &[json!(target), press]).await?;
        Ok(Some(format!("the element was covered by {over}; it was clicked through the DOM")))
    }

    pub(crate) async fn hover(&self, target: &str) -> Result<()> {
        let frame = self.frame_of(target).await?;
        let spot = self.spot(&frame, target, "hovered", false).await?;
        if spot.over.is_some() {
            return frame.call("hover", &[target.into()]).await;
        }
        self.approach(spot.x, spot.y).await?;
        self.mouse("mouseMoved", spot.x, spot.y, json!({})).await
    }

    pub(crate) async fn tick(&self, target: &str, force: bool, wanted: bool) -> Result<Option<String>> {
        let frame = self.frame_of(target).await?;
        let is_set = async || Ok::<_, anyhow::Error>(frame.call::<bool>("ticked", &[target.into()]).await? == wanted);
        if is_set().await? {
            return Ok(None);
        }
        let click = Click { selector: target.into(), force, ..Click::default() };
        let note = self.click_on(&click, if wanted { "check" } else { "uncheck" }).await?;
        sleep(ANSWERS).await;
        if is_set().await? {
            return Ok(note);
        }
        frame.call::<()>("press", &[target.into(), json!({})]).await?;
        if !is_set().await? {
            let state = if wanted { "unchecked" } else { "checked" };
            bail!("the element stayed {state}; it may be a custom control, take a snapshot");
        }
        Ok(Some("a native click did not change it; it was clicked through the DOM".into()))
    }

    pub(crate) async fn write(&self, target: &str, text: &str, all: bool) -> Result<Option<String>> {
        let frame = self.frame_of(target).await?;
        let takes_keys: bool = frame.call("enter", &[target.into(), text.into(), all.into()]).await?;
        match text {
            _ if !takes_keys => {}
            "" if all => self.press("Backspace").await?,
            _ => self.type_text(text).await?,
        }
        let wrote: bool = frame.call("wrote", &[target.into()]).await?;
        let rewritten = "native typing did not produce the text; the value was set through the DOM";
        Ok((takes_keys && !wrote).then(|| rewritten.into()))
    }

    /// Picks in a list. What it cannot pick leaves the list as it was.
    pub(crate) async fn select(&self, target: &str, values: &[String]) -> Result<(Vec<String>, Option<String>)> {
        let asked = [json!(target), json!(values)];
        let frame = self.frame_of(target).await?;
        let mut list: Choices = frame.call("choices", &asked).await?;
        if list.is == "native" {
            return Ok((frame.call("select", &asked).await?, None));
        }
        let note = self.open(&frame, target, &asked, &mut list).await?;
        if values.len() > 1 && !list.many {
            bail!("this {} takes one value; nothing was selected", list.is);
        }
        for at in 0..values.len() {
            if let Err(error) = list.pick(at, values) {
                bail!("{error}; nothing was selected");
            }
        }
        let mut picked: Vec<String> = vec![];
        for at in 0..values.len() {
            let done = async {
                // One pick may close the list, or draw it again.
                if at > 0 {
                    sleep(ANSWERS).await;
                    list = frame.call("choices", &asked).await?;
                    self.open(&frame, target, &asked, &mut list).await?;
                }
                let pick = list.pick(at, values)?;
                // A click on what a list of several values already has would drop it.
                if !(list.many && pick.chosen) {
                    self.click_on(&Click { selector: pick.r#ref.clone(), ..Click::default() }, "click").await?;
                }
                Ok::<_, anyhow::Error>(pick.name.clone())
            };
            match done.await {
                Ok(name) => picked.push(name),
                Err(error) if picked.is_empty() => return Err(error),
                Err(error) => bail!("selected {}, then stopped: {error:#}", json!(picked)),
            }
        }
        Ok((picked, note))
    }

    /// Opens a list, as a person does with a click, unless it is: the click would close it.
    async fn open(
        &self,
        frame: &Frame,
        target: &str,
        asked: &[serde_json::Value],
        list: &mut Choices,
    ) -> Result<Option<String>> {
        if list.open && list.count > 0 {
            return Ok(None);
        }
        if list.is == "listbox" {
            bail!("{target} lists no option to select; take a snapshot");
        }
        let (was_open, mut note) = (list.open, None);
        if !was_open {
            note = self.click_on(&Click { selector: target.into(), ..Click::default() }, "click").await?;
            let end = Instant::now() + OPENS_WITHIN;
            loop {
                *list = frame.call("choices", asked).await?;
                if (list.open && list.count > 0) || Instant::now() >= end {
                    break;
                }
                sleep(LOOKS_AGAIN).await;
            }
        }
        if !list.tied {
            bail!(
                "{target} ties no list to itself (no aria-controls or aria-owns), so its options cannot be told from \
                 another list's; click it, then click the option"
            );
        }
        if list.count == 0 {
            let state = if was_open { "is open with no options" } else { "showed no options once clicked" };
            bail!("{target} {state}; a combobox that searches may need text first: fill it, then select");
        }
        Ok(note)
    }
}

impl Choices {
    fn pick(&self, at: usize, values: &[String]) -> Result<&Pick> {
        let Some(pick) = self.picks.get(at).and_then(Option::as_ref) else {
            let more = self.count.saturating_sub(self.names.len());
            let more = if more > 0 { format!(" and {more} more") } else { String::new() };
            bail!("no option {}; options are {}{more}", json!(values[at]), json!(self.names));
        };
        if pick.disabled {
            bail!("option {} is disabled", json!(pick.name));
        }
        Ok(pick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{Session, Wire};
    use api::browser::Wait;
    use serde_json::Value;
    use tokio::{
        sync::mpsc::{UnboundedReceiver, unbounded_channel},
        time::Instant,
    };

    /// The first frame of the page has left, three never say what they are, three hang, and the last one has what is
    /// looked for.
    async fn browser(root: &Session, mut ordered: UnboundedReceiver<String>) {
        const NAMES: [&str; 8] = ["left", "mute-1", "mute-2", "mute-3", "hangs-1", "hangs-2", "hangs-3", "has"];
        while let Some(order) = ordered.recv().await {
            let order: Value = serde_json::from_str(&order).unwrap();
            let params = &order["params"];
            let asked = params["expression"].as_str().unwrap_or_default();
            let (frame, object) = (params["frameId"].as_str(), params["objectId"].as_str());
            let is_page = params["contextId"] == 1;
            let result = match order["method"].as_str().unwrap() {
                "Page.createIsolatedWorld" if frame.unwrap().starts_with("hangs") => continue,
                "Page.createIsolatedWorld" => {
                    json!({ "executionContextId": if frame == Some("page") { 1 } else { 2 } })
                }
                "Runtime.evaluate" if asked.starts_with("boite.element") => {
                    let name = NAMES.into_iter().find(|name| asked.contains(name)).unwrap();
                    if name.starts_with("mute") {
                        continue;
                    }
                    json!({ "result": { "objectId": name } })
                }
                // The page itself goes on waiting.
                "Runtime.evaluate" if asked.starts_with("boite.until") && is_page => continue,
                "Runtime.evaluate" if asked.starts_with("boite.until") => json!({ "result": { "value": true } }),
                "Runtime.evaluate" if asked.starts_with("boite.holds") => {
                    json!({ "result": { "value": if is_page { 0 } else { 1 } } })
                }
                "Runtime.evaluate" if is_page => json!({ "result": { "value": NAMES } }),
                "Runtime.evaluate" => json!({ "result": { "value": [] } }),
                "DOM.describeNode" if object == Some("left") => json!({ "node": {} }),
                "DOM.describeNode" => json!({ "node": { "frameId": object } }),
                _ => json!({}),
            };
            root.hear(&json!({ "id": order["id"], "result": result }).to_string());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn frames_that_leave_or_hang_hide_no_other() {
        let (orders, ordered) = unbounded_channel::<String>();
        let (root, _events) = Wire::new(orders).session("");
        let tab = Tab::attach(&root, "view", "page", None, None, unbounded_channel().0);
        let since = Instant::now();
        let holders = tokio::select! {
            holders = tab.holders("#wanted") => holders.unwrap(),
            () = browser(&root, ordered) => panic!("the browser is gone"),
        };
        assert_eq!(holders.iter().map(|(frame, count)| (&*frame.id, *count)).collect::<Vec<_>>(), [("has", 1)]);
        assert!(since.elapsed() < Duration::from_secs(4), "{:?}", since.elapsed());
    }

    #[tokio::test(start_paused = true)]
    async fn frames_that_hang_keep_nobody_waiting_for_another() {
        let (orders, ordered) = unbounded_channel::<String>();
        let (root, _events) = Wire::new(orders).session("");
        let tab = Tab::attach(&root, "view", "page", None, None, unbounded_channel().0);
        let wait = Wait { text: Some("wanted".into()), timeout_ms: Some(4_000), ..Wait::default() };
        tokio::select! {
            met = tab.wait(&wait) => met.unwrap(),
            () = browser(&root, ordered) => panic!("the browser is gone"),
        }
    }
}
