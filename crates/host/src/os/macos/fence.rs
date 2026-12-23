//! A fence that `sandbox-exec` puts up before the agent starts.

use super::super::{
    Fence, Fenced,
    grants::{Grants, told},
};
use serde_json::json;
use std::path::Path;

pub fn fence(fence: &Fence) -> Result<Fenced, String> {
    let Grants { read, write } = Grants::of(fence)?;
    let home = fence.home.canonicalize().map_err(|error| told(&fence.home, &error))?;
    let quoted = |path: &Path| json!(path.to_string_lossy()).to_string();
    let within = |path: &Path| format!("(subpath {})", quoted(path));
    let read: Vec<_> = read.iter().map(|path| within(path)).collect();
    let write: Vec<_> = write.iter().map(|path| within(path)).collect();
    // It opens each folder above its account to have the disk settle, and nothing in them.
    let above: Vec<_> = home.ancestors().skip(1).map(|path| format!("(literal {})", quoted(path))).collect();
    let rules = [
        "(version 1)".into(),
        "(allow default)".into(),
        "(deny file-read-data file-write* process-info* mach-lookup)".into(),
        "(deny network-outbound)".into(),
        "(allow network-outbound (remote ip \"localhost:*\"))".into(),
        format!("(allow file-read-data {})", above.join(" ")),
        // Node as Homebrew has it is linked to the libraries of other packages.
        r#"(allow file-read-data (regex #"^/opt/homebrew/(Cellar/[^/]+/[^/]+/|opt/[^/]+/)?lib/[^/]+[.]dylib$"))"#
            .into(),
        format!("(allow file-read-data (subpath \"/System\") (subpath \"/Library/Apple\") {})", read.join(" ")),
        format!("(allow file-read-data file-write* {})", write.join(" ")),
    ];
    let mut args = vec!["-p".into(), rules.join("\n"), fence.program.clone()];
    args.extend(fence.args.iter().cloned());
    // Node reads the settings of OpenSSL before it runs anything, and stops when it may not.
    let env = vec![("OPENSSL_CONF".into(), Some("/dev/null".into()))];
    Ok(Fenced { program: "/usr/bin/sandbox-exec".into(), args, env })
}
