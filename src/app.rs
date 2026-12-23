//! The tray icon, the shortcut and the card window.

use std::cell::RefCell;
use std::io::Write;
use std::process::ExitCode;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

use windows::core::{w, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::{
    GetLastError, COLORREF, ERROR_ALREADY_EXISTS, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetMonitorInfoW, MonitorFromPoint, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS, HBITMAP, HDC,
    HGDIOBJ, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::CF_DIB;
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, TrackMouseEvent, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION,
    NIN_SELECT, NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::card::{Button, Look, Page, Picture, Studio};
use crate::case::{Case, Casebook};
use crate::{ears, eyes, perp, plugs};

/// Something the ears or the eyes noticed.
pub enum News {
    Case(Box<Case>),
    Lasted { pid: u32, lasted: Duration },
    StartedBy { pid: u32, text: String },
}

/// Hands news to the main thread and wakes it up.
#[derive(Clone)]
pub struct Post {
    tx: Sender<News>,
    window: isize,
}

impl Post {
    pub fn send(&self, news: News) {
        if self.tx.send(news).is_ok() {
            unsafe {
                let _ = PostMessageW(Some(self.window()), WM_NEWS, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn window(&self) -> HWND {
        HWND(self.window as *mut _)
    }
}

pub const TIMER_EYES: usize = 1;
const TIMER_SLIDE: usize = 2;
const TIMER_HIDE: usize = 3;
const TIMER_STAGED: usize = 4;

const WM_NEWS: u32 = WM_APP + 1;
const WM_TRAY: u32 = WM_APP + 2;
const WM_ASK: u32 = WM_APP + 3;

const SLIDE_MS: u64 = 170;
/// The stamp comes down shortly after the card has arrived.
const STAMP_FROM_MS: u64 = 260;
const STAMP_MS: u64 = 120;
const STAY_MS: u32 = 9000;

const MENU_ASK: usize = 1;
const MENU_STAGE: usize = 2;
const MENU_AUTOSTART: usize = 3;
const MENU_QUIT: usize = 4;

const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const NAME: PCWSTR = w!("whodingit");

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    /// Lives in the tray. `hello` shows a card on start.
    Tray { hello: bool },
    /// Prints one line of JSON per case and shows nothing.
    Watch,
}

struct App {
    window: HWND,
    mode: Mode,
    news: Receiver<News>,
    book: Casebook,
    hotkey: &'static str,
    me: String,
    crimes: u32,
    taskbar_created: u32,
    studio: Option<Studio>,
    card: Card,
}

struct Card {
    window: HWND,
    shown: Option<Shown>,
}

struct Shown {
    number: Option<u32>,
    surface: Surface,
    picture: Picture,
    at: POINT,
    scale: f32,
    since: u64,
    look: Look,
}

thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });

fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn run(mode: Mode) -> ExitCode {
    match start(mode) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            crate::say(&format!("whodingit could not start: {e}"));
            ExitCode::FAILURE
        }
    }
}

fn start(mode: Mode) -> Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if mode != Mode::Watch {
            // Stays open until the program ends, so there is only one of these.
            CreateMutexW(None, false, w!(r"Local\whodingit"))?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                // Already on duty. Ask that one to show its latest case.
                if let Ok(other) = FindWindowW(NAME, None) {
                    PostMessageW(Some(other), WM_ASK, WPARAM(0), LPARAM(0))?;
                }
                return Ok(());
            }
        }

        let instance = GetModuleHandleW(None)?.into();
        let class = |name, proc| WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance,
            lpszClassName: name,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        // Watch mode gets another class name, so a tray instance is never mistaken for it.
        let main = if mode == Mode::Watch { w!("whodingit.watch") } else { NAME };
        RegisterClassW(&class(main, on_main as _));
        RegisterClassW(&class(w!("whodingit.card"), on_card as _));
        let window = CreateWindowExW(
            Default::default(),
            main,
            NAME,
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;
        let card = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("whodingit.card"),
            NAME,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;

        let mut hotkey = "the tray icon";
        if mode != Mode::Watch {
            // D for detective. If another app has it already, Q for question.
            let shortcuts = [
                (MOD_WIN | MOD_SHIFT, 'D', "Win+Shift+D"),
                (MOD_WIN | MOD_SHIFT, 'Q', "Win+Shift+Q"),
                (MOD_CONTROL | MOD_ALT | MOD_SHIFT, 'D', "Ctrl+Alt+Shift+D"),
            ];
            for (keys, letter, name) in shortcuts {
                if RegisterHotKey(Some(window), 1, keys | MOD_NOREPEAT, letter as u32).is_ok() {
                    hotkey = name;
                    break;
                }
            }
        }

        let (tx, news) = channel();
        let post = Post { tx, window: window.0 as isize };
        APP.set(Some(App {
            window,
            mode,
            news,
            book: Casebook::default(),
            hotkey,
            me: std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default(),
            crimes: 0,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
            studio: None,
            card: Card { window: card, shown: None },
        }));
        ears::listen(post.clone());
        eyes::open(post);
        plugs::watch(window);
        if mode != Mode::Watch {
            with(|a| a.tray(true));
        }
        if mode == (Mode::Tray { hello: true }) {
            with(|a| a.show(None));
        }

        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
        // Let go of the drawing libraries while Windows can still unload them in order.
        APP.set(None);
        Ok(())
    }
}

unsafe extern "system" fn on_main(window: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match message {
        WM_NEWS => {
            with(App::read_news);
        }
        WM_HOTKEY | WM_ASK => {
            with(App::ask);
        }
        WM_TRAY => match lp.0 as u32 & 0xFFFF {
            NIN_SELECT => {
                with(App::ask);
            }
            WM_CONTEXTMENU => unsafe { menu(window) },
            _ => {}
        },
        WM_TIMER if wp.0 == TIMER_EYES => {
            if !eyes::tick() {
                let _ = unsafe { KillTimer(Some(window), TIMER_EYES) };
            }
        }
        WM_TIMER if wp.0 == TIMER_STAGED => {
            let _ = unsafe { KillTimer(Some(window), TIMER_STAGED) };
            with(App::ask);
        }
        WM_DEVICECHANGE => {
            unsafe { plugs::on_change(wp, lp) };
            return LRESULT(1);
        }
        WM_DESTROY => {
            with(|a| a.tray(false));
            unsafe { PostQuitMessage(0) };
        }
        m if with(|a| a.taskbar_created == m && a.mode != Mode::Watch) == Some(true) => {
            // Explorer restarted, so the icon is gone.
            with(|a| a.tray(true));
        }
        _ => return unsafe { DefWindowProcW(window, message, wp, lp) },
    }
    LRESULT(0)
}

unsafe extern "system" fn on_card(window: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let spot = || ((lp.0 & 0xFFFF) as i16 as f32, (lp.0 >> 16 & 0xFFFF) as i16 as f32);
    match message {
        WM_TIMER if wp.0 == TIMER_SLIDE => {
            with(App::slide);
        }
        WM_TIMER if wp.0 == TIMER_HIDE => {
            with(App::time_is_up);
        }
        WM_MOUSEMOVE => {
            let (x, y) = spot();
            with(|a| a.hover(a.button_at(x, y)));
            let mut t = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: window,
                dwHoverTime: 0,
            };
            let _ = unsafe { TrackMouseEvent(&mut t) };
        }
        windows::Win32::UI::Controls::WM_MOUSELEAVE => {
            with(|a| a.hover(None));
        }
        WM_LBUTTONUP => {
            let (x, y) = spot();
            with(|a| a.click(a.button_at(x, y)));
        }
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        _ => return unsafe { DefWindowProcW(window, message, wp, lp) },
    }
    LRESULT(0)
}

unsafe fn menu(window: HWND) {
    let Some(hotkey) = with(|a| a.hotkey) else { return };
    let choice = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let check = if autostart() { MF_CHECKED } else { MF_UNCHECKED };
        let _ = AppendMenuW(menu, MF_STRING, MENU_ASK, &HSTRING::from(format!("Who was that?\t{hotkey}")));
        let _ = AppendMenuW(menu, MF_STRING, MENU_STAGE, w!("Stage a crime"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING | check, MENU_AUTOSTART, w!("Start with Windows"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_QUIT, w!("Quit"));
        let _ = SetMenuDefaultItem(menu, MENU_ASK as u32, 0);
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        // Without this the menu would not close when you click elsewhere.
        let _ = SetForegroundWindow(window);
        let choice = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, None, window, None);
        let _ = DestroyMenu(menu);
        choice.0 as usize
    };
    match choice {
        MENU_ASK => {
            with(App::ask);
        }
        MENU_STAGE => {
            with(App::stage_a_crime);
        }
        MENU_AUTOSTART => unsafe { set_autostart(!autostart()) },
        MENU_QUIT => {
            let _ = unsafe { DestroyWindow(window) };
        }
        _ => {}
    }
}

impl App {
    fn tray(&self, there: bool) {
        unsafe {
            let mut n = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.window,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
                uCallbackMessage: WM_TRAY,
                ..Default::default()
            };
            if !there {
                let _ = Shell_NotifyIconW(NIM_DELETE, &n);
                return;
            }
            let size = GetSystemMetrics(SM_CXSMICON);
            if let Ok(module) = GetModuleHandleW(None) {
                #[allow(clippy::manual_dangling_ptr)]
                let icon = LoadImageW(Some(module.into()), PCWSTR(1 as _), IMAGE_ICON, size, size, LR_DEFAULTCOLOR);
                n.hIcon = icon.map(|h| HICON(h.0)).unwrap_or_default();
            }
            let tip = format!("whodingit: press {} to ask who did it", self.hotkey);
            for (to, from) in n.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
                *to = from;
            }
            let _ = Shell_NotifyIconW(NIM_ADD, &n);
            n.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &n);
        }
    }

    fn read_news(&mut self) {
        let mut touched = false;
        while let Ok(news) = self.news.try_recv() {
            let number = match news {
                News::Case(mut case) => {
                    if case.path.as_deref() == Some(self.me.as_str()) {
                        case.what = "Staged. The detective did it.".into();
                        case.started_by = None;
                    }
                    Some(self.book.file(*case))
                }
                News::Lasted { pid, lasted } => {
                    self.book.lasted(pid, lasted);
                    None
                }
                News::StartedBy { pid, text } => self.book.started_by(pid, text),
            };
            if self.mode == Mode::Watch {
                self.print(number);
            }
            touched = true;
        }
        if touched && self.card.shown.is_some() {
            self.redraw();
        }
    }

    fn print(&self, number: Option<u32>) {
        let Some(case) = number.and_then(|n| self.book.get(n)) else { return };
        let mut out = std::io::stdout().lock();
        if writeln!(out, "{}", case.json()).and_then(|()| out.flush()).is_err() {
            // Nobody is reading any more.
            unsafe { PostQuitMessage(0) };
        }
    }

    /// Someone wants to know who it was.
    fn ask(&mut self) {
        eyes::tick();
        self.read_news();
        self.show(self.book.latest().map(|c| c.number));
    }

    fn stage_a_crime(&mut self) {
        self.crimes += 1;
        let wait = if self.crimes % 2 == 1 {
            perp::stage_ding();
            1300
        } else {
            perp::stage_flash();
            2200
        };
        unsafe { SetTimer(Some(self.window), TIMER_STAGED, wait, None) };
    }

    fn draw(&mut self, number: Option<u32>, scale: f32, look: Look) -> Result<Picture> {
        if self.studio.is_none() {
            self.studio = Some(Studio::new()?);
        }
        let studio = self.studio.as_ref().unwrap();
        match number.and_then(|n| self.book.get(n)) {
            Some(case) => {
                let earlier = self.book.earlier(case.number, 3);
                studio.draw(&Page::Case { case, earlier: &earlier, look }, scale)
            }
            None => studio.draw(&Page::Quiet { hotkey: self.hotkey }, scale),
        }
    }

    /// Slides the card in at the bottom right of the screen you are on. It never takes the focus.
    fn show(&mut self, number: Option<u32>) {
        unsafe {
            let mut cursor = POINT::default();
            let _ = GetCursorPos(&mut cursor);
            let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(monitor, &mut info);
            let (mut dpi, mut dpi_y) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
            let scale = dpi as f32 / 96.0;
            let look = Look { stamp: 0.0, ..Default::default() };
            let Ok(picture) = self.draw(number, scale, look) else { return };
            let Ok(surface) = Surface::new(&picture) else { return };
            // The picture has a transparent edge for the shadow, which may hang over the border.
            let edge = (12.0 * scale) as i32;
            let at = POINT {
                x: info.rcWork.right - picture.width as i32 + edge,
                y: info.rcWork.bottom - picture.height as i32 + edge,
            };
            let since = crate::suspects::now();
            self.card.shown = Some(Shown { number, surface, picture, at, scale, since, look });
            self.slide();
            let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
            let _ = SetWindowPos(self.card.window, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
            SetTimer(Some(self.card.window), TIMER_SLIDE, 15, None);
            SetTimer(Some(self.card.window), TIMER_HIDE, STAY_MS, None);
        }
    }

    /// Moves the card into place, then brings the stamp down.
    fn slide(&mut self) {
        let Some(s) = &mut self.card.shown else { return };
        let age = crate::suspects::now() - s.since;
        let p = (age as f32 / SLIDE_MS as f32).min(1.0);
        if p < 1.0 || s.look.stamp == 0.0 {
            let eased = 1.0 - (1.0 - p).powi(3);
            let at = POINT { x: s.at.x, y: s.at.y + ((1.0 - eased) * 18.0 * s.scale) as i32 };
            s.surface.put(self.card.window, at, (eased * 255.0) as u8);
        }
        let down = (age.saturating_sub(STAMP_FROM_MS) as f32 / STAMP_MS as f32).min(1.0);
        if down > 0.0 {
            s.look.stamp = down * down;
            self.redraw();
        }
        if down >= 1.0 {
            let _ = unsafe { KillTimer(Some(self.card.window), TIMER_SLIDE) };
        }
    }

    /// Draws the open card again, in place.
    fn redraw(&mut self) {
        let Some(s) = &self.card.shown else { return };
        let (number, scale, look, bottom) = (s.number, s.scale, s.look, s.at.y + s.picture.height as i32);
        let Ok(picture) = self.draw(number, scale, look) else { return };
        let Ok(surface) = Surface::new(&picture) else { return };
        let window = self.card.window;
        if let Some(s) = &mut self.card.shown {
            s.at.y = bottom - picture.height as i32;
            surface.put(window, s.at, 255);
            s.surface = surface;
            s.picture = picture;
        }
    }

    fn button_at(&self, x: f32, y: f32) -> Option<Button> {
        let all = &self.card.shown.as_ref()?.picture.buttons;
        all.iter().find(|(_, r)| x >= r.left && x < r.right && y >= r.top && y < r.bottom).map(|(b, _)| *b)
    }

    fn hover(&mut self, button: Option<Button>) {
        let Some(s) = &mut self.card.shown else { return };
        if button.is_some() {
            unsafe { SetCursor(LoadCursorW(None, IDC_HAND).ok()) };
        }
        if s.look.hover != button {
            s.look.hover = button;
            self.redraw();
        }
    }

    fn click(&mut self, button: Option<Button>) {
        let Some(case) = self.card.shown.as_ref().and_then(|s| s.number).and_then(|n| self.book.get(n)).cloned() else {
            return self.hide();
        };
        match button {
            Some(Button::Copy) => {
                let done = self.copy_picture(&case).is_ok();
                if let Some(s) = &mut self.card.shown {
                    s.look.copied = done;
                }
                self.redraw();
            }
            Some(Button::ShowFile) => {
                if let Some(path) = &case.path {
                    let select = HSTRING::from(format!("/select,\"{path}\""));
                    unsafe { ShellExecuteW(None, w!("open"), w!("explorer.exe"), &select, None, SW_SHOWNORMAL) };
                }
                self.hide();
            }
            Some(Button::Remedy) => {
                if let Some(remedy) = case.remedy {
                    unsafe {
                        ShellExecuteW(None, w!("open"), &HSTRING::from(remedy.target()), None, None, SW_SHOWNORMAL)
                    };
                }
                self.hide();
            }
            None => self.hide(),
        }
    }

    fn copy_picture(&self, case: &Case) -> Result<()> {
        let studio = self.studio.as_ref().ok_or_else(windows::core::Error::empty)?;
        let picture = studio.draw(&Page::Picture { case }, 2.0)?;
        let png = studio.png(&picture)?;
        unsafe {
            OpenClipboard(Some(self.card.window))?;
            let r = EmptyClipboard()
                .and_then(|()| put_on_clipboard(RegisterClipboardFormatW(w!("PNG")), &png))
                .and_then(|()| put_on_clipboard(CF_DIB.0 as u32, &on_white(&picture)));
            let _ = CloseClipboard();
            r
        }
    }

    fn time_is_up(&mut self) {
        let (mut cursor, mut card) = (POINT::default(), RECT::default());
        unsafe {
            let _ = GetCursorPos(&mut cursor);
            let _ = GetWindowRect(self.card.window, &mut card);
        }
        let reading = cursor.x >= card.left && cursor.x < card.right && cursor.y >= card.top && cursor.y < card.bottom;
        if !reading {
            self.hide();
        }
    }

    fn hide(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.card.window), TIMER_HIDE);
            let _ = KillTimer(Some(self.card.window), TIMER_SLIDE);
            let _ = ShowWindow(self.card.window, SW_HIDE);
        }
        // The drawing libraries are the largest thing in memory, and they are not needed until next time.
        self.card.shown = None;
        self.studio = None;
    }
}

unsafe fn put_on_clipboard(format: u32, data: &[u8]) -> Result<()> {
    unsafe {
        let memory: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, data.len())?;
        std::ptr::copy_nonoverlapping(data.as_ptr(), GlobalLock(memory).cast(), data.len());
        let _ = GlobalUnlock(memory);
        SetClipboardData(format, Some(HANDLE(memory.0))).map(|_| ())
    }
}

/// The picture as a plain bitmap on white, for apps that do not understand PNG.
fn on_white(p: &Picture) -> Vec<u8> {
    let head = header(p.width, p.height as i32);
    let head = unsafe { std::slice::from_raw_parts((&raw const head).cast::<u8>(), size_of::<BITMAPINFOHEADER>()) };
    let mut out = head.to_vec();
    for row in p.pixels.chunks_exact(p.width as usize * 4).rev() {
        for px in row.as_chunks::<4>().0 {
            let rest = 255 - px[3];
            out.extend_from_slice(&[px[0] + rest, px[1] + rest, px[2] + rest, 255]);
        }
    }
    out
}

fn header(width: u32, height: i32) -> BITMAPINFOHEADER {
    BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width as i32,
        biHeight: height,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    }
}

/// A bitmap that Windows can blend onto the screen.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    before: HGDIOBJ,
    size: SIZE,
}

impl Surface {
    fn new(p: &Picture) -> Result<Surface> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO { bmiHeader: header(p.width, -(p.height as i32)), ..Default::default() };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).inspect_err(|_| {
                let _ = DeleteDC(dc);
            })?;
            std::ptr::copy_nonoverlapping(p.pixels.as_ptr(), bits.cast(), p.pixels.len());
            let before = SelectObject(dc, bitmap.into());
            Ok(Surface { dc, bitmap, before, size: SIZE { cx: p.width as i32, cy: p.height as i32 } })
        }
    }

    fn put(&self, window: HWND, at: POINT, alpha: u8) {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            let _ = UpdateLayeredWindow(
                window,
                None,
                Some(&at),
                Some(&self.size),
                Some(self.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.before);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

fn autostart() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN_KEY, NAME, RRF_RT_REG_SZ, None, None, None) }.is_ok()
}

unsafe fn set_autostart(on: bool) {
    unsafe {
        if !on {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN_KEY, NAME);
        } else if let Ok(me) = std::env::current_exe() {
            let command = HSTRING::from(format!("\"{}\" --quiet", me.display()));
            let bytes = (command.len() as u32 + 1) * 2;
            let _ = RegSetKeyValueW(HKEY_CURRENT_USER, RUN_KEY, NAME, REG_SZ.0, Some(command.as_ptr().cast()), bytes);
        }
    }
}
