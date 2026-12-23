//! How a mochi works in Boite, which it is told beside its prompts whatever its person turned off: the block of its
//! tools alone goes with the guide of Boite. A person may write each block another way, or empty it.

use crate::{
    App, brain,
    error::Result,
    plugins,
    settings::settings,
    skills::{self, Reader},
    store::Db,
};

pub const ALL: &str = include_str!("guide.md");
/// The names of its blocks, in their order.
const BLOCKS: [&str; 9] = ["intro", "who", "talk", "alone", "memory", "wakes", "threads", TOOLS, "settings"];
const TOOLS: &str = "tools";

pub fn guide(app: &'static App, db: &Db) -> Result<String> {
    let (own, has_tools) = (settings(db)?.boite_instructions, brain::guides(db)?);
    let mut told = vec![];
    for (name, text) in BLOCKS.into_iter().zip(ALL.trim_end().split("\n\n")) {
        let text = own.get(&format!("mochi.{name}")).map_or(text, |own| own.trim());
        told.push(match name {
            TOOLS if has_tools => {
                let (skills, plugins) = (skills::told(app, db, Reader::Mochi)?, plugins::guide(app, db)?);
                [text, skills.trim_end(), &plugins].join("\n").trim().into()
            }
            TOOLS => skills::of_mochi(app),
            _ => text.to_string(),
        });
    }
    told.retain(|text| !text.is_empty());
    Ok(if told.is_empty() { String::new() } else { told.join("\n\n") + "\n" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_block_has_its_name() {
        let starts: Vec<_> = ALL.trim_end().split("\n\n").map(|text| text.lines().next().unwrap()).collect();
        assert_eq!(starts.len(), BLOCKS.len(), "{starts:?}");
        assert_eq!((starts[1], starts[7], starts[8]), ("## Who you are", "## Boite tools", "## Settings"));
    }
}
