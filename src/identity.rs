//! Proof that the process serving a pipe is the PDM daemon.
//!
//! Pipe names are global, so any program of the same user can serve
//! `pdm-daemon-ipc-v1` before the real daemon does. Before a request is sent
//! the server process behind the pipe has to be the `pdmd.exe` installed next
//! to this program and has to run as the same user. The pipe object itself
//! has to be owned by that user too, which stays true even if the process id
//! is reused between the checks.

use std::fs::File;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_KERNEL_OBJECT};
use windows_sys::Win32::Security::{
    EqualSid, GetLengthSid, GetTokenInformation, TokenOwner, TokenUser, OWNER_SECURITY_INFORMATION,
    PSECURITY_DESCRIPTOR, PSID, TOKEN_INFORMATION_CLASS, TOKEN_QUERY,
};
use windows_sys::Win32::System::Pipes::GetNamedPipeServerProcessId;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, QueryFullProcessImageNameW,
    PROCESS_QUERY_LIMITED_INFORMATION,
};

use crate::error::{Error, Result};

/// Decides whether the other end of a freshly opened pipe may be trusted.
pub trait ServerCheck: Send + Sync {
    fn verify(&self, pipe: &File) -> Result<()>;
}

/// The check used by the shipped program.
pub struct DaemonCheck {
    expected_exe: PathBuf,
}

impl DaemonCheck {
    /// Trusts the `pdmd.exe` found in `app_dir`.
    pub fn beside(app_dir: &Path) -> Self {
        DaemonCheck {
            expected_exe: app_dir.join("pdmd.exe"),
        }
    }
}

impl ServerCheck for DaemonCheck {
    fn verify(&self, pipe: &File) -> Result<()> {
        let refuse = |why: &str| Error::Identity(why.to_string());

        let expected = std::fs::canonicalize(&self.expected_exe)
            .map_err(|_| refuse("pdmd.exe was not found next to pdm-mcp.exe"))?;

        let mut pid = 0u32;
        // SAFETY: the handle belongs to `pipe`, which outlives the call.
        let ok = unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle() as HANDLE, &mut pid) };
        if ok == 0 {
            return Err(refuse("the pipe server could not be identified"));
        }

        // SAFETY: plain Win32 call; the returned handle is closed by `Process`.
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        let server =
            Process::from_raw(raw).ok_or_else(|| refuse("the pipe server cannot be inspected"))?;

        let image = server
            .image_path()
            .and_then(|p| std::fs::canonicalize(p).ok())
            .ok_or_else(|| refuse("the pipe server's program could not be determined"))?;
        if !same_path(&image, &expected) {
            return Err(refuse(
                "the pipe is served by a program other than pdmd.exe",
            ));
        }

        let theirs = server
            .user_sid()
            .ok_or_else(|| refuse("the pipe server's user could not be determined"))?;
        let ours = Process::current()
            .user_sid()
            .ok_or_else(|| refuse("this program's user could not be determined"))?;
        if !same_sid(&theirs, &ours) {
            return Err(refuse("the pipe is served by a different Windows user"));
        }

        // A process created the pipe with its own token, so the owner it
        // got is this user, or the token's default owner when that is a group
        // (an elevated administrator's pipes belong to Administrators).
        let owner = pipe_owner(pipe)
            .ok_or_else(|| refuse("the owner of the pipe could not be determined"))?;
        let default_owner = Process::current().default_owner_sid();
        if !owned_by_us(&owner, &ours, default_owner.as_ref()) {
            return Err(refuse("the pipe is owned by a different Windows user"));
        }
        Ok(())
    }
}

fn owned_by_us(owner: &Sid, user: &Sid, default_owner: Option<&Sid>) -> bool {
    same_sid(owner, user) || default_owner.is_some_and(|d| same_sid(owner, d))
}

/// Windows paths compare without regard to ASCII case. Anything else that
/// differs, including non-ASCII case, counts as a different path, so an
/// unusual spelling is refused rather than trusted.
fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}

/// A SID kept as raw bytes, compared with `EqualSid`.
struct Sid(Vec<u8>);

fn same_sid(a: &Sid, b: &Sid) -> bool {
    // SAFETY: both buffers were filled by Windows with a valid SID.
    unsafe { EqualSid(a.0.as_ptr() as *mut _, b.0.as_ptr() as *mut _) != 0 }
}

struct Process {
    handle: HANDLE,
    owned: bool,
}

impl Process {
    fn from_raw(handle: HANDLE) -> Option<Process> {
        (!handle.is_null()).then_some(Process {
            handle,
            owned: true,
        })
    }

    fn current() -> Process {
        Process {
            // SAFETY: returns a pseudo handle that needs no closing.
            handle: unsafe { GetCurrentProcess() },
            owned: false,
        }
    }

    fn image_path(&self) -> Option<PathBuf> {
        use std::os::windows::ffi::OsStringExt;
        let mut buf = vec![0u16; 32_768];
        let mut len = buf.len() as u32;
        // SAFETY: `buf` has `len` writable elements.
        let ok = unsafe { QueryFullProcessImageNameW(self.handle, 0, buf.as_mut_ptr(), &mut len) };
        (ok != 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize])))
    }

    fn user_sid(&self) -> Option<Sid> {
        self.token_sid(TokenUser)
    }

    /// The owner that objects created by this process get by default.
    fn default_owner_sid(&self) -> Option<Sid> {
        self.token_sid(TokenOwner)
    }

    fn token_sid(&self, class: TOKEN_INFORMATION_CLASS) -> Option<Sid> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: `token` is closed below on every path that opened it.
        if unsafe { OpenProcessToken(self.handle, TOKEN_QUERY, &mut token) } == 0 {
            return None;
        }
        let sid = token_sid(token, class);
        unsafe { CloseHandle(token) };
        sid
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: the handle came from OpenProcess and is closed once.
            unsafe { CloseHandle(self.handle) };
        }
    }
}

/// The SID in a `TokenUser` or `TokenOwner` record. Both records start with
/// the pointer to the SID, which lies inside the same buffer.
fn token_sid(token: HANDLE, class: TOKEN_INFORMATION_CLASS) -> Option<Sid> {
    let mut needed = 0u32;
    // The first call only reports the size.
    unsafe { GetTokenInformation(token, class, std::ptr::null_mut(), 0, &mut needed) };
    if needed == 0 {
        return None;
    }
    // u64 elements keep the buffer aligned for the record.
    let mut buf = vec![0u64; (needed as usize).div_ceil(8)];
    // SAFETY: the buffer holds at least `needed` bytes.
    let ok =
        unsafe { GetTokenInformation(token, class, buf.as_mut_ptr().cast(), needed, &mut needed) };
    if ok == 0 {
        return None;
    }
    // SAFETY: on success the buffer starts with a record whose first field is
    // a pointer to a valid SID inside the same buffer.
    let sid = unsafe { *(buf.as_ptr() as *const PSID) };
    // SAFETY: `sid` points to a valid SID.
    Some(unsafe { copy_sid(sid) })
}

/// # Safety
/// `sid` must point to a valid SID.
unsafe fn copy_sid(sid: PSID) -> Sid {
    let len = GetLengthSid(sid) as usize;
    Sid(std::slice::from_raw_parts(sid as *const u8, len).to_vec())
}

/// The owner of the pipe object behind `pipe`, read from the open handle.
fn pipe_owner(pipe: &File) -> Option<Sid> {
    let mut owner: PSID = std::ptr::null_mut();
    let mut descriptor: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: the handle belongs to `pipe`; the descriptor Windows allocates
    // is freed below and the owner SID is copied out before that.
    let status = unsafe {
        GetSecurityInfo(
            pipe.as_raw_handle() as HANDLE,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut descriptor,
        )
    };
    let sid = (status == 0 && !owner.is_null()).then(|| unsafe { copy_sid(owner) });
    if !descriptor.is_null() {
        // SAFETY: allocated by GetSecurityInfo for this call.
        unsafe { LocalFree(descriptor) };
    }
    sid
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_compare_without_regard_to_case() {
        assert!(same_path(
            Path::new(r"C:\Apps\PDM\pdmd.exe"),
            Path::new(r"c:\apps\pdm\PDMD.EXE")
        ));
        assert!(!same_path(
            Path::new(r"C:\Apps\PDM\pdmd.exe"),
            Path::new(r"C:\Apps\Other\pdmd.exe")
        ));
    }

    #[test]
    fn paths_that_differ_beyond_ascii_case_are_different() {
        assert!(!same_path(
            Path::new("C:\\Apps\\\u{e9}\\pdmd.exe"),
            Path::new("C:\\Apps\\\u{c9}\\pdmd.exe")
        ));
    }

    fn sid(text: &str) -> Sid {
        use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
        let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
        let mut raw: PSID = std::ptr::null_mut();
        // SAFETY: `wide` is NUL-terminated; the SID Windows allocates is
        // copied and freed.
        unsafe {
            assert_ne!(ConvertStringSidToSidW(wide.as_ptr(), &mut raw), 0);
            let copy = copy_sid(raw);
            LocalFree(raw);
            copy
        }
    }

    #[test]
    fn a_pipe_owned_by_someone_else_is_not_ours() {
        let user = sid("S-1-5-21-1-2-3-1001");
        let admins = sid("S-1-5-32-544");
        let other = sid("S-1-5-21-1-2-3-1002");
        assert!(owned_by_us(&user, &user, None));
        assert!(owned_by_us(&admins, &user, Some(&admins)));
        assert!(!owned_by_us(&other, &user, Some(&admins)));
        assert!(!owned_by_us(&other, &user, None));
        assert!(!owned_by_us(&admins, &user, None));
        assert!(!owned_by_us(&sid("S-1-1-0"), &user, Some(&admins)));
    }

    #[test]
    fn a_file_we_created_is_owned_by_us() {
        let path = std::env::temp_dir().join(format!("pdm-mcp-owner-{}.tmp", std::process::id()));
        let file = File::create(&path).unwrap();
        let owner = pipe_owner(&file).expect("owner of our own file");
        let user = Process::current().user_sid().unwrap();
        let default = Process::current().default_owner_sid().unwrap();
        assert!(same_sid(&owner, &user) || same_sid(&owner, &default));
        drop(file);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn this_process_has_a_user_sid_equal_to_itself() {
        let a = Process::current().user_sid().unwrap();
        let b = Process::current().user_sid().unwrap();
        assert!(same_sid(&a, &b));
    }
}
