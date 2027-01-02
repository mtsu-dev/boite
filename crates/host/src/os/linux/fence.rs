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
/// Takes the rules out whose path is not there, then becomes what is left. A box shows less than the machine does, only
/// what runs in there can tell what, and `setpriv` stops at the first path that it does not find.
const SIFT: &str = r#"rules=yes
for word do
    shift
    case $rules:$word in
        yes:--) rules= ;;
        yes:--landlock-rule=*) [ -e "${word#*:*:}" ] || continue ;;
    esac
    set -- "$@" "$word"
done
exec "$@""#;

pub fn fence(fence: &Fence) -> Result<Fenced, String> {
    let Grants { read, mut write } = Grants::of(fence)?;
    if fence.launcher.is_some() {
        // A box has these two under the names it is given, wherever they lead out here.
        write.extend([&fence.home, &fence.scratch].map(Clone::clone));
    }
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
        args.push(format!("--landlock-rule=path-beneath:{rights}:{}", path.display()));
    };
    read.iter().for_each(|path| rule(READ, path));
    write.iter().for_each(|path| rule(if path.is_dir() { WRITE } else { WRITE_FILE }, path));
    args.extend(["--".into(), fence.program.clone()]);
    args.extend(fence.args.iter().cloned());
    let Some(launcher) = &fence.launcher else { return Ok(Fenced { program: SETPRIV.into(), args, env: openssl() }) };
    let (home, scratch) = (fence.home.to_string_lossy(), fence.scratch.to_string_lossy());
    let inside =
        ["agent", "exec", "--home", &home, "--scratch", &scratch, "--", "/bin/sh", "-c", SIFT, "sift", SETPRIV];
    let args = inside.into_iter().map(String::from).chain(args).collect();
    Ok(Fenced { program: launcher.clone(), args, env: openssl() })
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf, process::Command};

    /// A fence around a program of a folder of its own, which the test takes away again.
    fn around(name: &str, launcher: Option<&str>) -> (PathBuf, Fence) {
        let root = std::env::temp_dir().join(format!("boite-box-{name}-{}", std::process::id()));
        let folder = |inside: &str| {
            fs::create_dir_all(root.join(inside)).unwrap();
            root.join(inside)
        };
        let program = folder("bin").join("dsh");
        fs::write(&program, "").unwrap();
        let fence = Fence {
            program: program.to_string_lossy().into_owned(),
            args: vec!["--profile".into(), "sdk".into()],
            cwd: folder("tree"),
            project: None,
            is_ours: false,
            home: folder("data/accounts/one"),
            scratch: folder("data/dsh/thr"),
            data: folder("data"),
            boite: program,
            launcher: launcher.map(Into::into),
        };
        (root, fence)
    }

    #[test]
    fn a_fence_goes_up_in_the_box_of_a_conversation_and_around_the_program_where_there_is_none() {
        let (root, plain) = around("where", None);
        let here = fence(&plain).unwrap();
        assert_eq!((&*here.program, &*here.args[0]), (SETPRIV, "--no-new-privs"));
        let dsh = ["--", &plain.program, "--profile", "sdk"];
        assert_eq!(here.args[here.args.len() - 4..], dsh);

        let there = fence(&Fence { launcher: Some("/usr/bin/os".into()), ..plain.clone() }).unwrap();
        let (home, scratch) = (plain.home.to_string_lossy(), plain.scratch.to_string_lossy());
        let launched = ["agent", "exec", "--home", &home, "--scratch", &scratch, "--", "/bin/sh", "-c", SIFT, "sift"];
        assert_eq!((&*there.program, &there.args[..11]), ("/usr/bin/os", &launched.map(String::from)[..]));
        assert_eq!((&*there.args[11], &*there.args[12]), (SETPRIV, "--no-new-privs"));
        assert_eq!(there.args[there.args.len() - 4..], dsh);
        // Not one rule less than out here.
        assert!(here.args.iter().all(|word| there.args.contains(word)));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_box_keeps_the_names_of_an_account_that_a_link_leads_to() {
        let (root, mut fence) = around("link", Some("/usr/bin/os"));
        std::os::unix::fs::symlink(root.join("data"), root.join("named")).unwrap();
        fence.home = root.join("named/accounts/one");
        let args = super::fence(&fence).unwrap().args;
        for home in [&fence.home, &crate::real(&fence.home).unwrap()] {
            assert!(args.contains(&format!("--landlock-rule=path-beneath:{WRITE}:{}", home.display())), "{args:?}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_path_that_a_box_lacks_has_no_rule_there() {
        let (there, gone) =
            ("--landlock-rule=path-beneath:read-file:/usr", "--landlock-rule=path-beneath:read-file:/no:ne");
        // What comes after the rules is for the program, whatever it looks like.
        let words = ["--landlock-access", "fs:a,b", gone, there, gone, "--", "/a b/dsh", gone, "--", ""];
        let said = Command::new("/bin/sh").args(["-c", SIFT, "sift", "/usr/bin/printf", "<%s>"]).args(words).output();
        let left = ["--landlock-access", "fs:a,b", there, "--", "/a b/dsh", gone, "--", ""];
        assert_eq!(String::from_utf8(said.unwrap().stdout).unwrap(), left.map(|word| format!("<{word}>")).concat());
    }
}
