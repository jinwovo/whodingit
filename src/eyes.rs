//! Watches windows come and go: consoles that flash up and vanish, and apps that take the focus.
//!
//! Windows reports these events to any program that asks. Window titles and contents are never read.

use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use windows::core::w;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
    SetTimer, EVENT_OBJECT_CREATE, EVENT_OBJECT_DESTROY, EVENT_OBJECT_SHOW, EVENT_SYSTEM_DIALOGSTART,
    EVENT_SYSTEM_FOREGROUND, OBJID_WINDOW, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

use crate::app::{News, Post, TIMER_EYES};
use crate::case::{span, Case, Icon, Kind, Remedy, Verdict};
use crate::ears::{LAST_CTRL, LAST_NAV};
use crate::suspects::{file_name, now, service_in, Lineup, Suspect};
use crate::tasks;

/// A console that stays open longer than this did not flash. You can read its title yourself.
const FLASH_MS: u64 = 3000;
/// A terminal window and the program inside it are announced separately, this far apart at most.
const PAIR_MS: u64 = 1500;
/// How long a console window counts as new. Windows Terminal can take a while to start.
const NEWBORN_MS: u64 = 5000;
/// A window that comes to the front this soon after a click or Alt+Tab was your own doing.
const YOUR_DOING_MS: u64 = 1500;
/// The same for shortcuts with Ctrl. Their apps are running already, so they are quick.
const SHORTCUT_MS: u64 = 500;
/// An app you start yourself may need this long to show its window.
const STARTUP_MS: u64 = 10_000;
/// Its process, however, starts this soon after your click.
const LAUNCH_MS: u64 = 1000;

/// When a dialog last opened, and whose it was. The listener asks when Windows plays an alert sound.
pub static LAST_DIALOG: Mutex<Option<(u64, Suspect)>> = Mutex::new(None);

/// Parts of the Windows shell. Passing through them is how people switch windows.
const SHELL: [&str; 14] = [
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.UI.Core.CoreWindow",
    "XamlExplorerHostIslandWindow",
    "MultitaskingViewFrame",
    "ForegroundStaging",
    "TaskSwitcherWnd",
    "TaskSwitcherOverlayWnd",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
    "Shell_InputSwitchTopLevelWindow",
    "Progman",
    "WorkerW",
    "#32768",
];

thread_local!(static EYES: RefCell<Option<Eyes>> = const { RefCell::new(None) });

struct Eyes {
    post: Post,
    lineup: Lineup,
    consoles: Vec<Console>,
    /// Programs that announced a console before its window showed up.
    waiting: Vec<(u32, u64)>,
    /// Console windows created lately. Some are gone 13 ms later, before their next event arrives.
    newborn: Vec<Newborn>,
    front: Option<Front>,
    /// Who lost the focus last. Getting it back is not a crime.
    robbed: Option<u32>,
    /// A console that took the focus, and from whom. Only reported if it stays open, because one
    /// that vanishes is reported as a flash already.
    loiterer: Option<(HWND, String)>,
    shell_at: u64,
    /// The desktop, the Start menu or the like came to the front last.
    in_shell: bool,
}

struct Console {
    window: HWND,
    client: Option<u32>,
    shown: u64,
}

struct Newborn {
    window: HWND,
    class: String,
    owner: u32,
    at: u64,
}

struct Front {
    window: HWND,
    pid: u32,
}

/// Starts watching. Events arrive through the message loop of the calling thread.
pub fn open(post: Post) {
    let mut lineup = Lineup::default();
    lineup.refresh();
    EYES.set(Some(Eyes {
        post,
        lineup,
        consoles: vec![],
        waiting: vec![],
        newborn: vec![],
        front: Some(unsafe { GetForegroundWindow() })
            .filter(|w| !w.is_invalid())
            .map(|window| Front { window, pid: pid_of(window) }),
        robbed: None,
        loiterer: None,
        shell_at: 0,
        in_shell: false,
    }));
    for (first, last) in [
        (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
        (EVENT_SYSTEM_DIALOGSTART, EVENT_SYSTEM_DIALOGSTART),
        (EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW),
    ] {
        unsafe {
            SetWinEventHook(first, last, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS)
        };
    }
}

unsafe extern "system" fn on_event(
    _: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object != OBJID_WINDOW.0 || child != 0 || window.is_invalid() {
        return;
    }
    with(|eyes| eyes.event(event, window));
}

/// Checks on open consoles. Returns whether there is anything left to check.
pub fn tick() -> bool {
    with(|eyes| eyes.check_consoles()).unwrap_or(false)
}

fn with<R>(f: impl FnOnce(&mut Eyes) -> R) -> Option<R> {
    EYES.with(|e| e.try_borrow_mut().ok()?.as_mut().map(f))
}

fn class_of(window: HWND) -> String {
    let mut buf = [0u16; 96];
    let n = unsafe { GetClassNameW(window, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

fn pid_of(window: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

fn is_console_host(s: &Suspect) -> bool {
    ["conhost.exe", "openconsole.exe"].contains(&s.exe.to_ascii_lowercase().as_str())
}

fn is_explorer(s: &Suspect) -> bool {
    s.exe.eq_ignore_ascii_case("explorer.exe")
}

fn is_open(window: HWND) -> bool {
    unsafe { IsWindow(Some(window)).as_bool() && IsWindowVisible(window).as_bool() }
}

/// Windows on another virtual desktop are cloaked.
fn is_elsewhere(window: HWND) -> bool {
    let mut cloaked = 0u32;
    let _ = unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4) };
    cloaked != 0
}

/// What is known about an app that comes to the front. Times are in milliseconds.
#[derive(Clone, Copy, Debug)]
struct Entrance {
    /// Since your last click or window-switching key.
    nav: u64,
    /// Since the app started.
    age: u64,
    /// The app you were in started it.
    by_front_app: bool,
    /// Explorer started it.
    by_explorer: bool,
    /// You were in Explorer, on the desktop or in the Start menu.
    from_explorer: bool,
}

impl Entrance {
    /// Whether you opened it yourself a moment ago, and it took a while to load.
    fn is_invited(&self) -> bool {
        self.by_front_app && self.age < STARTUP_MS
            || self.nav < STARTUP_MS
                && (self.from_explorer
                    || self.by_explorer && self.age < self.nav + 500
                    // Store apps are started by a service. The time gives them away.
                    || self.age.abs_diff(self.nav) < LAUNCH_MS)
    }
}

impl Eyes {
    fn event(&mut self, event: u32, window: HWND) {
        match event {
            EVENT_SYSTEM_FOREGROUND => self.came_to_front(window),
            EVENT_SYSTEM_DIALOGSTART => {
                if let Some(s) = Suspect::of(pid_of(window)) {
                    *LAST_DIALOG.lock().unwrap() = Some((now(), s));
                }
            }
            EVENT_OBJECT_DESTROY => {
                if let Some(i) = self.consoles.iter().position(|c| c.window == window) {
                    let c = self.consoles.swap_remove(i);
                    self.console_closed(c);
                }
            }
            EVENT_OBJECT_CREATE | EVENT_OBJECT_SHOW => self.window_appeared(window, event == EVENT_OBJECT_SHOW),
            _ => {}
        }
    }

    fn window_appeared(&mut self, window: HWND, shown: bool) {
        let mut class = class_of(window);
        if class.is_empty() {
            // Gone already. If it was a console, it is remembered.
            class = self.newborn.iter().rev().find(|n| n.window == window).map_or(class, |n| n.class.clone());
        }
        match class.as_str() {
            // The classic console. The window belongs to its host at first, then to the program in it.
            "ConsoleWindowClass" => {
                self.remember(window, class);
                self.lineup.refresh();
                if shown {
                    let owner = self.newborn.iter().rev().find(|n| n.window == window).map(|n| n.owner);
                    self.console_shown(window, owner);
                }
            }
            // Windows Terminal. The visible window belongs to the terminal...
            "CASCADIA_HOSTING_WINDOW_CLASS" => {
                self.remember(window, class);
                self.lineup.refresh();
                if shown {
                    let t = now();
                    self.waiting.retain(|(_, at)| t - at < PAIR_MS);
                    let client = self.waiting.pop().map(|(pid, _)| pid);
                    self.console_shown(window, client);
                }
            }
            // ...and this invisible one names the program inside.
            "PseudoConsoleWindow" if !shown => {
                self.lineup.refresh();
                let (t, pid) = (now(), pid_of(window));
                match self.consoles.iter_mut().rev().find(|c| c.client.is_none() && t - c.shown < PAIR_MS) {
                    Some(c) => c.client = Some(pid),
                    None => self.waiting.push((pid, t)),
                }
            }
            // The first sign of a terminal starting up. The program inside is still held back at
            // this point, so this is the best moment to write down who is there.
            "OleMainThreadWndClass" | "IME" => {
                let host = Suspect::of(pid_of(window)).map(|s| s.exe.to_ascii_lowercase());
                if matches!(host.as_deref(), Some("windowsterminal.exe" | "openconsole.exe" | "conhost.exe")) {
                    self.lineup.refresh();
                }
            }
            _ => {}
        }
    }

    /// Notes who owns a console window, before anything that takes time.
    fn remember(&mut self, window: HWND, class: String) {
        let (at, owner) = (now(), pid_of(window));
        self.newborn.retain(|n| at - n.at < NEWBORN_MS);
        if owner != 0 {
            self.newborn.push(Newborn { window, class, owner, at });
        }
    }

    fn console_shown(&mut self, window: HWND, client: Option<u32>) {
        if self.consoles.iter().any(|c| c.window == window) {
            return;
        }
        self.consoles.push(Console { window, client, shown: now() });
        unsafe { SetTimer(Some(self.post.window()), TIMER_EYES, 100, None) };
    }

    fn check_consoles(&mut self) -> bool {
        let t = now();
        for c in std::mem::take(&mut self.consoles) {
            if !is_open(c.window) {
                self.console_closed(c);
            } else if t - c.shown <= FLASH_MS {
                self.consoles.push(c);
            } else if let Some((_, what)) = self.loiterer.take_if(|l| l.0 == c.window) {
                if let Some(client) = self.program_in(&c).or_else(|| self.lineup.find(pid_of(c.window))) {
                    let mut case = self.name_console(client, Duration::ZERO);
                    case.kind = Kind::Focus;
                    case.lasted = None;
                    case.what = what;
                    self.post.send(News::Case(case));
                }
            }
        }
        !self.consoles.is_empty()
    }

    fn console_closed(&mut self, c: Console) {
        let ms = now() - c.shown;
        if ms > FLASH_MS {
            return;
        }
        let lasted = Duration::from_millis(ms);
        let client = self.program_in(&c).or_else(|| {
            // Older Windows Terminal versions do not name the program. Its console host is the
            // newest one around.
            self.lineup.newest_parent_of("conhost.exe").filter(|s| s.age_ms().is_some_and(|a| a < FLASH_MS + ms))
        });
        let case = match client {
            Some(client) => self.name_console(client, lasted),
            None => Case::unnamed(Kind::Flash),
        };
        self.post.send(News::Case(case));
    }

    fn program_in(&mut self, c: &Console) -> Option<Suspect> {
        let owner = self.lineup.find(c.client?)?;
        if !is_console_host(&owner) {
            return Some(owner);
        }
        // `conhost.exe some.exe` starts the program itself. Otherwise the program came first.
        self.lineup.child_of(owner.pid).or_else(|| self.lineup.find(owner.parent))
    }

    /// A process, its parent, its parent's parent and so on.
    fn ancestry(&mut self, s: &Suspect) -> Vec<Suspect> {
        let mut chain = vec![s.clone()];
        while chain.len() < 8 {
            let last = chain.last().unwrap();
            // A parent that started later is a different process that got the same number.
            let Some(p) = self.lineup.find(last.parent).filter(|p| p.pid != 0 && p.started <= last.started) else {
                break;
            };
            chain.push(p);
        }
        chain
    }

    /// The program in the window is often just `cmd.exe`. The one to blame is whoever ran it.
    fn name_console(&mut self, client: Suspect, lasted: Duration) -> Case {
        let mut chain = self.ancestry(&client);
        // Explicit console hosts in between are furniture.
        let mut first = true;
        chain.retain(|s| std::mem::take(&mut first) || !is_console_host(s));
        let is_root = |s: &Suspect| {
            ["explorer.exe", "svchost.exe", "services.exe", "wininit.exe", "winlogon.exe"]
                .contains(&s.exe.to_ascii_lowercase().as_str())
        };
        let guilty = chain.iter().position(|s| !s.is_go_between() && !is_root(s)).unwrap_or(0);
        let boss = chain.get(guilty + 1).cloned();
        let who = chain.swap_remove(guilty);

        let script = who.is_go_between().then(|| who.command.as_deref().and_then(script_in)).flatten();
        let mut case = Case::new(Kind::Flash, Verdict::Caught, script.unwrap_or_else(|| who.name()), who.exe.clone());
        case.pid = client.pid;
        case.lasted = Some(lasted);
        case.what = if guilty == 0 {
            format!("Its window was open for {}", span(lasted))
        } else {
            format!("Ran {} for {}", client.exe, span(lasted))
        };
        case.icon = who.path.clone().map_or(Icon::Unknown, Icon::File);
        case.path = who.path.clone();
        if let Some(boss) = boss {
            let service = boss.exe.eq_ignore_ascii_case("svchost.exe").then(|| service_in(boss.pid)).flatten();
            if service.as_ref().is_some_and(|s| s.key.eq_ignore_ascii_case("Schedule")) {
                case.remedy = Some(Remedy::Tasks);
                if let Some(command) = who.command.clone() {
                    self.look_up_task(client.pid, command);
                }
            }
            case.started_by = Some(service.map_or_else(|| boss.name(), |s| s.name));
        }
        case
    }

    /// Reading all scheduled tasks takes a moment, so the task's name is added to the case later.
    fn look_up_task(&self, pid: u32, command: String) {
        let post = self.post.clone();
        std::thread::spawn(move || {
            if let Some(task) = tasks::that_runs(&command) {
                post.send(News::StartedBy { pid, text: format!("scheduled task {task}") });
            }
        });
    }

    fn came_to_front(&mut self, window: HWND) {
        let t = now();
        let class = class_of(window);
        if SHELL.contains(&class.as_str()) {
            self.shell_at = t;
            self.in_shell = true;
            return;
        }
        // Store apps live inside a frame that belongs to Windows. Look for the app inside it.
        let owner = if class == "ApplicationFrameWindow" {
            unsafe { FindWindowExW(Some(window), None, w!("Windows.UI.Core.CoreWindow"), None) }.unwrap_or(window)
        } else {
            window
        };
        let pid = pid_of(owner);
        if pid == 0 || pid == std::process::id() {
            return;
        }
        let in_shell = std::mem::take(&mut self.in_shell);
        let Some(before) = self.front.replace(Front { window, pid }) else { return };
        let is_return = self.robbed.take() == Some(pid);
        let since = |last: &AtomicU64| t.saturating_sub(last.load(Ordering::Relaxed));
        let (nav, ctrl) = (since(&LAST_NAV), since(&LAST_CTRL));
        let is_your_doing = nav < YOUR_DOING_MS || ctrl < SHORTCUT_MS || t - self.shell_at < YOUR_DOING_MS;
        if before.pid == pid || is_return || is_your_doing {
            return;
        }
        // When the front window closes, or you go to another desktop, the next one moves up by itself.
        if !is_open(before.window) || is_elsewhere(before.window) || unsafe { IsIconic(before.window) }.as_bool() {
            return;
        }
        self.lineup.refresh();
        let Some(thief) = self.lineup.find(pid) else { return };
        let victim = self.lineup.find(before.pid);
        // Some programs run as several processes, which hand the focus to each other.
        if victim.as_ref().is_some_and(|v| v.path.is_some() && v.path == thief.path) {
            return;
        }
        let entrance = Entrance {
            nav,
            age: thief.age_ms().unwrap_or(u64::MAX / 2),
            by_front_app: self.ancestry(&thief).iter().any(|a| a.pid == before.pid),
            by_explorer: self.lineup.find(thief.parent).is_some_and(|p| is_explorer(&p)),
            from_explorer: in_shell || victim.as_ref().is_some_and(is_explorer),
        };
        if entrance.is_invited() {
            return;
        }
        self.robbed = Some(before.pid);
        let victim = victim.map_or("another app".into(), |v| v.name());
        let what = if idle_ms() < 60_000 {
            format!("You were in {victim}")
        } else {
            format!("{victim} was in front, and you were away")
        };
        if matches!(class.as_str(), "ConsoleWindowClass" | "CASCADIA_HOSTING_WINDOW_CLASS")
            && self.newborn.iter().any(|n| n.window == window)
        {
            self.loiterer = Some((window, what));
            return;
        }
        let mut case = Case::new(Kind::Focus, Verdict::Caught, thief.name(), thief.exe.clone());
        case.pid = pid;
        case.what = what;
        case.icon = thief.path.clone().map_or(Icon::Unknown, Icon::File);
        case.path = thief.path;
        self.post.send(News::Case(case));
    }
}

/// Time since the last key press or mouse movement.
fn idle_ms() -> u64 {
    let mut i = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    unsafe {
        let _ = GetLastInputInfo(&mut i);
    }
    (now() as u32).wrapping_sub(i.dwTime) as u64
}

/// The script in a command line like `cmd.exe /c "C:\My Tools\backup.cmd" --all`.
fn script_in(command: &str) -> Option<String> {
    const ENDINGS: [&str; 9] = [".cmd", ".bat", ".ps1", ".vbs", ".js", ".mjs", ".py", ".pyw", ".sh"];
    let script = |word: &str| {
        let lower = word.to_ascii_lowercase();
        ENDINGS.iter().any(|e| lower.ends_with(e)).then(|| file_name(word).to_string())
    };
    // A quoted word can be a command line of its own.
    words(command).iter().find_map(|w| script(w).or_else(|| words(w).iter().find_map(|w| script(w))))
}

/// Splits at spaces, except inside quotes.
fn words(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quote = None;
    for c in line.chars() {
        match quote {
            Some(q) if q == c => quote = None,
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c.is_whitespace() || c == ';' => out.push(String::new()),
            _ => out.last_mut().unwrap().push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An app that has been running for an hour jumps in front of you while you are typing.
    const THIEF: Entrance =
        Entrance { nav: 4_000, age: 3_600_000, by_front_app: false, by_explorer: false, from_explorer: false };

    #[test]
    fn thieves_are_not_invited() {
        assert!(!THIEF.is_invited());
        // Started by a service or an updater while you were typing.
        assert!(!Entrance { age: 1_200, ..THIEF }.is_invited());
        // Explorer started it when you signed in.
        assert!(!Entrance { by_explorer: true, ..THIEF }.is_invited());
        // The app you are in started it, but long ago.
        assert!(!Entrance { by_front_app: true, ..THIEF }.is_invited());
        // You left Explorer open and went for a coffee.
        assert!(!Entrance { nav: 300_000, from_explorer: true, ..THIEF }.is_invited());
    }

    #[test]
    fn slow_apps_that_you_opened_are_invited() {
        // A Store app, started by a service right after your click.
        assert!(Entrance { nav: 4_000, age: 3_700, ..THIEF }.is_invited());
        // An app that runs already and opens the document you double-clicked.
        assert!(Entrance { nav: 3_000, from_explorer: true, ..THIEF }.is_invited());
        // The same, but it was opened from Explorer in the first place.
        assert!(
            Entrance { nav: 3_000, from_explorer: true, by_front_app: true, by_explorer: true, ..THIEF }.is_invited()
        );
        // The third icon of three that you double-clicked in a row.
        assert!(Entrance { nav: 6_000, age: 3_000, by_explorer: true, ..THIEF }.is_invited());
        // A link in the app you are in, which starts the browser.
        assert!(Entrance { nav: 9_000, age: 5_000, by_front_app: true, ..THIEF }.is_invited());
    }

    #[test]
    fn finds_the_script_behind_a_shell() {
        assert_eq!(script_in(r#"cmd.exe /c "C:\My Tools\backup.cmd" --all"#).as_deref(), Some("backup.cmd"));
        assert_eq!(script_in(r"powershell -File C:\x\Sync.PS1").as_deref(), Some("Sync.PS1"));
        assert_eq!(script_in(r"python.exe d:\jobs\nightly.py --fast").as_deref(), Some("nightly.py"));
        assert_eq!(script_in(r#"pwsh -Command "& 'C:\My Tools\tidy up.ps1' -Force""#).as_deref(), Some("tidy up.ps1"));
        assert_eq!(script_in(r#"cmd.exe /c "sync.bat --all""#).as_deref(), Some("sync.bat"));
        assert_eq!(script_in("cmd.exe /c exit"), None);
        assert_eq!(script_in("node.exe -e \"console.log(1)\""), None);
    }
}
