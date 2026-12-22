//! Harmless staged crimes, so you can see whodingit work without waiting for a real mystery.
//! The test suite uses the same ones.

use std::os::windows::process::CommandExt;
use std::process::{Command, ExitCode};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::Media::Audio::{PlaySoundW, SND_MEMORY, SND_NODEFAULT, SND_SYNC};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId, CREATE_NEW_CONSOLE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetForegroundWindow, GetWindowThreadProcessId, PeekMessageW,
    SetForegroundWindow, MSG, PM_REMOVE, WS_EX_TOOLWINDOW, WS_POPUP, WS_VISIBLE,
};

/// Runs inside a separate copy of whodingit: `whodingit --perp ding 0.15`.
pub fn commit(args: &[String]) -> ExitCode {
    let number = |i: usize, default: f32| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(default);
    match args.first().map(String::as_str) {
        Some("ding") => ding(number(1, 0.15)),
        Some("focus") => take_focus(number(1, 300.0) as u64),
        _ => return ExitCode::from(2),
    }
    ExitCode::SUCCESS
}

/// Plays a short bell from another process.
pub fn stage_ding() {
    if let Ok(me) = std::env::current_exe() {
        let _ = Command::new(me).args(["--perp", "ding"]).spawn();
    }
}

/// Opens a black window that is gone right away.
pub fn stage_flash() {
    let _ = Command::new("cmd.exe").args(["/c", "exit"]).creation_flags(CREATE_NEW_CONSOLE.0).spawn();
}

fn ding(volume: f32) {
    const RATE: f32 = 48_000.0;
    let samples = (0..(RATE * 0.45) as usize).flat_map(|i| {
        let t = i as f32 / RATE;
        let fade = (-7.0 * t).exp() * (t * 400.0).min(1.0) * ((0.45 - t) * 60.0).min(1.0);
        let tone = |hz: f32, level: f32| level * (std::f32::consts::TAU * hz * t).sin();
        let v = (tone(1174.7, 0.6) + tone(1760.0, 0.3) + tone(3520.0, 0.1)) * fade * volume;
        ((v.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes()
    });
    let data: Vec<u8> = samples.collect();
    let mut wav = Vec::with_capacity(44 + data.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    for n in [16u32, 1 << 16 | 1, 48_000, 96_000, 16 << 16 | 2] {
        wav.extend_from_slice(&n.to_le_bytes());
    }
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
    wav.extend_from_slice(&data);
    let _ = unsafe { PlaySoundW(PCWSTR(wav.as_ptr().cast()), None, SND_MEMORY | SND_SYNC | SND_NODEFAULT) };
}

/// Does what focus thieves do: joins the input queue of the app in front, then moves ahead of it.
/// Hands the focus back afterwards. Only the tests use this.
fn take_focus(ms: u64) {
    unsafe {
        let victim = GetForegroundWindow();
        let Ok(window) = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("Static"),
            w!("whodingit test"),
            WS_POPUP | WS_VISIBLE,
            0,
            0,
            1,
            1,
            None,
            None,
            None,
            None,
        ) else {
            return;
        };
        let (me, them) = (GetCurrentThreadId(), GetWindowThreadProcessId(victim, None));
        let to_front = |w: HWND| {
            let _ = AttachThreadInput(me, them, true);
            let _ = SetForegroundWindow(w);
            let _ = AttachThreadInput(me, them, false);
        };
        to_front(window);
        let end = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        let mut m = MSG::default();
        while std::time::Instant::now() < end {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        to_front(victim);
        let _ = DestroyWindow(window);
    }
}
