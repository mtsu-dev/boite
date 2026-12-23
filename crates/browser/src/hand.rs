//! What an action does to an element: where the pointer goes for it, what is in its way, what it is left with.

use crate::{
    input::{bits, name_of},
    kit::Frame,
    tab::Tab,
};
use anyhow::{Context, Result, bail};
use api::browser::{Button, Click};
use serde::Deserialize;
use serde_json::json;
use std::time::{Duration, Instant};
use tokio::time::sleep;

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

impl Tab {
    pub(crate) fn main(&self) -> Frame {
        self.frames.lock()[0].clone()
    }

    /// The document that has a target: the page, or the frame that the ref names.
    pub(crate) fn frame_of(&self, target: &str) -> Result<Frame> {
        let named =
            target.trim().trim_start_matches('@').strip_prefix('e').and_then(|number| number.parse::<u32>().ok());
        // As `page.js` numbers them.
        let number = named.map_or(0, |number| match number / 10_000_000 {
            0 => number / 10_000,
            far => far - 1,
        });
        if named.is_some() && number == 0 {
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
        let frame = self.frame_of(target)?;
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
        let frame = self.frame_of(target)?;
        let spot = self.spot(&frame, target, "hovered", false).await?;
        if spot.over.is_some() {
            return frame.call("hover", &[target.into()]).await;
        }
        self.approach(spot.x, spot.y).await?;
        self.mouse("mouseMoved", spot.x, spot.y, json!({})).await
    }

    pub(crate) async fn tick(&self, target: &str, force: bool, wanted: bool) -> Result<Option<String>> {
        let frame = self.frame_of(target)?;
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
        let frame = self.frame_of(target)?;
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
        let frame = self.frame_of(target)?;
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
