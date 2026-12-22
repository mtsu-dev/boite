//! What a person does in a page they watch: where they point is a point of a picture of it.

use crate::{input::SHIFT, tab::Tab};
use anyhow::{Context, Result, bail};
use api::browser::{Direction, Gesture, Picker, Point, PointerAction, SelectionAnswer, Sizing};
use serde_json::json;

/// A page follows a drag that goes through some points, not one that jumps.
const DRAG: u32 = 4;

impl Tab {
    /// Does it in a page of `width` by `height`. A list that was opened comes back, for whoever watches to draw it.
    pub async fn gesture(&self, gesture: &Gesture, width: u32, height: u32) -> Result<Option<Picker>> {
        let side = |part: f64, whole: u32| (part * f64::from(whole)).min(f64::from(whole) - 1.0);
        let on = |at: &Point| (side(at.x, width), side(at.y, height));
        self.wake().await?;
        self.drive();
        match gesture {
            Gesture::Tap { at, count, shift, .. } => {
                let ((x, y), count) = (on(at), count.unwrap_or(1));
                if count == 1 && !shift {
                    let picker: Option<Picker> = self.main().call("picker", &[json!(x), json!(y)]).await?;
                    if picker.is_some() {
                        self.mouse("mouseMoved", x, y, json!({})).await?;
                        return Ok(picker);
                    }
                }
                self.click_nth(x, y, count, if *shift { SHIFT } else { 0 }).await?;
            }
            Gesture::Choose { at, index, label, .. } => {
                let (x, y) = on(at);
                self.main().call::<()>("choose", &[json!(x), json!(y), json!(index), json!(label)]).await?;
            }
            Gesture::Drag { from, to, .. } => self.drag(on(from), on(to)).await?,
            Gesture::Pointer { action, at, buttons, .. } => self.point(*action, on(at), buttons == &Some(1)).await?,
            Gesture::Text { text } => {
                if !self.main().call::<bool>("editable", &[]).await? {
                    bail!("Tap a text field in the page first.");
                }
                self.session.order("Input.insertText", json!({ "text": text })).await?;
            }
            Gesture::Press { keys } => {
                for key in keys {
                    self.press(key).await?;
                }
            }
            Gesture::Key { key } => self.press(key).await?,
            Gesture::SelectAll => self.press("Control+a").await?,
            Gesture::Scroll { x, y, at } => {
                // Where the finger began, so that what scrolls there moves and not the page around it.
                let (left, top) = on(at.as_ref().unwrap_or(&Point { x: 0.5, y: 0.5 }));
                self.mouse("mouseWheel", left, top, json!({ "deltaX": x, "deltaY": y })).await?;
            }
            Gesture::Viewport { width, height, fit, follow } => {
                // The panel of a viewer changes by itself. It does not undo what somebody chose.
                if !(*follow && self.page().sizing == Sizing::Pinned) {
                    self.resize(Some((*width, *height)), if *fit { Sizing::Fit } else { Sizing::Pinned }).await?;
                }
            }
            Gesture::ResetViewport => self.resize(None, Sizing::Pinned).await?,
            Gesture::Navigate { url } => drop(self.leave_for(url).await?),
            Gesture::History { direction } => self.travel(*direction).await?,
            Gesture::Reload => self.travel(Direction::Reload).await?,
        }
        Ok(None)
    }

    /// A person acts in the page now: its pictures come faster for a while.
    fn drive(&self) {
        self.driven.send_replace(Some(tokio::time::Instant::now()));
    }

    /// The first click of two, or the second: a person who clicks twice sends both.
    async fn click_nth(&self, x: f64, y: f64, nth: u32, held: u32) -> Result<()> {
        self.mouse("mouseMoved", x, y, json!({ "modifiers": held })).await?;
        let mut event = json!({ "button": "left", "buttons": 1, "clickCount": nth, "modifiers": held });
        self.mouse("mousePressed", x, y, event.clone()).await?;
        event["buttons"] = 0.into();
        self.mouse("mouseReleased", x, y, event).await
    }

    async fn drag(&self, from: (f64, f64), to: (f64, f64)) -> Result<()> {
        self.point(PointerAction::Down, from, true).await?;
        for step in 1..=DRAG {
            let part = f64::from(step) / f64::from(DRAG);
            let between = (from.0 + (to.0 - from.0) * part, from.1 + (to.1 - from.1) * part);
            self.point(PointerAction::Move, between, true).await?;
        }
        self.point(PointerAction::Up, to, false).await
    }

    /// The mouse of a person as it moves, with its button down or not.
    async fn point(&self, action: PointerAction, (x, y): (f64, f64), down: bool) -> Result<()> {
        let left = |buttons| json!({ "button": "left", "buttons": buttons, "clickCount": 1 });
        match action {
            PointerAction::Move if down => {
                *self.held.lock() = Some((x, y));
                self.mouse("mouseMoved", x, y, json!({ "button": "left", "buttons": 1 })).await
            }
            PointerAction::Move => self.mouse("mouseMoved", x, y, json!({})).await,
            PointerAction::Down => {
                *self.held.lock() = Some((x, y));
                self.mouse("mouseMoved", x, y, json!({})).await?;
                self.mouse("mousePressed", x, y, left(1)).await
            }
            PointerAction::Up => {
                *self.held.lock() = None;
                self.mouse("mouseReleased", x, y, left(0)).await
            }
        }
    }

    /// Lets go of the button that a person who left still held.
    pub async fn let_go(&self) {
        let held = self.held.lock().take();
        if let Some(at) = held {
            let _ = self.point(PointerAction::Up, at, false).await;
        }
    }

    /// What is selected in the page, but for a password.
    pub async fn selection(&self) -> Result<SelectionAnswer> {
        self.main().call("selection", &[]).await.context("the page could not be read")
    }
}
