//! Stages real incidents on your desktop and counts how often whodingit names the right process.
//! The numbers in the README come from here.
//!
//!     cargo test --release --test lineup -- --ignored --nocapture
//!
//! It takes about a minute. Black windows will flash up and a few test notifications will arrive.
//! Keep your hands off the mouse and keyboard while it runs.
#![cfg(windows)]

use std::io::{BufRead, BufReader};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use windows::core::PWSTR;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{CreateProcessW, CREATE_NEW_CONSOLE, PROCESS_INFORMATION, STARTUPINFOW};

const EXE: &str = env!("CARGO_BIN_EXE_whodingit");
const NO_WINDOW: u32 = 0x0800_0000;

/// A running `whodingit --watch` and the lines it prints.
struct Detective {
    process: Child,
    cases: Receiver<String>,
    wrong: Vec<String>,
}

impl Detective {
    fn on_duty() -> Detective {
        let mut process = Command::new(EXE).arg("--watch").stdout(Stdio::piped()).spawn().unwrap();
        let (tx, cases) = channel();
        let out = BufReader::new(process.stdout.take().unwrap());
        std::thread::spawn(move || out.lines().map_while(Result::ok).try_for_each(|l| tx.send(l)));
        std::thread::sleep(Duration::from_millis(1500));
        Detective { process, cases, wrong: vec![] }
    }

    /// Waits until a case of this kind mentions `clue`. Cases that blame someone else are kept.
    fn names(&mut self, kind: &str, clue: &str, patience: Duration) -> bool {
        let end = Instant::now() + patience;
        while let Ok(case) = self.cases.recv_timeout(end.saturating_duration_since(Instant::now())) {
            if case.contains(&format!("\"kind\":\"{kind}\"")) {
                if case.contains(clue) {
                    return true;
                }
                self.wrong.push(case);
            }
        }
        false
    }

    fn report(&self, what: &str, right: usize, times: usize) {
        println!("{what:<44} {right:>3} of {times:<3} named correctly, {} wrong", self.wrong.len());
        self.wrong.iter().for_each(|w| println!("    wrong: {w}"));
    }
}

impl Drop for Detective {
    fn drop(&mut self) {
        let _ = self.process.kill();
    }
}

/// Commits the same crime several times and counts how often the culprit is named.
fn stage(what: &str, kind: &str, times: usize, pause: u64, crime: impl Fn(usize) -> String) {
    let mut detective = Detective::on_duty();
    let mut right = 0;
    for i in 0..times {
        let clue = crime(i);
        right += detective.names(kind, &clue, Duration::from_millis(2500)) as usize;
        std::thread::sleep(Duration::from_millis(pause));
    }
    detective.report(what, right, times);
}

fn pid(id: u32) -> String {
    format!("\"pid\":{id},")
}

fn ran(command: &str) -> String {
    format!("\"ran\":\"{command}\"")
}

/// Starts a program in a console of its own, the way Explorer or an updater would.
fn console(command: &str) -> u32 {
    let mut line: Vec<u16> = command.encode_utf16().chain([0]).collect();
    let start = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
    let mut p = PROCESS_INFORMATION::default();
    unsafe {
        let line = Some(PWSTR(line.as_mut_ptr()));
        CreateProcessW(None, line, None, None, false, CREATE_NEW_CONSOLE, None, None, &start, &mut p).unwrap();
        let _ = (CloseHandle(p.hThread), CloseHandle(p.hProcess));
    }
    p.dwProcessId
}

/// Sounds and windows are watched independently, so both lists run at the same time.
#[test]
#[ignore = "makes noise and opens windows"]
fn sounds() {
    stage("App plays a short sound", "sound", 25, 850, |_| {
        pid(Command::new(EXE).args(["--perp", "ding", "0.004"]).spawn().unwrap().id())
    });
    notifications(5);
}

#[test]
#[ignore = "makes noise and opens windows"]
fn windows() {
    stage("Black window, quits at once", "flash", 15, 250, |_| pid(console("cmd.exe /c exit")));
    stage("Black window, open for a moment", "flash", 10, 250, |_| {
        pid(console("cmd.exe /c ping -n 1 -w 200 192.0.2.1 >nul"))
    });
    stage("Black window, classic console", "flash", 15, 250, |_| {
        console("conhost.exe cmd.exe /c ping -n 1 -w 1 192.0.2.1 >nul");
        ran("ping")
    });
    stage("The same, on screen for about 13 ms", "flash", 15, 250, |_| {
        console("conhost.exe cmd.exe /c exit");
        ran("cmd.exe")
    });
    // The way coding agents and editors run their tools and hooks.
    let hook = std::env::temp_dir().join("whodingit test hook.cmd");
    std::fs::write(&hook, "@exit").unwrap();
    let hook = hook.display();
    let commands = [
        (r#"cmd.exe /d /s /c "tasklist | findstr /I "Code.exe Cursor.exe"""#.into(), "tasklist"),
        (format!(r#"cmd.exe /d /s /c ""{hook}" --all""#), "whodingit test hook.cmd"),
        (r#"powershell.exe -NoProfile -Command "$ErrorActionPreference = 'Stop'; Get-Date""#.into(), "Get-Date"),
        (r"whoami.exe /user".into(), "whoami"),
        (r#"conhost.exe cmd.exe /q /c "chcp 65001 >nul & where cmd""#.into(), "where"),
    ];
    stage("What ran in the black window", "flash", 20, 250, |i| {
        let (command, name) = &commands[i % commands.len()];
        console(command);
        ran(name)
    });
    let _ = std::fs::remove_file(hook.to_string());
    stage("App takes the focus", "focus", 10, 900, |_| {
        pid(Command::new(EXE).args(["--perp", "focus", "350"]).spawn().unwrap().id())
    });
}

/// Two senders take turns, faster than Windows can play the sounds. Windows makes them queue, so
/// the last sound comes many seconds after its notification.
#[allow(clippy::zombie_processes)] // They clean up after themselves, long after the test is over.
fn notifications(times: usize) {
    const SENDERS: [(&str, &str); 2] = [
        ("{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}", "Windows PowerShell (x86)"),
        ("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}", "Windows PowerShell"),
    ];
    let script = |folder: &str| {
        format!(
            "[Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime]|Out-Null;
             $x=[Windows.Data.Xml.Dom.XmlDocument,Windows.Data.Xml.Dom,ContentType=WindowsRuntime]::new();
             $x.LoadXml('<toast><visual><binding template=\"ToastGeneric\"><text>whodingit test</text></binding></visual></toast>');
             $t=[Windows.UI.Notifications.ToastNotification]::new($x); $t.Group='whodingit';
             $id='{folder}\\WindowsPowerShell\\v1.0\\powershell.exe'; $m=[Windows.UI.Notifications.ToastNotificationManager];
             $m::CreateToastNotifier($id).Show($t); Start-Sleep 40; $m::History.RemoveGroup('whodingit',$id)"
        )
    };
    let mut detective = Detective::on_duty();
    for i in 0..times {
        Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", &script(SENDERS[i % 2].0)])
            .creation_flags(NO_WINDOW)
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(3000));
    }
    let right = (0..times)
        .filter(|i| detective.names("sound", &format!("\"app\":\"{}\"", SENDERS[i % 2].1), Duration::from_secs(9)))
        .count();
    detective.report("Notifications from two apps, in a burst", right, times);
}
