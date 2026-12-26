use super::{
    super::languages::{LANGUAGES, language},
    *,
};

/// The parts of each kind, in their order.
fn parts<'a>(name: &str, text: &'a str, kind: Kind) -> Vec<&'a str> {
    let spans = scan(text, language("", Some(name)).unwrap());
    assert_eq!(spans.last().map_or(0, |(end, _)| *end), text.len(), "{name}: {text}");
    let starts = std::iter::once(0).chain(spans.iter().map(|(end, _)| *end));
    starts.zip(&spans).filter(|(_, span)| span.1 == kind).map(|(from, span)| &text[from..span.0]).collect()
}

#[test]
fn a_language_is_found_by_its_file_or_by_its_name() {
    let found = |path, hint| language(path, hint).map(|language| language.name);
    assert_eq!(found("src/app.tsx", None), Some("typescript"));
    assert_eq!(found("a/Dockerfile.dev", None), Some("dockerfile"));
    assert_eq!(found("GNUmakefile", None), Some("makefile"));
    assert_eq!(found("", Some("C#")), Some("csharp"));
    assert_eq!(found("Component.svelte", None), Some("xml"));
    assert_eq!((found("notes.txt", None), found("", Some("mermaid"))), (None, None));
}

#[test]
fn the_words_the_values_and_the_remarks_are_told_apart() {
    type Parts = &'static [&'static str];
    let cases: [(&str, &str, Parts, Parts, Parts); 13] = [
        ("rust", "#[test]\nfn a<'a>(b: &'a str) { '\\'' } // c", &["fn", "str"], &["'\\''"], &["#[test]", "// c"]),
        ("rust", "println!(r#\"a \"b\" c\"#, 0x1f_u8)", &["println"], &["r#\"a \"b\" c\"#", "0x1f_u8"], &[]),
        ("ts", "const a = `x${b ? `y` : '}'}` / 2; /* c */", &["const"], &["`x${b ? `y` : '}'}`", "2"], &["/* c */"]),
        ("js", "return /a[/]b/gi.test(x) / y", &["return"], &["/a[/]b/gi"], &[]),
        ("python", "@cache\ndef f(self): '''a\nb''' # c", &["def"], &["'''a\nb'''"], &["@cache", "# c"]),
        ("bash", "echo \"a#b\" $if x#y # c", &["echo"], &["\"a#b\""], &["# c"]),
        ("json", "{\"a\": \"b\", \"c\": [1, null]}", &[], &["\"b\"", "1", "null"], &[]),
        ("sql", "SELECT 'it''s' -- c", &["SELECT"], &["'it''s'"], &["-- c"]),
        ("yaml", "# c\na: b # d\ne:\n  - 'f'", &[], &[" b", "'f'"], &["# c", " # d"]),
        (
            "css",
            "a:hover, .b { color: #fff; margin: 1.5em !important } /* c */",
            &["a"],
            &["#fff", "1.5em"],
            &["!important", "/* c */"],
        ),
        (
            "html",
            "<!-- c --><a href=\"b\">it's</a><script>let x = 'y</script>",
            &["let"],
            &["\"b\"", "'y"],
            &["<!-- c -->"],
        ),
        ("c", "#include <a.h>\nint a = 1;", &["int"], &["1"], &["#include <a.h>"]),
        ("toml", "[a]\nb = \"c\" # d", &[], &["\"c\""], &["# d"]),
    ];
    for (name, text, words, values, remarks) in cases {
        assert_eq!(parts(name, text, Kind::Word), words, "words of {text}");
        assert_eq!(parts(name, text, Kind::Value), values, "values of {text}");
        assert_eq!(parts(name, text, Kind::Remark), remarks, "remarks of {text}");
    }
    assert_eq!(parts("diff", "@@ 1\n-a\n+b\n c", Kind::Come), ["+b"]);
}

#[test]
fn a_text_that_ends_anywhere_is_read_whole() {
    let text = "é'\"`${ /* \\ <a b=\"{c <!-- [d](e) #! @f: - \n--- 'x\\";
    for language in &LANGUAGES {
        for (at, _) in text.char_indices() {
            for part in [&text[at..], &text[..at]] {
                let spans = scan(part, language);
                assert_eq!(spans.last().map_or(0, |(end, _)| *end), part.len(), "{}: {part:?}", language.name);
            }
        }
    }
}
