//! The models Boite has to offer and the programs that run them, each a file of one publisher that is checked against
//! its digest. They are the same files, in the same places, as those of the Boite before this one: whoever has one
//! brings nothing.

use crate::providers::{Archive, Format, InstallFile};
use api::speech::{Backend, Tier};

/// A model. Several files together, or one.
pub struct Entry {
    pub id: &'static str,
    pub name: &'static str,
    pub tier: Tier,
    pub backend: Option<Backend>,
    /// For those who chose it once. It is no first choice any more.
    pub is_old: bool,
    /// The folder of its files, or nothing.
    pub folder: &'static str,
    /// The address its files stand under.
    from: &'static str,
    files: &'static [Pinned],
}

/// A file: its name, its size and its digest.
type Pinned = (&'static str, u64, &'static str);

/// In the order a person sees them. The first one there takes the place of one that is removed.
///
/// Words wrong in French, in sixty clips of FLEURS in December 2026: Cohere Nano 5.8 %, Parakeet 8.1 %, TinyASR 8.5 %,
/// and Whistle 20.2 % in twenty of them. In a quarter of the memory, Nano makes fewer mistakes than the Cohere before it.
pub static CATALOGUE: [Entry; 9] = [
    Entry {
        id: "cohere-nano",
        name: "Cohere Nano",
        tier: Tier::Accurate,
        backend: Some(Backend::Cohere),
        is_old: false,
        folder: "cohere-nano",
        from: "https://huggingface.co/Sporer/sherpa-onnx-cohere-transcribe-2.0-nano-int8/resolve/9bff1a1247b6d156ed361deecbebbc644faeba79/",
        files: &[
            ("encoder.onnx.data", 371_791_872, "3598ea22525ec29c7a4f59b13833fd98c68efb9df9cb84702de1c848307ddece"),
            ("encoder.onnx", 2_434_985, "c4ef6ee9a3f15c99b3ee709de848e1336fc1cc4d64480ab2edae7abecf9bf76c"),
            ("decoder.onnx.data", 143_052_800, "edcf36a57a2e885e1c1b0af3748481a068bc768226ec23b06d9307e14482a866"),
            ("decoder.onnx", 452_998, "0550d6079c2e8e8dcf459efc915d31592a711d627bf4e480d1ae7bb74d160a4f"),
            ("tokens.txt", 207_432, "21ab6cd6f8e45f78021764f2e904e66434ff3a82508463a7f0a218eada320899"),
        ],
    },
    Entry {
        id: "cohere-transcribe",
        name: "Cohere Transcribe",
        tier: Tier::Accurate,
        backend: Some(Backend::Cohere),
        is_old: true,
        folder: "cohere",
        from: "https://huggingface.co/csukuangfj2/sherpa-onnx-cohere-transcribe-14-lang-int8-2026-04-01/resolve/156a470cf08eefe706a0004f3c52d9ee567ca7a0/",
        files: &[
            (
                "encoder.int8.onnx.data",
                2_731_503_072,
                "bcf1b7148c8518ae52df1ad2d2fc2b4e89261ea23e6c874eef1d9f55bcbaa4a3",
            ),
            ("encoder.int8.onnx", 3_090_822, "cf704f8cfa90e3f0a76f9ffc05998bdf00ba9ae983192c14a85a3a5eb008b367"),
            ("decoder.int8.onnx", 153_250_705, "8372ca6c8ff4db8b916ca3592f5c757a715e691b9edec751ba19b29fc854baf9"),
            ("tokens.txt", 207_437, "013ede043ae2480e3a9205cc34550d9686100cc682bacc90f702facdfbb93035"),
        ],
    },
    Entry {
        id: "parakeet-v3",
        name: "Parakeet v3",
        tier: Tier::Balanced,
        backend: Some(Backend::Parakeet),
        is_old: false,
        folder: "parakeet",
        from: "https://huggingface.co/csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/ed5d745623472f97cfc2e6c2916ee248798fc5a8/",
        files: &[
            ("encoder.int8.onnx", 652_282_294, "1afbe69c1ffdabee94755f42e4daf1d93549131a3da11356bda84fcef0f2c479"),
            ("decoder.int8.onnx", 11_845_274, "0222a86147299d4dee90edf95b6d13827edb42ad8b7c9cf0b2582f030937c0b5"),
            ("joiner.int8.onnx", 6_355_277, "cbd02f3696e9944970111fb439d9c3fd365a80374565f13f2b9c7007d253fc98"),
            ("tokens.txt", 93_939, "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d"),
        ],
    },
    Entry {
        id: "nemotron-streaming",
        name: "Nemotron 3.5 Streaming",
        tier: Tier::Live,
        backend: Some(Backend::Nemotron),
        is_old: false,
        folder: "nemotron",
        from: "https://huggingface.co/csukuangfj2/sherpa-onnx-nemotron-3.5-asr-streaming-0.6b-560ms-int8-2026-06-11/resolve/ab43d895f5985b1bbab8b6eac8607fcdc05343f3/",
        files: &[
            ("encoder.int8.onnx", 657_601_403, "012e9321373af99021415e0b0eb3ec827b4be3153be6f30d9b448fe65e896e68"),
            ("decoder.int8.onnx", 14_978_075, "19f9c98fc6d0a2c33a65a43b36fdb2e914c26c0aa9764be3aebc502a1e982fb0"),
            ("joiner.int8.onnx", 9_504_438, "4101c7c679a0bc30483794b27a059e34e79232aa2068d78d51231a22c8b0d7ce"),
            ("tokens.txt", 131_440, "729cc103155bafa785f9cd45746cd41cabe97eab7182fc04d594129587958f8a"),
        ],
    },
    Entry {
        id: "tinyasr",
        name: "TinyASR",
        tier: Tier::Fast,
        backend: Some(Backend::Tinyasr),
        is_old: false,
        folder: "tinyasr",
        from: "https://huggingface.co/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models/",
        files: &[
            ("fr-de.tzf.gz", 32_274_593, "bad824503ae2250abab9004e36e863746e540209e01200a2294314e185a6b226"),
            ("en-es-it-pt.tzf.gz", 32_201_841, "7f2dcfcf16abd076769291aff538afa48ae08697c1ec69b90c7b9896f28b2e20"),
            ("tinylid.bin.gz", 3_877_996, "40237963d6012b31ac8a62a3efe887f0a1a1a07ed6dd99bf0b3e48b739029876"),
            ("silero_vad.onnx.gz", 1_936_861, "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13"),
        ],
    },
    Entry {
        id: "whistle",
        name: "Whistle",
        tier: Tier::Fast,
        backend: Some(Backend::Whistle),
        is_old: true,
        folder: "",
        from: "https://huggingface.co/Cactus-Compute/whistle/resolve/b358ddadd89b7a713b5aa131f23032d3cca1b251/",
        files: &[("whistle.cact", 16_919_407, "b6e02f048568ac5d01a2042556c658061e699acbc0aa2a1439f52f3d461dffeb")],
    },
    whisper(
        "base-q5_1",
        "Whisper Base",
        Tier::Fast,
        &[("ggml-base-q5_1.bin", 59_707_625, "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898")],
    ),
    whisper(
        "small-q5_1",
        "Whisper Small",
        Tier::Fast,
        &[("ggml-small-q5_1.bin", 190_085_487, "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb")],
    ),
    whisper(
        "large-v3-turbo-q5_0",
        "Whisper Large v3 Turbo",
        Tier::Accurate,
        &[(
            "ggml-large-v3-turbo-q5_0.bin",
            574_041_195,
            "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2",
        )],
    ),
];

/// The program that hears with Whistle: its model is elsewhere.
const NEEDLE: &str = "https://huggingface.co/Cactus-Compute/needle3/resolve/c7c415a3d1b3d929014bc6e866d51ebb971f7089/";

const fn whisper(id: &'static str, name: &'static str, tier: Tier, files: &'static [Pinned]) -> Entry {
    let from = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/";
    Entry { id, name, tier, backend: None, is_old: true, folder: "", from, files }
}

pub fn entry(id: &str) -> Option<&'static Entry> {
    CATALOGUE.iter().find(|entry| entry.id == id)
}

/// What a machine that nobody chose for uses: the most accurate that runs there.
pub fn first_choice(has_sherpa: bool) -> &'static str {
    if has_sherpa { "cohere-nano" } else { "tinyasr" }
}

impl Entry {
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|file| file.1).sum()
    }

    /// Its files, by the path each has in the folder of the models.
    pub fn paths(&self) -> impl Iterator<Item = String> {
        self.files.iter().map(|file| self.path(file.0))
    }

    fn path(&self, name: &str) -> String {
        if self.folder.is_empty() { name.into() } else { format!("{}/{name}", self.folder) }
    }

    /// The same, each with what it takes to bring it.
    pub fn archives(&self) -> impl Iterator<Item = (String, Archive)> {
        self.files
            .iter()
            .map(|(name, bytes, digest)| (self.path(name), plain(format!("{}{name}", self.from), *bytes, digest)))
    }
}

/// A file that is no archive, whatever the word: it is used as it came.
pub fn plain(url: String, bytes: u64, digest: &str) -> Archive {
    let host = url.split('/').nth(2).unwrap_or_default();
    Archive {
        version: format!("from {host}"),
        arch: None,
        format: Format::Binary,
        sha256: digest.into(),
        archive_bytes: bytes,
        files: vec![],
        latest: None,
        url,
    }
}

/// Whether Boite has what runs the models of a kind on a machine: in itself, or to bring.
pub fn can_run(backend: Option<Backend>, os: &str, arch: &str) -> bool {
    backend == Some(Backend::Tinyasr) || Runtime::of(backend, os, arch).is_some()
}

/// What runs the models of a kind.
pub struct Runtime {
    pub name: &'static str,
    /// Its folder beside the models.
    pub folder: &'static str,
    /// The folder of its files in the archive.
    pub inner: &'static str,
    pub archive: Archive,
}

impl Runtime {
    /// The one a backend needs on a machine, if its makers have one for it. TinyASR needs none.
    pub fn of(backend: Option<Backend>, os: &str, arch: &str) -> Option<Self> {
        match backend {
            None => whisper_runtime(os, arch),
            Some(Backend::Tinyasr) => None,
            Some(Backend::Whistle) => needle(os, arch),
            Some(_) => sherpa(os, arch),
        }
    }

    /// The files it is not whole without, by their names in its folder.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        let start = if self.inner.is_empty() { 0 } else { self.inner.len() + 1 };
        self.archive.files.iter().map(move |file| &file.path[start..])
    }
}

/// sherpa-onnx, as the npm package that carries it for a system. Only its two libraries are used.
fn sherpa(os: &str, arch: &str) -> Option<Runtime> {
    let (package, bytes, digest, engine, onnx) = match (os, arch) {
        ("linux", "x86_64") => (
            "linux-x64",
            11_089_653,
            "13291bcd825da5858ca27a35443e9a2c229a40616c0910086de2db12c5c9312c",
            5_116_576,
            27_026_609,
        ),
        ("linux", "aarch64") => (
            "linux-arm64",
            13_910_679,
            "e1671ad6e94e51947229a5736d06022780f3fba967da8d917173cd9765902ee8",
            4_613_032,
            34_606_912,
        ),
        ("windows", "x86_64") => (
            "win-x64",
            8_894_875,
            "fe522f02a5c113c2567a43982107ef41ae517f9a431931e90731e7e4d4341073",
            4_605_952,
            17_799_168,
        ),
        ("macos", "x86_64") => (
            "darwin-x64",
            11_191_481,
            "3e583d3423160cb8a0f9316008e293ad9a6b66c63e1966ad399a88300390fbaa",
            4_594_168,
            32_315_856,
        ),
        ("macos", "aarch64") => (
            "darwin-arm64",
            10_047_754,
            "e1abc1d9676478996574de922e55714d80b4500b860bc4e7349aa01cd0ea4929",
            4_275_368,
            29_006_384,
        ),
        _ => return None,
    };
    let (before, after) = match os {
        "windows" => ("", ".dll"),
        "macos" => ("lib", ".dylib"),
        _ => ("lib", ".so"),
    };
    let file = |name, bytes| InstallFile { path: format!("package/{before}{name}{after}"), bytes };
    Some(Runtime {
        name: "sherpa-onnx",
        folder: "runtime-sherpa",
        inner: "package",
        archive: Archive {
            version: "1.13.8".into(),
            format: Format::Tgz,
            files: vec![file("onnxruntime", onnx), file(host::speech::LIBRARY, engine)],
            ..plain(
                format!("https://registry.npmjs.org/sherpa-onnx-{package}/-/sherpa-onnx-{package}-1.13.8.tgz"),
                bytes,
                digest,
            )
        },
    })
}

/// The program that Whistle comes with.
fn needle(os: &str, arch: &str) -> Option<Runtime> {
    let (folder, bytes, digest) = match (os, arch) {
        ("linux", "x86_64") => {
            ("linux-x86_64", 1_517_200, "b197ceaef3b300a0b14c3a4fde92305527e43f9256c53d2a53d2a2fe8fe69678")
        }
        ("linux", "aarch64") => {
            ("linux-arm64", 1_409_312, "bcf48b66a3e1834e8cb92c9f9998d85d4618d3e949c8a9d293116749a1f0d205")
        }
        ("windows", "x86_64") => {
            ("windows-x86_64", 1_540_096, "c70ca998f6c542c862c06c22352046e303ef5c769384069ee25cef9f4667e4cf")
        }
        ("windows", "aarch64") => {
            ("windows-arm64", 1_331_712, "078a7659770c5117458abf23b320e7de603aeac8d0d9cbbb31eb65eedbc0795d")
        }
        ("macos", "aarch64") => {
            ("macos-arm64", 1_073_160, "f52c9ce7c05ef44e8d8441584aec9e6ac6054f811866eacd70f33da2462577dc")
        }
        _ => return None,
    };
    let name = if os == "windows" { "needle.exe" } else { "needle" };
    let archive = plain(format!("{NEEDLE}{folder}/{name}"), bytes, digest);
    let files = vec![InstallFile { path: name.into(), bytes }];
    Some(Runtime {
        name: "Whistle's program",
        folder: "runtime-whistle",
        inner: "",
        archive: Archive { files, ..archive },
    })
}

/// whisper.cpp, which has a build of its own for Windows only. Elsewhere a person installs it.
fn whisper_runtime(os: &str, arch: &str) -> Option<Runtime> {
    const FILES: [(&str, u64); 14] = [
        ("ggml.dll", 67_584),
        ("ggml-base.dll", 666_624),
        ("ggml-cpu-alderlake.dll", 809_984),
        ("ggml-cpu-cannonlake.dll", 853_504),
        ("ggml-cpu-cascadelake.dll", 850_944),
        ("ggml-cpu-haswell.dll", 811_008),
        ("ggml-cpu-icelake.dll", 850_944),
        ("ggml-cpu-sandybridge.dll", 803_328),
        ("ggml-cpu-skylakex.dll", 852_992),
        ("ggml-cpu-sse42.dll", 790_016),
        ("ggml-cpu-x64.dll", 794_112),
        ("whisper.dll", 1_368_064),
        ("whisper-cli.exe", 479_232),
        ("whisper-server.exe", 725_504),
    ];
    let file = |(name, bytes)| InstallFile { path: format!("Release/{name}"), bytes };
    (os == "windows" && arch == "x86_64").then(|| Runtime {
        name: "whisper.cpp",
        folder: "runtime",
        inner: "Release",
        archive: Archive {
            version: "1.9.2".into(),
            format: Format::Zip,
            files: FILES.into_iter().map(file).collect(),
            ..plain(
                "https://github.com/ggml-org/whisper.cpp/releases/download/v1.9.2/whisper-bin-x64.zip".into(),
                8_194_445,
                "49dcc16de826f20bd53d44f947a1ae49dfa81f86cad67a64d80820cb192d674a",
            )
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_machine_starts_with_the_best_that_runs_there() {
        assert_eq!([true, false].map(first_choice), ["cohere-nano", "tinyasr"]);
        assert!(Runtime::of(Some(Backend::Parakeet), "windows", "aarch64").is_none());
        assert!(can_run(Some(Backend::Tinyasr), "windows", "aarch64"));
    }

    #[test]
    fn a_runtime_is_looked_for_by_the_names_it_is_unpacked_under() {
        let files = |backend, os| {
            let runtime = Runtime::of(backend, os, "x86_64").expect("it has one");
            runtime.files().map(String::from).collect::<Vec<_>>()
        };
        let sherpa = files(Some(Backend::Cohere), "linux");
        assert_eq!(sherpa, ["libonnxruntime.so", "libsherpa-onnx-c-api.so"]);
        assert_eq!(files(Some(Backend::Whistle), "windows"), ["needle.exe"]);
        assert!(files(None, "windows").contains(&"whisper-server.exe".into()));
    }
}
