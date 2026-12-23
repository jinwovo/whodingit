//! Draws the pictures for the README with the same code that draws the real card.
//!
//! `cargo run --release --features docs -- --render docs/samples target/pictures`
//!
//! The apps in these pictures are made up.

use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use windows::core::Result;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

use crate::card::{Look, Page, Studio};
use crate::case::{Case, Icon, Kind, Remedy, Verdict};

pub fn render(args: &[String]) -> ExitCode {
    let [icons, out] = args else { return ExitCode::from(2) };
    match draw(Path::new(icons), Path::new(out)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            crate::say(&e.to_string());
            ExitCode::FAILURE
        }
    }
}

struct Sample<'a> {
    kind: Kind,
    who: &'a str,
    exe: &'a str,
    icon: &'a str,
    what: &'a str,
    ago: u64,
    offenses: u32,
}

fn draw(icons: &Path, out: &Path) -> Result<()> {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _ = std::fs::create_dir_all(out);
    let icons = std::fs::canonicalize(icons).unwrap_or(icons.into());
    let icons = icons.display().to_string().trim_start_matches(r"\\?\").to_string();
    let case = |number: u32, s: Sample| {
        let mut c = Case::new(s.kind, Verdict::Caught, s.who, s.exe);
        c.number = number;
        c.when = SystemTime::now() - Duration::from_secs(s.ago);
        c.what = s.what.into();
        c.offenses = s.offenses;
        c.path = Some(s.exe.into());
        c.icon =
            if s.icon.is_empty() { Icon::Glyph('\u{E88E}') } else { Icon::File(format!(r"{icons}\{}.ico", s.icon)) };
        c
    };
    let mut chat = case(
        23,
        Sample {
            kind: Kind::Sound,
            who: "Contoso Chat",
            exe: "notification",
            icon: "chat",
            what: "Sent a notification",
            ago: 2,
            offenses: 14,
        },
    );
    chat.path = None;
    chat.remedy = Some(Remedy::Notifications);
    let mut update = case(
        24,
        Sample {
            kind: Kind::Flash,
            who: "Fabrikam Updater",
            exe: "fabrikam-update.exe",
            icon: "update",
            what: "Ran cmd.exe for a split second",
            ago: 1,
            offenses: 3,
        },
    );
    update.started_by = Some(r"scheduled task \Fabrikam\Update".into());
    update.remedy = Some(Remedy::Tasks);
    let meet = case(
        25,
        Sample {
            kind: Kind::Focus,
            who: "Contoso Meetings",
            exe: "meetings.exe",
            icon: "meet",
            what: "You were in Notepad",
            ago: 1,
            offenses: 2,
        },
    );
    let mut plug = case(
        26,
        Sample {
            kind: Kind::Sound,
            who: "USB Receiver",
            exe: "device",
            icon: "",
            what: "Was just disconnected",
            ago: 4,
            offenses: 9,
        },
    );
    plug.path = None;
    plug.verdict = Verdict::Suspect;

    let mut agent = case(
        27,
        Sample {
            kind: Kind::Flash,
            who: "Contoso Agent",
            exe: "agent.exe",
            icon: "agent",
            what: "format.js ran git status for a split second",
            ago: 1,
            offenses: 41,
        },
    );
    agent.started_by = Some("Windows Terminal Host".into());

    let aged = |c: &Case, ago: u64| Case { when: SystemTime::now() - Duration::from_secs(ago), ..c.clone() };
    let earlier = [aged(&update, 14 * 60), aged(&meet, 72 * 60), aged(&plug, 3 * 3600)];
    let studio = Studio::new()?;
    let save = |name: &str, page: Page| -> Result<()> {
        let png = studio.png(&studio.draw(&page, 2.0)?)?;
        std::fs::write(out.join(format!("{name}.png")), png).map_err(|_| windows::core::Error::from_thread())
    };
    save("card", Page::Case { case: &chat, earlier: &earlier, look: Look::default() })?;
    save("case-sound", Page::Picture { case: &chat })?;
    save("case-flash", Page::Picture { case: &update })?;
    save("case-focus", Page::Picture { case: &meet })?;
    save("case-device", Page::Picture { case: &plug })?;
    save("quiet", Page::Quiet { hotkey: "Win+Shift+D" })?;
    let agents = [("npx weather-mcp", 9), ("npm run lint", 34), ("tasklist", 71)]
        .map(|(ran, ago)| Case { ran: Some(ran.into()), ..aged(&agent, ago) });
    save("case-agent", Page::Case { case: &agent, earlier: &agents, look: Look::default() })?;

    // The two acts of the demo, with the stamp on its way down.
    let first = [aged(&meet, 14 * 60), aged(&plug, 3 * 3600)];
    let second = [aged(&chat, 9), first[0].clone(), first[1].clone()];
    for (act, case, earlier) in [(1, &chat, &first[..]), (2, &update, &second[..])] {
        for (i, stamp) in [0.0, 0.15, 0.5, 1.0].into_iter().enumerate() {
            let look = Look { stamp, ..Default::default() };
            save(&format!("act{act}-{i}"), Page::Case { case, earlier, look })?;
        }
    }
    Ok(())
}
