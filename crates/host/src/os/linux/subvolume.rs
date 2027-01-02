//! The subvolumes of btrfs: folders that are copied in one call, whatever is in them, and go in one.

use rustix::{
    fd::OwnedFd,
    fs::{
        AtFlags, CWD, Mode, OFlags, RenameFlags, StatxFlags, Timespec, Timestamps, open, renameat_with, statx, syncfs,
        utimensat,
    },
    ioctl::{Getter, Setter, ioctl, opcode},
};
use std::{
    fs,
    io::{self, ErrorKind},
    os::unix::{ffi::OsStrExt, fs::MetadataExt},
    path::Path,
    time::{Duration, SystemTime},
};

/// The group of the calls of btrfs, and those that are used here (`linux/btrfs.h`).
const BTRFS: u8 = 0x94;
const COPY: u32 = opcode::write::<Named>(BTRFS, 1);
const MAKE: u32 = opcode::write::<Named>(BTRFS, 14);
const REMOVE: u32 = opcode::write::<Named>(BTRFS, 15);
const FLAGS: u32 = opcode::read::<u64>(BTRFS, 25);
const FLAG: u32 = opcode::write::<u64>(BTRFS, 26);
const ABOUT: u32 = opcode::read::<About>(BTRFS, 60);

const READ_ONLY: u64 = 1 << 1;
/// The number of the folder that a subvolume is.
const ROOT: u64 = 256;

/// `btrfs_ioctl_vol_args`: a name in the folder that is asked, and what it is to be a copy of.
#[repr(C)]
struct Named {
    from: i64,
    name: [u8; 4088],
}

/// `btrfs_ioctl_get_subvol_info_args`.
#[repr(C, align(8))]
struct About {
    before: [u8; 296],
    id: [u8; 16],
    after: [u8; 192],
}

fn folder(path: &Path) -> io::Result<OwnedFd> {
    Ok(open(path, OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC, Mode::empty())?)
}

/// Asks the folder around `path` something about the name `path` has there.
fn ask<const WHAT: u32>(path: &Path, from: i64) -> io::Result<()> {
    let (Some(above), Some(own)) = (path.parent(), path.file_name()) else {
        return Err(ErrorKind::InvalidInput.into());
    };
    let own = own.as_bytes();
    let mut named = Named { from, name: [0; 4088] };
    // The kernel wants an end after it.
    named.name[..4087].get_mut(..own.len()).ok_or(ErrorKind::InvalidFilename)?.copy_from_slice(own);
    // SAFETY: each of the calls this is made for reads one `btrfs_ioctl_vol_args`, and writes nothing in it.
    Ok(unsafe { ioctl(folder(above)?, Setter::<WHAT, _>::new(named)) }?)
}

/// Makes an empty one. Another file system says that it has none.
pub fn make(path: &Path) -> io::Result<()> {
    ask::<MAKE>(path, 0)
}

/// Makes a copy of the one at `from`, which can be written in. What is in a subvolume inside it stays out.
pub fn copy(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    let from = folder(from)?;
    ask::<COPY>(to, from.as_raw_fd().into())
}

/// Has all that was written in it on the disk, where a power cut leaves it. That takes as long as the disk needs, for
/// what others wrote goes too.
pub fn flush(path: &Path) -> io::Result<()> {
    Ok(syncfs(folder(path)?)?)
}

/// Lets nobody write in it any more, or everybody again.
pub fn freeze(path: &Path, is_frozen: bool) -> io::Result<()> {
    let folder = folder(path)?;
    // SAFETY: the first writes one `u64`, and the second reads one.
    let flags = unsafe { ioctl(&folder, Getter::<FLAGS, u64>::new()) }?;
    let wanted = if is_frozen { flags | READ_ONLY } else { flags & !READ_ONLY };
    if wanted != flags {
        unsafe { ioctl(&folder, Setter::<FLAG, u64>::new(wanted)) }?;
    }
    Ok(())
}

/// What tells a subvolume from any other there ever was. An error for a folder that is none.
pub fn id(path: &Path) -> io::Result<String> {
    if fs::symlink_metadata(path)?.ino() != ROOT {
        return Err(ErrorKind::Unsupported.into());
    }
    // SAFETY: it writes one `btrfs_ioctl_get_subvol_info_args`, which any bytes are.
    let about = unsafe { ioctl(folder(path)?, Getter::<ABOUT, About>::new()) }?;
    Ok(about.id.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Removes the one with this id and all that is in it, in one call. The system may not allow that, and refuses it when
/// another is inside.
pub fn remove(path: &Path, id: &str) -> io::Result<()> {
    if self::id(path)? != id {
        return Err(io::Error::other("another folder took its place"));
    }
    // One that nobody may write in does not go either.
    freeze(path, false)?;
    ask::<REMOVE>(path, 0)
}

/// Has two folders take the place of one another, with no moment in between.
pub fn exchange(one: &Path, other: &Path) -> io::Result<()> {
    Ok(renameat_with(CWD, one, CWD, other, RenameFlags::EXCHANGE)?)
}

/// What its folder knows of a file, as git has it in its index: when it was changed and when it was written, each in
/// seconds and nanoseconds, and how long it is.
pub fn known(file: &Path) -> io::Result<[u32; 5]> {
    let asked = StatxFlags::CTIME | StatxFlags::MTIME | StatxFlags::SIZE;
    let now = statx(CWD, file, AtFlags::SYMLINK_NOFOLLOW, asked)?;
    let (changed, written) = (now.stx_ctime, now.stx_mtime);
    Ok([changed.tv_sec as u32, changed.tv_nsec, written.tv_sec as u32, written.tv_nsec, now.stx_size as u32])
}

/// Gives a file the time `at`.
pub fn date(file: &Path, at: SystemTime) -> io::Result<()> {
    let at = at.duration_since(SystemTime::UNIX_EPOCH).unwrap_or(Duration::ZERO);
    let at = Timespec { tv_sec: at.as_secs() as i64, tv_nsec: at.subsec_nanos().into() };
    Ok(utimensat(CWD, file, &Timestamps { last_access: at, last_modification: at }, AtFlags::SYMLINK_NOFOLLOW)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;

    #[test]
    fn a_subvolume_is_copied_and_goes_in_one_call_and_nothing_else_does() {
        let base = env::temp_dir().join(format!("boite-subvolume-{}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        let [one, two, plain, link] = ["one", "two", "plain", "link"].map(|name| base.join(name));
        if let Err(error) = make(&one) {
            fs::remove_dir(&base).unwrap();
            return eprintln!("NOT RUN: no subvolume can be made in {}: {error}", base.display());
        }
        fs::write(one.join("file"), "as it was").unwrap();
        freeze(&one, true).unwrap();
        fs::write(one.join("file"), "late").unwrap_err();
        copy(&one, &two).unwrap();
        fs::write(two.join("file"), "its own").unwrap();
        assert_eq!(fs::read_to_string(one.join("file")).unwrap(), "as it was");

        fs::create_dir(&plain).unwrap();
        std::os::unix::fs::symlink(&two, &link).unwrap();
        let (own, other) = (id(&two).unwrap(), id(&one).unwrap());
        for (path, id) in [(&two, &other), (&link, &own), (&plain, &own)] {
            remove(path, id).unwrap_err();
        }
        exchange(&plain, &two).unwrap();
        assert_eq!(id(&plain).unwrap(), own, "it is the same one under another name");

        make(&plain.join("inside")).unwrap();
        remove(&plain, &own).unwrap_err();
        assert!(plain.join("file").exists(), "nothing goes with another inside it");
        fs::remove_dir(plain.join("inside")).unwrap();
        // Not every system lets whoever made one remove it, and then it goes as any folder does.
        if let Err(error) = remove(&plain, &own) {
            eprintln!("NOT RUN: a subvolume cannot be removed here: {error}");
        } else {
            assert!(!plain.exists());
            remove(&one, &other).unwrap();
            assert!(!one.exists(), "also one that was frozen");
        }
        let _ = freeze(&one, false);
        fs::remove_dir_all(&base).unwrap();
    }
}
