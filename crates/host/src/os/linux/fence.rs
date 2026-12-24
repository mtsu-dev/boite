//! A fence of Landlock, with a filter of system calls: `setpriv` puts both up before the agent starts, and nothing the
//! agent runs can take them down.

use super::super::{
    Fence, Fenced,
    grants::{Grants, openssl, told},
};
use std::path::Path;

const SETPRIV: &str = "/usr/bin/setpriv";
/// The names in a folder stay readable everywhere: the agent opens each one above its account.
const READ: &str = "read-file";
const WRITE: &str = "read-file,write-file,remove-file,remove-dir,make-reg,make-dir,make-sym,make-fifo,make-sock,refer,\
                     truncate";
const WRITE_FILE: &str = "read-file,write-file";

pub fn fence(fence: &Fence) -> Result<Fenced, String> {
    let Grants { read, write, .. } = Grants::of(fence)?;
    if !Path::new(SETPRIV).exists() {
        return Err("dsh requires setpriv with Landlock support".into());
    }
    let filter = fence.scratch.join("tools.bpf");
    let program = filter::program().ok_or("dsh runs on x64 and arm64 only")?;
    std::fs::write(&filter, program).map_err(|error| told(&filter, &error))?;
    let mut args: Vec<String> =
        ["--no-new-privs", "--seccomp-filter", &filter.to_string_lossy(), "--landlock-access"].map(Into::into).into();
    args.push(format!("fs:{WRITE}"));
    let mut rule = |rights: &str, path: &Path| {
        args.extend(["--landlock-rule".into(), format!("path-beneath:{rights}:{}", path.display())]);
    };
    read.iter().for_each(|path| rule(READ, path));
    write.iter().for_each(|path| rule(if path.is_dir() { WRITE } else { WRITE_FILE }, path));
    args.extend(["--".into(), fence.program.clone()]);
    args.extend(fence.args.iter().cloned());
    Ok(Fenced { program: SETPRIV.into(), args, env: openssl() })
}

/// A program the kernel asks of each system call. It takes away the ways around the fence: another set of namespaces,
/// the sockets by which this machine's own services are asked, `io_uring`, and the memory of other processes.
mod filter {
    const LOAD: u16 = 0x20;
    const IS: u16 = 0x15;
    const HAS: u16 = 0x45;
    const ANSWER: u16 = 0x06;

    const KILL: u32 = 0x8000_0000;
    const ALLOW: u32 = 0x7fff_0000;
    /// It says that this is not permitted, or that there is no such call.
    const NOT_PERMITTED: u32 = 0x0005_0001;
    const NO_SUCH_CALL: u32 = 0x0005_0026;
    /// Where the kernel puts what is asked: the number of the call, the kind of processor, the first argument.
    const NUMBER: u32 = 0;
    const PROCESSOR: u32 = 4;
    const FIRST: u32 = 16;

    const CLONE3: u32 = 435;
    const UNIX: u32 = 1;
    /// Of a new process: each of the namespaces it could have for itself.
    const NAMESPACES: u32 = 0x7e02_0000;
    /// The same on every processor.
    const DENIED: [u32; 11] = [425, 426, 427, 428, 429, 430, 431, 432, 433, 438, 442];

    struct Calls {
        processor: u32,
        clone: u32,
        socket: u32,
        denied: &'static [u32],
    }

    #[cfg(target_arch = "x86_64")]
    const CALLS: Option<Calls> = Some(Calls {
        processor: 0xc000_003e,
        clone: 56,
        socket: 41,
        denied: &[
            101, 155, 161, 165, 166, 169, 175, 176, 246, 248, 249, 250, 272, 298, 303, 304, 308, 310, 311, 313, 321,
            323,
        ],
    });
    #[cfg(target_arch = "aarch64")]
    const CALLS: Option<Calls> = Some(Calls {
        processor: 0xc000_00b7,
        clone: 220,
        socket: 198,
        denied: &[
            39, 40, 41, 51, 97, 104, 105, 106, 117, 142, 217, 218, 219, 241, 264, 265, 268, 270, 271, 273, 280, 282,
        ],
    });
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    const CALLS: Option<Calls> = None;

    /// An instruction, how many to skip when it holds and when it does not, and what it is about.
    type Step = (u16, u8, u8, u32);

    pub fn program() -> Option<Vec<u8>> {
        let calls = CALLS?;
        let mut steps: Vec<Step> =
            vec![(LOAD, 0, 0, PROCESSOR), (IS, 1, 0, calls.processor), (ANSWER, 0, 0, KILL), (LOAD, 0, 0, NUMBER)];
        if cfg!(target_arch = "x86_64") {
            // The same calls have other numbers in the 32-bit way of asking.
            steps.extend([(HAS, 0, 1, 0x4000_0000), (ANSWER, 0, 0, KILL)]);
        }
        // Its arguments are out of sight. The C library then asks the other way.
        steps.extend([(IS, 0, 1, CLONE3), (ANSWER, 0, 0, NO_SUCH_CALL)]);
        for call in calls.denied.iter().chain(&DENIED) {
            steps.extend([(IS, 0, 1, *call), (ANSWER, 0, 0, NOT_PERMITTED)]);
        }
        steps.extend([
            (IS, 0, 4, calls.socket),
            (LOAD, 0, 0, FIRST),
            (IS, 0, 1, UNIX),
            (ANSWER, 0, 0, NOT_PERMITTED),
            (LOAD, 0, 0, NUMBER),
            (IS, 0, 3, calls.clone),
            (LOAD, 0, 0, FIRST),
            (HAS, 0, 1, NAMESPACES),
            (ANSWER, 0, 0, NOT_PERMITTED),
            (ANSWER, 0, 0, ALLOW),
        ]);
        let bytes = |(code, yes, no, about): Step| {
            let mut step = code.to_le_bytes().to_vec();
            step.extend([yes, no]);
            step.extend(about.to_le_bytes());
            step
        };
        Some(steps.into_iter().flat_map(bytes).collect())
    }
}
