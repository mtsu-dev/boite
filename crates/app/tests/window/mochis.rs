//! What a person does with a mochi.

use super::Core;
use api::{
    accounts,
    mochis::{PutPicture, PutPictureParams, Save},
};
use serde_json::json;

/// Three pixels by three, all of a red.
const RED: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAMAAAADCAIAAADZSiLoAAAAEElEQVR4nGM4YaMBQQxYWACj8gqNnuHqhwAAAABJRU5ErkJggg==";

impl Core {
    /// A mochi of this name, that wears a picture.
    fn mochi(&self, name: &str, picture: &str) {
        self.runtime.block_on(async {
            let accounts = self.client.call::<accounts::List>(&api::Empty {}).await.unwrap();
            let account = accounts.iter().find(|account| account.provider_id == "echo").unwrap().id;
            let picture = PutPictureParams { data_url: picture.into(), thread_id: None };
            let avatar = self.client.call::<PutPicture>(&picture).await.unwrap().avatar;
            let runs = json!({
                "providerId": "echo", "accountId": account, "model": null, "effort": null, "permissionMode": "acceptEdits",
            });
            let value = json!({ "name": name, "selection": runs, "status": "active", "avatar": avatar });
            self.client.call::<Save>(&serde_json::from_value(json!({ "value": value })).unwrap()).await.unwrap();
        });
    }
}

#[test]
fn a_person_talks_to_a_mochi() {
    let Some(core) = Core::start("mochi") else { return };
    core.conversation("A garden", "Hello");
    let mut window = core.window();
    // The window hears of the one that comes while it is open.
    core.mochi("Olive", RED);
    window.until("its picture, in greys and in colours", |window| {
        let textures = window.ctx.tex_manager();
        textures.read().allocated().filter(|(_, texture)| texture.resolution == [3, 3]).count() == 2
    });
    // It said who it is.
    window.press("Olive, Done");
    window.see("Copy");
    window.write("/ask Thursday or Friday?");
    window.see("Olive, Needs you, Answer: Thursday or Friday?");
    // What a mochi may do is no choice for the next conversation.
    window.click("New conversation");
    window.see("Permission: Ask first");
}
