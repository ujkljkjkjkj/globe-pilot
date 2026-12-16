// SPDX-License-Identifier: GPL-3.0-or-later
//
// Whether the Mullvad Windows service is installed and running, asked from Windows' service
// manager (read-only).

use windows_sys::Win32::{
    Foundation::{ERROR_SERVICE_DOES_NOT_EXIST, GetLastError},
    System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus,
        SC_MANAGER_CONNECT, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START_PENDING,
        SERVICE_STATUS,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WinService {
    NotInstalled,
    Stopped,
    Starting,
    Running,
    /// Windows didn't say. Globe Pilot then just tries the pipe.
    Unknown,
}

pub const MULLVAD_SERVICE: &str = "MullvadVPN";

pub fn state(name: &str) -> WinService {
    let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: plain Win32 calls with valid, NUL-terminated strings; every handle opened here is
    // closed here.
    unsafe {
        let manager = OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_CONNECT);
        if manager.is_null() {
            return WinService::Unknown;
        }
        let service = OpenServiceW(manager, wide.as_ptr(), SERVICE_QUERY_STATUS);
        if service.is_null() {
            let error = GetLastError();
            CloseServiceHandle(manager);
            return if error == ERROR_SERVICE_DOES_NOT_EXIST {
                WinService::NotInstalled
            } else {
                WinService::Unknown
            };
        }
        let mut status: SERVICE_STATUS = std::mem::zeroed();
        let ok = QueryServiceStatus(service, &mut status) != 0;
        CloseServiceHandle(service);
        CloseServiceHandle(manager);
        if !ok {
            return WinService::Unknown;
        }
        match status.dwCurrentState {
            SERVICE_RUNNING => WinService::Running,
            SERVICE_START_PENDING => WinService::Starting,
            _ => WinService::Stopped,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_service_is_not_installed() {
        assert_eq!(state("GlobePilotNoSuchService"), WinService::NotInstalled);
    }
}
