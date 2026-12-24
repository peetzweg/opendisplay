//! The state of this Windows session's screen: locked or showing a secure
//! prompt, and whether it is the session at the physical console.

use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::RemoteDesktop::{
    WTS_CURRENT_SESSION, WTS_SESSIONSTATE_UNLOCK, WTSFreeMemory, WTSINFOEXW,
    WTSQuerySessionInformationW, WTSSessionInfoEx,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetUserObjectInformationW,
    OpenInputDesktop, UOI_NAME,
};
use windows::core::PWSTR;

/// Whether Windows shows the lock screen or a secure prompt (UAC,
/// Ctrl+Alt+Del). Unlocked needs positive evidence: the input desktop is
/// this session's Default desktop and the session reports itself unlocked.
/// Anything unreadable counts as locked.
pub fn screen_locked() -> bool {
    !(input_desktop_is_default() && session_unlocked())
}

fn input_desktop_is_default() -> bool {
    unsafe {
        // A desktop we may not open is the secure one.
        let Ok(desk) = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS)
        else {
            return false;
        };
        let mut name = [0u16; 32];
        let named = GetUserObjectInformationW(
            HANDLE(desk.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size_of_val(&name) as u32,
            None,
        )
        .is_ok();
        let _ = CloseDesktop(desk);
        let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        named && String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case("Default")
    }
}

fn session_unlocked() -> bool {
    unsafe {
        let mut info = PWSTR::null();
        let mut bytes = 0u32;
        if WTSQuerySessionInformationW(
            None,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut info,
            &mut bytes,
        )
        .is_err()
            || info.is_null()
        {
            return false;
        }
        // The length first: only then may the buffer be read as the struct.
        let unlocked = bytes as usize >= size_of::<WTSINFOEXW>() && {
            let ex = &*(info.0 as *const WTSINFOEXW);
            ex.Level == 1 && ex.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_UNLOCK as i32
        };
        WTSFreeMemory(info.0.cast());
        unlocked
    }
}

/// Whether this process runs in the Windows session at the physical screen.
/// With several users signed in, each may run OpenDisplay ("Start with
/// Windows" is per user); the per-session lock can't stop them, and the
/// receiver always adopts the newest connection, so only the session at the
/// screen may stream.
pub fn session_is_active() -> bool {
    use windows::Win32::System::RemoteDesktop::{
        ProcessIdToSessionId, WTSGetActiveConsoleSessionId,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;
    unsafe {
        let mut mine = 0u32;
        if ProcessIdToSessionId(GetCurrentProcessId(), &mut mine).is_err() {
            return true;
        }
        // 0xFFFFFFFF: between sessions (switching users); wait it out.
        WTSGetActiveConsoleSessionId() == mine
    }
}
