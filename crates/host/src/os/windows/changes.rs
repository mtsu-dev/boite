//! What changes in a folder.

use super::{checked, wide};
use std::{io, path::Path};
use windows_sys::Win32::{
    Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0},
    Storage::FileSystem::{
        FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FindCloseChangeNotification,
        FindFirstChangeNotificationW, FindNextChangeNotification,
    },
    System::Threading::{INFINITE, WaitForSingleObject},
};

/// Tells that files of a folder came, went or were written.
pub struct Changes(HANDLE);

impl Changes {
    pub fn of(folder: &Path) -> io::Result<Self> {
        let what = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE;
        // SAFETY: the text ends with a zero.
        let told = unsafe { FindFirstChangeNotificationW(wide(&folder.to_string_lossy()).as_ptr(), 0, what) };
        if told == INVALID_HANDLE_VALUE { Err(io::Error::last_os_error()) } else { Ok(Self(told)) }
    }

    /// Blocks its thread until there was one, or several, since the last time.
    pub fn wait(&self) -> io::Result<()> {
        // SAFETY: the handle is open for as long as this lives.
        unsafe {
            if WaitForSingleObject(self.0, INFINITE) != WAIT_OBJECT_0 {
                return Err(io::Error::last_os_error());
            }
            checked(FindNextChangeNotification(self.0))
        }
    }
}

impl Drop for Changes {
    fn drop(&mut self) {
        // SAFETY: it is open, and nobody uses it after this.
        unsafe { FindCloseChangeNotification(self.0) };
    }
}
