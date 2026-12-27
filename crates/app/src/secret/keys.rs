//! Finds the keys and passwords in a text that a person pastes.

use regex::Regex;
use std::{collections::HashSet, ops::Range, sync::LazyLock};
use zeroize::Zeroizing;

/// What the keys of known makers look like, wherever they are in a text. A key of several parts is one key.
const FORMATS: [&str; 8] = [
    r"\b(?:sk-|gsk_|hf_|xai-|r8_|pplx-|tvly-|exa-|sk_|AIza|GOCSPX-|pcsk_|lsv2_|nvapi-|xoxe-)[\w-]{16,}",
    r"\b(?:gh[pousr]_|github_pat_|gl(?:pat|dt|rt|cbt|ptt|soat|oat|ft|agent|imt|ffct)-|npm_|pypi-|nuget_|dckr_pat_|pul-|tfp_)[\w-]{16,}",
    r"\b(?:AKIA|ASIA)[A-Z0-9]{16}\b",
    r"\b(?:do[por]_v1_|vercel_|vcp_|nfp_|flyv1_|sb_secret_|sbp_|rnd_|vke_|hvs\.|hvb\.|ya29\.)[\w-]{16,}(?:\.[\w-]+)*",
    r"\b(?:rk_(?:live|test)_|whsec_|sq0(?:atp|csp)-|shp(?:at|ca|pa|ss)_|xox[baprs]-|xapp-|ntn_|lin_api_|re_)[\w-]{16,}",
    r"\b(?:secret_|key-)[a-zA-Z0-9]{32,}\b",
    r"\b(?:eyJ[\w-]{5,}\.[\w-]+\.[\w-]+|SG\.[\w-]{22}\.[\w-]{43}|[MNO][\w-]{22,27}\.[\w-]{6}\.[\w-]{25,})",
    r"https://(?:hooks\.slack\.com/services/[\w-]+/[\w-]+|(?:canary\.|ptb\.)?discord(?:app)?\.com/api(?:/v[\d]+)?/webhooks/[\d]+)/[\w-]{16,}",
];
/// What a key or a password is called.
const NAME: &str = r"(?:[a-z][\w-]{0,62})?(?:api[_ -]?key|cl[ée] api|access[_-]?key(?:[_-]?id)?|account[_-]?key|token|secret(?:[_-]?key)?|password|passwd)";
/// The first line of a private key. Its last one says the same.
const PRIVATE: &str = r"-----BEGIN ((?:RSA |EC |DSA |OPENSSH |ENCRYPTED |PGP )?PRIVATE KEY(?: BLOCK)?)-----";
/// How many letters there may be between the two.
const LONGEST: usize = 16384;

/// The value beside what says that it is one, which stays: a user, a header, a command, another key.
const BESIDE: [&str; 5] = [
    r"(?:\b|/bot)([\d]{6,12}:[\w-]{35})",
    r#"(?i)\b(?:bearer|authorization["']?[ \t]*[:=][ \t]*["']?(?:bearer|basic|bot|token|apikey))[ \t]+([\w+~./=-]{8,})"#,
    r#"\b(?:AKIA|ASIA)[A-Z0-9]{16}["']?[\s,;:|]{1,4}["']?([a-zA-Z0-9/+]{40})(?:[^\w/+]|$)"#,
    r"(?i)\b[a-z][\w+.-]{0,30}://[^\s/:@]*:([^\s/@]+)@",
    r#"(?:^|\s)(?:-u|--user)[ \t]+["']?[^\s:'"]+:([^\s'"]+)"#,
];

/// Letters and digits are those of ASCII: what a key is made of.
fn made(pattern: &str) -> Regex {
    let pattern = pattern.replace(r"\w", "0-9A-Za-z_").replace(r"\d", "0-9").replace(r"\b", r"(?-u:\b)");
    Regex::new(&pattern).expect("a pattern of this file")
}

struct Patterns {
    formats: Vec<Regex>,
    beside: Vec<Regex>,
    given: Regex,
    private: Regex,
    lines: Regex,
    word: Regex,
    placeholder: Regex,
    code: Regex,
    path: Regex,
    snake: Regex,
}

static PATTERNS: LazyLock<Patterns> = LazyLock::new(|| {
    // In the address of a page & and # end a value. In a password they can be part of it.
    let given = format!(
        r#"(?i)[?&](?:{NAME}|key|sig)=([^\s"'`,;#&)}}\]]+)|(?:\b{NAME}["']?[ \t]*[:=][ \t]*|--{NAME}[ \t]+)(?:"([^"\r\n]+)"|'([^'\r\n]+)'|([^\s"'`,;)}}\]]+))"#
    );
    Patterns {
        formats: FORMATS.iter().copied().map(made).collect(),
        beside: BESIDE.iter().copied().map(made).collect(),
        given: made(&given),
        private: made(PRIVATE),
        lines: made(r"(?mR)^[ \t]*[\w+/-]{24,256}={0,2}(?:[ \t,;]+[\w+/-]{24,256}={0,2})*[ \t]*$"),
        word: made(r"[\w+/-]+={0,2}"),
        placeholder: made(r"(?i)^(?:secret:sec_|\$|<|\*+|\.+|your[_-]|example|changeme)"),
        code: made(r"(?i)^(?:(?:undefined|null|true|false|none|string)$|process\.env\.|[a-z_$][\w$.]*[(\[])"),
        path: made(r"(?i)^[a-z_$][\w$]*(?:\.[\w$]+)+$"),
        snake: made(r"^(?:sk|re)(?:[-_][a-z]{1,12}){3,}$"),
    }
});

/// Whether this is a value, and not what stands for one or the code that reads it.
fn is_literal(value: &str, quoted: bool) -> bool {
    let all = &*PATTERNS;
    if value.chars().count() < 8 || all.placeholder.is_match(value) {
        return false;
    }
    quoted
        || !all.code.is_match(value) && (value.contains(|one: char| one.is_ascii_digit()) || !all.path.is_match(value))
}

/// Whether a word that nothing names looks like a key. Only asked of a line made of such words: the hash in a sentence
/// and the path in a program are left alone.
fn is_opaque(value: &str) -> bool {
    let has = |is: fn(&char) -> bool| value.chars().any(|one| is(&one));
    if value.starts_with('/') || value.starts_with("sec_paste_") {
        return false;
    }
    let digit = has(char::is_ascii_digit);
    if matches!(value.len(), 32 | 64) && value.bytes().all(|one| one.is_ascii_hexdigit()) {
        return digit && has(char::is_ascii_alphabetic);
    }
    let kinds = value.chars().collect::<HashSet<_>>().len();
    digit && has(char::is_ascii_lowercase) && has(char::is_ascii_uppercase) && kinds >= 16
}

fn found(text: &str) -> Vec<Range<usize>> {
    let (all, mut spans) = (&*PATTERNS, Vec::new());
    for one in all.given.captures_iter(text) {
        let bare = one.get(4);
        let Some(value) = one.get(1).or(one.get(2)).or(one.get(3)).or(bare) else { continue };
        if is_literal(value.as_str(), bare.is_none()) && !starts(&one[0], "secret:sec_") {
            spans.push(value.range());
        }
    }
    for one in all.beside.iter().flat_map(|pattern| pattern.captures_iter(text)) {
        let Some(value) = one.get(1) else { continue };
        let said = value.as_str();
        // A short word after Bearer is one of a sentence.
        let word = said.strip_suffix('.').unwrap_or(said);
        let is_word = (8..=19).contains(&word.len()) && word.bytes().all(|one| one.is_ascii_lowercase());
        let bearer = starts(&one[0], "bearer ") || starts(&one[0], "bearer\t");
        if is_literal(said, true) && !(bearer && is_word) {
            spans.push(value.range());
        }
    }
    for line in all.lines.find_iter(text) {
        let words = all.word.find_iter(line.as_str()).filter(|word| is_opaque(word.as_str()));
        spans.extend(words.map(|word| line.start() + word.start()..line.start() + word.end()));
    }
    let known = all.formats.iter().flat_map(|format| format.find_iter(text));
    spans.extend(known.filter(|one| !all.snake.is_match(one.as_str())).map(|one| one.range()));
    for one in all.private.captures_iter(text) {
        let (begins, inside) = (one.get_match().start(), one.get_match().end());
        let last = format!("-----END {}-----", &one[1]);
        if let Some(tall) = text[inside..].find(&last).filter(|tall| (1..=LONGEST).contains(tall)) {
            spans.push(begins..inside + tall + last.len());
        }
    }
    spans
}

fn starts(text: &str, with: &str) -> bool {
    text.get(..with.len()).is_some_and(|start| start.eq_ignore_ascii_case(with))
}

/// A text with keys in it.
pub struct Keys {
    text: Zeroizing<String>,
    /// Where each one is, and which of the values it is.
    places: Vec<(Range<usize>, usize)>,
    /// Where each value is the first time.
    values: Vec<Range<usize>>,
}

impl Keys {
    pub fn of(text: &str) -> Option<Self> {
        let mut spans = found(text);
        spans.sort_by_key(|span| (span.start, usize::MAX - span.end));
        let (mut places, mut values, mut at) = (Vec::new(), Vec::<Range<usize>>::new(), 0);
        for span in spans.into_iter().filter(|span| !span.is_empty()) {
            if span.start < at {
                continue;
            }
            at = span.end;
            let same = values.iter().position(|known| text[known.clone()] == text[span.clone()]);
            let which = same.unwrap_or_else(|| {
                values.push(span.clone());
                values.len() - 1
            });
            places.push((span, which));
        }
        (!values.is_empty()).then(|| Self { text: Zeroizing::new(text.to_string()), places, values })
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn value(&self, which: usize) -> &str {
        &self.text[self.values[which].clone()]
    }

    /// All of the text, as it was pasted.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text with something else in the place of each value.
    pub fn replaced(&self, with: &[impl AsRef<str>]) -> Option<String> {
        let (mut text, mut at) = (String::new(), 0);
        for (span, which) in &self.places {
            text += &self.text[at..span.start];
            text += with.get(*which)?.as_ref();
            at = span.end;
        }
        Some(text + &self.text[at..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> (Vec<String>, String) {
        let Some(keys) = Keys::of(text) else { return Default::default() };
        let values: Vec<_> = (0..keys.len()).map(|which| keys.value(which).to_string()).collect();
        let refs: Vec<_> = (1..=keys.len()).map(|which| format!("ref{which}")).collect();
        (values, keys.replaced(&refs).unwrap())
    }

    fn sample() -> String {
        "sample".repeat(6)
    }

    #[test]
    fn known_keys_are_found_in_a_sentence_and_the_rest_stays() {
        let prefixes = "sk- sk-ant-api03- sk-proj- gsk_ hf_ xai- r8_ pplx- tvly- exa- pcsk_ lsv2_ nvapi- xoxe- ghp_ gho_ \
            ghs_ github_pat_ glpat- gldt- glsoat- npm_ pypi- nuget_ dckr_pat_ pul- hvs. hvb. tfp_ dop_v1_ dor_v1_ vercel_ \
            vcp_ nfp_ flyv1_ sb_secret_ sbp_ ya29. GOCSPX- sk_live_ rk_test_ whsec_ sq0atp- shpat_ xoxb- xapp- ntn_ \
            secret_ lin_api_ re_ key-";
        for prefix in prefixes.split_whitespace() {
            assert_eq!(read(&format!("Use ({prefix}{}).", sample())).1, "Use (ref1).", "{prefix}");
        }
        let key = format!("sk-{}", sample());
        let (values, text) =
            read(&format!("Use {key} here.\nAPI_KEY=\"{key}\"\nACCESS_TOKEN='another test value' # local"));
        assert_eq!(values, [&key, "another test value"]);
        assert_eq!(text, "Use ref1 here.\nAPI_KEY=\"ref1\"\nACCESS_TOKEN='ref2' # local");

        let pem = |end| format!("-----BEGIN OPENSSH PRIVATE KEY-----\n{}\n-----END {end}PRIVATE KEY-----", sample());
        let whole = [
            format!("AKIA{}", "A".repeat(16)),
            format!("AIza{}", "a".repeat(35)),
            format!("{}.sample.{}", "M".repeat(24), "a".repeat(27)),
            format!("123456789:{}", "b".repeat(35)),
            format!("SG.{}.{}", "a".repeat(22), "b".repeat(43)),
            format!("eyJ{0}.eyJ{0}.{0}", sample()),
            pem("OPENSSH "),
        ];
        assert_eq!(read(&whole.join(", ")), (whole.to_vec(), "ref1, ref2, ref3, ref4, ref5, ref6, ref7".into()));
        assert_eq!(read(&pem("RSA ")).0, [""; 0], "it has no end");
    }

    #[test]
    fn what_is_beside_a_value_says_that_it_is_one() {
        let secret = "aB/c+3ZK".repeat(5);
        let bot = format!("123456789:{}", "b".repeat(35));
        let hook = format!("https://hooks.slack.com/services/T{0}/B{0}/{0}", sample());
        for (text, left) in [
            (format!("AKIA{},{secret}", "A".repeat(16)), "ref1,ref2".to_string()),
            (
                format!("Use {hook}, https://api.telegram.org/bot{bot}/x"),
                "Use ref1, https://api.telegram.org/botref2/x".into(),
            ),
            (
                "curl -u admin:pass1234 https://a.test db://app:pass5678@b".into(),
                "curl -u admin:ref1 https://a.test db://app:ref2@b".into(),
            ),
            ("DB_PASSWORD=Xy7#kq9!Lm&2Pw".into(), "DB_PASSWORD=ref1".into()),
            ("https://a.test/?token=opaque+sample&b=1".into(), "https://a.test/?token=ref1&b=1".into()),
            ("Clé API : opaque+sample/test==".into(), "Clé API : ref1".into()),
            ("run --api-key opaque+sample/test==".into(), "run --api-key ref1".into()),
            ("Authorization: Bearer alphabetic".into(), "Authorization: Bearer ref1".into()),
            ("bearer ABCDEFGH".into(), "bearer ref1".into()),
        ] {
            assert_eq!(read(&text).1, left);
        }
        let list = ["a7QMnVhJ38DbYxc45Anz6Rfntcu0mJsK", "0123456789abcdef0123456789abcdef"];
        for between in ["\r\n", ", ", " "] {
            assert_eq!(read(&list.join(between)).0, list);
        }
    }

    #[test]
    fn a_sentence_and_a_program_are_pasted_as_they_are() {
        let paste = format!("secret:sec_paste_{}", "a".repeat(20));
        for text in [
            "uses Bearer authentication",
            "Uses bearer authentication.",
            "const token = response.data.token;",
            "password: process.env.DB_PASSWORD",
            "secret: undefined",
            "token = getToken()",
            "Bearer $MY_TOKEN",
            "password=os.environ[\"DB_PASSWORD\"]",
            "API_KEY=${MY_TOKEN}",
            "0123456789abcdef0123456789abcdef12345678",
            "2ebdcf0c-8550-49f6-8cd2-2336807f13e7",
            "ThisIsJustALongIdentifierInACodeSample",
            "basic authentication",
            "/home/ExampleUser/projects/branch1234",
            "key=valueAlreadySet",
            "re_validate_email_address",
            "sk_stream_wait_memory",
            ".sk-fading-circle-container",
            "dbPassword: process.env.DB2_PASSWORD",
            "A long string 1234567890abcdef1234567890abcdef",
            "sk-short",
            "API_KEY=$MY_API_KEY",
            "token=secret:sec_12345678",
            "API_KEY=<your-key>",
            &paste,
            &format!("Authorization: Bearer {paste}"),
        ] {
            assert!(Keys::of(text).is_none(), "{text}");
        }
    }
}
