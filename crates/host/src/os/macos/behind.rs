//! What a person does on this machine comes before what its agents do.

use std::{ffi::c_int, os::unix::process::CommandExt, process::Command};

const IOPOL_TYPE_DISK: c_int = 0;
const IOPOL_SCOPE_PROCESS: c_int = 0;
/// For work that somebody waits for without looking at it.
const IOPOL_UTILITY: c_int = 4;

unsafe extern "C" {
    fn setiopolicy_np(kind: c_int, scope: c_int, policy: c_int) -> c_int;
}

pub struct Behind;

impl Behind {
    pub fn new() -> Self {
        Self
    }

    /// Has this program, and with it all that it starts, come after the person at the disks. At the processors nothing
    /// does: neither a niceness nor the class "utility" takes any time from it, and the classes below leave it one
    /// hundredth of what it had.
    pub fn put(&self, command: &mut Command) {
        // SAFETY: between fork and exec a child may only make system calls, and this is one. What the system refuses
        // leaves an agent as quick as the person, which is no reason not to start it.
        unsafe {
            command.pre_exec(|| {
                let _ = setiopolicy_np(IOPOL_TYPE_DISK, IOPOL_SCOPE_PROCESS, IOPOL_UTILITY);
                Ok(())
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    unsafe extern "C" {
        fn getiopolicy_np(kind: c_int, scope: c_int) -> c_int;
    }

    #[test]
    fn an_agent_leaves_the_disks_to_the_person() {
        let mut agent = Command::new("true");
        Behind::new().put(&mut agent);
        // SAFETY: a system call and nothing else.
        unsafe {
            agent.pre_exec(|| {
                let policy = getiopolicy_np(IOPOL_TYPE_DISK, IOPOL_SCOPE_PROCESS);
                if policy == IOPOL_UTILITY { Ok(()) } else { Err(io::ErrorKind::Other.into()) }
            });
        }
        assert!(agent.status().is_ok());
    }
}
