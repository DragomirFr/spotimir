//! How long nobody has touched the computer, for the screensaver.

use std::time::Duration;

/// The time since the last key press or mouse movement in any app. `None`
/// where the system isn't asked (everywhere but Windows).
#[cfg(windows)]
pub fn time() -> Option<Duration> {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: the structure is ours and says its own size.
    let (known, now) = unsafe { (GetLastInputInfo(&raw mut info) != 0, GetTickCount()) };
    // The tick count starts over every 49 days, for both alike.
    known.then(|| Duration::from_millis(u64::from(now.wrapping_sub(info.dwTime))))
}

#[cfg(not(windows))]
pub fn time() -> Option<Duration> {
    None
}
