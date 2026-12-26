//! A copy of an agent that no installer brought, such as a program in a folder of the person. Its own updater cannot tell
//! how it came there, so Boite puts the program of the last release in its place.

use super::{end, npm, read};
use crate::{
    App,
    error::{Result, log, refuse},
    providers::{
        Provider, Shelf,
        file::{Install, Kind},
        find::real,
        installs::{remove, unpack_one},
        newest,
    },
    web,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use host::task::spawn_blocking;
use hyper::{Request, Uri};
use ring::digest::{Context as Hash, SHA512};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::time::timeout;

const REGISTRY: &str = "https://registry.npmjs.org";
/// The folders that package managers keep what they install in.
const MANAGERS: [&str; 6] = ["node_modules", "cellar", "caskroom", "winget", "scoop", "chocolatey"];
/// How the programs of each system begin. A script is not what the package has.
const PROGRAMS: [&[u8]; 5] = [b"MZ", b"\x7fELF", b"\xcf\xfa\xed\xfe", b"\xce\xfa\xed\xfe", b"\xca\xfe\xba\xbe"];
/// How long the registry may say nothing.
const SILENCE: Duration = Duration::from_secs(30);
const LARGEST: u64 = 1 << 30;
/// What has to be left of a disk.
const MARGIN: u64 = 256 << 20;

/// The program that takes the place of such a copy.
pub struct Release {
    program: PathBuf,
    /// The package that has it, and where in there.
    package: String,
    member: String,
    /// The package whose last version is that of the agent.
    named: String,
}

/// A version of a package, as the registry has it.
struct Published {
    archive: String,
    digest: String,
    /// The size of what is in it, where the registry says so.
    size: Option<u64>,
}

impl Release {
    /// `None` for a copy that somebody else looks after, or an agent that nobody publishes this way.
    pub fn of(provider: &Provider, program: &str) -> Option<Self> {
        let update = &provider.profile.update;
        let (from, named) = (update.standalone.as_ref()?, update.latest_npm.clone()?);
        let (program, arch) = (real(program), Install::processor());
        let is_free = !is_owned(provider, &program) && is_program(&program) && ["x64", "arm64"].contains(&arch);
        is_free.then(|| Self { program, package: from.npm.replace("{arch}", arch), member: from.path.clone(), named })
    }

    /// Puts the last release in the place of the copy there is, which comes back when the new one does not start.
    pub async fn put(self, app: &'static App, provider: &Provider, latest: Option<String>) -> Result<()> {
        let version = match latest {
            Some(latest) => latest,
            None => npm::latest(&self.named).await?,
        };
        let before = read::version(app, &provider.id).await?;
        if !newest::is_newer(&before, &version) {
            return Ok(());
        }
        let [next, old, failed] = ["new", "previous", "failed"].map(|name| {
            let name = format!("{}.boite-{name}", self.program.file_name().unwrap_or_default().to_string_lossy());
            self.program.with_file_name(name)
        });
        [&next, &old, &failed].into_iter().for_each(|path| clear(path));
        self.check_place(provider, &version, &next)?;
        let published = self.published(provider, &version).await?;
        let made = self.make(app, provider, &version, published, &next).await;
        if let Err(error) = made.and_then(|()| self.swap(&version, &next, &old)) {
            clear(&next);
            return Err(error);
        }
        let Err(why) = end::starts(app, &provider.id, None).await else {
            clear(&old);
            log!(Info, "{}: replaced by {}@{version}", provider.id, self.package);
            return Ok(());
        };
        let program = self.program.display();
        let broken = format!("{}@{version} put in place of {program} did not start ({why})", self.package);
        let back = async {
            fs::rename(&self.program, &failed)?;
            fs::rename(&old, &self.program)?;
            clear(&failed);
            Ok(())
        };
        end::undo(app, &provider.id, &broken, Some(&version), Some(&before), back, None).await
    }

    /// Refuses before anything is downloaded.
    fn check_place(&self, provider: &Provider, version: &str, next: &Path) -> Result<()> {
        let Err(error) = File::create(next).and_then(|_| fs::remove_file(next)) else { return Ok(()) };
        let folder = self.program.parent().unwrap_or(&self.program).display();
        let (name, program, user) = (&provider.name, self.program.display(), npm::user());
        let (member, package) = (&self.member, &self.package);
        refuse!(
            "{name} runs from {program}, a copy no installer owns, and {user} cannot write {folder} ({error}), so Boite \
             cannot put {version} in its place. Let {user} write that folder, or replace the program by hand with \
             {member} from the npm package {package}@{version}."
        )
    }

    async fn published(&self, provider: &Provider, version: &str) -> Result<Published> {
        let what = format!("{}@{version}", self.package);
        let address = format!("{REGISTRY}/{}/{version}", self.package.replace('/', "%2F"));
        let request = Request::get(address).header("accept", "application/json").body(vec![]);
        let answer = timeout(SILENCE, web::send(request.map_err(anyhow::Error::from)?)).await;
        let answer = answer.map_err(anyhow::Error::from)??;
        if answer.status().as_u16() == 404 {
            let (name, program) = (&provider.name, self.program.display());
            refuse!(
                "{name} runs from {program}, a copy no installer owns, and the npm registry has no {what} to put in its \
                 place: no {version} program is published for this system. Install {name} with its own installer, which \
                 Boite then updates through it."
            );
        }
        if !answer.status().is_success() {
            refuse!("the npm registry answered {} for {what}", answer.status().as_str());
        }
        let about: Value = serde_json::from_slice(answer.body()).unwrap_or_default();
        if about["name"] != *self.package || about["version"] != *version {
            refuse!("the npm registry answered another package than {what}");
        }
        let archive = about["dist"]["tarball"].as_str().unwrap_or("undefined");
        let is_of = |uri: &Uri, host: &Uri| uri.scheme() == host.scheme() && uri.authority() == host.authority();
        let registry: Uri = REGISTRY.parse().map_err(anyhow::Error::from)?;
        if !archive.parse().is_ok_and(|uri| is_of(&uri, &registry)) {
            refuse!("the npm registry named {archive} as the tarball of {what}, outside {REGISTRY}");
        }
        let digests = about["dist"]["integrity"].as_str().unwrap_or_default();
        let Some(digest) = digests.split_whitespace().find_map(|digest| digest.strip_prefix("sha512-")) else {
            refuse!("the npm registry gave no SHA-512 integrity for {what}")
        };
        let size = about["dist"]["unpackedSize"].as_u64().filter(|size| *size > 0);
        Ok(Published { archive: archive.into(), digest: digest.into(), size })
    }

    /// Has the new program beside the old one, as `next`.
    async fn make(
        &self,
        app: &App,
        provider: &Provider,
        version: &str,
        Published { archive, digest, size }: Published,
        next: &Path,
    ) -> Result<()> {
        let folder = self.program.parent().unwrap_or(&self.program);
        for (folder, times) in [(&*app.dir, 2), (folder, 1)] {
            if let (Some(size), Some((free, _))) = (size, host::room(folder))
                && free < size * times + MARGIN
            {
                let (needed, free, folder) = (size * times + MARGIN, free >> 20, folder.display());
                refuse!(
                    "not enough free space to update {}: {} MB needed in {folder}, {free} MB free",
                    provider.name,
                    needed >> 20
                );
            }
        }
        let shelf = Shelf::new(&app.dir, &provider.id);
        let stage = shelf.home().join("standalone");
        if shelf.leads_away() || stage.is_symlink() {
            refuse!("{} is reached through a link", stage.display());
        }
        remove(&stage)?;
        fs::create_dir_all(&stage)?;
        let part = stage.join("package.tgz");
        let made = async {
            web::fetch(&archive, &part, LARGEST, SILENCE).await?;
            let (member, program, next) = (self.member.clone(), self.program.clone(), next.to_path_buf());
            let (what, unpacked) = (format!("{}@{version}", self.package), stage.join("package"));
            spawn_blocking(move || {
                let found = BASE64_STANDARD.encode(hash(&part)?);
                if found != digest {
                    refuse!("{archive} hashes to sha512-{found}, the npm registry named sha512-{digest}");
                }
                fs::create_dir(&unpacked)?;
                if !unpack_one(&part, &member, &unpacked)? {
                    refuse!("{what} holds no {member}");
                }
                fs::copy(unpacked.join(&member), &next)?;
                Ok(fs::set_permissions(&next, fs::metadata(program)?.permissions())?)
            })
            .await?
        };
        let made = made.await;
        remove(&stage)?;
        made
    }

    /// One that still runs keeps the file it was started from.
    fn swap(&self, version: &str, next: &Path, old: &Path) -> Result<()> {
        let program = self.program.display();
        if let Err(error) = fs::rename(&self.program, old) {
            refuse!("{program} could not be moved aside ({error}), so it was not replaced");
        }
        if let Err(error) = fs::rename(next, &self.program) {
            fs::rename(old, &self.program)?;
            refuse!("{version} could not take the place of {program} ({error}); the copy that ran before stays");
        }
        Ok(())
    }
}

/// Whether some installer looks after a program: npm, a package manager, or the agent's own.
fn is_owned(provider: &Provider, program: &Path) -> bool {
    let Some(folder) = program.parent() else { return true };
    let is_managed = folder.components().any(|part| {
        let name = part.as_os_str().to_string_lossy().to_lowercase();
        MANAGERS.contains(&&*name)
    });
    let places = provider.profile.executable.iter().filter(|place| matches!(place.kind, Kind::File));
    let mut places = places.filter_map(|place| provider.places.fill(&place.value));
    is_managed
        || program.starts_with("/nix/store")
        || program.starts_with("/snap")
        || places.any(|place| {
            Path::new(&place).parent().is_some_and(|place| place == folder || real(&place.to_string_lossy()) == folder)
        })
}

fn is_program(path: &Path) -> bool {
    let mut start = [0; 4];
    File::open(path).and_then(|mut file| file.read_exact(&mut start)).is_ok()
        && PROGRAMS.iter().any(|known| start.starts_with(known))
}

fn hash(path: &Path) -> io::Result<impl AsRef<[u8]> + use<>> {
    let (mut file, mut hash, mut block) = (File::open(path)?, Hash::new(&SHA512), vec![0; 1 << 20]);
    loop {
        match file.read(&mut block)? {
            0 => return Ok(hash.finish()),
            read => hash.update(&block[..read]),
        }
    }
}

/// Windows holds a program that still runs, until the next update.
fn clear(path: &Path) {
    if let Err(error) = remove(path) {
        log!("{} could not be removed yet ({error}); the next update tries again", path.display());
    }
}
