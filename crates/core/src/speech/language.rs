//! The languages: which there are, and which a model knows.

use crate::error::{Error, Result, refuse};
use api::speech::Backend;

/// What has a name in English.
const KNOWN: &str = "\
    aa ab ae af ak am an ar as av ay az ba be bg bh bi bm bn bo br bs ca ce ch co cr cs cu cv cy da de \
    dv dz ee el en eo es et eu fa ff fi fj fo fr fy ga gd gl gn gu gv ha he hi ho hr ht hu hy hz ia id \
    ie ig ii ik in io is it iu iw ja ji jv jw ka kg ki kj kk kl km kn ko kr ks ku kv kw ky la lb lg li \
    ln lo lt lu lv mg mh mi mk ml mn mo mr ms mt my na nb nd ne ng nl nn no nr nv ny oc oj om or os pa \
    pi pl ps pt qu rm rn ro ru rw sa sc sd se sg sh si sk sl sm sn so sq sr ss st su sv sw ta te tg th \
    ti tk tl tn to tr ts tt tw ty ug uk ur uz ve vi vo wa wo xh yi yo za zh zu";
/// Cohere does not find out what it hears: it is told one of these.
const COHERE: [&str; 14] = ["ar", "de", "el", "en", "es", "fr", "it", "ja", "ko", "nl", "pl", "pt", "vi", "zh"];
const TINYASR: [&str; 6] = ["de", "en", "es", "fr", "it", "pt"];
const WHISTLE: [&str; 7] = ["en", "de", "fr", "es", "it", "nl", "pl"];

pub fn is_code(language: &str) -> bool {
    language.len() == 2 && language.bytes().all(|byte| byte.is_ascii_lowercase())
}

/// Refuses two letters that are no language, where somebody chooses them.
pub fn check(language: &str) -> Result<()> {
    if language.is_empty() || KNOWN.split(' ').any(|known| known == language) {
        return Ok(());
    }
    let why = "is no language code; use one such as en or fr, or empty for detection";
    Err(Error::Invalid(format!("speech.language: {language} {why}")))
}

/// Why a model that knows few languages cannot write in the one somebody chose.
pub fn trouble(backend: Option<Backend>, chosen: &str) -> Option<String> {
    let (name, known): (_, &[&str]) = match backend? {
        Backend::Cohere => ("Cohere", &COHERE),
        Backend::Tinyasr => ("TinyASR", &TINYASR),
        _ => return None,
    };
    (!chosen.is_empty() && !known.contains(&chosen)).then(|| {
        format!(
            "{name} does not transcribe \"{chosen}\"; it knows {}. Take another model or another language in the \
             Voice settings.",
            known.join(", ")
        )
    })
}

/// Refuses the same.
pub fn check_for(backend: Option<Backend>, chosen: &str) -> Result<()> {
    trouble(backend, chosen).map_or(Ok(()), |why| Err(Error::Refused(why)))
}

/// What Cohere is told: what was chosen, else what the interface speaks.
pub fn for_cohere<'a>(chosen: &'a str, interface: Option<&'a str>) -> Result<&'a str> {
    check_for(Some(Backend::Cohere), chosen)?;
    let known = interface.filter(|language| COHERE.contains(language));
    Ok(if chosen.is_empty() { known.unwrap_or("en") } else { chosen })
}

/// What Whistle is told, if anything.
pub fn for_whistle<'a>(chosen: &'a str, heard: Option<&'a str>) -> Result<Option<&'a str>> {
    if !chosen.is_empty() && !WHISTLE.contains(&chosen) {
        let all = WHISTLE.join(", ");
        refuse!(
            { "says": "speech-languages", "all": all },
            "Whistle supports {all}; choose one of these languages or automatic detection."
        );
    }
    let known = |language: &&str| WHISTLE.contains(language);
    Ok(Some(chosen).filter(known).or(heard.filter(known)))
}

/// What Whisper is told: its own word for a language that it heard in a preview will do.
pub fn for_whisper<'a>(chosen: &'a str, heard: Option<&'a str>) -> &'a str {
    if chosen.is_empty() { heard.unwrap_or("auto") } else { chosen }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_chosen_wins_over_what_was_heard() {
        assert_eq!(["", "de"].map(|chosen| for_whisper(chosen, Some("french"))), ["french", "de"]);
        assert_eq!(["", "de"].map(|chosen| for_whistle(chosen, Some("fr")).unwrap()), [Some("fr"), Some("de")]);
        assert_eq!(["", "de"].map(|chosen| for_cohere(chosen, Some("fr")).unwrap()), ["fr", "de"]);
        assert_eq!((for_whisper("", None), for_whistle("", Some("ja")).unwrap()), ("auto", None));
        assert_eq!(for_cohere("", Some("ru")).unwrap(), "en");
        assert!(for_whistle("ja", None).is_err() && for_cohere("ru", None).is_err());
        assert!(check_for(Some(Backend::Tinyasr), "nl").is_err() && check_for(Some(Backend::Tinyasr), "").is_ok());
    }
}
