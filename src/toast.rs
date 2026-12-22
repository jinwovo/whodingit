//! Works out which app's notification made Windows play a sound.
//!
//! Only the app's name, its id and the time are read. The notification text is never touched.

use std::collections::HashMap;

use windows::core::Result;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::NotificationKinds;

/// Windows shows one notification at a time and lets the others wait. Each gets this long, so in a
/// burst the third sound comes many seconds after the third notification.
const TURN_MS: u64 = 7_050;
/// From the moment a notification arrives until it is on screen.
const SETUP_MS: u64 = 500;
/// How far these times may be off.
const SLACK_MS: u64 = 1_500;
/// A notification that made its sound this long ago can be forgotten.
const FORGET_MS: u64 = 300_000;

pub struct Toast {
    id: u32,
    /// Milliseconds since 1970.
    at: u64,
    pub app: String,
    /// The app's id, which also leads to its icon.
    pub app_id: String,
}

/// Remembers which notifications have made their sound already.
#[derive(Default)]
pub struct Queue {
    heard: HashMap<u32, u64>,
}

impl Queue {
    /// The notification behind a sound at `at` (milliseconds since 1970), and whether that is certain.
    pub fn who_rang(&mut self, at: u64) -> Option<(Toast, bool)> {
        let mut all = read().ok()?;
        all.sort_by_key(|t| t.at);
        let times: Vec<_> = all.iter().map(|t| (t.at, self.heard.get(&t.id).copied())).collect();
        let (i, certain) = whose_turn(at, &times)?;
        let toast = all.swap_remove(i);
        self.heard.insert(toast.id, at);
        self.heard.retain(|_, heard| at.saturating_sub(*heard) < FORGET_MS);
        Some((toast, certain))
    }
}

/// Replays the queue: `toasts` holds when each one arrived and, if known, when it was heard.
fn whose_turn(at: u64, toasts: &[(u64, Option<u64>)]) -> Option<(usize, bool)> {
    let mut free = 0;
    for (i, &(arrived, heard)) in toasts.iter().enumerate() {
        if arrived > at + 200 {
            break;
        }
        let shown = heard.unwrap_or((arrived + SETUP_MS).max(free));
        free = shown + TURN_MS;
        if heard.is_none() && shown + SLACK_MS >= at {
            // Ahead of its turn? Then the one before was dismissed early, or this was no notification.
            return Some((i, shown <= at + SLACK_MS));
        }
    }
    None
}

fn read() -> Result<Vec<Toast>> {
    let listener = UserNotificationListener::Current()?;
    if listener.GetAccessStatus()? != UserNotificationListenerAccessStatus::Allowed {
        return Ok(vec![]);
    }
    let mut out = vec![];
    for n in listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()? {
        let Ok(app) = n.AppInfo() else { continue };
        let (Ok(info), Ok(app_id)) = (app.DisplayInfo(), app.AppUserModelId()) else { continue };
        let name = info.DisplayName()?.to_string();
        if !name.is_empty() {
            out.push(Toast {
                id: n.Id()?,
                at: unix_ms(n.CreationTime()?.UniversalTime),
                app: name,
                app_id: app_id.to_string(),
            });
        }
    }
    Ok(out)
}

/// Windows counts in 100 ns steps from 1601.
fn unix_ms(ticks: i64) -> u64 {
    (ticks / 10_000 - 11_644_473_600_000).max(0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_time_to_unix_time() {
        assert_eq!(unix_ms(116_444_736_000_000_000), 0);
        assert_eq!(unix_ms(116_444_736_010_000_000), 1000);
    }

    #[test]
    fn one_notification_one_sound() {
        assert_eq!(whose_turn(100_650, &[(100_000, None)]), Some((0, true)));
    }

    #[test]
    fn old_silent_notifications_are_not_blamed() {
        assert_eq!(whose_turn(100_650, &[(40_000, None), (70_000, None)]), None);
        assert_eq!(whose_turn(100_650, &[(40_000, None), (100_000, None)]), Some((1, true)));
    }

    #[test]
    fn a_burst_is_heard_one_by_one() {
        // Measured on a real PC: four notifications 4.4 seconds apart, sounds 7 seconds apart.
        let arrived = [28_257, 32_613, 37_010, 41_414];
        let sounds = [28_907, 35_935, 43_019, 50_119];
        let mut toasts: Vec<(u64, Option<u64>)> = vec![];
        for (i, at) in sounds.into_iter().enumerate() {
            let known: Vec<_> = toasts.clone();
            toasts = arrived.iter().filter(|a| **a <= at).map(|a| (*a, None)).collect();
            for (t, k) in toasts.iter_mut().zip(known) {
                t.1 = k.1;
            }
            assert_eq!(whose_turn(at, &toasts), Some((i, true)), "sound {i}");
            toasts[i].1 = Some(at);
        }
    }

    #[test]
    fn a_beep_while_one_is_waiting_is_only_a_guess() {
        let toasts = [(1_000, Some(1_600)), (3_000, None)];
        assert_eq!(whose_turn(4_000, &toasts), Some((1, false)));
    }
}
