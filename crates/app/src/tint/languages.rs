//! What tells the parts of each language apart: its words, and how it writes a remark and a text.

use super::scan::Way;

pub struct Language {
    pub name: &'static str,
    /// The endings of its files, and what else a fence calls it.
    names: &'static [&'static str],
    pub way: Way,
    /// Its own words, then those that stand for a value, with a space between.
    pub words: &'static str,
    pub values: &'static str,
    /// What begins a remark up to the end of the line, and one that goes on.
    pub remark: &'static [&'static str],
    pub remarks: Option<(&'static str, &'static str)>,
    pub quotes: &'static [Quote],
    /// What begins a line that is for the compiler, or a word that is.
    pub meta: &'static [&'static str],
    /// Its words are the same in capitals.
    pub loud: bool,
}

pub struct Quote {
    pub opens: &'static str,
    pub closes: &'static str,
    /// A backslash takes the next letter with it.
    pub escapes: bool,
    /// It goes on after the end of the line.
    pub on: bool,
}

const fn quote(sign: &'static str) -> Quote {
    Quote { opens: sign, closes: sign, escapes: true, on: false }
}

const fn long(sign: &'static str) -> Quote {
    Quote { opens: sign, closes: sign, escapes: true, on: true }
}

const fn raw(opens: &'static str, closes: &'static str) -> Quote {
    Quote { opens, closes, escapes: false, on: true }
}

const SLASHES: Option<(&str, &str)> = Some(("/*", "*/"));
const SINGLE: Quote = quote("'");
const DOUBLE: Quote = quote("\"");

const NONE: Language = Language {
    name: "",
    names: &[],
    way: Way::Code,
    words: "",
    values: "",
    remark: &["//"],
    remarks: SLASHES,
    quotes: &[DOUBLE, SINGLE],
    meta: &[],
    loud: false,
};

/// Whether a word is one of these.
pub fn among(words: &str, word: &str) -> bool {
    words.split(' ').any(|known| known == word)
}

/// The language of a file, or the one that a fence names. A file whose ending says nothing stays plain.
pub fn language(path: &str, named: Option<&str>) -> Option<&'static Language> {
    let name = path.rsplit(['/', '\\']).next().unwrap_or_default().to_lowercase();
    let whole = match &*name {
        "makefile" | "gnumakefile" => Some("makefile"),
        name if name == "dockerfile" || name.starts_with("dockerfile.") => Some("dockerfile"),
        _ => None,
    };
    let ending = whole.or_else(|| name.rsplit_once('.').map(|(_, ending)| ending));
    let named = named.map(str::to_lowercase);
    [ending, named.as_deref()]
        .into_iter()
        .flatten()
        .find_map(|name| LANGUAGES.iter().find(|language| language.name == name || language.names.contains(&name)))
}

const JAVASCRIPT: &str = "\
    Array Boolean Date Error JSON Map Math Number Object Promise RegExp Set String Symbol WeakMap any as async \
    await break case catch class console const continue debugger default delete do document else export extends \
    finally for from function get if import in instanceof let module new of process require return set static \
    super switch this throw try typeof using var void while window with yield";
const TYPESCRIPT: &str = "\
    Array Boolean Date Error JSON Map Math Number Object Promise RegExp Set String Symbol WeakMap abstract any \
    as async await bigint boolean break case catch class console const continue debugger declare default delete \
    do document else enum export extends finally for from function get if implements import in infer instanceof \
    interface is keyof let module namespace never new number object of override private process protected public \
    readonly require return satisfies set static string super switch symbol this throw try type typeof unknown \
    using var void while window with yield";
const C: &str = "\
    alignas alignof and asm auto bool break case catch char char16_t char32_t char8_t class co_await co_return \
    co_yield concept const const_cast consteval constexpr constinit continue decltype default delete do double \
    dynamic_cast else enum explicit export extern final float for friend goto if import inline int int16_t \
    int32_t int64_t int8_t long module mutable namespace new noexcept not operator or override private protected \
    public register reinterpret_cast requires restrict return short signed size_t sizeof static static_assert \
    static_cast std struct switch template this thread_local throw try typedef typeid typename uint16_t uint32_t \
    uint64_t uint8_t union unsigned using virtual void volatile wchar_t while xor";
const C_QUOTES: &[Quote] = &[raw("R\"(", ")\""), DOUBLE, SINGLE];

/// By the names of `code-highlight.ts`.
pub static LANGUAGES: [Language; 24] = [
    Language {
        name: "typescript",
        names: &["ts", "tsx", "mts", "cts"],
        words: TYPESCRIPT,
        values: "Infinity NaN false null true undefined",
        quotes: &[DOUBLE, SINGLE, long("`")],
        meta: &["@"],
        way: Way::Script,
        ..NONE
    },
    Language {
        name: "javascript",
        names: &["js", "jsx", "mjs", "cjs"],
        words: JAVASCRIPT,
        values: "Infinity NaN false null true undefined",
        quotes: &[DOUBLE, SINGLE, long("`")],
        meta: &["@"],
        way: Way::Script,
        ..NONE
    },
    Language {
        name: "xml",
        names: &["svelte", "vue", "html", "htm", "svg", "xhtml", "rss", "plist"],
        way: Way::Markup,
        ..NONE
    },
    Language { name: "css", way: Way::Style, remark: &[], ..NONE },
    Language { name: "scss", way: Way::Style, ..NONE },
    Language { name: "json", names: &["jsonc", "json5"], way: Way::Json, values: "false null true", ..NONE },
    Language { name: "markdown", names: &["md", "mdx", "mkd"], way: Way::Prose, ..NONE },
    Language { name: "yaml", names: &["yml"], way: Way::Pairs, remark: &["#"], remarks: None, ..NONE },
    Language {
        name: "ini",
        names: &["toml"],
        way: Way::Code,
        values: "false no off on true yes",
        remark: &["#", ";"],
        remarks: None,
        quotes: &[raw("\"\"\"", "\"\"\""), raw("'''", "'''"), DOUBLE, SINGLE],
        ..NONE
    },
    Language {
        name: "bash",
        names: &["sh", "zsh", "shell", "console"],
        way: Way::Shell,
        words: "\
            alias bg bind break builtin caller case cat cd chmod chown command continue cp curl declare do done \
            echo elif else enable esac eval exec exit export fg fi find for function getopts grep hash help if \
            in let local logout ls mapfile mkdir mv printf pwd read readarray readonly return rm sed select set \
            shift shopt sleep source sudo tee test then time times touch trap type typeset ulimit umask unalias \
            unset until while",
        values: "false true",
        remark: &["#"],
        remarks: None,
        quotes: &[long("\""), raw("'", "'")],
        ..NONE
    },
    Language {
        name: "powershell",
        names: &["ps1", "psm1", "ps", "pwsh"],
        way: Way::Shell,
        words: "\
            begin break catch class continue data do dynamicparam else elseif end enum exit filter finally for \
            foreach from function hidden if in param process return static switch throw trap try until using \
            while",
        values: "$false $null $true",
        remark: &["#"],
        remarks: Some(("<#", "#>")),
        quotes: &[raw("@\"", "\"@"), raw("@'", "'@"), raw("\"", "\""), raw("'", "'")],
        loud: true,
        ..NONE
    },
    Language {
        name: "python",
        names: &["py", "pyi", "gyp"],
        words: "\
            abs all and any as assert async await bool break bytes case class continue def del dict elif else \
            enumerate except filter finally float for from getattr global hasattr if import in input int is \
            isinstance iter lambda len list map match max min next nonlocal not object open or pass print raise \
            range repr return reversed round set setattr sorted str sum super tuple type while with yield zip",
        values: "Ellipsis False None NotImplemented True",
        remark: &["#"],
        remarks: None,
        quotes: &[long("\"\"\""), long("'''"), DOUBLE, SINGLE],
        meta: &["@"],
        ..NONE
    },
    Language {
        name: "rust",
        names: &["rs"],
        words: "\
            Box Clone Copy Debug Default Drop Err Fn FnMut FnOnce From Into Iterator None Ok Option Result Self \
            Send Some String Sync Vec as async await bool break char const continue crate dyn else enum extern \
            f32 f64 fn for i128 i16 i32 i64 i8 if impl in isize let loop macro_rules match mod move mut pub ref \
            return self static str struct super trait type u128 u16 u32 u64 u8 union unsafe use usize where \
            while",
        values: "false true",
        quotes: &[raw("r#\"", "\"#"), raw("r\"", "\""), long("\""), SINGLE],
        meta: &["#[", "#!["],
        ..NONE
    },
    Language {
        name: "go",
        names: &["golang"],
        words: "\
            any append bool break byte cap case chan clear close complex128 complex64 const continue copy \
            default defer delete else error fallthrough float32 float64 for func go goto if import int int16 \
            int32 int64 int8 interface len make map max min new package panic print println range recover return \
            rune select string struct switch type uint uint16 uint32 uint64 uint8 uintptr var",
        values: "false iota nil true",
        quotes: &[raw("`", "`"), DOUBLE, SINGLE],
        ..NONE
    },
    Language {
        name: "csharp",
        names: &["cs", "c#"],
        words: "\
            abstract add as async await base bool break byte case catch char checked class const continue \
            decimal default delegate do double dynamic else enum event explicit extern finally fixed float for \
            foreach from get global goto if implicit in init int interface internal is join let lock long nameof \
            namespace new nint not object on operator or orderby out override params partial private protected \
            public readonly record ref remove required return sbyte sealed select set short sizeof stackalloc \
            static string struct switch this throw try typeof uint ulong unchecked unsafe ushort using value var \
            virtual void volatile when where while with yield",
        values: "false null true",
        quotes: &[raw("\"\"\"", "\"\"\""), raw("@\"", "\""), raw("$@\"", "\""), DOUBLE, SINGLE],
        meta: &["#"],
        ..NONE
    },
    Language {
        name: "java",
        words: "\
            abstract assert boolean break byte case catch char class continue default do double else enum \
            exports extends final finally float for if implements import instanceof int interface long module \
            native new non-sealed package permits private protected public record requires return sealed short \
            static strictfp super switch synchronized this throw throws transient try var void volatile while \
            yield",
        values: "false null true",
        quotes: &[long("\"\"\""), DOUBLE, SINGLE],
        meta: &["@"],
        ..NONE
    },
    Language {
        name: "c",
        names: &["h"],
        words: C,
        values: "NULL false nullptr true",
        quotes: C_QUOTES,
        meta: &["#"],
        ..NONE
    },
    Language {
        name: "cpp",
        names: &["hpp", "cc", "cxx", "hh", "c++"],
        words: C,
        values: "NULL false nullptr true",
        quotes: C_QUOTES,
        meta: &["#"],
        ..NONE
    },
    Language {
        name: "sql",
        words: "\
            add all alter and any as asc begin between bigint blob boolean by cascade case cast char check \
            coalesce column commit conflict constraint count create cross current_timestamp database date \
            decimal default delete desc distinct do drop each else end except exists explain float for foreign \
            from full function grant group having if in index inner insert int integer intersect interval into \
            is join key left like limit max min not numeric offset on or order outer over partition primary \
            procedure real recursive references replace returning revoke right rollback row rows schema select \
            serial set smallint sum table text then time timestamp to transaction trigger truncate union unique \
            update using values varchar view when where window with without",
        values: "false null true unknown",
        remark: &["--"],
        quotes: &[raw("'", "'")],
        loud: true,
        ..NONE
    },
    Language {
        name: "ruby",
        names: &["rb", "gemspec"],
        words: "\
            BEGIN END alias and attr_accessor attr_reader attr_writer begin break case class def defined do else \
            elsif end ensure extend for if in include lambda module next not or prepend private proc protected \
            public puts raise redo require require_relative rescue retry return self super then undef unless \
            until when while yield",
        values: "false nil true",
        remark: &["#"],
        remarks: Some(("=begin", "=end")),
        quotes: &[long("\""), SINGLE, quote("`")],
        ..NONE
    },
    Language {
        name: "php",
        words: "\
            abstract and array as bool break callable case catch class clone const continue count declare \
            default die do echo else elseif empty enum exit extends final finally float fn for foreach function \
            global goto if implements include include_once instanceof int interface isset iterable list match \
            mixed namespace never new object or parent print private protected public readonly require \
            require_once return self static string switch throw trait try unset use var void while xor yield",
        values: "false null true",
        remark: &["//", "#"],
        quotes: &[long("\""), long("'")],
        meta: &["#[", "<?", "?>"],
        ..NONE
    },
    Language {
        name: "dockerfile",
        names: &["docker"],
        way: Way::Shell,
        words: "\
            add arg as cmd copy entrypoint env expose from healthcheck label maintainer onbuild run shell \
            stopsignal user volume workdir",
        remark: &["#"],
        remarks: None,
        quotes: &[DOUBLE, SINGLE],
        loud: true,
        ..NONE
    },
    Language {
        name: "makefile",
        names: &["mk", "mak", "make"],
        way: Way::Shell,
        words: "\
            -include define else endef endif export ifdef ifeq ifndef ifneq include override private sinclude \
            undefine unexport vpath",
        remark: &["#"],
        remarks: None,
        quotes: &[DOUBLE, SINGLE],
        meta: &["."],
        ..NONE
    },
    Language { name: "diff", names: &["patch"], way: Way::Changes, ..NONE },
];
