//! Finds the scheduled task behind a command line. Reads only, changes nothing.

use windows::core::{Interface, Result, BSTR, HSTRING};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows::Win32::System::TaskScheduler::{IExecAction, ITaskFolder, ITaskService, TaskScheduler, TASK_ENUM_HIDDEN};
use windows::Win32::System::Variant::VARIANT;

use crate::errand;
use crate::suspects::{file_name, stem};

#[derive(Debug, Clone, PartialEq)]
struct Task {
    /// Such as `\Contoso\Nightly backup`.
    path: String,
    program: String,
    arguments: String,
}

/// The path of the task that would run `command`, if there is one.
pub fn that_runs(command: &str) -> Option<String> {
    let all = unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        list().ok()?
    };
    find(&all, command).map(|t| t.path.clone())
}

/// A task that says `some.bat` runs `cmd.exe /c "some.bat"`, so that is worth a second look.
fn find<'a>(tasks: &'a [Task], command: &str) -> Option<&'a Task> {
    best_match(tasks, command).or_else(|| best_match(tasks, &errand::told_to_cmd(command)?))
}

unsafe fn list() -> Result<Vec<Task>> {
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_ALL)?;
        let none = VARIANT::default();
        service.Connect(&none, &none, &none, &none)?;
        let mut out = vec![];
        let mut folders = vec![service.GetFolder(&BSTR::from("\\"))?];
        while let Some(folder) = folders.pop() {
            // Folders this account may not read are skipped.
            let _ = read_folder(&folder, &mut out);
            if let Ok(inner) = folder.GetFolders(0) {
                for i in 1..=inner.Count()? {
                    folders.push(inner.get_Item(&VARIANT::from(i))?);
                }
            }
        }
        Ok(out)
    }
}

unsafe fn read_folder(folder: &ITaskFolder, out: &mut Vec<Task>) -> Result<()> {
    unsafe {
        let tasks = folder.GetTasks(TASK_ENUM_HIDDEN.0)?;
        for i in 1..=tasks.Count()? {
            let task = tasks.get_Item(&VARIANT::from(i))?;
            let actions = task.Definition()?.Actions()?;
            let mut n = 0;
            actions.Count(&mut n)?;
            for j in 1..=n {
                if let Ok(exec) = actions.get_Item(j)?.cast::<IExecAction>() {
                    let (mut program, mut arguments) = (BSTR::new(), BSTR::new());
                    exec.Path(&mut program)?;
                    exec.Arguments(&mut arguments)?;
                    out.push(Task {
                        path: task.Path()?.to_string(),
                        program: expand(&program.to_string()),
                        arguments: expand(&arguments.to_string()),
                    });
                }
            }
        }
        Ok(())
    }
}

/// Fills in `%ProgramFiles%` and the like, as the Task Scheduler does.
fn expand(text: &str) -> String {
    let mut buf = vec![0u16; 4096];
    let n = unsafe { ExpandEnvironmentStringsW(&HSTRING::from(text), Some(&mut buf)) } as usize;
    // The length includes the zero at the end. It is larger than the buffer if that was too small.
    if n == 0 || n > buf.len() {
        text.into()
    } else {
        String::from_utf16_lossy(&buf[..n - 1])
    }
}

/// The same program with the same arguments. If there are several, the one in the same folder.
fn best_match<'a>(tasks: &'a [Task], command: &str) -> Option<&'a Task> {
    let (program, arguments) = split(command);
    let (program, arguments) = (tidy(&program), tidy(&arguments));
    let task_program = |t: &Task| tidy(t.program.trim_matches('"'));
    tasks
        .iter()
        .filter(|t| stem(file_name(&task_program(t))) == stem(file_name(&program)))
        .filter(|t| tidy(&t.arguments) == arguments)
        .max_by_key(|t| task_program(t) == program)
}

fn tidy(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// Splits a command line into the program and the rest.
fn split(command: &str) -> (String, String) {
    let command = command.trim();
    let (program, rest) = match command.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
        None => command.split_once(' ').unwrap_or((command, "")),
    };
    (program.to_string(), rest.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(path: &str, program: &str, arguments: &str) -> Task {
        Task { path: path.into(), program: program.into(), arguments: arguments.into() }
    }

    #[test]
    fn matches_program_and_arguments() {
        let all = [
            task(r"\Other", "cmd.exe", "/c exit"),
            task(r"\Contoso\Backup", r#""C:\Windows\System32\cmd.exe""#, r"/c  C:\Tools\Backup.cmd"),
            task(r"\Notes", "notepad.exe", ""),
        ];
        let find = |c: &str| find(&all, c).map(|t| t.path.as_str());
        assert_eq!(find(r#""C:\WINDOWS\system32\cmd.exe" /c C:\Tools\backup.cmd"#), Some(r"\Contoso\Backup"));
        assert_eq!(find("CMD.EXE /c exit"), Some(r"\Other"));
        assert_eq!(find("notepad.exe"), Some(r"\Notes"));
        assert_eq!(find("cmd.exe /c something else"), None);
    }

    #[test]
    fn finds_batch_files() {
        let all = [
            task(r"\Fabrikam", r"C:\Fabrikam\run.bat", ""),
            task(r"\Contoso", r"C:\Contoso Tools\run.bat", ""),
            task(r"\Contoso full", r#""C:\Contoso Tools\run.bat""#, "--full now"),
            task(r"\Northwind", r"C:\Northwind\run.bat", ""),
        ];
        let find = |c: &str| find(&all, c).map(|t| t.path.as_str());
        assert_eq!(find(r#"C:\Windows\SYSTEM32\cmd.exe /c "C:\Fabrikam\run.bat""#), Some(r"\Fabrikam"));
        assert_eq!(find(r#"C:\Windows\SYSTEM32\cmd.exe /c ""C:\Contoso Tools\run.bat"""#), Some(r"\Contoso"));
        assert_eq!(find(r#"cmd.exe /c ""C:\Contoso Tools\run.bat" --full now""#), Some(r"\Contoso full"));
        assert_eq!(find(r#"cmd.exe /c "C:\Northwind\run.bat --other""#), None);
    }

    #[test]
    fn splits_quoted_programs() {
        assert_eq!(split(r#""C:\A B\x.exe" -a "b c""#), (r"C:\A B\x.exe".into(), r#"-a "b c""#.into()));
        assert_eq!(split("x.exe"), ("x.exe".into(), String::new()));
    }

    #[test]
    fn fills_in_variables() {
        let windows = std::env::var("SystemRoot").unwrap();
        assert_eq!(expand(r"%SystemRoot%\a.exe /x"), format!(r"{windows}\a.exe /x"));
        assert_eq!(expand("100% normal"), "100% normal");
        assert_eq!(expand(""), "");
    }

    #[test]
    fn can_read_the_real_task_list() {
        assert!(that_runs("surely-not-a-real-program.exe --at-all").is_none());
    }
}
