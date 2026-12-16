// SPDX-License-Identifier: GPL-3.0-or-later
//
// Opens the Mullvad service's named pipe and checks who owns it before anything is sent.
//
// `is_admin_owned` is copied from the Mullvad VPN app (mullvadvpn-app, tag 2026.7-beta1,
// talpid-windows/src/fs.rs), Copyright (C) Mullvad VPN AB, GPL-3.0-or-later. Changed for Globe
// Pilot on 2026-12-16: it takes a raw handle, and the result is enforced (the owner must be
// SYSTEM or the Administrators group) on the very pipe connection that is then used, instead of a
// separate check.

use std::{ffi::c_void, io, os::windows::io::AsRawHandle, ptr, time::Duration};

use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};
use windows_sys::Win32::{
    Foundation::{ERROR_SUCCESS, HANDLE, LocalFree},
    Security::{
        Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
        IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
        WinBuiltinAdministratorsSid, WinLocalSystemSid,
    },
};

/// The pipe the Mullvad service listens on (see mullvad-paths, `get_rpc_socket_path`).
pub const MULLVAD_PIPE: &str = r"\\.\pipe\Mullvad VPN";

const ERROR_PIPE_BUSY: i32 = 231;
const ERROR_FILE_NOT_FOUND: i32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipeTrust {
    /// The pipe must be owned by SYSTEM or the Administrators group. Always used in release builds.
    RequireAdminOwner,
    /// No owner check. Only exists in test builds, for the fake service's private pipe.
    #[cfg(any(test, feature = "fake-service"))]
    TestOnlySkipOwnerCheck,
}

#[derive(Debug, thiserror::Error)]
pub enum PipeError {
    #[error("the Mullvad service's pipe doesn't exist")]
    NotFound,
    #[error("couldn't open the Mullvad service's pipe: {0}")]
    Open(#[source] io::Error),
    #[error("couldn't check who owns the Mullvad service's pipe: {0}")]
    OwnerCheck(#[source] io::Error),
    #[error("the Mullvad service's pipe isn't owned by SYSTEM or Administrators")]
    NotAdminOwned,
}

impl From<PipeError> for io::Error {
    fn from(error: PipeError) -> Self {
        let kind = match error {
            PipeError::NotFound => io::ErrorKind::NotFound,
            PipeError::NotAdminOwned => io::ErrorKind::PermissionDenied,
            _ => io::ErrorKind::Other,
        };
        io::Error::new(kind, error)
    }
}

/// Opens the pipe and, unless told otherwise by a test build, refuses it if it isn't owned by
/// SYSTEM or the Administrators group. The check runs on the same handle that is returned, so the
/// pipe can't be swapped between the check and its use.
pub async fn open_verified(path: &str, trust: PipeTrust) -> Result<NamedPipeClient, PipeError> {
    let pipe = open(path).await?;
    match trust {
        PipeTrust::RequireAdminOwner => {
            if !is_admin_owned(pipe.as_raw_handle()).map_err(PipeError::OwnerCheck)? {
                return Err(PipeError::NotAdminOwned);
            }
        }
        #[cfg(any(test, feature = "fake-service"))]
        PipeTrust::TestOnlySkipOwnerCheck => {}
    }
    Ok(pipe)
}

async fn open(path: &str) -> Result<NamedPipeClient, PipeError> {
    // All pipe instances can be busy for a moment, e.g. while another app connects.
    for _ in 0..40 {
        match ClientOptions::new().open(path) {
            Ok(pipe) => return Ok(pipe),
            Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(error) if error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND) => {
                return Err(PipeError::NotFound);
            }
            Err(error) => return Err(PipeError::Open(error)),
        }
    }
    Err(PipeError::Open(io::Error::from_raw_os_error(ERROR_PIPE_BUSY)))
}

/// Whether a kernel object handle (file or pipe) is owned by SYSTEM or the built-in
/// Administrators group.
pub fn is_admin_owned(handle: std::os::windows::io::RawHandle) -> io::Result<bool> {
    let mut security_descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
    let mut owner: PSID = ptr::null_mut();

    // SAFETY: `handle` is a valid, open handle for the duration of this call.
    let result = unsafe {
        GetSecurityInfo(
            handle as HANDLE,
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut security_descriptor,
        )
    };
    if result != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(result as i32));
    }

    // SAFETY: `owner` points into `security_descriptor`, which is still alive.
    let is_system = unsafe { IsWellKnownSid(owner, WinLocalSystemSid) != 0 };
    // SAFETY: as above.
    let is_admins = unsafe { IsWellKnownSid(owner, WinBuiltinAdministratorsSid) != 0 };

    // SAFETY: the descriptor was allocated by GetSecurityInfo and isn't used after this.
    unsafe { LocalFree(security_descriptor as *mut c_void) };

    Ok(is_system || is_admins)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;

    #[test]
    fn owner_check_matches_known_system_objects() {
        // Owned by TrustedInstaller: not accepted.
        let kernel = std::fs::File::open(r"C:\Windows\System32\ntoskrnl.exe").unwrap();
        assert!(!is_admin_owned(kernel.as_raw_handle()).unwrap());

        // Owned by SYSTEM and readable without admin rights: accepted.
        let program_data = std::fs::File::options()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(r"C:\ProgramData")
            .unwrap();
        assert!(is_admin_owned(program_data.as_raw_handle()).unwrap());
    }

    #[tokio::test]
    async fn missing_pipe_is_reported_as_not_found() {
        let result = open_verified(
            r"\\.\pipe\globe-pilot-test-no-such-pipe",
            PipeTrust::RequireAdminOwner,
        )
        .await;
        assert!(matches!(result, Err(PipeError::NotFound)));
    }
}
