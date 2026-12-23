//! One instruction, from the first word to the server until every button is up again.
//!
//! Derived from Dexter by Steelman Labs (<https://github.com/Steelman-Labs/dexter>, commit 959f53a5), licensed under
//! the Apache License, Version 2.0; see THIRD_PARTY_NOTICES.md. Modified for Boite.

use super::{
    link::Link,
    player::Player,
    wire::{Config, Heard, Part, Progress, Say},
};
use crate::{update::VERSION, windows::picture::jpeg_bytes};
use anyhow::{Context, Result, bail, ensure};
use api::desktop::{End, Pointed, Until};
use host::desktop::{Area, Motion, Mouse};
use image::RgbImage;
use std::time::Duration;
use tokio::{
    sync::{mpsc, oneshot},
    task::{JoinHandle, spawn_blocking},
    time::{Instant, sleep, sleep_until, timeout},
};

const HANDSHAKE: Duration = Duration::from_secs(10);
/// How long the server has to look at the screen it is shown, and to have its model ready.
const VIEW: Duration = Duration::from_secs(60);
const WARMUP: Duration = Duration::from_secs(120);
/// How long the model may say nothing.
const ANSWER: Duration = Duration::from_secs(10);
/// How long the display has to take the last of it.
const REST: Duration = Duration::from_secs(2);
const QUALITY: u8 = 50;

pub struct Order {
    pub url: String,
    pub key: Option<String>,
    pub session: String,
    pub instruction: String,
    pub limit: Duration,
    pub until: Until,
}

/// Where the mouse is, and what the screen shows with it.
type Seen = ((i32, i32), Vec<u8>);

struct Ask {
    motions: Vec<Motion>,
    part: Part,
    answer: oneshot::Sender<Result<Seen>>,
}

/// A mouse on a thread of its own: its display answers at once, and nobody else waits for it.
struct Hand {
    asks: mpsc::UnboundedSender<Ask>,
    holds: JoinHandle<()>,
}

impl Hand {
    fn new(mut mouse: Mouse) -> Self {
        let (asks, mut asked) = mpsc::unbounded_channel::<Ask>();
        let holds = spawn_blocking(move || {
            while let Some(Ask { motions, part, answer }) = asked.blocking_recv() {
                let _ = answer.send(act(&mut mouse, motions, part));
            }
        });
        Self { asks, holds }
    }

    async fn act(&self, motions: Vec<Motion>, part: Part) -> Result<Seen> {
        let (answer, seen) = oneshot::channel();
        let _ = self.asks.send(Ask { motions, part, answer });
        seen.await.context("the mouse was lost")?
    }

    /// Every button is up after it.
    async fn let_go(self) {
        drop(self.asks);
        let _ = timeout(REST, self.holds).await;
    }
}

fn act(mouse: &mut Mouse, motions: Vec<Motion>, Part { x, y, w, h }: Part) -> Result<Seen> {
    motions.into_iter().try_for_each(|motion| mouse.go(motion))?;
    let at = mouse.at()?;
    let picture = mouse.sees(Area { x, y, width: w, height: h })?;
    let picture = RgbImage::from_raw(picture.width, picture.height, picture.pixels).context("half a picture came")?;
    Ok((at, jpeg_bytes(&picture, QUALITY)?))
}

/// Has the server carry it out with this mouse, until that is done, its time is over or somebody stops it.
pub async fn play(order: &Order, mouse: Mouse, stop: impl Future<Output = ()>) -> Result<Pointed> {
    let mut stop = std::pin::pin!(stop);
    let (width, height) = mouse.size();
    let screen = Part { x: 0, y: 0, w: width.try_into()?, h: height.try_into()? };
    let mut link = tokio::select! {
        biased;
        () = &mut stop => bail!("stopped while connecting to the Dexter server"),
        link = Link::open(&order.url, order.key.as_deref(), order.session.clone()) => link?,
    };
    let hand = Hand::new(mouse);
    let begun = tokio::select! {
        biased;
        () = &mut stop => Err(anyhow::anyhow!("stopped before the mouse moved")),
        begun = begin(&mut link, &hand, screen, &order.instruction) => begun,
    };
    let done = match begun {
        Ok((config, part)) => {
            let (since, mut count) = (Instant::now(), Count::default());
            let end = tokio::select! {
                biased;
                () = stop => Ok(End::Stopped),
                () = sleep(order.limit) => Ok(End::TimedOut),
                end = follow(&mut link, &hand, &config, part, order.until, &mut count) => end,
            };
            let seconds = (since.elapsed().as_secs_f64() * 100.0).round() / 100.0;
            end.map(|end| Pointed { end, steps: count.steps, frames: count.frames, seconds, model: config.model })
        }
        Err(error) => Err(error),
    };
    hand.let_go().await;
    link.close().await;
    done
}

/// Shows the server the screen, waits for its model and says what to do.
async fn begin(link: &mut Link, hand: &Hand, screen: Part, instruction: &str) -> Result<(Config, Part)> {
    link.say(&Say::hello(&VERSION)).await?;
    let config = |heard| if let Heard::Config(config) = heard { Ok(config) } else { Err(heard) };
    let config = link.expect("server_config", HANDSHAKE, config).await?;
    config.check()?;

    link.say(&Say::View { display: screen, wanted: screen }).await?;
    let view = |heard| match heard {
        Heard::View(part) => Ok(Ok(part)),
        Heard::NoView(why) => Ok(Err(why)),
        other => Err(other),
    };
    let part = match link.expect("view_set", VIEW, view).await? {
        Ok(part) => part,
        Err(why) => bail!("the Dexter server refused the view of the desktop: {why}"),
    };
    let Part { x, y, w, h } = part;
    let is_inside = x >= 0 && y >= 0 && w <= screen.w - x && h <= screen.h - y;
    let (width, height) = (screen.w, screen.h);
    ensure!(is_inside, "the Dexter server asked for {w}x{h} at ({x}, {y}), outside the {width}x{height} desktop");

    let (_, frame) = hand.act(vec![], part).await?;
    link.say(&Say::Warmup { frame: &frame }).await?;
    link.expect("warmup_done", WARMUP, |heard| matches!(heard, Heard::Warm).then_some(()).ok_or(heard)).await?;
    link.say(&Say::SessionBegin { session_id: &link.session }).await?;
    link.expect("session_ready", HANDSHAKE, |heard| matches!(heard, Heard::Ready).then_some(()).ok_or(heard)).await?;
    link.say(&Say::Instruction { session_id: &link.session, text: instruction, frame_id: 0 }).await?;
    Ok((config, part))
}

#[derive(Default)]
struct Count {
    steps: u32,
    frames: u32,
}

/// Plays what the model says, and shows it what comes of it, until it is done.
async fn follow(
    link: &mut Link,
    hand: &Hand,
    config: &Config,
    part: Part,
    until: Until,
    count: &mut Count,
) -> Result<End> {
    let mut player = Player::new(config, part, until);
    let (begun, often) = (Instant::now(), f64::from(config.control_hz.get()));
    let (mut heard_at, mut came, mut last, mut ending) = (begun, vec![], -1, None);
    loop {
        let next = begun + Duration::from_secs_f64((last + 1) as f64 / often);
        tokio::select! {
            heard = link.hear() => match heard? {
                Heard::Steps(steps) => came.push(steps),
                _ => bail!("the Dexter server spoke out of turn"),
            },
            () = sleep_until(next) => {
                let since = begun.elapsed().as_secs_f64();
                let frame = ((since * often) as i64).max(last + 1);
                for steps in came.drain(..) {
                    heard_at = Instant::now();
                    count.steps += 1;
                    let progress = steps.step_status;
                    let over = player.take(steps, frame);
                    let end = match progress {
                        Progress::Complete => End::Complete,
                        Progress::Impossible => End::Impossible,
                        Progress::None => continue,
                    };
                    if until == Until::Done {
                        ending.get_or_insert((end, over));
                    }
                }
                let (at, picture) = hand.act(player.play(frame), part).await?;
                let (state, request) = player.told(frame, at);
                let session_id = &link.session;
                let said = Say::Obs { session_id, frame: &picture, state, frame_id: frame, t: since, request };
                if link.try_say(&said)? {
                    count.frames += 1;
                } else if request {
                    player.unasked();
                }
                if player.is_released {
                    return Ok(End::Released);
                }
                if let Some((end, over)) = ending && frame + 1 >= over {
                    return Ok(end);
                }
                ensure!(heard_at.elapsed() < ANSWER, "the model gave no answer for {} s", ANSWER.as_secs());
                last = frame;
            }
        }
    }
}
