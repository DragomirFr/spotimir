//! The alarm clock: at the chosen time, a playlist starts.
//!
//! A thread of its own watches the clock, so the alarm goes off while the
//! window is closed to the tray, as long as Spotimir is running and the
//! computer is awake.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::backend::Waker;
use crate::single_instance::ControlCommand;

/// The alarm as settings keep it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Alarm {
    pub on: bool,
    pub hour: u8,
    pub minute: u8,
    /// What plays: a `spotify:` playlist, album or artist URI.
    pub uri: Option<String>,
    /// Its name, as the settings page shows it.
    pub name: Option<String>,
}

impl Default for Alarm {
    fn default() -> Self {
        Self {
            on: false,
            hour: 7,
            minute: 30,
            uri: None,
            name: None,
        }
    }
}

static CURRENT: Mutex<Option<Alarm>> = Mutex::new(None);
/// The day the alarm last went off, as YYYYMMDD, so it rings once a day.
static RANG_ON: AtomicU32 = AtomicU32::new(0);

/// Starts watching the clock for `alarm`.
pub fn install(commands: Arc<Mutex<Vec<ControlCommand>>>, waker: Waker, alarm: &Alarm) {
    set(alarm);
    let _ = std::thread::Builder::new()
        .name("alarm".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(15));
                let now = jiff::Zoned::now();
                if let Some(uri) = due(&now)
                    && let Ok(mut queue) = commands.lock()
                {
                    queue.push(ControlCommand::SetVolume(60));
                    queue.push(ControlCommand::PlayUri(uri));
                    waker.wake();
                }
            }
        });
}

/// Takes a change made in settings.
pub fn set(alarm: &Alarm) {
    if let Ok(mut current) = CURRENT.lock() {
        // A time changed to one later today may ring today.
        if current.as_ref() != Some(alarm) {
            RANG_ON.store(0, Ordering::SeqCst);
        }
        *current = Some(alarm.clone());
    }
}

/// What to play if the alarm is due at `now` and has not rung today.
fn due(now: &jiff::Zoned) -> Option<String> {
    let alarm = CURRENT.lock().ok()?.clone()?;
    let uri = alarm.uri.filter(|_| alarm.on)?;
    let today = now.year() as u32 * 10_000 + now.month() as u32 * 100 + now.day() as u32;
    let minutes = |hour: u8, minute: u8| u32::from(hour) * 60 + u32::from(minute);
    let set = minutes(alarm.hour, alarm.minute);
    let now_minutes = minutes(now.hour() as u8, now.minute() as u8);
    // Within ten minutes of the time, so a computer that woke a little late
    // still rings.
    let ring = now_minutes >= set && now_minutes < set + 10;
    (ring && RANG_ON.swap(today, Ordering::SeqCst) != today).then_some(uri)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_rings_once_at_its_time() {
        set(&Alarm {
            on: true,
            hour: 7,
            minute: 30,
            uri: Some("spotify:playlist:wake".into()),
            name: None,
        });
        let at = |time: &str| -> jiff::Zoned { format!("2026-12-21T{time}[UTC]").parse().unwrap() };
        assert_eq!(due(&at("07:29:50")), None);
        assert_eq!(
            due(&at("07:30:05")).as_deref(),
            Some("spotify:playlist:wake")
        );
        assert_eq!(due(&at("07:30:20")), None);
        assert_eq!(due(&at("07:45:00")), None);
    }
}
