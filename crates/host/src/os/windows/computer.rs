//! Where the ChatGPT app keeps Codex Computer Use on Windows: in its package of the Microsoft Store, or in the folder of
//! the person.

use crate::{
    command::{Finished, command},
    computer::{Found, Parts},
    os::real,
};
use serde::Deserialize;
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const PACKAGE: &str = "@oai/sky";
/// The package, in a runtime.
const SKY: &str = r"bin\node_modules\@oai\sky";
/// Its scripts that Boite loads.
const SCRIPTS: [&str; 2] = [
    r"dist\project\cua\sky_js\src\targets\windows\internal\computer_use_client.js",
    r"dist\project\cua\sky_js\src\targets\windows\internal\helper_transport.js",
];
const HELPER: &str =
    if cfg!(target_arch = "aarch64") { "codex-computer-use-arm64.exe" } else { "codex-computer-use.exe" };
/// Who signed the programs of OpenAI.
const SIGNER: &str = "OpenAI OpCo, LLC";
const LINK: &str = "is reached through a link, which Boite does not follow for Codex Computer Use";

/// How long a question to the system takes at most.
const LIMIT: Duration = Duration::from_secs(20);

/// A package of scripts, and the `codex` that goes with it.
struct Candidate {
    sky: PathBuf,
    codex: PathBuf,
}

impl Candidate {
    fn helper(&self) -> PathBuf {
        helper(&self.sky)
    }

    /// What the package says of itself.
    fn version(&self) -> Result<String, String> {
        #[derive(Deserialize)]
        struct About {
            name: String,
            version: String,
        }
        let folder = self.sky.display();
        let about = fs::read(self.sky.join("package.json")).ok().and_then(|said| serde_json::from_slice(&said).ok());
        let About { name, version } =
            about.ok_or_else(|| format!("the {PACKAGE} package manifest in {folder} could not be read"))?;
        if name != PACKAGE || version.is_empty() {
            return Err(format!("{folder} is not the official {PACKAGE} package"));
        }
        Ok(version)
    }

    fn check(&self) -> Result<(), String> {
        for path in [self.helper(), self.codex.clone()] {
            let real = real(&path).map_err(|_| format!("{} could not be resolved", path.display()))?;
            if !real.as_os_str().eq_ignore_ascii_case(&path) {
                return Err(format!("{} {LINK}", path.display()));
            }
        }
        match SCRIPTS.iter().find(|script| !self.sky.join(script).is_file()) {
            Some(script) => Err(format!("the {PACKAGE} package in {} has no {script}", self.sky.display())),
            None => Ok(()),
        }
    }
}

fn helper(sky: &Path) -> PathBuf {
    sky.join(r"bin\windows").join(HELPER)
}

/// The folder of the ChatGPT app in that of the person.
fn own() -> PathBuf {
    env::home_dir().unwrap_or_default().join(r"AppData\Local\OpenAI\Codex")
}

fn runtimes(own: &Path) -> Vec<PathBuf> {
    inside(&own.join(r"runtimes\cua_node")).into_iter().map(|runtime| runtime.join(SKY)).collect()
}

fn codexes(own: &Path) -> Vec<PathBuf> {
    inside(&own.join("bin")).into_iter().map(|folder| folder.join("codex.exe")).collect()
}

fn inside(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder).map_or(vec![], |all| all.flatten().map(|entry| entry.path()).collect())
}

/// Which of these changed last, by a file of it.
fn newest(all: Vec<PathBuf>, file: impl Fn(&Path) -> PathBuf) -> Option<PathBuf> {
    let changed = |path: &PathBuf| fs::metadata(file(path)).and_then(|about| about.modified()).ok();
    let dated = all.into_iter().filter_map(|path| Some((changed(&path)?, path)));
    dated.max_by_key(|(at, _): &(SystemTime, _)| *at).map(|(_, path)| path)
}

/// The files that change when it is installed, turned on or removed.
pub fn watched() -> Vec<PathBuf> {
    let own = own();
    runtimes(&own).iter().map(|sky| helper(sky)).chain(codexes(&own)).collect()
}

/// Which one to take: the newest, and that of the store when both are the same.
fn look(stores: &[PathBuf], own: &Path) -> Result<(Candidate, String), String> {
    let (runtime, codex) = (newest(runtimes(own), helper), newest(codexes(own), Path::to_path_buf));
    let mut all: Vec<_> = stores
        .iter()
        .map(|store| store.join(r"app\resources"))
        .map(|place| Candidate { sky: place.join("cua_node").join(SKY), codex: place.join("codex.exe") })
        .filter(|one| one.helper().is_file() && one.codex.is_file())
        .collect();
    let has_runtime = runtime.is_some();
    all.extend(runtime.zip(codex).map(|(sky, codex)| Candidate { sky, codex }));
    if all.is_empty() {
        return Err(if !own.exists() {
            format!("the ChatGPT desktop app is not installed (no {} and no OpenAI.Codex package)", own.display())
        } else if has_runtime {
            format!("the ChatGPT app's codex.exe is missing under {}", own.join("bin").display())
        } else {
            "Computer Use is not installed or not turned on in the ChatGPT app (Settings > Computer Use)".into()
        });
    }
    let (mut best, mut why) = (None::<(Candidate, String)>, None);
    for one in all {
        match one.version() {
            Ok(version) if best.as_ref().is_none_or(|(_, best)| numbers(&version) > numbers(best)) => {
                best = Some((one, version));
            }
            Ok(_) => {}
            Err(error) => why = why.or(Some(error)),
        }
    }
    let (best, version) = best.ok_or_else(|| why.unwrap_or_default())?;
    best.check()?;
    Ok((best, version))
}

/// `1.10.0` comes after `1.9.3`.
fn numbers(version: &str) -> [u64; 3] {
    let mut parts = version.split(['.', '+', '-']).map(|part| part.parse().unwrap_or(0));
    [(); 3].map(|()| parts.next().unwrap_or(0))
}

pub async fn find() -> Result<Found, String> {
    let (Candidate { sky, codex }, version) = look(&stores().await, &own())?;
    let helper = helper(&sky);
    signed(&helper, SIGNER).await?;
    signed(&codex, SIGNER).await?;
    Ok(Found { version: format!("{PACKAGE} {version}"), parts: Parts::Windows { package: sky, helper, codex } })
}

/// Where the store put the ChatGPT app.
async fn stores() -> Vec<PathBuf> {
    let all = "Get-AppxPackage -Name 'OpenAI.Codex' | ForEach-Object { [Console]::Out.WriteLine($_.InstallLocation) }";
    let Ok(said) = powershell("Appx", all).await else { return vec![] };
    let folders = said.stdout.lines().map(|line| PathBuf::from(line.trim()));
    folders.filter(|folder| said.ok && folder.is_absolute()).collect()
}

/// Asks the PowerShell of Windows, and never another on the `PATH`. One that is newer leaves modules this one cannot
/// load, so its own is named.
async fn powershell(module: &str, script: &str) -> Result<Finished, String> {
    let windows = env::var_os("SystemRoot").map_or_else(|| r"C:\Windows".into(), PathBuf::from);
    let program = windows.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let load = format!(r#"$ErrorActionPreference = 'Stop'; Import-Module "$PSHOME\Modules\{module}\{module}.psd1"; "#);
    let words = ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &(load + script)];
    command(&windows, &program.to_string_lossy(), &words, LIMIT).await.map_err(|error| format!("{error:#}"))
}

/// Whether this organization signed a file, and nobody changed it since.
async fn signed(path: &Path, organization: &str) -> Result<(), String> {
    let (file, refused) = (path.display(), |why| Err(format!("signature check failed: {why}")));
    let quoted = path.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$signature = Get-AuthenticodeSignature -LiteralPath '{quoted}'; \
         [Console]::Out.Write($signature.Status.ToString() + '|' + [string]$signature.SignerCertificate.Subject)"
    );
    let said = powershell("Microsoft.PowerShell.Security", &script).await?;
    let (status, subject) = said.stdout.trim().split_once('|').unwrap_or_default();
    if !said.ok || status != "Valid" {
        return refused(format!("{file} has no valid Authenticode signature ({status})"));
    }
    // A name with a comma in it is in quotes.
    let is_its = [format!("O=\"{organization}\""), format!("O={organization}")].iter().any(|named| {
        subject.match_indices(named.as_str()).any(|(at, _)| {
            let (before, after) = (&subject[..at], &subject[at + named.len()..]);
            (before.is_empty() || before.ends_with(", ")) && (after.is_empty() || after.starts_with(','))
        })
    });
    if is_its { Ok(()) } else { refused(format!("{file} is signed by {subject}, expected {organization}")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn package(sky: &Path, version: &str) {
        write(&helper(sky), "");
        write(&sky.join("package.json"), &format!(r#"{{ "name": "{PACKAGE}", "version": "{version}" }}"#));
        SCRIPTS.iter().for_each(|script| write(&sky.join(script), ""));
    }

    #[test]
    fn the_newest_package_is_taken_from_the_store_or_from_the_folder_of_the_person() {
        let root = env::temp_dir().join(format!("boite-computer-{}", process::id()));
        fs::create_dir_all(&root).unwrap();
        let root = real(root).unwrap();
        let (own, store) = (root.join("Codex"), root.join("Store"));
        let version = || look(std::slice::from_ref(&store), &own).map(|(_, version)| version);
        let refused = |expected: &str| {
            let why = version().unwrap_err();
            assert!(why.contains(expected), "{why}");
        };
        refused("the ChatGPT desktop app is not installed");
        write(&own.join(r"bin\1\codex.exe"), "");
        refused("not turned on in the ChatGPT app");
        let runtime = own.join(r"runtimes\cua_node\one").join(SKY);
        package(&runtime, "1.9.3");
        assert_eq!(version().unwrap(), "1.9.3");
        let shop = store.join(r"app\resources");
        package(&shop.join("cua_node").join(SKY), "1.10.0");
        assert_eq!(version().unwrap(), "1.9.3", "that of the store has no codex");
        write(&shop.join("codex.exe"), "");
        assert_eq!(version().unwrap(), "1.10.0");

        write(&shop.join("cua_node").join(SKY).join("package.json"), r#"{ "name": "sky", "version": "9.0.0" }"#);
        assert_eq!(version().unwrap(), "1.9.3", "it is not the official one");
        fs::remove_file(runtime.join(SCRIPTS[0])).unwrap();
        refused("has no dist");
        fs::remove_dir_all(own.join("bin")).unwrap();
        fs::remove_dir_all(&store).unwrap();
        refused("codex.exe is missing");
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn only_what_its_maker_signed_passes() {
        let windows = PathBuf::from(env::var_os("SystemRoot").unwrap());
        let known = windows.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
        signed(&known, "Microsoft Corporation").await.unwrap();
        let why = signed(&known, SIGNER).await.unwrap_err();
        assert!(why.contains("Microsoft Corporation") && why.contains("expected OpenAI OpCo, LLC"), "{why}");
        let why = signed(&env::current_exe().unwrap(), SIGNER).await.unwrap_err();
        assert!(why.contains("no valid Authenticode signature (NotSigned)"), "{why}");
    }

    #[tokio::test]
    async fn the_store_is_asked() {
        // This machine has no such app, and the question itself works.
        assert_eq!(stores().await, Vec::<PathBuf>::new());
        assert!(powershell("Appx", "[Console]::Out.Write('here')").await.unwrap().stdout.contains("here"));
    }
}
