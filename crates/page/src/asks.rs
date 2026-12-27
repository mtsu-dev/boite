//! What a page asks a person before it goes on: a word, a yes or a no, a name and a password. WebKit draws these in the
//! page, where nobody can press them: here they are windows of the desktop.

use crate::hands;
use gtk::{ButtonsType, DialogFlags, Entry, MessageDialog, MessageType, ResponseType, Window, prelude::*};
use std::cell::Cell;
use webkit2gtk::{
    AuthenticationRequestExt, Credential, CredentialPersistence, ScriptDialog, ScriptDialogType, WebView, WebViewExt,
};

pub fn hears(view: &WebView) {
    view.connect_script_dialog(|view, asked| {
        script(view, asked);
        true
    });
    view.connect_authenticate(|view, asked| {
        let host = asked.host().unwrap_or_default();
        let dialog = window(view, ButtonsType::OkCancel, &host);
        let [name, password] = [(); 2].map(|()| field(&dialog));
        password.set_visibility(false);
        let asked = Cell::new(Some(asked.clone()));
        dialog.connect_response(move |dialog, answer| {
            let Some(asked) = asked.take() else { return };
            if answer == ResponseType::Ok {
                let known = Credential::new(&name.text(), &password.text(), CredentialPersistence::ForSession);
                hands::signs(&asked, known);
            } else {
                asked.cancel();
            }
            dialog.close();
        });
        dialog.show();
        true
    });
}

fn script(view: &WebView, asked: &ScriptDialog) {
    let kind = asked.dialog_type();
    let buttons = if kind == ScriptDialogType::Alert { ButtonsType::Ok } else { ButtonsType::OkCancel };
    let dialog = window(view, buttons, &asked.message().unwrap_or_default());
    let written = (kind == ScriptDialogType::Prompt).then(|| {
        let field = field(&dialog);
        field.set_text(&asked.prompt_get_default_text().unwrap_or_default());
        field
    });
    // Closing the window answers once more.
    let asked = Cell::new(Some(asked.clone()));
    dialog.connect_response(move |dialog, answer| {
        let Some(asked) = asked.take() else { return };
        match (kind, answer == ResponseType::Ok, &written) {
            (ScriptDialogType::Prompt, true, Some(written)) => asked.prompt_set_text(&written.text()),
            (ScriptDialogType::Confirm | ScriptDialogType::BeforeUnloadConfirm, is_sure, _) => {
                asked.confirm_set_confirmed(is_sure);
            }
            _ => {}
        }
        // The page goes on from here.
        asked.close();
        dialog.close();
    });
    dialog.show();
}

/// A window that says this, under the name of the page, and goes with that page.
fn window(view: &WebView, buttons: ButtonsType, text: &str) -> MessageDialog {
    let dialog = MessageDialog::new(None::<&Window>, DialogFlags::empty(), MessageType::Other, buttons, text);
    dialog.set_title(&view.uri().unwrap_or_default());
    dialog.set_default_response(ResponseType::Ok);
    let shown = dialog.downgrade();
    view.connect_destroy(move |_| shown.upgrade().iter().for_each(|dialog| dialog.close()));
    dialog
}

fn field(dialog: &MessageDialog) -> Entry {
    let field = Entry::new();
    field.set_activates_default(true);
    field.show();
    dialog.content_area().add(&field);
    field
}
