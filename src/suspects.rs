//! Turning a process id into something a person recognises.
//!
//! Console windows often belong to programs that are gone a few milliseconds later, so the
//! [`Lineup`] keeps details of every process it has seen recently, including dead ones.

use std::collections::HashMap;

use windows::core::{w, HSTRING, PCWSTR, PWSTR};
use windows::Wdk::System::Threading::{NtQueryInformationProcess, PROCESSINFOCLASS};
use windows::Win32::Foundation::{CloseHandle, ERROR_MORE_DATA, FILETIME, HANDLE, UNICODE_STRING};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, EnumServicesStatusExW, OpenSCManagerW, ENUM_SERVICE_STATUS_PROCESSW, SC_ENUM_PROCESS_INFO,
    SC_MANAGER_ENUMERATE_SERVICE, SERVICE_ACTIVE, SERVICE_WIN32,
};
use windows::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount64};
use windows::Win32::System::Threading::{
    GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHGFI_EXETYPE};

/// `ProcessCommandLineInformation`, available since Windows 8.1.
const COMMAND_LINE: PROCESSINFOCLASS = PROCESSINFOCLASS(60);
/// How long a finished process stays in the lineup.
const REMEMBER_MS: u64 = 120_000;

/// Milliseconds since boot. Every module uses this one clock.
pub fn now() -> u64 {
    unsafe { GetTickCount64() }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Suspect {
    pub pid: u32,
    pub parent: u32,
    pub exe: String,
    pub path: Option<String>,
    pub command: Option<String>,
    /// Start time in 100 ns ticks, 0 when unknown.
    pub started: u64,
}

impl Suspect {
    /// Looks at a running process.
    pub fn of(pid: u32) -> Option<Suspect> {
        let mut s = Suspect { pid, ..Default::default() };
        s.fill();
        s.path.as_ref()?;
        Some(s)
    }

    fn fill(&mut self) {
        unsafe {
            let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, self.pid) else { return };
            let mut buf = [0u16; 1024];
            let mut n = buf.len() as u32;
            if QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n).is_ok() {
                let path = String::from_utf16_lossy(&buf[..n as usize]);
                if self.exe.is_empty() {
                    self.exe = file_name(&path).to_string();
                }
                self.path = Some(path);
            }
            let mut t = [FILETIME::default(); 4];
            let [a, b, c, d] = &mut t;
            if GetProcessTimes(h, a, b, c, d).is_ok() {
                self.started = (t[0].dwHighDateTime as u64) << 32 | t[0].dwLowDateTime as u64;
            }
            self.command = command_line(h);
            let _ = CloseHandle(h);
        }
    }

    /// Milliseconds since it started.
    pub fn age_ms(&self) -> Option<u64> {
        let t = unsafe { GetSystemTimeAsFileTime() };
        let t = (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
        (self.started > 0).then(|| t.saturating_sub(self.started) / 10_000)
    }

    /// The name on the tin: the file description, or the file name when there is none.
    pub fn name(&self) -> String {
        let stem = stem(&self.exe);
        // Apps made with these often forget to put their own name there.
        let is_borrowed = |tin: &String| ["Bun", "Electron"].contains(&tin.as_str()) && !tin.eq_ignore_ascii_case(stem);
        self.path.as_deref().and_then(description).filter(|tin| !is_borrowed(tin)).unwrap_or_else(|| stem.to_string())
    }

    /// Whether it came with Windows.
    pub fn is_part_of_windows(&self) -> bool {
        let folder = format!("{}\\", std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into()));
        self.path.as_ref().and_then(|p| p.get(..folder.len())).is_some_and(|p| p.eq_ignore_ascii_case(&folder))
    }
}

unsafe fn command_line(h: HANDLE) -> Option<String> {
    let mut buf = vec![0u64; 1024];
    let mut need = 0u32;
    for _ in 0..2 {
        let size = (buf.len() * 8) as u32;
        let status = unsafe { NtQueryInformationProcess(h, COMMAND_LINE, buf.as_mut_ptr().cast(), size, &mut need) };
        if status.is_ok() {
            let s = unsafe { &*buf.as_ptr().cast::<UNICODE_STRING>() };
            if s.Buffer.is_null() || s.Length == 0 {
                return None;
            }
            let text = unsafe { std::slice::from_raw_parts(s.Buffer.0, s.Length as usize / 2) };
            return Some(String::from_utf16_lossy(text));
        }
        if need <= size {
            return None;
        }
        buf = vec![0u64; need as usize / 8 + 1];
    }
    None
}

pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

pub fn stem(exe: &str) -> &str {
    exe.strip_suffix(".exe").or_else(|| exe.strip_suffix(".EXE")).unwrap_or(exe)
}

/// Whether Windows opens a console window for this program when it starts.
pub fn is_for_console(path: &str) -> bool {
    let kind = unsafe { SHGetFileInfoW(&HSTRING::from(path), Default::default(), None, 0, SHGFI_EXETYPE) };
    // The upper half is the version of Windows that an app was made for. Console programs have none.
    kind >> 16 == 0
}

/// Reads the "File description" that Explorer shows in a file's properties.
pub fn description(path: &str) -> Option<String> {
    unsafe {
        let file = HSTRING::from(path);
        let size = GetFileVersionInfoSizeW(&file, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&file, None, size, data.as_mut_ptr().cast()).ok()?;
        let find = |key: PCWSTR| -> Option<(*const u16, u32)> {
            let (mut p, mut n) = (std::ptr::null_mut(), 0u32);
            (VerQueryValueW(data.as_ptr().cast(), key, &mut p, &mut n).as_bool() && n > 0 && !p.is_null())
                .then_some((p as *const u16, n))
        };
        let (lang, page) = match find(w!("\\VarFileInfo\\Translation")) {
            Some((p, n)) if n >= 4 => (*p, *p.add(1)),
            _ => (0x0409, 0x04b0),
        };
        for field in ["FileDescription", "ProductName"] {
            let key = HSTRING::from(format!("\\StringFileInfo\\{lang:04x}{page:04x}\\{field}"));
            if let Some((p, n)) = find(PCWSTR(key.as_ptr())) {
                let text = String::from_utf16_lossy(std::slice::from_raw_parts(p, n as usize));
                let text = text.trim_matches(['\0', ' ']).to_string();
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
        None
    }
}

pub struct Service {
    /// Such as "Schedule". The same in every language.
    pub key: String,
    /// Such as "Task Scheduler".
    pub name: String,
}

/// The service that runs in this process.
pub fn service_in(pid: u32) -> Option<Service> {
    unsafe {
        let scm = OpenSCManagerW(None, None, SC_MANAGER_ENUMERATE_SERVICE).ok()?;
        let mut buf = vec![0u64; 32 * 1024];
        let (mut need, mut count, mut resume) = (0u32, 0u32, 0u32);
        let mut found = None;
        loop {
            let bytes = std::slice::from_raw_parts_mut(buf.as_mut_ptr().cast::<u8>(), buf.len() * 8);
            let r = EnumServicesStatusExW(
                scm,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_ACTIVE,
                Some(bytes),
                &mut need,
                &mut count,
                Some(&mut resume),
                None,
            );
            let list = std::slice::from_raw_parts(buf.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(), count as usize);
            if let Some(s) = list.iter().find(|s| s.ServiceStatusProcess.dwProcessId == pid) {
                let text = |p: PWSTR| p.to_string().unwrap_or_default();
                found = Some(Service { key: text(s.lpServiceName), name: text(s.lpDisplayName) });
                break;
            }
            match r {
                Err(e) if e.code() == ERROR_MORE_DATA.to_hresult() && count > 0 => continue,
                _ => break,
            }
        }
        let _ = CloseServiceHandle(scm);
        found
    }
}

struct Seen {
    who: Suspect,
    last: u64,
}

/// Every process seen in the last two minutes.
#[derive(Default)]
pub struct Lineup {
    seen: HashMap<u32, Seen>,
    /// When the last look was, 0 before the first one.
    refreshed: u64,
}

impl Lineup {
    /// Takes stock of what is running. New processes are looked at right away, because they may
    /// not be there for the next look.
    pub fn refresh(&mut self) {
        let (t, before) = (now(), self.refreshed);
        unsafe {
            let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return };
            let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut ok = Process32FirstW(snap, &mut e).is_ok();
            while ok {
                let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
                let exe = String::from_utf16_lossy(&e.szExeFile[..len]);
                let (pid, parent) = (e.th32ProcessID, e.th32ParentProcessID);
                match self.seen.get_mut(&pid) {
                    // Windows reuses process ids, so one that was gone in between is someone new.
                    Some(s) if s.last == before && s.who.exe == exe && s.who.parent == parent => s.last = t,
                    _ => {
                        let mut who = Suspect { pid, parent, exe, ..Default::default() };
                        if before > 0 {
                            who.fill();
                        }
                        self.seen.insert(pid, Seen { who, last: t });
                    }
                }
                ok = Process32NextW(snap, &mut e).is_ok();
            }
            let _ = CloseHandle(snap);
        }
        self.seen.retain(|_, s| t - s.last < REMEMBER_MS);
        self.refreshed = t;
    }

    pub fn find(&mut self, pid: u32) -> Option<Suspect> {
        let s = &mut self.seen.get_mut(&pid)?.who;
        if s.path.is_none() {
            s.fill();
        }
        Some(s.clone())
    }

    /// The program that `pid` started last.
    pub fn child_of(&mut self, pid: u32) -> Option<Suspect> {
        let child = self.seen.values().filter(|s| s.who.parent == pid).max_by_key(|s| s.who.started)?;
        Some(child.who.clone())
    }

    /// The most recently started process that has a child called `child`.
    pub fn newest_parent_of(&mut self, child: &str) -> Option<Suspect> {
        let pid = self
            .seen
            .values()
            .filter(|s| s.who.exe.eq_ignore_ascii_case(child))
            .max_by_key(|s| s.who.started)
            .map(|s| s.who.parent)?;
        self.find(pid)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_itself() {
        let me = Suspect::of(std::process::id()).expect("own process is visible");
        assert!(me.exe.ends_with(".exe"), "{me:?}");
        assert!(me.command.is_some_and(|c| !c.is_empty()));
        assert!(me.started > 0);
    }

    #[test]
    fn reads_file_descriptions() {
        let explorer = format!(r"{}\explorer.exe", std::env::var("SystemRoot").unwrap());
        assert!(!description(&explorer).unwrap().is_empty());
        assert_eq!(description(r"C:\no\such\file.exe"), None);
    }

    #[test]
    fn knows_console_programs() {
        let windows = std::env::var("SystemRoot").unwrap();
        assert!(is_for_console(&format!(r"{windows}\System32\cmd.exe")));
        assert!(!is_for_console(&format!(r"{windows}\explorer.exe")));
        let suspect = |path: String| Suspect { path: Some(path), ..Default::default() };
        assert!(suspect(format!(r"{}\System32\tasklist.exe", windows.to_uppercase())).is_part_of_windows());
        assert!(!suspect(format!("{windows}.old\\cmd.exe")).is_part_of_windows());
    }

    #[test]
    fn lineup_knows_parents() {
        let mut l = Lineup::default();
        l.refresh();
        let me = l.find(std::process::id()).unwrap();
        assert!(l.find(me.parent).is_some(), "parent of {me:?}");
    }

    #[test]
    fn file_names() {
        assert_eq!(file_name(r"C:\Program Files\App\app.exe"), "app.exe");
        assert_eq!(stem("app.exe"), "app");
        assert_eq!(stem("app"), "app");
    }
}
