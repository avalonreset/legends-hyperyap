#[cfg(any(test, target_os = "windows"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ForegroundIntegrity {
    Level(u32),
    Denied,
    Unknown,
}

/// Returns `true` on Windows when the foreground window belongs to a higher-integrity
/// (administrator/elevated) process that Windows UIPI will prevent us from sending
/// synthetic `Ctrl+V` keystrokes into.
pub fn foreground_window_is_elevated() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let ours = unsafe { process_integrity_level(GetCurrentProcess()) }.ok();
        let foreground = foreground_integrity();
        log::debug!(
            "Integrity levels: foreground {:?}, HyperYap {:?}",
            foreground,
            ours
        );
        integrity_blocks_input(foreground, ours)
    }

    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

#[cfg(any(test, target_os = "windows"))]
fn integrity_blocks_input(foreground: ForegroundIntegrity, ours: Option<u32>) -> bool {
    match foreground {
        ForegroundIntegrity::Level(theirs) => ours.is_some_and(|ours| theirs > ours),
        ForegroundIntegrity::Denied => true,
        ForegroundIntegrity::Unknown => false,
    }
}

#[cfg(target_os = "windows")]
fn foreground_integrity() -> ForegroundIntegrity {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, FALSE};
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };

    unsafe {
        let window = GetForegroundWindow();
        if window.is_null() {
            return ForegroundIntegrity::Unknown;
        }
        let mut process_id = 0u32;
        if GetWindowThreadProcessId(window, &mut process_id) == 0 || process_id == 0 {
            return ForegroundIntegrity::Unknown;
        }

        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, process_id);
        if process.is_null() {
            let err = GetLastError();
            if err == ERROR_ACCESS_DENIED {
                return ForegroundIntegrity::Denied;
            }
            log::debug!(
                "Could not open foreground process for integrity check (err={})",
                err
            );
            return ForegroundIntegrity::Unknown;
        }

        let level = process_integrity_level(process);
        CloseHandle(process);

        match level {
            Ok(level) => ForegroundIntegrity::Level(level),
            Err(ERROR_ACCESS_DENIED) => ForegroundIntegrity::Denied,
            Err(err) => {
                log::debug!(
                    "Could not read foreground window integrity level (err={})",
                    err
                );
                ForegroundIntegrity::Unknown
            }
        }
    }
}

#[cfg(target_os = "windows")]
unsafe fn process_integrity_level(
    process: windows_sys::Win32::Foundation::HANDLE,
) -> Result<u32, u32> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
    use windows_sys::Win32::Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, IsValidSid,
        TokenIntegrityLevel, TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::OpenProcessToken;

    let mut token: HANDLE = std::ptr::null_mut();
    if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
        return Err(GetLastError());
    }

    let mut buffer = [0u64; 16];
    let mut written = 0u32;
    let ok = GetTokenInformation(
        token,
        TokenIntegrityLevel,
        buffer.as_mut_ptr().cast(),
        std::mem::size_of_val(&buffer) as u32,
        &mut written,
    );
    let err = if ok == 0 { GetLastError() } else { 0 };
    CloseHandle(token);

    if ok == 0 {
        return Err(err);
    }

    let sid = (*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
    if sid.is_null() || IsValidSid(sid) == 0 {
        return Err(0);
    }
    let count_ptr = GetSidSubAuthorityCount(sid);
    if count_ptr.is_null() {
        return Err(GetLastError());
    }
    let count = u32::from(*count_ptr);
    if count == 0 {
        return Err(0);
    }
    let sub_ptr = GetSidSubAuthority(sid, count - 1);
    if sub_ptr.is_null() {
        return Err(GetLastError());
    }
    Ok(*sub_ptr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_higher_integrity_level_blocks_input() {
        const MEDIUM: u32 = 0x2000;
        const HIGH: u32 = 0x3000;
        use ForegroundIntegrity::*;

        assert!(integrity_blocks_input(Level(HIGH), Some(MEDIUM)));
        assert!(!integrity_blocks_input(Level(MEDIUM), Some(MEDIUM)));
        assert!(!integrity_blocks_input(Level(HIGH), Some(HIGH)));
        assert!(!integrity_blocks_input(Level(MEDIUM), Some(HIGH)));
        assert!(integrity_blocks_input(Denied, Some(MEDIUM)));
        assert!(!integrity_blocks_input(Unknown, Some(MEDIUM)));
        assert!(!integrity_blocks_input(Level(HIGH), None));
    }
}
