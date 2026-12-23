//! What a finding looks like, and the list of recent ones.
//!
//! Everything here is plain data and plain logic, so it can be tested without a desktop.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How many cases are kept. They live in memory only.
const KEEP: usize = 50;
/// Sounds longer than this are not a "ding" any more.
const LONG_SOUND: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Sound,
    Flash,
    Focus,
}

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Kind::Sound => "sound",
            Kind::Flash => "flash",
            Kind::Focus => "focus",
        }
    }

    /// Two findings about the same app this close together are one incident.
    fn same_incident(self) -> Duration {
        match self {
            Kind::Sound => Duration::from_secs(5),
            Kind::Flash => Duration::from_millis(400),
            Kind::Focus => Duration::from_secs(1),
        }
    }
}

/// How sure we are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Windows itself named the process.
    Caught,
    /// Windows did not say, so this is the best guess.
    Suspect,
}

/// Where to get the culprit's icon from.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Icon {
    File(String),
    App(String),
    /// A character of the Windows icon font.
    Glyph(char),
    #[default]
    Unknown,
}

/// The Windows settings page where you can do something about it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remedy {
    Notifications,
    Mixer,
    Tasks,
    Devices,
}

impl Remedy {
    pub fn label(self) -> &'static str {
        match self {
            Remedy::Notifications => "Notification settings",
            Remedy::Mixer => "Volume mixer",
            Remedy::Tasks => "Task Scheduler",
            Remedy::Devices => "Devices",
        }
    }

    pub fn target(self) -> &'static str {
        match self {
            Remedy::Notifications => "ms-settings:notifications",
            Remedy::Mixer => "ms-settings:apps-volume",
            Remedy::Tasks => "taskschd.msc",
            Remedy::Devices => "ms-settings:connecteddevices",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Case {
    pub number: u32,
    pub when: SystemTime,
    pub kind: Kind,
    pub verdict: Verdict,
    /// The name a person would recognise, such as "Slack".
    pub who: String,
    /// The file name, such as "slack.exe".
    pub exe: String,
    /// Full path, when Windows lets us see it.
    pub path: Option<String>,
    pub icon: Icon,
    pub pid: u32,
    /// One sentence about what it did.
    pub what: String,
    /// What ran in the black window, such as `git status`.
    pub ran: Option<String>,
    /// The script that ran it, such as `format.js`.
    pub via: Option<String>,
    pub started_by: Option<String>,
    pub remedy: Option<Remedy>,
    pub lasted: Option<Duration>,
    /// How many times this app has done this since whodingit started.
    pub offenses: u32,
}

impl Case {
    pub fn new(kind: Kind, verdict: Verdict, who: impl Into<String>, exe: impl Into<String>) -> Self {
        Case {
            number: 0,
            when: SystemTime::now(),
            kind,
            verdict,
            who: who.into(),
            exe: exe.into(),
            path: None,
            icon: Icon::Unknown,
            pid: 0,
            what: String::new(),
            ran: None,
            via: None,
            started_by: None,
            remedy: None,
            lasted: None,
            offenses: 1,
        }
    }

    /// The culprit was gone before anyone could ask for its name.
    pub fn unnamed(kind: Kind) -> Self {
        let mut case = Case::new(kind, Verdict::Suspect, "A very quick program", "unknown");
        case.what = "It quit before Windows could name it".into();
        case
    }

    pub fn is_long_sound(&self) -> bool {
        self.kind == Kind::Sound && self.lasted.is_some_and(|d| d >= LONG_SOUND)
    }

    /// The small line above the name.
    pub fn headline(&self) -> &'static str {
        match (self.kind, self.verdict) {
            (Kind::Sound, Verdict::Caught) if self.is_long_sound() => "THAT NOISE WAS",
            (Kind::Sound, Verdict::Caught) => "THAT DING WAS",
            (Kind::Sound, Verdict::Suspect) => "THAT DING WAS PROBABLY",
            (Kind::Flash, _) => "THAT BLACK WINDOW WAS",
            (Kind::Focus, _) => "YOUR FOCUS WAS TAKEN BY",
        }
    }

    pub fn stamp(&self) -> &'static str {
        match self.verdict {
            Verdict::Caught => "CAUGHT RED-PAWED",
            Verdict::Suspect => "PRIME SUSPECT",
        }
    }

    /// One JSON object on one line, for `--watch`.
    pub fn json(&self) -> String {
        let unix = self.when.duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
        let mut s = format!(
            "{{\"case\":{},\"unix_ms\":{},\"kind\":\"{}\",\"verdict\":\"{}\",\"app\":{},\"exe\":{},\"pid\":{},\"what\":{}",
            self.number,
            unix,
            self.kind.id(),
            if self.verdict == Verdict::Caught { "caught" } else { "suspect" },
            quote(&self.who),
            quote(&self.exe),
            self.pid,
            quote(&self.what),
        );
        let more = [("ran", &self.ran), ("via", &self.via), ("path", &self.path), ("started_by", &self.started_by)];
        for (key, value) in more {
            if let Some(value) = value {
                s += &format!(",\"{key}\":{}", quote(value));
            }
        }
        s.push('}');
        s
    }
}

fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The cases seen since whodingit started.
#[derive(Default)]
pub struct Casebook {
    cases: VecDeque<Case>,
    counts: HashMap<(Kind, String), u32>,
    last_number: u32,
}

impl Casebook {
    /// Files a finding and returns its case number. A repeat within the same moment updates the
    /// case that is already open.
    pub fn file(&mut self, mut case: Case) -> u32 {
        let is_same = |c: &&mut Case| c.kind == case.kind && c.who == case.who && c.ran == case.ran;
        if let Some(open) = self.cases.iter_mut().find(is_same) {
            let gap = case.when.duration_since(open.when).unwrap_or_default();
            if gap < case.kind.same_incident() {
                open.when = case.when;
                open.pid = case.pid;
                if case.verdict == Verdict::Caught {
                    open.verdict = Verdict::Caught;
                    open.what = case.what;
                }
                return open.number;
            }
        }
        let count = self.counts.entry((case.kind, case.who.clone())).or_insert(0);
        *count += 1;
        case.offenses = *count;
        self.last_number += 1;
        case.number = self.last_number;
        self.cases.push_front(case);
        self.cases.truncate(KEEP);
        self.last_number
    }

    /// Fills in how long a sound went on once it stops.
    pub fn lasted(&mut self, pid: u32, lasted: Duration) {
        if let Some(c) = self.cases.iter_mut().find(|c| c.kind == Kind::Sound && c.pid == pid) {
            c.lasted = Some(lasted);
        }
    }

    /// Adds detail that took longer to look up, such as the name of a scheduled task.
    pub fn started_by(&mut self, pid: u32, text: String) -> Option<u32> {
        let c = self.cases.iter_mut().find(|c| c.kind != Kind::Sound && c.pid == pid)?;
        c.started_by = Some(text);
        Some(c.number)
    }

    pub fn get(&self, number: u32) -> Option<&Case> {
        self.cases.iter().find(|c| c.number == number)
    }

    pub fn latest(&self) -> Option<&Case> {
        self.cases.iter().max_by_key(|c| c.when)
    }

    /// The most recent cases other than `number`, newest first.
    pub fn earlier(&self, number: u32, n: usize) -> Vec<Case> {
        let mut rest: Vec<_> = self.cases.iter().filter(|c| c.number != number).cloned().collect();
        rest.sort_by_key(|c| std::cmp::Reverse(c.when));
        rest.truncate(n);
        rest
    }
}

/// "2 seconds ago", for the main line.
pub fn ago(d: Duration) -> String {
    let s = d.as_secs();
    let unit = |n: u64, name: &str| format!("{n} {name}{} ago", if n == 1 { "" } else { "s" });
    match s {
        0 => "just now".into(),
        1..=59 => unit(s, "second"),
        60..=3599 => unit(s / 60, "minute"),
        3600..=86_399 => unit(s / 3600, "hour"),
        _ => unit(s / 86_400, "day"),
    }
}

/// "2s", "14m", "3h", for the list of earlier cases.
pub fn ago_short(d: Duration) -> String {
    match d.as_secs() {
        s @ 0..=59 => format!("{s}s"),
        s @ 60..=3599 => format!("{}m", s / 60),
        s @ 3600..=86_399 => format!("{}h", s / 3600),
        s => format!("{}d", s / 86_400),
    }
}

/// "a split second", "0.4 seconds", "3 seconds", "2 minutes".
pub fn span(d: Duration) -> String {
    let ms = d.as_millis();
    if ms < 150 {
        return "a split second".into();
    }
    if ms < 10_000 {
        let tenths = (ms + 50) / 100;
        return match (tenths / 10, tenths % 10) {
            (1, 0) => "1 second".into(),
            (whole, 0) => format!("{whole} seconds"),
            (whole, part) => format!("{whole}.{part} seconds"),
        };
    }
    match d.as_secs() {
        s @ 0..=119 => format!("{s} seconds"),
        s => format!("{} minutes", s / 60),
    }
}

/// "1st", "2nd", "3rd", "11th".
pub fn ordinal(n: u32) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound(who: &str, at: u64) -> Case {
        let mut c = Case::new(Kind::Sound, Verdict::Caught, who, format!("{who}.exe"));
        c.when = UNIX_EPOCH + Duration::from_secs(at);
        c
    }

    #[test]
    fn repeats_in_the_same_moment_are_one_incident() {
        let mut b = Casebook::default();
        let first = b.file(sound("Chat", 100));
        assert_eq!(b.file(sound("Chat", 102)), first);
        assert_eq!(b.latest().unwrap().offenses, 1);
    }

    #[test]
    fn later_repeats_count_as_new_offenses() {
        let mut b = Casebook::default();
        b.file(sound("Chat", 100));
        b.file(sound("Mail", 130));
        let third = b.file(sound("Chat", 160));
        assert_eq!(b.get(third).unwrap().offenses, 2);
        assert_eq!(b.latest().unwrap().number, third);
        assert_eq!(b.earlier(third, 5).iter().map(|c| c.who.as_str()).collect::<Vec<_>>(), ["Mail", "Chat"]);
    }

    #[test]
    fn different_commands_are_different_cases() {
        let mut b = Casebook::default();
        let flash = |ran: &str| Case { ran: Some(ran.into()), ..Case::new(Kind::Flash, Verdict::Caught, "Agent", "") };
        let first = b.file(flash("git status"));
        assert_eq!(b.file(flash("git status")), first);
        let second = b.file(flash("git config"));
        assert_ne!(second, first);
        assert_eq!(b.get(second).unwrap().offenses, 2);
        assert!(b.get(second).unwrap().json().contains(r#""ran":"git config""#));
    }

    #[test]
    fn a_certain_finding_upgrades_a_guess() {
        let mut b = Casebook::default();
        let mut guess = sound("Chat", 100);
        guess.verdict = Verdict::Suspect;
        let n = b.file(guess);
        b.file(sound("Chat", 101));
        assert_eq!(b.get(n).unwrap().verdict, Verdict::Caught);
    }

    #[test]
    fn history_is_bounded() {
        let mut b = Casebook::default();
        for i in 0..200 {
            b.file(sound(&format!("app{i}"), i * 60));
        }
        assert_eq!(b.cases.len(), KEEP);
    }

    #[test]
    fn long_sounds_are_not_dings() {
        let mut c = sound("Player", 0);
        assert_eq!(c.headline(), "THAT DING WAS");
        c.lasted = Some(Duration::from_secs(90));
        assert_eq!(c.headline(), "THAT NOISE WAS");
    }

    #[test]
    fn times_read_like_english() {
        assert_eq!(ago(Duration::from_millis(300)), "just now");
        assert_eq!(ago(Duration::from_secs(1)), "1 second ago");
        assert_eq!(ago(Duration::from_secs(150)), "2 minutes ago");
        assert_eq!(span(Duration::from_millis(13)), "a split second");
        assert_eq!(span(Duration::from_millis(430)), "0.4 seconds");
        assert_eq!(span(Duration::from_millis(1000)), "1 second");
        assert_eq!(span(Duration::from_millis(2340)), "2.3 seconds");
        assert_eq!(span(Duration::from_secs(300)), "5 minutes");
        assert_eq!(
            ["1st", "2nd", "3rd", "4th", "11th", "12th", "22nd", "113th"].map(String::from),
            [1, 2, 3, 4, 11, 12, 22, 113].map(ordinal)
        );
    }

    #[test]
    fn json_survives_odd_names() {
        let mut c = sound("Bob's \"Chat\"\n", 1);
        c.path = Some(r"C:\Apps\chat.exe".into());
        let j = c.json();
        assert!(j.contains(r#""app":"Bob's \"Chat\"\u000a""#), "{j}");
        assert!(j.contains(r#""path":"C:\\Apps\\chat.exe""#), "{j}");
    }
}
