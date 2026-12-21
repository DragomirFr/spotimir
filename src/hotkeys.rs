//! Shortcuts that work while another app has the keyboard, on Windows:
//! Ctrl+Alt with Space, the arrows and L control the music.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use crate::backend::Waker;
use crate::single_instance::ControlCommand;

/// Whether the shortcuts are registered; changed from settings.
static ENABLED: AtomicBool = AtomicBool::new(false);
/// The listening thread, so a change in settings can wake it.
static THREAD: AtomicU32 = AtomicU32::new(0);

/// The shortcuts, held with Ctrl+Alt: the key, and what it does.
pub const SHORTCUTS: &[(&str, &str)] = &[
    ("Ctrl+Alt+Space", "Play or pause"),
    ("Ctrl+Alt+→", "Next"),
    ("Ctrl+Alt+←", "Previous"),
    ("Ctrl+Alt+↑", "Volume up"),
    ("Ctrl+Alt+↓", "Volume down"),
    ("Ctrl+Alt+L", "Like or unlike the playing song"),
];

fn command(id: i32) -> Option<ControlCommand> {
    Some(match id {
        1 => ControlCommand::PlayPause,
        2 => ControlCommand::Next,
        3 => ControlCommand::Previous,
        4 => ControlCommand::VolumeBy(5),
        5 => ControlCommand::VolumeBy(-5),
        6 => ControlCommand::ToggleSaved,
        _ => return None,
    })
}

/// Starts listening, with the shortcuts on or off.
pub fn install(commands: Arc<Mutex<Vec<ControlCommand>>>, waker: Waker, enabled: bool) {
    ENABLED.store(enabled, Ordering::SeqCst);
    #[cfg(windows)]
    {
        let _ = std::thread::Builder::new()
            .name("global-shortcuts".into())
            .spawn(move || imp::listen(&commands, &waker));
    }
    #[cfg(not(windows))]
    let _ = (commands, waker);
}

/// Turns the shortcuts on or off while the app runs.
pub fn set_enabled(enabled: bool) {
    if ENABLED.swap(enabled, Ordering::SeqCst) != enabled {
        #[cfg(windows)]
        imp::wake(THREAD.load(Ordering::SeqCst));
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_DOWN, VK_LEFT,
        VK_RIGHT, VK_SPACE, VK_UP,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY,
    };

    const KEYS: [(i32, u32, bool); 6] = [
        (1, VK_SPACE as u32, false),
        (2, VK_RIGHT as u32, false),
        (3, VK_LEFT as u32, false),
        (4, VK_UP as u32, true),
        (5, VK_DOWN as u32, true),
        (6, b'L' as u32, false),
    ];

    pub(super) fn wake(thread: u32) {
        if thread != 0 {
            // SAFETY: posting to a thread id is harmless if it has gone.
            unsafe { PostThreadMessageW(thread, WM_APP, 0, 0) };
        }
    }

    fn register(on: bool, registered: &mut bool) {
        if on == *registered {
            return;
        }
        for (id, key, repeats) in KEYS {
            // SAFETY: the hot keys belong to this thread, with no window.
            unsafe {
                if on {
                    let modifiers = MOD_CONTROL | MOD_ALT | if repeats { 0 } else { MOD_NOREPEAT };
                    if RegisterHotKey(std::ptr::null_mut(), id, modifiers, key) == 0 {
                        log::info!("another app already uses global shortcut {id}");
                    }
                } else {
                    UnregisterHotKey(std::ptr::null_mut(), id);
                }
            }
        }
        *registered = on;
    }

    pub(super) fn listen(commands: &Arc<Mutex<Vec<ControlCommand>>>, waker: &Waker) {
        // SAFETY: plain Win32 message loop on this thread's own queue.
        unsafe {
            let mut message: MSG = std::mem::zeroed();
            PeekMessageW(&mut message, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
            THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
            let mut registered = false;
            register(ENABLED.load(Ordering::SeqCst), &mut registered);
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                match message.message {
                    WM_HOTKEY => {
                        if let Some(command) = command(message.wParam as i32)
                            && let Ok(mut queue) = commands.lock()
                        {
                            queue.push(command);
                            waker.wake();
                        }
                    }
                    WM_APP => register(ENABLED.load(Ordering::SeqCst), &mut registered),
                    _ => {}
                }
            }
        }
    }
}
