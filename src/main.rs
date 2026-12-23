//! New ding, who dis?
//!
//! whodingit names the Windows app behind a mystery sound, a flashing console window or a stolen
//! focus. The ears hear, the eyes watch, and the card tells you.

// A tool that catches flashing console windows had better not flash one itself.
#![windows_subsystem = "windows"]

mod app;
mod card;
mod case;
mod ears;
mod errand;
mod eyes;
mod perp;
mod plugs;
#[cfg(feature = "docs")]
mod samples;
mod suspects;
mod tasks;
mod toast;

use std::process::ExitCode;

use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};

const HELP: &str = "\
whodingit: names the app behind a mystery sound, a flashing console window or a stolen focus.

  whodingit             live in the tray, press Win+Shift+D to ask who it was
  whodingit --quiet     the same, without the hello card
  whodingit --watch     print one line of JSON per case instead (pipe it somewhere)
  whodingit --version   print the version";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None => app::run(app::Mode::Tray { hello: true }),
        Some("--quiet") => app::run(app::Mode::Tray { hello: false }),
        Some("--watch") => app::run(app::Mode::Watch),
        Some("--perp") => perp::commit(&args[1..]),
        #[cfg(feature = "docs")]
        Some("--render") => samples::render(&args[1..]),
        Some("--version" | "-V") => {
            say(concat!("whodingit ", env!("CARGO_PKG_VERSION")));
            ExitCode::SUCCESS
        }
        Some("--help" | "-h") => {
            say(HELP);
            ExitCode::SUCCESS
        }
        Some(_) => {
            say(HELP);
            ExitCode::from(2)
        }
    }
}

/// Prints to the terminal whodingit was started from, if there is one.
fn say(text: &str) {
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    println!("{text}");
}
