//! What a command line sets out to do, in a word or two: `git status`, `npx prettier`, `format.js`.
//!
//! Cards get shared, and command lines can hold passwords and paths. So a command line is never
//! repeated. Only the names of programs, scripts and packages come out of here, plus the subcommand
//! for tools that are known to have one. When in doubt, nothing does.

use crate::suspects::{file_name, Suspect};

/// Shells can run shells that run shells. This is deep enough for all of them.
const DEPTH: u32 = 12;

const SHELLS: [&str; 8] = ["cmd", "powershell", "pwsh", "bash", "sh", "zsh", "dash", "wsl"];
const RUNTIMES: [&str; 15] = [
    "node", "python", "python3", "pythonw", "py", "pyw", "ruby", "perl", "php", "java", "javaw", "wscript", "cscript",
    "mshta", "rundll32",
];
/// Their first plain word is a subcommand.
const TOOLS: [&str; 32] = [
    "git",
    "gh",
    "npm",
    "pnpm",
    "yarn",
    "bun",
    "deno",
    "uv",
    "pip",
    "pipx",
    "poetry",
    "cargo",
    "rustup",
    "dotnet",
    "go",
    "docker",
    "podman",
    "kubectl",
    "helm",
    "terraform",
    "az",
    "aws",
    "gcloud",
    "adb",
    "winget",
    "choco",
    "scoop",
    "reg",
    "sc",
    "net",
    "netsh",
    "wmic",
];
/// They fetch a package and run it.
const FETCHERS: [&str; 3] = ["npx", "bunx", "uvx"];
/// They only run another command.
const WRAPPERS: [&str; 14] = [
    "builtin", "call", "command", "env", "eval", "exec", "nice", "nohup", "start", "sudo", "time", "timeout", "winpty",
    "xargs",
];
/// Options of theirs that have no value.
#[rustfmt::skip]
const FLAGS: [&str; 33] = [
    "--", "-0", "-H", "-L", "-P", "-c", "-i", "-k", "-l", "-n", "-r", "-t", "-v", "-x", "--foreground",
    "--no-run-if-empty", "--null", "--preserve-status", "/abovenormal", "/b", "/belownormal", "/high", "/i", "/low",
    "/max", "/min", "/nobreak", "/normal", "/realtime", "/separate", "/shared", "/t", "/wait",
];
/// They set the stage for the command that matters.
#[rustfmt::skip]
const PLUMBING: [&str; 74] = [
    ".", ":", "[", "[[", "add-type", "alias", "break", "cat", "cd", "chcp", "chdir", "cls", "color", "complete",
    "continue", "declare", "echo", "enable", "endlocal", "exit", "export", "false", "goto", "hash", "iex",
    "import-module", "invoke-expression", "join-path", "jq", "let", "local", "mapfile", "mode", "param", "path",
    "pause", "pop-location", "popd", "printf", "prompt", "push-location", "pushd", "pwd", "read", "readarray",
    "readonly", "rem", "resolve-path", "return", "set", "set-executionpolicy", "set-location", "set-strictmode",
    "set-variable", "setlocal", "shift", "shopt", "sleep", "source", "split-path", "start-sleep", "test", "test-path",
    "throw", "title", "trap", "true", "type", "typeset", "ulimit", "umask", "unalias", "unset", "wait",
];
/// From here on, nobody knows which commands really ran.
const BRANCHES: [&str; 8] = ["if", "for", "foreach", "while", "until", "case", "switch", "function"];

/// These tools come as scripts, such as `npm.cmd`.
const SHIMS: [&str; 6] = ["npm", "npx", "pnpm", "yarn", "az", "gcloud"];

const PROGRAMS: [&str; 2] = [".exe", ".com"];
const SCRIPTS: [&str; 20] = [
    ".cmd", ".bat", ".ps1", ".vbs", ".wsf", ".hta", ".js", ".mjs", ".cjs", ".ts", ".mts", ".py", ".pyw", ".sh", ".rb",
    ".pl", ".php", ".jar", ".lua", ".dll",
];
/// Every other project has one of these, so the folder is worth a mention.
const COMMON: [&str; 9] = ["index", "main", "cli", "server", "app", "run", "start", "hook", "__main__"];
const BUILD_FOLDERS: [&str; 7] = ["dist", "build", "out", "lib", "src", "bin", "scripts"];

#[derive(Clone, Debug, PartialEq)]
pub enum Errand {
    /// A program, with its subcommand if it has one. Such as `git status`.
    Tool(String),
    /// Something that runs inside a shell or a runtime, such as `format.js`.
    Script(String),
    /// The same, but it came from npm. Such as `@playwright/mcp`.
    Package(String),
}

impl Errand {
    pub fn label(&self) -> &str {
        let (Errand::Tool(s) | Errand::Script(s) | Errand::Package(s)) = self;
        s
    }
}

/// What this process was started for, if its command line gives that away.
pub fn of(s: &Suspect) -> Option<Errand> {
    let command = s.command.as_deref()?;
    if name_of(&s.exe) == "cmd" {
        return shell(&told_to_cmd(command)?, Dialect::Cmd, DEPTH);
    }
    describe(&s.exe, &argv(arguments(&s.exe, command)), DEPTH)
}

/// The command that cmd.exe was started for.
pub fn told_to_cmd(command: &str) -> Option<String> {
    let args = arguments("cmd.exe", command);
    let program = command.strip_suffix(args)?.trim().trim_matches('"');
    (name_of(program) == "cmd").then(|| after_c(args)).flatten()
}

/// Programs that run something for someone else.
pub fn is_go_between(exe: &str) -> bool {
    let name = name_of(exe);
    is_known(&name) || WRAPPERS.contains(&name.as_str()) || ["conhost", "openconsole"].contains(&name.as_str())
}

/// Go-betweens whose own name says nothing at all.
pub fn is_blank(exe: &str) -> bool {
    let name = name_of(exe);
    is_go_between(exe) && !TOOLS.contains(&name.as_str())
}

fn is_known(name: &str) -> bool {
    SHELLS.contains(&name) || RUNTIMES.contains(&name) || TOOLS.contains(&name) || FETCHERS.contains(&name)
}

/// `C:\Program Files\nodejs\npm.cmd` is `npm`, but `start.cmd` is a script of someone's own.
fn name_of(program: &str) -> String {
    let file = file_name(program).to_ascii_lowercase();
    let bare = without_ending(&file);
    if has_ending(&file, &PROGRAMS) || SHIMS.contains(&bare) {
        bare.into()
    } else {
        file
    }
}

fn without_ending(file: &str) -> &str {
    file.rsplit_once('.').map_or(file, |(name, _)| name)
}

fn has_ending(path: &str, endings: &[&str]) -> bool {
    let path = path.to_ascii_lowercase();
    endings.iter().any(|e| path.ends_with(e))
}

/// Whether this can be the name of a file, and not a piece of code, an option or a variable.
fn is_name(s: &str) -> bool {
    s.contains(char::is_alphabetic)
        && s.len() <= 64
        && !s.starts_with('-')
        && !s.contains(|c: char| c.is_control() || "$%*?\"'`<>|=,;:!#&(){}[]".contains(c))
}

/// Whether this can be a subcommand, or a script in `package.json`.
fn is_plain(s: &str) -> bool {
    s.len() <= 24
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_:.".contains(c))
}

/// Names a program by what it is told to do. None if its own name is all there is to say.
fn describe(program: &str, args: &[String], depth: u32) -> Option<Errand> {
    let depth = depth.checked_sub(1)?;
    let name = name_of(program);
    let name = name.as_str();
    if let [only] = args {
        if only == "--version" || is_known(name) && only.eq_ignore_ascii_case("-v") {
            return is_name(name).then(|| Errand::Tool(format!("{name} --version")));
        }
    }
    match name {
        "cmd" => {
            let c = args.iter().position(|a| ["/c", "//c", "/k"].contains(&a.to_ascii_lowercase().as_str()))?;
            told(&args[c + 1..], Dialect::Cmd, depth)
        }
        "powershell" | "pwsh" => powershell(args, depth),
        "wsl" => wsl(args, depth),
        _ if SHELLS.contains(&name) => bash(args, depth),
        _ if RUNTIMES.contains(&name) => runtime(name, args, depth),
        _ if FETCHERS.contains(&name) => {
            let package = first_word(name, args).and_then(|(w, _)| package(w));
            Some(Errand::Tool(package.map_or(name.into(), |p| format!("{name} {p}"))))
        }
        _ if TOOLS.contains(&name) => Some(tool(name, args, depth)),
        _ => file(program, args, false, depth),
    }
}

/// A tool with its subcommand. Those that run scripts get to name the script as well.
fn tool(name: &str, args: &[String], depth: u32) -> Errand {
    let only = |more: &str| Errand::Tool(format!("{name}{more}"));
    let Some((first, rest)) = first_word(name, args) else { return only("") };
    if ["bun", "deno", "dotnet"].contains(&name) && has_ending(first, &SCRIPTS) {
        return file(first, rest, true, depth).unwrap_or(only(""));
    }
    if !is_plain(first) {
        return only("");
    }
    let one = only(&format!(" {first}"));
    let is_project_script = first == "run" && ["npm", "pnpm", "yarn", "bun"].contains(&name);
    let runs_a_program = ["run", "exec", "x", "dlx"].contains(&first)
        && ["uv", "deno", "pipx", "poetry"].contains(&name)
        || ["exec", "x", "dlx"].contains(&first) && ["npm", "pnpm", "yarn", "bun"].contains(&name);
    if !is_project_script && !runs_a_program {
        return one;
    }
    let Some((second, more)) = first_word(name, rest) else { return one };
    if has_ending(second, &SCRIPTS) {
        return file(second, more, true, depth).unwrap_or(one);
    }
    if runs_a_program && is_known(&name_of(second)) {
        return describe(second, more, depth).unwrap_or(one);
    }
    let second = if is_project_script { is_plain(second).then(|| second.to_string()) } else { package(second) };
    second.map_or(one, |s| only(&format!(" {first} {s}")))
}

/// The first word that is not an option, and what follows it. An unknown option ends the search:
/// the word after it could be its value, and that could be a password.
fn first_word<'a>(tool: &str, mut args: &'a [String]) -> Option<(&'a str, &'a [String])> {
    let is = |tools: &[&str]| tools.contains(&tool);
    loop {
        let (word, rest) = args.split_first()?;
        let has_value = match word.as_str() {
            "-C" | "--git-dir" | "--work-tree" | "--prefix" | "--workspace" | "--filter" | "--namespace"
            | "--context" | "--package" | "--from" | "--with" | "--python" | "--directory" | "--project"
            | "--env-file" => true,
            "-c" => is(&["git", "docker"]),
            "-n" => is(&["kubectl", "helm"]),
            "-p" => is(&["uv", "uvx", "npx", "bunx"]),
            "-s" => is(&["adb", "kubectl"]),
            "-w" => is(&["npm"]),
            _ => false,
        };
        let stands_alone = match word.as_str() {
            "--" | "-y" | "--yes" | "-q" | "--quiet" | "--silent" | "-g" | "--global" | "--script" | "-A" => true,
            "-s" => is(&["npm", "npx", "pnpm", "yarn"]),
            "-w" => is(&["pnpm"]),
            w => w.starts_with("--no-") || w.starts_with("--allow-") || w.starts_with('-') && w.contains('='),
        };
        args = match word.as_str() {
            _ if has_value => rest.get(1..)?,
            _ if stands_alone => rest,
            w if w.starts_with('-') => return None,
            w => return Some((w, rest)),
        };
    }
}

/// `@playwright/mcp@latest` is `@playwright/mcp`.
fn package(word: &str) -> Option<String> {
    let name = match word.char_indices().skip(1).find(|(_, c)| *c == '@') {
        Some((version, _)) => &word[..version],
        None => word,
    };
    let plain = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_alphabetic())
            && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    let is_package = match name.strip_prefix('@') {
        Some(scoped) => scoped.split_once('/').is_some_and(|(scope, name)| plain(scope) && plain(name)),
        None => plain(name),
    };
    is_package.then(|| name.to_string())
}

/// Names a file by itself, or by the package it came with.
fn file(path: &str, args: &[String], is_script: bool, depth: u32) -> Option<Errand> {
    if path.contains("://") {
        return None;
    }
    let mut folders = vec![];
    for part in path.split(['\\', '/']) {
        match part {
            "" | "." => {}
            ".." => drop(folders.pop()),
            part => folders.push(part),
        }
    }
    let file = folders.pop().filter(|f| is_name(f))?;
    if let Some(i) = folders.iter().rposition(|f| *f == "node_modules") {
        return match folders[i + 1..] {
            // `npm` is a script in a package too, but it only runs others.
            ["npm", ..] => describe(if file.starts_with("npx") { "npx" } else { "npm" }, args, depth),
            [tool @ ("pnpm" | "yarn"), ..] => describe(tool, args, depth),
            [] | [".bin", ..] => describe(without_ending(file), args, depth),
            [scope, name, ..] if scope.starts_with('@') => Some(Errand::Package(format!("{scope}/{name}"))),
            [name, ..] => Some(Errand::Package(name.into())),
        };
    }
    if !is_script && !has_ending(file, &SCRIPTS) {
        let is_program = has_ending(file, &PROGRAMS);
        return Some(Errand::Tool(if is_program { without_ending(file) } else { file }.into()));
    }
    if COMMON.contains(&without_ending(file)) {
        let at = folders.iter().rposition(|f| !BUILD_FOLDERS.contains(f));
        // Never the home folder, which is named after its owner.
        let is_home = |i: usize| i > 0 && ["users", "home"].contains(&folders[i - 1].to_ascii_lowercase().as_str());
        if let Some(folder) = at.filter(|&i| !is_home(i)).map(|i| folders[i]).filter(|f| is_name(f)) {
            return Some(Errand::Script(format!("{folder}/{file}")));
        }
    }
    Some(Errand::Script(file.into()))
}

/// The script that node, python and the like are given. Code on the command line has no name.
fn runtime(name: &str, args: &[String], depth: u32) -> Option<Errand> {
    let mut args = args;
    let mut is_sure = true;
    while let Some((word, rest)) = args.split_first() {
        args = rest;
        let word = word.as_str();
        // These four come with Windows, and their options start with a slash.
        if ["wscript", "cscript", "mshta", "rundll32"].contains(&name) {
            if word.starts_with(['/', '-']) {
                continue;
            }
            // `rundll32.exe some.dll,Entry`
            return file(word.split(',').next()?, rest, true, depth);
        }
        let Some(option) = word.strip_prefix('-') else {
            // After an unknown option, this could be its value.
            return (is_sure || has_ending(word, &SCRIPTS)).then(|| file(word, rest, true, depth))?;
        };
        if name.starts_with("py") && !option.starts_with('-') && !option.is_empty() {
            // Letters can stick together, as in `-um http.server`. `-V:3.14` picks a version.
            match option.find(['c', 'm', 'W', 'X']).filter(|_| !option.starts_with('V')).map(|i| option.split_at(i)) {
                Some((_, "m")) => return rest.first().filter(|m| is_name(m)).map(|m| Errand::Script(m.clone())),
                Some((_, "W" | "X")) => args = rest.get(1..)?,
                Some((_, o)) if o.starts_with(['c', 'm']) => return None,
                _ => {}
            }
            continue;
        }
        let is_code = match name {
            "perl" | "ruby" => !option.starts_with('-') && option.contains(['e', 'E']),
            "php" => ["r", "R", "B", "E"].contains(&option),
            _ => ["e", "p", "pe"].contains(&option) || option.starts_with("-eval") || option.starts_with("-print"),
        };
        if option.is_empty() || is_code {
            return None;
        }
        match word {
            "-r"
            | "--require"
            | "--import"
            | "--loader"
            | "--experimental-loader"
            | "--env-file"
            | "-C"
            | "--conditions"
            | "-I"
            | "-cp"
            | "-classpath" => args = rest.get(1..)?,
            _ => is_sure &= option.contains('='),
        }
    }
    None
}

fn bash(args: &[String], depth: u32) -> Option<Errand> {
    let mut args = args.iter();
    let mut told = false;
    while let Some(word) = args.next() {
        match word.as_str() {
            "--rcfile" | "--init-file" => drop(args.next()),
            w if w.starts_with("--") => {}
            w if w.starts_with(['-', '+']) => {
                // `bash -s` reads its commands from elsewhere. The words are for them.
                if w.contains('s') {
                    return None;
                }
                told |= w.contains('c');
                // `-euo pipefail`
                if w.ends_with(['o', 'O']) {
                    args.next();
                }
            }
            w if told => return shell(w, Dialect::Bash, depth),
            w => return file(w, &[], true, depth),
        }
    }
    None
}

fn wsl(args: &[String], depth: u32) -> Option<Errand> {
    let mut args = args;
    while let Some((word, rest)) = args.split_first() {
        args = match word.as_str() {
            "-d" | "--distribution" | "-u" | "--user" | "--cd" => rest.get(1..)?,
            "-e" | "--exec" | "--" => return told(rest, Dialect::Bash, depth),
            w if w.starts_with('-') => return None,
            _ => return told(args, Dialect::Bash, depth),
        };
    }
    None
}

fn powershell(args: &[String], depth: u32) -> Option<Errand> {
    let mut args = args;
    while let Some((word, rest)) = args.split_first() {
        let Some(option) = word.strip_prefix(['-', '/']).map(str::to_ascii_lowercase) else {
            return shell(&args.join(" "), Dialect::PowerShell, depth);
        };
        // Options may be cut short, as in `-c`, `-nop` or `-ExecutionPol`.
        let is = |full: &str| !option.is_empty() && full.starts_with(&option);
        if is("command") {
            return shell(&rest.join(" "), Dialect::PowerShell, depth);
        }
        if is("file") {
            return file(rest.first()?, &[], true, depth);
        }
        if is("encodedcommand") || option == "ec" {
            return None;
        }
        let is_flag = option.starts_with("no") || is("sta") || is("mta") || is("login") || is("interactive");
        args = if is_flag { rest } else { rest.get(1..)? };
    }
    None
}

/// Every shell has its own idea of quotes and of where a command ends.
#[derive(Clone, Copy, PartialEq)]
enum Dialect {
    Cmd,
    Bash,
    PowerShell,
}

#[derive(Clone, Default)]
struct Word {
    text: String,
    quoted: bool,
}

/// What a shell is told: a whole line in one piece, or a command word by word.
fn told(words: &[String], how: Dialect, depth: u32) -> Option<Errand> {
    if let [line] = words {
        return shell(line, how, depth);
    }
    let words: Vec<Word> = words.iter().map(|w| Word { text: w.clone(), quoted: false }).collect();
    command(&words, how, depth)
}

/// The first command in a line that does something worth naming.
fn shell(line: &str, how: Dialect, depth: u32) -> Option<Errand> {
    let is_branch = |c: &Vec<Word>| {
        let first = c.iter().find(|w| !comes_before(&w.text, how));
        first.is_some_and(|w| !w.quoted && BRANCHES.contains(&w.text.to_ascii_lowercase().as_str()))
    };
    commands(line, how).iter().take_while(|c| !is_branch(c)).find_map(|c| command(c, how, depth))
}

fn command(words: &[Word], how: Dialect, depth: u32) -> Option<Errand> {
    let depth = depth.checked_sub(1)?;
    let at = words.iter().position(|w| !comes_before(&w.text, how))?;
    let (program, args) = (&words[at], &words[at + 1..]);
    // `@echo off`
    let path = if how == Dialect::Cmd { program.text.trim_start_matches('@') } else { &program.text };
    if path.contains("://") {
        return None;
    }
    let name = name_of(path);
    let name = name.as_str();
    if WRAPPERS.contains(&name) {
        // `command -v node` only asks where node is.
        if name == "command" && args.first().is_some_and(|a| a.text.starts_with('-')) {
            return None;
        }
        if name == "eval" {
            let line: Vec<&str> = args.iter().map(|w| w.text.as_str()).collect();
            return shell(&line.join(" "), how, depth);
        }
        let mut told = after_options(args)?;
        if name == "start" {
            // `start "Title" /min some.exe`
            if told.len() > 1 && told[0].quoted {
                told = after_options(&told[1..])?;
            }
            // It opens folders, documents and web pages as well.
            if told[0].text.contains(['\\', '/', '.', ':']) && !is_executable(&told[0].text) {
                return None;
            }
        }
        return command(told, how, depth);
    }
    if PLUMBING.contains(&name) {
        return None;
    }
    // So does cmd.exe, and what documents are called is nobody's business.
    if how == Dialect::Cmd && file_name(path).contains('.') && !is_executable(path) {
        return None;
    }
    if how == Dialect::PowerShell {
        // PowerShell is full of values that look like commands, so this one has to look like one.
        let called = at > 0 && ["&", "."].contains(&words[at - 1].text.as_str());
        let letters = |s: &str| s.contains(char::is_alphabetic) && s.chars().all(|c| c.is_ascii_alphanumeric());
        let is_cmdlet = path.split_once('-').is_some_and(|(verb, noun)| letters(verb) && letters(noun));
        let is_plumbing = name.ends_with("-object")
            || ["convertfrom-", "convertto-", "out-", "write-"].iter().any(|verb| name.starts_with(verb));
        if program.quoted && !called || is_plumbing || !is_cmdlet && !is_known(name) && !is_executable(path) {
            return None;
        }
    }
    let args: Vec<String> = args.iter().map(|w| w.text.clone()).collect();
    describe(path, &args, depth).or_else(|| is_name(name).then(|| Errand::Tool(name.into())))
}

fn is_executable(path: &str) -> bool {
    has_ending(path, &PROGRAMS) || has_ending(path, &SCRIPTS)
}

/// What a wrapper runs, such as the `foo` in `timeout 10 foo`. An unknown option ends the search.
fn after_options(mut words: &[Word]) -> Option<&[Word]> {
    let is_number = |s: &str| {
        s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(|c| c.is_ascii_digit() || "smhd.".contains(c))
    };
    loop {
        let (word, rest) = words.split_first()?;
        let text = word.text.as_str();
        words = match text {
            "-I" | "-a" | "-d" | "-g" | "-u" | "/d" | "/D" => rest.get(1..)?,
            _ if FLAGS.contains(&text) || is_number(text.trim_start_matches(['-', 'n', 'P', 'L'])) => rest,
            _ if text.starts_with('/') && FLAGS.contains(&text.to_ascii_lowercase().as_str()) => rest,
            _ if text.starts_with("--") && text.contains('=') => rest,
            _ if text.starts_with('-') || text.starts_with('/') && text.len() < 4 => return None,
            _ => return Some(words),
        };
    }
}

/// `FOO=bar`, `$x =` and the like come before the command.
fn comes_before(word: &str, how: Dialect) -> bool {
    if how == Dialect::PowerShell {
        return word.starts_with(['$', '[']) && !word.contains(['/', '\\']) || ["=", "&", "."].contains(&word);
    }
    let is_assignment = word.split_once('=').is_some_and(|(name, _)| {
        let name = name.trim_end_matches('+');
        !name.starts_with(|c: char| c.is_ascii_digit()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    });
    is_assignment || ["{", "}", "!"].contains(&word)
}

/// A line, while it is taken apart.
#[derive(Default)]
struct Split {
    commands: Vec<Vec<Word>>,
    command: Vec<Word>,
    word: Option<Word>,
    /// The next word is a file, as in `> log.txt`.
    is_redirected: bool,
}

impl Split {
    fn text(&self) -> &str {
        self.word.as_ref().map_or("", |w| &w.text)
    }

    fn add(&mut self, s: &str) {
        self.word.get_or_insert_default().text.push_str(s);
    }

    fn end_word(&mut self) {
        if let Some(word) = self.word.take() {
            if !std::mem::take(&mut self.is_redirected) {
                self.command.push(word);
            }
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        self.is_redirected = false;
        self.commands.push(std::mem::take(&mut self.command));
    }
}

/// Splits a line into commands, and those into words. Comments, redirections and the results of
/// other commands drop out, so that nobody takes them for a command.
fn commands(line: &str, how: Dialect) -> Vec<Vec<Word>> {
    let (quotes, escape, breaks) = match how {
        Dialect::Cmd => ("\"", '^', "&|\n"),
        Dialect::Bash => ("\"'", '\\', "&|();\n"),
        Dialect::PowerShell => ("\"'", '`', "|(){};\n"),
    };
    let (is_cmd, is_bash, is_powershell) = (how == Dialect::Cmd, how == Dialect::Bash, how == Dialect::PowerShell);
    let line = line.replace("\r\n", "\n");
    let mut chars = line.chars().peekable();
    let mut split = Split::default();
    let mut quote = None;
    let mut blocks = 0;
    let mut has_input_below = false;
    while let Some(c) = chars.next() {
        let next = chars.peek().copied();
        // A backslash in front of a letter is more likely part of a Windows path.
        let is_escape = c == escape && quote != Some('\'') && !(c == '\\' && next.is_some_and(char::is_alphanumeric));
        match quote {
            _ if is_escape => {
                chars.next();
                // The line goes on below. And `^"` is still a quote for the program that gets it.
                if let Some(c) = next.filter(|c| *c != '\n' && !(is_cmd && "^\"".contains(*c))) {
                    split.add(c.encode_utf8(&mut [0; 4]));
                }
            }
            // `$(some command)` is a value.
            None | Some('"') if c == '(' && !is_cmd && split.text().ends_with('$') => {
                skip_parentheses(&mut chars);
                split.add("()");
            }
            Some(q) if q == c => quote = None,
            Some(_) => split.add(c.encode_utf8(&mut [0; 4])),
            None if quotes.contains(c) => {
                // `@'` starts a text of many lines.
                if is_powershell && split.text() == "@" {
                    break;
                }
                quote = Some(c);
                split.word.get_or_insert(Word { quoted: true, ..Default::default() });
            }
            None if c == '#' && !is_cmd && split.word.is_none() => while chars.next_if(|c| *c != '\n').is_some() {},
            None if c == '`' && is_bash => {
                chars.by_ref().find(|c| *c == '`');
                split.add("()");
            }
            None if "<>".contains(c) => {
                // `2> log.txt`
                if split.text().chars().all(|c| c.is_ascii_digit() || c == '*') {
                    split.word = None;
                }
                split.end_word();
                if is_bash && next == Some('(') {
                    chars.next();
                    skip_parentheses(&mut chars);
                    split.add("()");
                    continue;
                }
                let mut arrows = 1;
                while let Some(more) = chars.next_if(|c| "<>|&".contains(*c)) {
                    arrows += (c == '<' && more == '<') as u32;
                }
                has_input_below |= is_bash && arrows == 2;
                split.is_redirected = true;
            }
            // In cmd.exe, these are only special around whole commands.
            None if c == '(' && is_cmd && split.command.is_empty() && split.word.is_none() => {
                blocks += 1;
                split.end_command();
            }
            None if c == ')' && is_cmd && blocks > 0 => {
                blocks -= 1;
                split.end_command();
            }
            // A function. Nobody knows if it is ever called.
            None if c == '(' && is_bash && next == Some(')') => {
                split.word = None;
                split.command.clear();
                break;
            }
            // `((i + 1))` and `names=(a b)`
            None if c == '(' && is_bash && (next == Some('(') || split.word.is_some()) => {
                skip_parentheses(&mut chars);
                split.add("()");
            }
            None if c == '&' && is_powershell => {
                split.end_word();
                if chars.next_if_eq(&'&').is_some() {
                    split.end_command();
                } else {
                    split.add("&");
                    split.end_word();
                }
            }
            // `$x=Get-Thing`
            None if c == '=' && is_powershell && split.text().starts_with('$') => {
                split.end_word();
                split.add("=");
                split.end_word();
            }
            None if breaks.contains(c) => {
                split.end_command();
                // After `cat <<EOF`, the lines below are no commands.
                if c == '\n' && has_input_below {
                    break;
                }
            }
            None if c.is_whitespace() => split.end_word(),
            None => split.add(c.encode_utf8(&mut [0; 4])),
        }
    }
    split.end_command();
    split.commands
}

/// Goes on behind the parenthesis that closes the one before.
fn skip_parentheses(chars: &mut impl Iterator<Item = char>) {
    let mut open = 1;
    for c in chars {
        open += (c == '(') as i32 - (c == ')') as i32;
        if open == 0 {
            break;
        }
    }
}

/// What follows the program in a command line. Its path may have spaces and still lack quotes.
fn arguments<'a>(exe: &str, command: &'a str) -> &'a str {
    let command = command.trim_start();
    if let Some(quoted) = command.strip_prefix('"') {
        return quoted.split_once('"').map_or("", |(_, rest)| rest);
    }
    let (first, rest) = command.split_once(char::is_whitespace).unwrap_or((command, ""));
    if name_of(first) == name_of(exe) {
        return rest;
    }
    let path = format!("\\{exe}").to_ascii_lowercase();
    command.to_ascii_lowercase().find(&path).map_or(rest, |i| &command[i + path.len()..])
}

/// Splits arguments the way Windows programs do.
fn argv(args: &str) -> Vec<String> {
    let mut out = vec![];
    let mut word: Option<String> = None;
    let mut quoted = false;
    for c in args.chars() {
        if c == '"' {
            let word = word.get_or_insert_default();
            let slashes = word.len() - word.trim_end_matches('\\').len();
            word.truncate(word.len() - slashes.div_ceil(2));
            if slashes % 2 == 1 {
                word.push('"');
            } else {
                quoted = !quoted;
            }
        } else if c.is_whitespace() && !quoted {
            out.extend(word.take());
        } else {
            word.get_or_insert_default().push(c);
        }
    }
    out.extend(word);
    out
}

/// What cmd.exe is told to do. It drops the outer quotes, unless there is only the path of a
/// program inside.
fn after_c(args: &str) -> Option<String> {
    let mut args = args.trim();
    let told = loop {
        let switch = args.strip_prefix('/')?;
        let letter = switch.chars().next()?;
        let rest = &switch[letter.len_utf8()..];
        if "cCkK".contains(letter) {
            break rest.trim();
        }
        args = rest.trim_start_matches(|c: char| !c.is_whitespace() && c != '/').trim_start();
    };
    let Some((inner, end)) = told.strip_prefix('"').and_then(|t| t.rsplit_once('"')) else {
        return Some(told.into());
    };
    let all = [&PROGRAMS[..], &SCRIPTS[..]].concat();
    let is_path = inner.get(1..3) == Some(":\\")
        && !inner.contains('"')
        && has_ending(inner, &all)
        && !inner.split_whitespace().next().is_some_and(|first| has_ending(first, &all));
    Some(if is_path { told.into() } else { format!("{inner}{end}") })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn errand(command: &str) -> Option<Errand> {
        let mut program = argv(command).swap_remove(0);
        if program.ends_with("Program") {
            // No quotes around `C:\Program Files`. It happens.
            program = command[..command.to_lowercase().find(".exe").unwrap() + 4].into();
        }
        let exe = format!("{}.exe", name_of(&program));
        of(&Suspect { exe, command: Some(command.into()), ..Default::default() })
    }

    fn check(cases: &[(&str, &str)]) {
        for (command, label) in cases {
            let found = errand(command);
            assert_eq!(found.as_ref().map_or("", Errand::label), *label, "{command}");
        }
    }

    /// Windows that people caught flashing, in the words of their bug reports.
    #[test]
    fn names_what_coding_agents_run() {
        check(&[
            (r#"C:\Windows\system32\cmd.exe /d /s /c "tasklist | findstr /I "Code.exe Cursor.exe"""#, "tasklist"),
            (r#"C:\WINDOWS\system32\cmd.exe /d /s /c "taskkill /pid 4242 /T /F""#, "taskkill"),
            (r#"C:\WINDOWS\system32\cmd.exe /d /s /c "ps -axo user,pid,stat,command""#, "ps"),
            (r#"cmd.exe /c "python --version""#, "python --version"),
            (
                r#"C:\WINDOWS\system32\cmd.exe /d /e:on /v:off /s /c "npx ^"@playwright/mcp@latest^"""#,
                "npx @playwright/mcp",
            ),
            (r"git.exe status --porcelain", "git status"),
            (
                r#""C:\Program Files\Git\cmd\git.exe" -c core.hooksPath=NUL -c core.fsmonitor= hash-object -- a.txt"#,
                "git hash-object",
            ),
            (r"git.EXE --no-optional-locks -c core.autocrlf=false rev-parse --git-dir", "git rev-parse"),
            (r#"C:\Program Files\Git\cmd\git.EXE --git-dir "C:\x y\.git" --work-tree C:\x add ."#, "git add"),
            (r"git config --null --get core.fsmonitor", "git config"),
            (r"gh.exe api graphql -f query=x", "gh api"),
            (r"taskkill.exe /pid 4242 /t /f", "taskkill"),
            (r"rg.exe --no-config --files --glob=!**/.git/** .", "rg"),
            (
                r#"powershell.exe -NoProfile -NonInteractive -Command "$ErrorActionPreference = 'Stop'; $cpu = @{}; Get-CimInstance Win32_Process | Select-Object ProcessId | ConvertTo-Json -Depth 2""#,
                "Get-CimInstance",
            ),
        ]);
    }

    /// Claude Code wraps every command for its Bash tool like this.
    #[test]
    fn unwraps_what_claude_code_runs() {
        let wrapper = r"source /c/Users/me/.claude/shell-snapshots/snapshot.sh 2>/dev/null || true && \builtin shopt -u extglob 2>/dev/null || true && { \builtin unalias -- 'which'; \builtin unset -f -- 'which'; } >/dev/null 2>&1 || true && { eval 'COMMAND' < /dev/null; } && { case ${PWD-} in /?|//*) false;; esac && pwd -PW 2>/dev/null >| /c/tmp/cwd || pwd -P >| /c/tmp/cwd; }";
        for (command, label) in [
            ("git status --short", "git status"),
            ("cd /c/dev/app && npm test 2>&1 | tail -5", "npm test"),
            ("# Build it (twice); then run it\nmake all", "make"),
            ("now=$(date +%s); ( timeout 40 ./tool.exe > log.txt )", "tool"),
            ("cat > notes.txt <<EOF\nfoo bar\nEOF\nmake all", ""),
            ("for f in *.rs; do wc $f; done", ""),
            ("echo done", ""),
        ] {
            let line = wrapper.replace("COMMAND", command).replace('"', "\\\"");
            check(&[(&format!(r#""C:\Program Files\Git\bin\bash.exe" -c "{line}""#), label)]);
        }
    }

    #[test]
    fn names_hooks_and_status_lines() {
        check(&[
            (
                r#""C:\Program Files\Git\bin\bash.exe" -c "node \"$CLAUDE_PROJECT_DIR\"/.claude/hooks/format.js""#,
                "format.js",
            ),
            (r#"bash.exe -c "sh -c 'exec sh /c/Users/me/.claude/statusline.sh'""#, "statusline.sh"),
            (r#"bash -lc "cd /c/dev/app && npm run lint:fix -- --quiet""#, "npm run lint:fix"),
            (r#"bash.exe -c "$HOME/.claude/hooks/bin/my-hook.exe --arg""#, "my-hook"),
            (r#"bash.exe -c "uv run --script ${CLAUDE_PLUGIN_ROOT}/hooks/check.py""#, "check.py"),
            (r#"bash.exe -c "jq -r '.tool_input.file_path' | xargs -r npx prettier --write""#, "npx prettier"),
            (
                r#"bash.exe -c "_R=\"${CLAUDE_PLUGIN_ROOT}\"; [ -z \"$_R\" ] && _R=\"$HOME/x\"; node \"$_R/scripts/worker.cjs\" start""#,
                "worker.cjs",
            ),
            (
                r#"bash.exe -c -l "source /c/Users/me/snapshot.sh 2>/dev/null || true && shopt -u extglob 2>/dev/null || true && eval 'npm test' \< /dev/null && pwd -P >| /c/tmp/cwd""#,
                "npm test",
            ),
            (
                r#"powershell -NoProfile -ExecutionPolicy Bypass -File "C:\Users\me\.claude\hooks\Notify.ps1" -Sound"#,
                "Notify.ps1",
            ),
            (r#"python3 "C:\Users\me\.claude\hooks\check style.py""#, "check style.py"),
            (r"bunx ccusage@latest statusline", "bunx ccusage"),
        ]);
    }

    #[test]
    fn names_scripts() {
        check(&[
            (r#"cmd.exe /c "C:\My Tools\backup.cmd" --all"#, "backup.cmd"),
            (r#"cmd.exe /c ""C:\My Tools\backup.cmd" --all""#, "backup.cmd"),
            (r#"cmd.exe /c "C:\My Tools\backup.cmd""#, "backup.cmd"),
            (r#"cmd.exe /c "sync.bat --all""#, "sync.bat"),
            (
                r#"cmd.exe /d /s /c ""C:\Apps\host.exe" chrome-extension://abc/ --parent-window=0" < \\.\pipe\in > \\.\pipe\out"#,
                "host",
            ),
            (r"powershell -File C:\x\Sync.PS1", "Sync.PS1"),
            (r#"pwsh -Command "& 'C:\My Tools\tidy up.ps1' -Force""#, "tidy up.ps1"),
            (r"python.exe d:\jobs\nightly.py --fast", "nightly.py"),
            (r"py -3 -m http.server", "http.server"),
            (r"wscript.exe //B C:\x\beep.vbs", "beep.vbs"),
            (r"rundll32.exe C:\x\update.dll,Start now", "update.dll"),
            (r"java -Xmx2G -jar server-1.2.jar nogui", "server-1.2.jar"),
            (r"C:\Program Files\nodejs\node.exe --import tsx C:\dev\hook-tools\notify.ts", "notify.ts"),
            // Everyone has an index.js, so these come with their folder. Unless it is the home folder.
            (r"node C:\dev\weather-mcp\build\index.js", "weather-mcp/index.js"),
            (r"node C:\Users\jane\index.js", "index.js"),
            (r"cmd /c C:\Fabrikam\start.cmd", "Fabrikam/start.cmd"),
            (r"node server.js", "server.js"),
        ]);
    }

    #[test]
    fn names_packages() {
        for (command, name) in [
            (
                r#""C:\nodejs\node.exe" "C:\Users\me\AppData\Roaming\npm\node_modules\@anthropic-ai\claude-code\cli.js""#,
                "@anthropic-ai/claude-code",
            ),
            (
                r#""node"   "C:\Users\me\AppData\Local\npm-cache\_npx\98\node_modules\.bin\\..\@playwright\mcp\cli.js" "#,
                "@playwright/mcp",
            ),
            (r"node C:\dev\app\node_modules\typescript\lib\tsserver.js", "typescript"),
        ] {
            assert_eq!(errand(command), Some(Errand::Package(name.into())), "{command}");
        }
        // npm is a package as well, but it only runs others.
        check(&[
            (
                r#""C:\nodejs\\node.exe"  "C:\nodejs\node_modules\npm\bin\npx-cli.js" "@playwright/mcp@latest""#,
                "npx @playwright/mcp",
            ),
            (r#"node "C:\nodejs\node_modules\npm\bin\npm-cli.js" run build"#, "npm run build"),
            (r#"cmd /d /s /c ""C:\dev\app\node_modules\.bin\prettier.cmd" --write a.js""#, "prettier"),
        ]);
    }

    #[test]
    fn sees_through_detours() {
        check(&[
            (
                r#"cmd.exe /q /d /s /c ""C:\Windows\System32\chcp.com" 65001 >nul & "C:\nodejs\npm.cmd" test""#,
                "npm test",
            ),
            (r#"cmd /c set FOO=1&& node build.js"#, "build.js"),
            (r#"cmd /c start "My App" /min C:\x\tool.exe"#, "tool"),
            (r#"cmd /c call "C:\x y\test.bat""#, "test.bat"),
            (r#"cmd /c "timeout /t 1 >nul & go.cmd""#, "go.cmd"),
            (r#"bash -c ". ~/.nvm/nvm.sh && timeout 10 node check.js""#, "check.js"),
            (r"wsl.exe -d Ubuntu -- git status", "git status"),
            (r#"wsl -e bash -c "python3 train.py""#, "train.py"),
            (r#"bash -c "cmd //c 'C:\x y\go.cmd' --all""#, "go.cmd"),
            (r#"powershell -Command "Set-Location 'C:\x'; & 'C:\nodejs\node.exe' worker.js *>> log.txt""#, "worker.js"),
            (r#"powershell -Command "$p = Get-Process node; $p.Kill()""#, "Get-Process"),
            (r#"cmd /c powershell -NoProfile -EncodedCommand ZQB4AGkAdAA="#, "powershell"),
            (r#"cmd /c "(echo one & foo.exe) 2>nul""#, "foo"),
            (r#"cmd /c start /d "C:\x y" /b tool.exe"#, "tool"),
            (r#"bash -euo pipefail -c "2>/dev/null npm run build""#, "npm run build"),
            (r#"bash -c "sudo -u me env -u FOO BAR=1 xargs -I {} -n1 tool {}""#, "tool"),
            (r#"bash -c "names=(one two); `which foo` bar; diff <(foo a) <(bar b)""#, "diff"),
            (r#"powershell -Command "$x=Get-Process; & 'C:\x y\tool.exe'""#, "Get-Process"),
            (r"python -um pytest tests", "pytest"),
            (r"python -X utf8 -W ignore train.py", "train.py"),
            (r"uv run --with rich python -u hook-7.py", "hook-7.py"),
            (r"uvx --from httpie http", "uvx http"),
            (r"poetry run python train.py", "train.py"),
            (r"pnpm --filter web run build", "pnpm run build"),
            (r"adb -s emulator-5554 shell", "adb shell"),
        ]);
    }

    /// A wrong name is worse than no name.
    #[test]
    fn admits_when_it_can_not_tell() {
        for command in [
            "cmd.exe",
            "cmd.exe /c exit",
            "cmd.exe /c %RUNNER% foo",
            r#"cmd.exe /c "echo a (foo) b""#,
            r#"bash.exe -c "$RUNNER foo""#,
            r#"bash.exe -c "[ $x = yes ] && true""#,
            r#"bash.exe -c "foo() { bar; }; foo""#,
            r#"bash.exe -c "{ case $x in a) foo;; esac; }""#,
            r#"bash.exe -c "echo a >| foo""#,
            "bash.exe -c \"# First (foo); then bar\necho\"",
            r#"node.exe -pe "process.version""#,
            r#"python.exe -uc "import foo""#,
            "node.exe --unknown foo",
            r#"cmd.exe /c "for %f in (a.txt b.txt) do type %f""#,
            r#"cmd.exe /c "if exist a.cmd (call a.cmd) else call b.cmd""#,
            r#"node.exe -e "require('fs')""#,
            r#"python -c "print(1)""#,
            r#"bash.exe -c "eval \"$line\"""#,
            r#"bash.exe -c "(( BASH_VERSINFO[0] * 100 + BASH_VERSINFO[1] >= 404 )) && \builtin printf . >> \"$MARK\" && IFS= \builtin read -r -d '' bytes""#,
            r#"powershell -Command "[Console]::Title = 'Some-Text'; [Math]::Max(1, 2)""#,
            r#"powershell -Command "$code = $env:SCRIPT; try { if ($x -ge 7) { $y = 0 } } catch {}; Invoke-Expression -Command $code""#,
            "powershell -NoProfile -EncodedCommand ZQB4AGkAdAA=",
        ] {
            assert_eq!(errand(command), None, "{command}");
        }
    }

    #[test]
    fn keeps_secrets() {
        for command in [
            "mysql -u root -phunter2",
            "mytool hunter2",
            "ssh hunter2@example.com",
            "curl -u me:hunter2 https://example.com/hunter2",
            r"cmd /c net use X: \\server\share hunter2 /user:me",
            r#"cmd /c "set TOKEN=hunter2&& node deploy.js hunter2""#,
            "git clone https://me:hunter2@example.com/x.git",
            "git -c http.extraheader=hunter2 status",
            "npx --token hunter2 deploy",
            "npx --registry=https://hunter2@example.com deploy",
            "aws --secret hunter2 s3 ls",
            "docker run -e TOKEN=hunter2 hunter2/app",
            "npm run deploy hunter2",
            r#"bash -c "TOKEN=hunter2 node deploy.js""#,
            r#"bash -c "echo hunter2 | docker login --password-stdin""#,
            r#"bash -c "(echo hunter2; cat) | gh auth login --with-token""#,
            r#"node -e "login('hunter2')""#,
            r#"powershell -Command "Connect-Thing -Password 'hunter2'""#,
            r#"powershell -Command "$p = 'hunter2-secret'; Login('hunter2-secret'); Get-Thing hunter2""#,
            r#"cmd /c "echo hunter2| tool --stdin""#,
            // What is opened, not run.
            "cmd /c start https://example.com/hunter2",
            r#"cmd /c start "" "https://example.com/?code=hunter2^&hunter2""#,
            r#"cmd /c start "" "C:\Users\me\hunter2 plan.docx""#,
            r"cmd /c start C:\Users\me\hunter2",
            r"cmd /c C:\Users\me\hunter2.docx",
            "mshta https://example.com/hunter2",
            // What is read, written or thrown away.
            "bash -c \"cat > .env <<EOF\nhunter2\nhunter2 foo\nEOF\nhunter2\"",
            "bash -c \"cat <<-'EOF' | tee x\n it's\n hunter2\nEOF\"",
            "bash -c \"# Not hunter2 (hunter2); hunter2\ntrue\"",
            "powershell -Command \"$x = @'\nit's\nGet-hunter2\n'@; Set-Thing\"",
            r#"bash -c "tokens=(foo hunter2); tokens+=(hunter2)""#,
            r#"bash -c "[ $x = hunter2 ] || > hunter2 echo &> hunter2""#,
            r#"bash -c "x=`foo hunter2 bar`; y=$(foo hunter2) true""#,
            // What follows an option.
            "bash -s hunter2",
            r#"bash -eo hunter2 -c "true""#,
            r#"bash -c "sudo -u hunter2 foo; timeout --signal hunter2 9 foo""#,
            "perl -pe s/a/hunter2/ x",
            "php -r hunter2 x",
            "node --title hunter2 x",
            "adb -s hunter2 shell",
            "docker --host hunter2 ps",
            "uvx --from git+https://hunter2@example.com/x foo",
        ] {
            let found = errand(command);
            assert!(!found.as_ref().is_some_and(|e| e.label().contains("hunter2")), "{command}: {found:?}");
        }
    }

    #[test]
    fn go_betweens() {
        assert!(["cmd.exe", "Git.exe", "node.exe", "conhost.exe", "npx.cmd"].iter().all(|e| is_go_between(e)));
        assert!(!is_go_between("claude.exe"));
        assert!(is_blank("node.exe") && !is_blank("git.exe") && !is_blank("slack.exe"));
    }
}
