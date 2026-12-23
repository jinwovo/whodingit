//! Hears sounds and works out which app made them.
//!
//! Windows keeps a level meter for every output device and for every app that plays through it.
//! Reading one device meter costs almost nothing, so that is all this does while the PC is quiet.
//! Only when a device makes noise are the per-app meters read.

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::core::{Interface, Result};
use windows::Win32::Foundation::S_OK;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eRender, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_LWIN, VK_MBUTTON, VK_MENU, VK_RBUTTON,
    VK_RETURN, VK_RWIN, VK_SNAPSHOT,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

use crate::app::{News, Post};
use crate::case::{Case, Icon, Kind, Remedy, Verdict};
use crate::eyes::LAST_DIALOG;
use crate::suspects::{now, Lineup, Suspect};
use crate::{plugs, toast};

/// How often to look at the meters: while it is quiet, and while something plays.
const TICK: Duration = Duration::from_millis(50);
const FAST_TICK: Duration = Duration::from_millis(30);
/// About -60 dB. Quieter than that is silence.
const LOUD: f32 = 0.001;
/// This much silence separates two sounds.
const QUIET_MS: u64 = 700;
/// Whatever plays longer than this is music, a video or a call. Those have pauses, so they only
/// end after a longer silence. Otherwise every pause in a podcast would look like a new sound.
const MEDIA_MS: u64 = 4000;
const MEDIA_QUIET_MS: u64 = 12_000;
/// Media that moves to other speakers is silent on the old ones for at least this long.
const MOVED_MS: u64 = 100;
/// Sounds that start this close together are compared before anyone is blamed.
const GROUP_MS: u64 = 90;
/// A stream opened this recently was opened for the sound we just heard.
const FRESH_MS: u64 = 1500;
/// How often to note which streams are open while it is quiet.
const CENSUS_MS: u64 = 2000;
/// A stream that was not there for this long is gone.
const GONE_MS: u64 = 15_000;
/// How often to look for new speakers, and how long after a device was connected.
const DEVICES_MS: u64 = 5000;
const NEW_DEVICE_MS: u64 = 300;
/// How long to wait for the notification that belongs to a system sound.
const TOAST_MS: u64 = 600;

/// When a click or a window-switching key was last down. The focus watcher uses it to tell your
/// own window switches from someone else's.
pub static LAST_NAV: AtomicU64 = AtomicU64::new(0);
/// The same for Ctrl, which starts many shortcuts but is also down all the time for copy and paste.
pub static LAST_CTRL: AtomicU64 = AtomicU64::new(0);

/// These and Ctrl are the only keys whodingit ever looks at: the ones that switch windows.
/// Letters, digits and symbols are none of its business.
const NAV_KEYS: [VIRTUAL_KEY; 9] =
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON, VK_MENU, VK_LWIN, VK_RWIN, VK_RETURN, VK_ESCAPE, VK_SNAPSHOT];

/// Programs that listen to everything the PC plays, so their meter moves with everyone else's.
const RECORDERS: [&str; 12] = [
    "remoting_desktop.exe",
    "obs64.exe",
    "obs32.exe",
    "parsecd.exe",
    "sunshine.exe",
    "rustdesk.exe",
    "anydesk.exe",
    "teamviewer.exe",
    "audiorelay.exe",
    "nvcontainer.exe",
    "gamebarftserver.exe",
    "audiodg.exe",
];

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub key: u64,
    pub pid: u32,
    pub system: bool,
    pub active: bool,
    pub peak: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heard {
    Started { pid: u32, system: bool, at: u64 },
    Stopped { pid: u32, lasted: u64 },
}

struct Track {
    pid: u32,
    system: bool,
    open_since: Option<u64>,
    loud_since: Option<u64>,
    last_loud: u64,
    last_seen: u64,
    fresh: bool,
    blamed: bool,
}

impl Track {
    fn is_media(&self) -> bool {
        self.loud_since.is_some_and(|since| self.last_loud - since >= MEDIA_MS)
    }
}

/// Decides who started making noise from a stream of meter readings. No Windows calls in here.
#[derive(Default)]
pub struct Ear {
    tracks: HashMap<u64, Track>,
    group: Option<(u64, Vec<u64>)>,
}

impl Ear {
    pub fn tick(&mut self, t: u64, samples: &[Sample], recorder: impl Fn(u32) -> bool) -> Vec<Heard> {
        for s in samples {
            // Music that moves to the headphones you just plugged in is not a new sound.
            let moved = self
                .tracks
                .iter()
                .find(|(key, k)| {
                    **key != s.key && k.pid == s.pid && !s.system && k.is_media() && t - k.last_loud >= MOVED_MS
                })
                .and_then(|(_, k)| k.loud_since);
            let track = self.tracks.entry(s.key).or_insert(Track {
                pid: s.pid,
                system: s.system,
                open_since: None,
                loud_since: None,
                last_loud: 0,
                last_seen: t,
                fresh: false,
                blamed: false,
            });
            track.last_seen = t;
            let open_for = track.open_since.map_or(0, |o| t - o);
            track.open_since = s.active.then(|| track.open_since.unwrap_or(t));
            if s.peak >= LOUD {
                if track.loud_since.is_none() {
                    track.loud_since = moved.or(Some(t));
                    track.fresh = open_for < FRESH_MS;
                    if moved.is_none() {
                        self.group.get_or_insert((t, vec![])).1.push(s.key);
                    }
                }
                track.last_loud = t;
            }
        }

        let mut out = vec![];
        if self.group.as_ref().is_some_and(|g| t - g.0 >= GROUP_MS) {
            let (at, keys) = self.group.take().unwrap();
            for key in self.blame(&keys, recorder) {
                let track = self.tracks.get_mut(&key).unwrap();
                track.blamed = true;
                out.push(Heard::Started { pid: track.pid, system: track.system, at });
            }
        }
        for track in self.tracks.values_mut() {
            let patience = if track.is_media() { MEDIA_QUIET_MS } else { QUIET_MS };
            if let Some(since) = track.loud_since.filter(|_| t - track.last_loud >= patience) {
                if track.blamed {
                    out.push(Heard::Stopped {
                        pid: track.pid,
                        lasted: track.last_loud - since + FAST_TICK.as_millis() as u64,
                    });
                }
                track.loud_since = None;
                track.blamed = false;
            }
        }
        self.tracks.retain(|_, k| k.loud_since.is_some() || t - k.last_seen < GONE_MS);
        out
    }

    /// Several meters moved at once. A stream that was just opened did it. One that has been open
    /// all along is more likely a recorder that heard the same thing.
    fn blame(&self, keys: &[u64], recorder: impl Fn(u32) -> bool) -> Vec<u64> {
        let honest: Vec<u64> = keys.iter().copied().filter(|k| !recorder(self.tracks[k].pid)).collect();
        let fresh: Vec<u64> = honest.iter().copied().filter(|k| self.tracks[k].fresh).collect();
        if fresh.is_empty() {
            honest
        } else {
            fresh
        }
    }
}

struct Speaker {
    id: String,
    meter: IAudioMeterInformation,
    sessions: IAudioSessionManager2,
}

impl Speaker {
    /// The output devices that are in use. Opening one is slow, so known ones are kept. One that
    /// does not work is left out, so the others are still heard.
    unsafe fn all(devices: &IMMDeviceEnumerator, mut known: Vec<Speaker>) -> Result<Vec<Speaker>> {
        unsafe {
            let list = devices.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            let mut open = |i| -> Result<Speaker> {
                let d = list.Item(i)?;
                let raw = d.GetId()?;
                let id = raw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(raw.0.cast()));
                match known.iter().position(|s| s.id == id) {
                    Some(i) => Ok(known.swap_remove(i)),
                    None => Ok(Speaker {
                        id,
                        meter: d.Activate(CLSCTX_ALL, None)?,
                        sessions: d.Activate(CLSCTX_ALL, None)?,
                    }),
                }
            };
            Ok((0..list.GetCount()?).filter_map(|i| open(i).ok()).collect())
        }
    }

    /// Reads the meter of every app that plays through this speaker.
    unsafe fn sample(&self, out: &mut Vec<Sample>) -> Result<()> {
        unsafe {
            let list = self.sessions.GetSessionEnumerator()?;
            let read = |i| -> Result<Sample> {
                let c: IAudioSessionControl2 = list.GetSession(i)?.cast()?;
                let raw = c.GetSessionInstanceIdentifier()?;
                let mut h = DefaultHasher::new();
                raw.as_wide().hash(&mut h);
                CoTaskMemFree(Some(raw.0.cast()));
                let system = c.IsSystemSoundsSession() == S_OK;
                Ok(Sample {
                    key: h.finish(),
                    pid: if system { 0 } else { c.GetProcessId().unwrap_or(0) },
                    system,
                    active: c.GetState()? == AudioSessionStateActive,
                    peak: c.cast::<IAudioMeterInformation>()?.GetPeakValue()?,
                })
            };
            out.extend((0..list.GetCount()?).filter_map(|i| read(i).ok()));
        }
        Ok(())
    }
}

/// Starts listening on a thread of its own.
pub fn listen(post: Post) {
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        loop {
            // Only fails when the Windows audio service does. Start over when it is back.
            let _ = hear(&post);
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

unsafe fn hear(post: &Post) -> Result<()> {
    let devices: IMMDeviceEnumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? };
    let mut speakers = unsafe { Speaker::all(&devices, vec![])? };
    let mut ear = Ear::default();
    let mut alert: Option<Alert> = None;
    let mut toasts = toast::Queue::default();
    let (mut census, mut devices_checked) = (0, now());
    let mut samples = vec![];
    let (mut busy_until, mut ringing_until) = (0, 0);
    loop {
        std::thread::sleep(if now() < busy_until || alert.is_some() { FAST_TICK } else { TICK });
        let t = now();
        // Down now, or pressed since the last look.
        let pressed = |k: VIRTUAL_KEY| unsafe { GetAsyncKeyState(k.0 as i32) } != 0;
        if NAV_KEYS.map(pressed).contains(&true) {
            LAST_NAV.store(t, Ordering::Relaxed);
        }
        if pressed(VK_CONTROL) {
            LAST_CTRL.store(t, Ordering::Relaxed);
        }
        let new_device = plugs::LAST_CHANGE.load(Ordering::Relaxed) >= devices_checked;
        if t - devices_checked > if new_device { NEW_DEVICE_MS } else { DEVICES_MS } {
            devices_checked = t;
            speakers = unsafe { Speaker::all(&devices, speakers)? };
        }
        samples.clear();
        let take_census = t - census >= CENSUS_MS;
        // A speaker that can not be read is gone.
        speakers.retain(|s| {
            let Ok(peak) = (unsafe { s.meter.GetPeakValue() }) else { return false };
            let loud = peak >= LOUD;
            if loud {
                busy_until = t + QUIET_MS + 200;
                ringing_until = t + MEDIA_QUIET_MS + 200;
            }
            !(loud || take_census) || unsafe { s.sample(&mut samples) }.is_ok()
        });
        if take_census {
            census = t;
        }
        if samples.is_empty() && t > ringing_until && alert.is_none() {
            continue;
        }
        let recorder =
            |pid: u32| Suspect::of(pid).is_some_and(|s| RECORDERS.contains(&s.exe.to_ascii_lowercase().as_str()));
        for heard in ear.tick(t, &samples, recorder) {
            match heard {
                Heard::Started { system: true, at, .. } => alert = Some(Alert::new(at)),
                Heard::Started { pid, .. } => {
                    if let Some(case) = played_by(pid) {
                        post.send(News::Case(Box::new(case)));
                    }
                }
                Heard::Stopped { pid, lasted } => {
                    post.send(News::Lasted { pid, lasted: Duration::from_millis(lasted) })
                }
            }
        }
        if let Some(a) = &mut alert {
            if let Some(case) = a.solve(t, &mut toasts) {
                post.send(News::Case(Box::new(case)));
                alert = None;
            }
        }
    }
}

fn played_by(pid: u32) -> Option<Case> {
    if pid == std::process::id() {
        return None;
    }
    // Windows does not let us look into some programs, but it still tells us their file name.
    let from_list = || {
        let mut all = Lineup::default();
        all.refresh();
        all.find(pid)
    };
    let Some(s) = Suspect::of(pid).or_else(from_list) else { return Some(Case::unnamed(Kind::Sound)) };
    let mut case = Case::new(Kind::Sound, Verdict::Caught, s.name(), s.exe.clone());
    case.pid = pid;
    case.what = "Played a sound".into();
    case.remedy = Some(Remedy::Mixer);
    case.icon = s.path.clone().map_or(Icon::Unknown, Icon::File);
    case.path = s.path;
    Some(case)
}

/// Windows played one of its own sounds for someone. Find out for whom.
struct Alert {
    at: u64,
    when: SystemTime,
    next_look: u64,
    in_front: Option<Suspect>,
}

impl Alert {
    fn new(at: u64) -> Alert {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
        Alert { at, when: SystemTime::now(), next_look: 0, in_front: Suspect::of(pid) }
    }

    fn solve(&mut self, t: u64, toasts: &mut toast::Queue) -> Option<Case> {
        if t < self.next_look {
            return None;
        }
        self.next_look = t + 150;
        let unix_ms = self.when.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64;
        if let Some((toast, certain)) = toasts.who_rang(unix_ms) {
            let verdict = if certain { Verdict::Caught } else { Verdict::Suspect };
            let mut case = Case::new(Kind::Sound, verdict, toast.app, "notification");
            case.when = self.when;
            case.what = "Sent a notification".into();
            case.icon = Icon::App(toast.app_id);
            case.remedy = Some(Remedy::Notifications);
            return Some(case);
        }
        if let Some(plug) = plugs::around(self.at) {
            let mut case = Case::new(Kind::Sound, Verdict::Suspect, plug.name, "device");
            case.when = self.when;
            case.what = if plug.connected { "Was just connected" } else { "Was just disconnected" }.into();
            case.icon = Icon::Glyph('\u{E88E}');
            case.remedy = Some(Remedy::Devices);
            return Some(case);
        }
        if t - self.at < TOAST_MS {
            return None;
        }
        // No notification, so it was a plain alert sound. A dialog that opened at the same moment
        // is the best lead. Without one, it is usually the app you were in.
        let dialog = LAST_DIALOG.lock().unwrap().clone().filter(|(at, _)| at.abs_diff(self.at) < 500);
        let what = if dialog.is_some() {
            "Opened a dialog as the alert sound played"
        } else {
            "Was in front when the alert sound played"
        };
        let Some(s) = dialog.map(|d| d.1).or(self.in_front.take()) else {
            let mut case = Case::new(Kind::Sound, Verdict::Suspect, "Windows", "windows");
            case.when = self.when;
            case.what = "Played an alert sound with no app in front".into();
            return Some(case);
        };
        let mut case = Case::new(Kind::Sound, Verdict::Suspect, s.name(), s.exe.clone());
        case.when = self.when;
        case.pid = s.pid;
        case.what = what.into();
        case.icon = s.path.clone().map_or(Icon::Unknown, Icon::File);
        case.path = s.path;
        Some(case)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: u32 = 10;
    const RECORDER: u32 = 99;

    fn s(pid: u32, active: bool, peak: f32) -> Sample {
        Sample { key: pid as u64, pid, system: false, active, peak }
    }

    /// Feeds one set of readings every 30 ms and collects what was heard.
    fn play(steps: &[(u64, Vec<Sample>)]) -> Vec<Heard> {
        let mut ear = Ear::default();
        let mut out = vec![];
        let mut t = 1000;
        for (ms, samples) in steps {
            for _ in 0..ms / 30 {
                out.extend(ear.tick(t, samples, |pid| pid == RECORDER));
                t += 30;
            }
        }
        out
    }

    fn started(h: &[Heard]) -> Vec<u32> {
        h.iter().filter_map(|h| if let Heard::Started { pid, .. } = h { Some(*pid) } else { None }).collect()
    }

    #[test]
    fn a_ding_is_heard_once_and_timed() {
        let h = play(&[(3000, vec![]), (390, vec![s(APP, true, 0.2)]), (1500, vec![s(APP, false, 0.0)])]);
        assert_eq!(started(&h), [APP]);
        assert!(matches!(h[1], Heard::Stopped { pid: APP, lasted: 360..=420 }), "{h:?}");
    }

    #[test]
    fn two_dings_apart_are_two_events() {
        let ding = || (210, vec![s(APP, true, 0.2)]);
        let rest = || (1200, vec![s(APP, false, 0.0)]);
        assert_eq!(started(&play(&[ding(), rest(), ding(), rest()])), [APP, APP]);
    }

    #[test]
    fn a_short_gap_does_not_split_a_sound() {
        let on = || (300, vec![s(APP, true, 0.2)]);
        assert_eq!(started(&play(&[on(), (300, vec![s(APP, true, 0.0)]), on()])), [APP]);
    }

    #[test]
    fn a_known_recorder_is_never_blamed() {
        let idle = vec![s(RECORDER, true, 0.0)];
        let ding = vec![s(RECORDER, true, 0.2), s(APP, true, 0.2)];
        assert_eq!(started(&play(&[(3000, idle), (300, ding)])), [APP]);
    }

    #[test]
    fn an_unknown_recorder_loses_to_the_stream_that_just_opened() {
        const SNEAKY: u32 = 50;
        let idle = vec![s(SNEAKY, true, 0.0)];
        let ding = vec![s(SNEAKY, true, 0.2), s(APP, true, 0.2)];
        assert_eq!(started(&play(&[(3000, idle), (300, ding)])), [APP]);
    }

    #[test]
    fn a_ding_over_music_is_still_heard() {
        const MUSIC: u32 = 20;
        let music = || vec![s(MUSIC, true, 0.4)];
        let both = vec![s(MUSIC, true, 0.4), s(APP, true, 0.2)];
        assert_eq!(started(&play(&[(3000, music()), (300, both), (600, music())])), [MUSIC, APP]);
    }

    #[test]
    fn a_podcast_with_pauses_is_one_event_and_a_ding_over_it_stands_out() {
        const PODCAST: u32 = 20;
        let talk = || (6000, vec![s(PODCAST, true, 0.3)]);
        let pause = || (2400, vec![s(PODCAST, true, 0.0)]);
        let ding = (300, vec![s(PODCAST, true, 0.3), s(APP, true, 0.2)]);
        assert_eq!(started(&play(&[talk(), pause(), talk(), ding, talk(), pause(), talk()])), [PODCAST, APP]);
    }

    #[test]
    fn music_that_starts_again_much_later_is_new() {
        let song = || (6000, vec![s(APP, true, 0.3)]);
        assert_eq!(started(&play(&[song(), (15_000, vec![s(APP, false, 0.0)]), song()])), [APP, APP]);
    }

    #[test]
    fn music_that_moves_to_the_headphones_is_not_new() {
        let on = |speaker: u64| vec![Sample { key: speaker, ..s(APP, true, 0.3) }];
        assert_eq!(started(&play(&[(6000, on(1)), (600, vec![]), (6000, on(2)), (600, vec![]), (900, on(1))])), [APP]);
        // Unlike a second sound that the same app plays over its music.
        let both = vec![on(1)[0], on(2)[0]];
        assert_eq!(started(&play(&[(6000, on(1)), (600, both), (900, on(1))])), [APP, APP]);
    }

    #[test]
    fn streams_that_are_gone_are_forgotten() {
        let mut ear = Ear::default();
        for i in 0..1000 {
            ear.tick(1000 + i * 1000, &[Sample { key: i, ..s(APP, true, 0.2) }], |_| false);
        }
        assert!(ear.tracks.len() < 30, "{}", ear.tracks.len());
    }

    #[test]
    fn whispers_below_the_threshold_are_silence() {
        assert_eq!(play(&[(600, vec![s(APP, true, 0.0004)])]), []);
    }
}
