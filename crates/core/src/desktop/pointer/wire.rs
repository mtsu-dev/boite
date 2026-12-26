//! What Boite and a Dexter server say to each other: maps of MessagePack, each with its `type`.
//!
//! Derived from Dexter by Steelman Labs (<https://github.com/Steelman-Labs/dexter>, commit 959f53a5), licensed under
//! the Apache License, Version 2.0; see THIRD_PARTY_NOTICES.md. Modified for Boite.

use crate::reading::{self, Misread};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, Serializer, de::DeserializeOwned};
use serde_json::Value;
use std::num::NonZeroU32;

const VERSION: i64 = 106;

/// A part of a screen, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// What Boite says.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Say<'a> {
    Config {
        protocol_version: i64,
        package_version: &'a str,
        platform: &'a str,
        features: [&'a str; 0],
    },
    View {
        display: Part,
        wanted: Part,
    },
    Warmup {
        #[serde(serialize_with = "bytes")]
        frame: &'a [u8],
    },
    SessionBegin {
        session_id: &'a str,
    },
    Instruction {
        session_id: &'a str,
        text: &'a str,
        frame_id: i64,
    },
    /// What the screen shows and where the mouse is: across, down, both buttons and the wheel.
    Obs {
        session_id: &'a str,
        #[serde(serialize_with = "bytes")]
        frame: &'a [u8],
        state: [f64; 5],
        frame_id: i64,
        t: f64,
        /// Whether the model is to say what comes next.
        request: bool,
    },
    SessionEnd {
        session_id: &'a str,
    },
}

fn bytes<S: Serializer>(bytes: &&[u8], to: S) -> Result<S::Ok, S::Error> {
    to.serialize_bytes(bytes)
}

impl Say<'_> {
    pub fn hello(version: &str) -> Say<'_> {
        Say::Config { protocol_version: VERSION, package_version: version, platform: "linux", features: [] }
    }
}

/// What the server says.
#[derive(Debug)]
pub enum Heard {
    Config(Config),
    View(Part),
    NoView(String),
    Warm,
    Ready,
    Steps(Steps),
    Ended,
}

impl Heard {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Config(_) => "server_config",
            Self::View(_) => "view_set",
            Self::NoView(_) => "view_refused",
            Self::Warm => "warmup_done",
            Self::Ready => "session_ready",
            Self::Steps(_) => "actions",
            Self::Ended => "session_ended",
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Config {
    protocol_version: i64,
    /// How often in a second the mouse moves.
    pub control_hz: NonZeroU32,
    image_schedule: Schedule,
    pub play: Feel,
    combine: Combine,
    allowed_features: Vec<String>,
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Schedule {
    request_stride: NonZeroU32,
    image_on_every_capture: bool,
}

/// From where on what the model says counts.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct Feel {
    pub button_threshold: f64,
    pub cursor_deadzone: f64,
    pub scroll_threshold: f64,
    pub scroll_gain: f64,
}

#[derive(Debug, Deserialize)]
struct Combine {
    name: String,
}

impl Config {
    /// How many rows there are at least from one question to the next.
    pub fn stride(&self) -> i64 {
        self.image_schedule.request_stride.get().into()
    }

    /// Refuses a server whose model works in another way than the one Boite plays.
    pub fn check(&self) -> Result<()> {
        let Feel { button_threshold, cursor_deadzone, scroll_threshold, scroll_gain } = self.play;
        let feel = [button_threshold, cursor_deadzone, scroll_threshold, scroll_gain];
        ensure!(
            feel.iter().all(|number| number.is_finite()),
            "bad server_config message: play: expected finite numbers"
        );
        if !self.allowed_features.is_empty() {
            bail!("the server granted {}, which this client did not ask for", self.allowed_features.join(", "));
        }
        if self.combine.name != "play_steps" {
            let rule = &self.combine.name;
            bail!("this client plays step models only, the server's combine rule is {rule}");
        }
        if !self.image_schedule.image_on_every_capture {
            bail!("this client plays models that read an image of every capture, the server's model does not");
        }
        Ok(())
    }
}

/// What the mouse does in the next moments, one row for each.
#[derive(Debug, Deserialize)]
pub struct Steps {
    session_id: String,
    /// Across and down as parts of the screen, both buttons, and the wheel.
    pub rows: Vec<[f64; 5]>,
    first_frame_id: i64,
    read_frame_id: i64,
    #[serde(default)]
    pub step_status: Progress,
}

/// What the model says of the whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Progress {
    #[default]
    None,
    Complete,
    Impossible,
}

impl Steps {
    /// How long before these the model saw the screen.
    pub fn delay(&self) -> i64 {
        self.first_frame_id - self.read_frame_id
    }

    fn check(self) -> Result<Self> {
        ensure!(!self.rows.is_empty(), "actions carry no rows");
        ensure!(self.rows.iter().flatten().all(|number| number.is_finite()), "rows: expected finite numbers");
        let (first, read) = (self.first_frame_id, self.read_frame_id);
        ensure!(first > read, "first_frame_id {first} is not after read_frame_id {read}");
        Ok(self)
    }
}

/// `None` is what needs no answer, and what is about another session.
pub fn read(message: &[u8], session: &str) -> Result<Option<Heard>> {
    #[derive(Deserialize)]
    struct Kind {
        r#type: String,
    }
    #[derive(Deserialize)]
    struct View {
        capture: Part,
    }
    #[derive(Deserialize)]
    struct NoView {
        reason: String,
    }
    fn whole<T: DeserializeOwned>(message: &str) -> Result<T> {
        reading::read(message).map_err(|Misread { path, reason }| anyhow::anyhow!("{path}: {reason}"))
    }
    let message = &*rmp_serde::from_slice::<Value>(message)?.to_string();
    let kind = whole::<Kind>(message)?.r#type;
    let heard = || {
        Ok(Some(match kind.as_str() {
            "server_config" => {
                let config: Config = whole(message)?;
                let theirs = config.protocol_version;
                ensure!(theirs == VERSION, "protocol version {theirs} is not {VERSION}, the one this client speaks");
                Heard::Config(config)
            }
            "view_set" => {
                let part = whole::<View>(message)?.capture;
                ensure!(part.w > 0 && part.h > 0, "capture needs a positive size, got {}x{}", part.w, part.h);
                Heard::View(part)
            }
            "view_refused" => Heard::NoView(whole::<NoView>(message)?.reason),
            "warmup_done" => Heard::Warm,
            "session_ready" => Heard::Ready,
            "session_ended" => Heard::Ended,
            "actions" => {
                let steps = whole::<Steps>(message)?.check()?;
                if steps.session_id != session {
                    return Ok(None);
                }
                Heard::Steps(steps)
            }
            "obs_ack" | "keepalive" => return Ok(None),
            _ => bail!("nobody knows this type"),
        }))
    };
    heard().with_context(|| format!("bad {kind} message"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn heard(message: &Value) -> Result<Option<Heard>, String> {
        read(&rmp_serde::to_vec_named(message).unwrap(), "here").map_err(|error| format!("{error:#}"))
    }

    #[test]
    fn a_picture_travels_as_bytes_and_the_rest_by_its_names() {
        let state = [0.5, 0.25, 1.0, 0.0, 0.0];
        let said = Say::Obs { session_id: "here", frame: &[9, 8], state, frame_id: 3, t: 0.1, request: true };
        let said = rmp_serde::to_vec_named(&said).unwrap();
        // The type of two bytes, their number, and they.
        assert!(said.windows(4).any(|four| four == [0xc4, 2, 9, 8]));
        assert!(
            rmp_serde::from_slice::<Value>(&rmp_serde::to_vec_named(&Say::hello("1")).unwrap()).unwrap()
                == json!({ "type": "config", "protocol_version": 106, "package_version": "1", "platform": "linux", "features": [] })
        );
    }

    #[test]
    fn a_bad_message_says_what_is_wrong_with_it() {
        let steps = |rows: Value, first: i64| json!({ "type": "actions", "session_id": "here", "rows": rows, "first_frame_id": first, "read_frame_id": 1 });
        let row = [0, 0, 1, 0, 0];
        for (message, why) in [
            (steps(json!([[0, 0, 0, 0, "x"]]), 2), "bad actions message: rows[0][4]:"),
            (steps(json!([]), 2), "actions carry no rows"),
            (steps(json!([row]), 1), "first_frame_id 1 is not after read_frame_id 1"),
            (json!({ "type": "server_config", "protocol_version": 106 }), "missing field `control_hz`"),
            (json!({ "type": "view_set", "capture": { "x": 0, "y": 0, "w": 0, "h": 5 } }), "a positive size"),
            (json!({ "type": "song" }), "bad song message"),
        ] {
            let said = heard(&message).unwrap_err();
            assert!(said.contains(why), "{said}");
        }
        let mut good = steps(json!([row]), 4);
        good["step_status"] = json!("complete");
        let Ok(Some(Heard::Steps(steps))) = heard(&good) else { panic!("these are steps") };
        assert_eq!((steps.delay(), steps.step_status), (3, Progress::Complete));
        good["session_id"] = json!("elsewhere");
        assert!(heard(&good).unwrap().is_none() && heard(&json!({ "type": "keepalive" })).unwrap().is_none());
    }
}
