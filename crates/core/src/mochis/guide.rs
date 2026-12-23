//! How a mochi works in Boite, which it is told beside its prompts whatever its person turned off: the block of its
//! tools alone goes with the guide of Boite.

use crate::{
    App, brain,
    error::Result,
    guide::{Words, names},
    plugins,
    skills::{self, Reader},
    store::Db,
};

const TOOLS: &str = "mochi.tools";

pub fn guide(app: &'static App, db: &Db, words: &Words) -> Result<String> {
    let has_tools = brain::guides(db)?;
    let mut told = vec![];
    for name in names().filter(|name| name.starts_with("mochi.")) {
        told.push(match name {
            TOOLS if has_tools => {
                let (skills, plugins) = (skills::told(app, db, words, Reader::Mochi)?, plugins::guide(app, db)?);
                [words.get(name), skills.trim_end(), &plugins].join("\n").trim().into()
            }
            TOOLS => skills::of_mochi(app),
            _ => words.get(name).to_string(),
        });
    }
    Ok(told.into_iter().filter(|text| !text.is_empty()).map(|text| text + "\n\n").collect())
}
