//! What a manifest comes to on this machine: what an install downloads, what runs, and what a person is shown of it.

use super::manifest::ANY;
use api::plugins::{Adds, Artifact, Manifest, Runtime, permissions::Permission};
use std::env::consts::{ARCH, OS};

/// This machine, as the artifacts of a manifest are called.
pub fn platform() -> String {
    let (os, arch) = (
        match OS {
            "windows" => "win32",
            "macos" => "darwin",
            os => os,
        },
        match ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            arch => arch,
        },
    );
    format!("{os}-{arch}")
}

pub fn is_script(manifest: &Manifest) -> bool {
    manifest.runtime == Some(Runtime::Bun)
}

/// What an install downloads here.
pub fn artifact(manifest: &Manifest) -> Option<&Artifact> {
    let platform = if is_script(manifest) { ANY.into() } else { platform() };
    manifest.artifacts.as_ref()?.get(&platform)
}

/// The name its program has on disk.
pub fn file(manifest: &Manifest) -> Option<String> {
    let name = manifest.executable.as_ref()?;
    Some(match () {
        () if is_script(manifest) => format!("{name}.js"),
        () if cfg!(windows) => format!("{name}.exe"),
        () => name.clone(),
    })
}

pub fn permissions(manifest: &Manifest) -> &[Permission] {
    manifest.permissions.as_deref().unwrap_or_default()
}

pub fn pools(manifest: &Manifest) -> &[String] {
    manifest.provides.account_pools.as_ref().map_or(&[], |pools| &pools.providers)
}

/// Whether it has something that keeps running: a service or the app of a desktop.
pub fn has_app(manifest: &Manifest) -> bool {
    manifest.provides.desktop_app.is_some() || is_service(manifest)
}

pub fn is_service(manifest: &Manifest) -> bool {
    manifest.provides.service.is_some()
}

pub fn has_gateway(manifest: &Manifest) -> bool {
    manifest.provides.gateway.is_some()
}

pub fn adds(manifest: &Manifest) -> Adds {
    let provides = &manifest.provides;
    Adds {
        commands: provides.commands.iter().flatten().map(|command| command.name.clone()).collect(),
        skills: provides.skills.iter().flatten().map(|skill| skill.name.clone()).collect(),
        slash_commands: provides.slash_commands.iter().flatten().map(|command| command.name.clone()).collect(),
        prompt: provides.prompt.is_some(),
        ui: provides.ui.is_some(),
    }
}

/// What `now` would change of what a person agreed to with `before`: what it asks for, and what Boite starts for it.
pub fn authority_change(before: &Manifest, now: &Manifest) -> Option<String> {
    let sorted = |mut all: Vec<String>| {
        all.sort();
        all.join(", ")
    };
    let asks = |of| sorted(permissions(of).iter().map(|one| one.name().into()).collect());
    let starts = |of: &Manifest| {
        let of_its_own = [
            (of.provides.desktop_app.is_some(), "desktop app"),
            (is_service(of), "service"),
            (has_gateway(of), "gateway"),
        ];
        let of_its_own = of_its_own.into_iter().filter(|(is, _)| *is).map(|(_, name)| name.to_string());
        sorted(of_its_own.chain(pools(of).iter().map(|provider| format!("{provider} pool"))).collect())
    };
    if before.schema != now.schema {
        return Some(format!("its schema from {} to {}", before.schema, now.schema));
    }
    if asks(before) != asks(now) {
        return Some(format!("its permissions from [{}] to [{}]", asks(before), asks(now)));
    }
    let (old, new) = (starts(before), starts(now));
    (old != new).then(|| format!("what Boite starts for it from [{old}] to [{new}]"))
}

/// What the program of a pool answers to.
pub fn pool_command(action: &str, provider: &str, more: &[&str]) -> Vec<String> {
    [&[action, &format!("-{provider}")], more].concat().into_iter().map(Into::into).collect()
}

/// The one that changes a login. `-Yes` answers what the program would ask a person.
pub fn pool_change(action: &str, provider: &str, email: &str) -> Vec<String> {
    pool_command(action, provider, &["-Email", email, "-Yes"])
}

/// Every command line that Boite may run for it, and what its programs are handed.
pub fn command_lines(manifest: &Manifest) -> Vec<String> {
    let (Some(file), Some(name)) = (file(manifest), &manifest.executable) else { return vec![] };
    let program = if is_script(manifest) { format!("bun {file}") } else { name.clone() };
    let commands = manifest.provides.commands.as_deref().unwrap_or_default();
    let (token, data) = if manifest.schema == 1 {
        ("<the owner token>".into(), "")
    } else {
        let names: Vec<_> = permissions(manifest).iter().map(|one| one.name()).collect();
        let what = if names.is_empty() { "no permission".into() } else { names.join(", ") };
        (format!("<{}'s token: {what}>", manifest.id), " BOITE_PLUGIN_DATA=<its data directory>")
    };
    let environment =
        format!("environment: BOITE_CORE_URL=<this core> BOITE_TOKEN={token} BOITE_PLUGIN_ID={}{data}", manifest.id);
    let mut lines = vec![];
    if has_app(manifest) {
        lines.extend([program.clone(), environment.clone()]);
    }
    if has_gateway(manifest) {
        lines.push(format!("{program} --config <its data directory>/{name}.toml"));
    }
    lines.extend(commands.iter().map(|command| {
        let (name, usage) = (&command.name, command.usage.as_deref().unwrap_or("<arguments>"));
        format!("{program} {name} {usage} (an agent's boite {name}, in its directory)")
    }));
    if !has_app(manifest) && !commands.is_empty() {
        lines.push(environment);
    }
    if !pools(manifest).is_empty() {
        let list = pool_command("list", "<pool>", &["-Json"]);
        let refreshed = pool_command("list", "<pool>", &["-Json", "-Refresh"]);
        let add = pool_command("add", "<pool>", &[]);
        let [switch, remove] = ["switch", "remove"].map(|action| pool_change(action, "<pool>", "<email>"));
        lines.extend([list, refreshed, add, switch, remove].map(|args| format!("{program} {}", args.join(" "))));
    }
    lines
}
