//! Draws the case file: a mugshot of the app, what it did, and a stamp.
//!
//! Everything is drawn into a bitmap first. The same picture goes to the screen, to the clipboard
//! and into the README.

use std::cell::{Cell, RefCell};
use std::time::SystemTime;

use windows::core::{w, Interface, Result, HSTRING, PCWSTR};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory, ID2D1RenderTarget, ID2D1SolidColorBrush, ID2D1StrokeStyle,
    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_DASH_STYLE_CUSTOM, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES, D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextLayout, IDWriteTextLayout1, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH, DWRITE_FONT_STRETCH_CONDENSED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
    DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA, GUID_WICPixelFormat32bppPBGRA,
    IWICBitmapSource, IWICImagingFactory, WICBitmapCacheOnLoad, WICBitmapDitherTypeNone, WICBitmapEncoderNoCache,
    WICBitmapPaletteTypeCustom, WICBitmapUseAlpha,
};
use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
use windows::Win32::System::Com::{CoCreateInstance, IStream, CLSCTX_INPROC_SERVER, STREAM_SEEK_SET};
use windows::Win32::UI::Shell::{
    IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows_numerics::{Matrix3x2, Vector2};

use crate::case::{ago, ago_short, ordinal, Case, Icon, Kind, Verdict};

const MARGIN: f32 = 26.0;
const WIDTH: f32 = 456.0;
const PAPER_TOP: f32 = MARGIN + 25.0;
const PAPER_HEIGHT: f32 = 180.0;
const ROW: f32 = 23.0;

const INK: u32 = 0x26221D;
const SOFT: u32 = 0x5B5347;
const FAINT: u32 = 0x928672;
const PAPER: u32 = 0xFCF8EE;
const MANILA: u32 = 0xE3C58C;
const MANILA_DARK: u32 = 0x6E5122;
const RED: u32 = 0xC23B2E;
const BLUE: u32 = 0x2F5E8C;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Copy,
    ShowFile,
    Remedy,
}

pub enum Page<'a> {
    /// The card on screen, with the cases before this one.
    Case { case: &'a Case, earlier: &'a [Case], look: Look },
    /// The same card as a picture to share. Other cases stay private.
    Picture { case: &'a Case },
    /// Nothing has happened yet.
    Quiet { hotkey: &'a str },
}

/// What changes while a card is open.
#[derive(Clone, Copy)]
pub struct Look {
    pub hover: Option<Button>,
    pub copied: bool,
    /// How far the stamp has come down: 0 is in the air, 1 is on the paper.
    pub stamp: f32,
}

impl Default for Look {
    fn default() -> Self {
        Look { hover: None, copied: false, stamp: 1.0 }
    }
}

pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Premultiplied BGRA, top row first.
    pub pixels: Vec<u8>,
    /// Where the buttons are, in pixels.
    pub buttons: Vec<(Button, D2D_RECT_F)>,
}

#[derive(Clone, Copy)]
struct Font {
    family: PCWSTR,
    size: f32,
    weight: i32,
    stretch: DWRITE_FONT_STRETCH,
    spacing: f32,
}

const fn font(family: PCWSTR, size: f32, weight: i32) -> Font {
    Font { family, size, weight, stretch: DWRITE_FONT_STRETCH_NORMAL, spacing: 0.0 }
}

const TEXT: PCWSTR = w!("Segoe UI Variable Text");
const DISPLAY: PCWSTR = w!("Segoe UI Variable Display");
const SIGN: PCWSTR = w!("Bahnschrift");
const MONO: PCWSTR = w!("Consolas");
const GLYPHS: PCWSTR = w!("Segoe MDL2 Assets");

#[derive(Clone, Copy, PartialEq)]
enum Align {
    Left,
    Center,
    Right,
}

/// Holds the drawing libraries. Created when the first card is needed.
pub struct Studio {
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    wic: IWICImagingFactory,
    /// The last icon. Asking Windows for one takes longer than drawing the whole card.
    icon: RefCell<Option<(Icon, IWICBitmapSource)>>,
}

struct Canvas<'a> {
    studio: &'a Studio,
    rt: ID2D1RenderTarget,
    scale: f32,
    fade: Cell<f32>,
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }
}

fn point(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

impl Canvas<'_> {
    fn brush(&self, rgb: u32, a: f32) -> Result<ID2D1SolidColorBrush> {
        let part = |shift: u32| ((rgb >> shift) & 0xFF) as f32 / 255.0;
        let color = D2D1_COLOR_F { r: part(16), g: part(8), b: part(0), a: a * self.fade.get() };
        unsafe { self.rt.CreateSolidColorBrush(&color, None) }
    }

    /// Everything drawn inside `f` is turned around a point, and larger by `grow`.
    fn turned(&self, degrees: f32, grow: f32, x: f32, y: f32, f: impl FnOnce() -> Result<()>) -> Result<()> {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (sin, cos, s) = (sin * grow, cos * grow, self.scale);
        let m = Matrix3x2 {
            M11: cos * s,
            M12: sin * s,
            M21: -sin * s,
            M22: cos * s,
            M31: (x - cos * x + sin * y) * s,
            M32: (y - sin * x - cos * y) * s,
        };
        unsafe { self.rt.SetTransform(&m) };
        let r = f();
        self.straight();
        r
    }

    fn straight(&self) {
        let s = self.scale;
        unsafe { self.rt.SetTransform(&Matrix3x2 { M11: s, M12: 0.0, M21: 0.0, M22: s, M31: 0.0, M32: 0.0 }) };
    }

    fn fill(&self, r: D2D_RECT_F, radius: f32, rgb: u32, a: f32) -> Result<()> {
        let shape = D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius };
        unsafe { self.rt.FillRoundedRectangle(&shape, &self.brush(rgb, a)?) };
        Ok(())
    }

    fn outline(&self, r: D2D_RECT_F, radius: f32, width: f32, rgb: u32, a: f32) -> Result<()> {
        let shape = D2D1_ROUNDED_RECT { rect: r, radiusX: radius, radiusY: radius };
        unsafe { self.rt.DrawRoundedRectangle(&shape, &self.brush(rgb, a)?, width, None) };
        Ok(())
    }

    fn dot(&self, x: f32, y: f32, rx: f32, ry: f32, rgb: u32, a: f32) -> Result<()> {
        unsafe {
            self.rt.FillEllipse(&D2D1_ELLIPSE { point: point(x, y), radiusX: rx, radiusY: ry }, &self.brush(rgb, a)?)
        };
        Ok(())
    }

    fn line(&self, a: Vector2, b: Vector2, width: f32, rgb: u32, dashed: bool) -> Result<()> {
        let style: Option<ID2D1StrokeStyle> = if dashed {
            let p = D2D1_STROKE_STYLE_PROPERTIES {
                dashStyle: D2D1_DASH_STYLE_CUSTOM,
                miterLimit: 10.0,
                ..Default::default()
            };
            Some(unsafe { self.studio.d2d.CreateStrokeStyle(&p, Some(&[3.0, 3.0]))? })
        } else {
            None
        };
        unsafe { self.rt.DrawLine(a, b, &self.brush(rgb, 1.0)?, width, style.as_ref()) };
        Ok(())
    }

    /// A soft shadow: thin layers that get stronger towards the middle.
    fn shadow(&self, r: D2D_RECT_F, radius: f32, reach: f32, strength: f32) -> Result<()> {
        let steps = (reach * 1.6) as i32 + 6;
        for i in 1..=steps {
            let inner = i as f32 / steps as f32;
            let grow = reach * (1.0 - inner);
            let down = reach * 0.3;
            let r = D2D_RECT_F {
                left: r.left - grow,
                top: r.top - grow + down,
                right: r.right + grow,
                bottom: r.bottom + grow + down,
            };
            self.fill(r, radius + grow, 0x000000, strength * 2.0 * inner / steps as f32)?;
        }
        Ok(())
    }

    fn layout(&self, s: &str, f: Font, width: f32, align: Align, lines: u32) -> Result<IDWriteTextLayout> {
        let text: Vec<u16> = s.encode_utf16().collect();
        unsafe {
            let dw = &self.studio.dwrite;
            let format = dw.CreateTextFormat(
                f.family,
                None,
                DWRITE_FONT_WEIGHT(f.weight),
                DWRITE_FONT_STYLE_NORMAL,
                f.stretch,
                f.size,
                w!("en-us"),
            )?;
            format.SetWordWrapping(if lines > 1 { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
            format.SetTextAlignment(match align {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            })?;
            let dots = dw.CreateEllipsisTrimmingSign(&format)?;
            let trim =
                DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
            let layout = dw.CreateTextLayout(&text, &format, width, f.size * 1.45 * lines as f32)?;
            layout.SetTrimming(&trim, &dots)?;
            if f.spacing != 0.0 {
                let all = DWRITE_TEXT_RANGE { startPosition: 0, length: text.len() as u32 };
                layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(0.0, f.spacing, 0.0, all)?;
            }
            Ok(layout)
        }
    }

    fn width_of(&self, s: &str, f: Font) -> Result<f32> {
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { self.layout(s, f, 4000.0, Align::Left, 1)?.GetMetrics(&mut m)? };
        Ok(m.widthIncludingTrailingWhitespace)
    }

    #[allow(clippy::too_many_arguments)]
    fn text(&self, s: &str, f: Font, x: f32, y: f32, width: f32, align: Align, lines: u32, rgb: u32) -> Result<()> {
        let layout = self.layout(s, f, width, align, lines)?;
        unsafe {
            self.rt.DrawTextLayout(
                point(x, y),
                &layout,
                &self.brush(rgb, 1.0)?,
                D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            )
        };
        Ok(())
    }

    fn paw(&self, x: f32, y: f32, size: f32, rgb: u32, a: f32) -> Result<()> {
        let s = size / 16.0;
        self.dot(x, y + 3.0 * s, 4.9 * s, 4.0 * s, rgb, a)?;
        for (dx, dy) in [(-5.8, -1.6), (-2.1, -5.0), (2.1, -5.0), (5.8, -1.6)] {
            self.dot(x + dx * s, y + dy * s, 1.75 * s, 2.35 * s, rgb, a)?;
        }
        Ok(())
    }
}

impl Studio {
    pub fn new() -> Result<Studio> {
        unsafe {
            Ok(Studio {
                d2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                dwrite: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
                icon: RefCell::new(None),
            })
        }
    }

    pub fn draw(&self, page: &Page, scale: f32) -> Result<Picture> {
        let earlier = match page {
            Page::Case { earlier, .. } => earlier.len(),
            _ => 0,
        };
        let list = if earlier > 0 { 34.0 + earlier as f32 * ROW } else { 0.0 };
        let footer = match page {
            Page::Quiet { .. } => 12.0,
            _ => 32.0,
        };
        let body = PAPER_HEIGHT + list;
        let width = WIDTH + 2.0 * MARGIN;
        let height = PAPER_TOP + body + footer + MARGIN;
        let (w, h) = ((width * scale).ceil() as u32, (height * scale).ceil() as u32);
        unsafe {
            let bitmap = self.wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let props = D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let c = Canvas {
                studio: self,
                rt: self.d2d.CreateWicBitmapRenderTarget(&bitmap, &props)?,
                scale,
                fade: Cell::new(1.0),
            };
            c.rt.BeginDraw();
            c.rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            c.rt.Clear(Some(&D2D1_COLOR_F::default()));
            c.straight();
            let mut buttons = vec![];
            self.folder(&c, page, body + footer)?;
            match page {
                Page::Case { case, earlier, look } => {
                    self.sheet(&c, case, body, look.stamp)?;
                    self.earlier(&c, earlier)?;
                    buttons = self.buttons(&c, case, look, PAPER_TOP + body)?;
                }
                Page::Picture { case } => {
                    self.sheet(&c, case, body, 1.0)?;
                    let y = PAPER_TOP + body + 8.0;
                    c.text("whodingit", font(SIGN, 12.5, 700), MARGIN + 18.0, y, 120.0, Align::Left, 1, MANILA_DARK)?;
                    c.text(
                        "New ding, who dis?",
                        font(TEXT, 11.5, 400),
                        MARGIN + 18.0,
                        y,
                        WIDTH - 36.0,
                        Align::Right,
                        1,
                        MANILA_DARK,
                    )?;
                }
                Page::Quiet { hotkey } => self.quiet(&c, hotkey, body)?,
            }
            c.rt.EndDraw(None, None)?;
            let stride = w * 4;
            let mut pixels = vec![0u8; (stride * h) as usize];
            bitmap.CopyPixels(std::ptr::null(), stride, &mut pixels)?;
            Ok(Picture { width: w, height: h, pixels, buttons })
        }
    }

    fn folder(&self, c: &Canvas, page: &Page, height: f32) -> Result<()> {
        let back = rect(MARGIN, MARGIN + 17.0, WIDTH, height + 8.0);
        c.shadow(back, 10.0, 20.0, 0.34)?;
        c.fill(rect(MARGIN + 12.0, MARGIN, 118.0, 40.0), 8.0, MANILA, 1.0)?;
        c.fill(back, 10.0, MANILA, 1.0)?;
        let label = match page {
            Page::Case { case, .. } | Page::Picture { case } => format!("CASE {:04}", case.number),
            Page::Quiet { .. } => "NO OPEN CASES".into(),
        };
        let f = Font { spacing: 0.9, ..font(SIGN, 11.5, 700) };
        c.text(&label, f, MARGIN + 12.0, MARGIN + 3.0, 118.0, Align::Center, 1, MANILA_DARK)
    }

    fn paper(&self, c: &Canvas, height: f32) -> Result<()> {
        let sheet = rect(MARGIN + 7.0, PAPER_TOP, WIDTH - 14.0, height);
        c.shadow(sheet, 5.0, 4.0, 0.2)?;
        c.fill(sheet, 5.0, PAPER, 1.0)
    }

    fn sheet(&self, c: &Canvas, case: &Case, height: f32, stamp: f32) -> Result<()> {
        self.paper(c, height)?;
        self.mugshot(c, &case.icon, &case.exe)?;

        let (x, width) = (MARGIN + 162.0, WIDTH - 162.0 - 24.0);
        let y = PAPER_TOP;
        c.text(
            case.headline(),
            Font { spacing: 0.8, ..font(SIGN, 11.5, 600) },
            x,
            y + 17.0,
            width,
            Align::Left,
            1,
            FAINT,
        )?;

        let mut name = font(DISPLAY, 29.0, 700);
        while name.size > 19.0 && c.width_of(&case.who, name)? > width {
            name.size -= 1.0;
        }
        c.text(&case.who, name, x, y + 33.0 + (29.0 - name.size) * 0.6, width, Align::Left, 1, INK)?;

        let since = ago(SystemTime::now().duration_since(case.when).unwrap_or_default());
        let what = match case.lasted {
            Some(d) if case.kind == Kind::Sound && case.what == "Played a sound" => {
                format!("Played a sound for {}", crate::case::span(d))
            }
            _ => case.what.clone(),
        };
        let body = font(TEXT, 13.0, 400);
        c.text(&what, body, x, y + 73.0, width, Align::Left, 1, SOFT)?;
        let record = match case.offenses {
            1 => format!("{since}, first offense"),
            n => format!("{since}, {} offense", ordinal(n)),
        };
        c.text(&capitalized(&record), body, x, y + 92.0, width, Align::Left, 1, SOFT)?;
        if let Some(by) = &case.started_by {
            c.text(&format!("Started by {by}"), body, x, y + 111.0, width, Align::Left, 1, SOFT)?;
        }
        self.stamp(c, case, y + PAPER_HEIGHT - 25.0, stamp)
    }

    fn stamp(&self, c: &Canvas, case: &Case, y: f32, down: f32) -> Result<()> {
        if down <= 0.0 {
            return Ok(());
        }
        let rgb = if case.verdict == Verdict::Caught { RED } else { BLUE };
        let f = Font { stretch: DWRITE_FONT_STRETCH_CONDENSED, spacing: 1.1, ..font(SIGN, 17.0, 700) };
        let text = c.width_of(case.stamp(), f)?;
        let (w, h) = (text + 46.0, 31.0);
        let x = MARGIN + WIDTH - 30.0 - w;
        c.fade.set(down);
        let grow = 1.0 + 0.7 * (1.0 - down);
        let done = c.turned(-4.0, grow, x + w / 2.0, y, || {
            c.outline(rect(x, y - h / 2.0, w, h), 5.0, 2.2, rgb, 0.88)?;
            c.outline(rect(x + 3.4, y - h / 2.0 + 3.4, w - 6.8, h - 6.8), 3.0, 0.8, rgb, 0.7)?;
            c.paw(x + 19.0, y - 0.5, 15.0, rgb, 0.88)?;
            c.text(case.stamp(), f, x + 32.0, y - 12.6, text + 6.0, Align::Left, 1, rgb)
        });
        c.fade.set(1.0);
        done
    }

    /// The app's icon in front of a height chart, holding a sign with its file name.
    fn mugshot(&self, c: &Canvas, icon: &Icon, exe: &str) -> Result<()> {
        let (x, y, w, h) = (MARGIN + 24.0, PAPER_TOP + 17.0, 116.0, 141.0);
        c.turned(-2.6, 1.0, x + w / 2.0, y + h / 2.0, || {
            c.shadow(rect(x, y, w, h), 3.0, 7.0, 0.36)?;
            c.fill(rect(x, y, w, h), 3.0, 0xFFFFFF, 1.0)?;
            let (px, py, pw, ph) = (x + 7.0, y + 7.0, w - 14.0, 108.0);
            c.fill(rect(px, py, pw, ph), 1.5, 0xCDD5D8, 1.0)?;
            for i in 0..6 {
                let ly = py + 10.0 + i as f32 * 16.0;
                c.line(point(px, ly), point(px + pw, ly), if i % 2 == 0 { 1.2 } else { 0.6 }, 0xAAB5BA, false)?;
            }
            let side = 62.0;
            let spot = rect(px + (pw - side) / 2.0, py + 15.0, side, side);
            c.dot(px + pw / 2.0, py + 15.0 + side + 1.0, side * 0.42, 3.4, 0x2A3338, 0.18)?;
            let glyph = if let Icon::Glyph(g) = icon { Some(g.to_string()) } else { None };
            match (glyph, self.icon(c, icon)) {
                (Some(g), _) => c.text(&g, font(GLYPHS, 56.0, 400), px, py + 19.0, pw, Align::Center, 1, 0x3E4A50)?,
                (None, Ok(bitmap)) => unsafe {
                    c.rt.DrawBitmap(&bitmap, Some(&spot), 1.0, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None)
                },
                (None, Err(_)) => c.text("?", font(SIGN, 46.0, 700), px, py + 13.0, pw, Align::Center, 1, 0x6C7A80)?,
            }
            let sign = rect(px + 5.0, py + ph - 25.0, pw - 10.0, 19.0);
            c.shadow(sign, 2.0, 3.0, 0.4)?;
            c.fill(sign, 2.0, 0x23272A, 1.0)?;
            let mut f = font(MONO, 11.0, 400);
            while f.size > 7.5 && c.width_of(exe, f)? > pw - 18.0 {
                f.size -= 0.5;
            }
            c.text(
                exe,
                f,
                sign.left + 4.0,
                sign.top + (19.0 - f.size * 1.18) / 2.0,
                pw - 18.0,
                Align::Center,
                1,
                0xF2F4F4,
            )?;
            c.text(
                "WHODINGIT P.D.",
                Font { spacing: 0.8, ..font(SIGN, 8.0, 600) },
                px,
                py + ph + 6.0,
                pw,
                Align::Center,
                1,
                0x9AA3A7,
            )
        })
    }

    fn icon(&self, c: &Canvas, icon: &Icon) -> Result<ID2D1Bitmap> {
        let mut last = self.icon.borrow_mut();
        let source = match last.take().filter(|(i, _)| i == icon) {
            Some((_, source)) => source,
            None => self.fetch_icon(icon)?,
        };
        let bitmap = unsafe { c.rt.CreateBitmapFromWicBitmap(&source, None) };
        *last = Some((icon.clone(), source));
        bitmap
    }

    fn fetch_icon(&self, icon: &Icon) -> Result<IWICBitmapSource> {
        let place = match icon {
            Icon::File(path) => path.clone(),
            Icon::App(id) => format!(r"shell:AppsFolder\{id}"),
            Icon::Glyph(_) | Icon::Unknown => return Err(windows::core::Error::empty()),
        };
        unsafe {
            let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(place), None)?;
            let bitmap = item.GetImage(SIZE { cx: 128, cy: 128 }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)?;
            let source = self.wic.CreateBitmapFromHBITMAP(bitmap, Default::default(), WICBitmapUseAlpha);
            let _ = DeleteObject(bitmap.into());
            let convert = self.wic.CreateFormatConverter()?;
            let format = &GUID_WICPixelFormat32bppPBGRA;
            convert.Initialize(&source?, format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            self.wic.CreateBitmapFromSource(&convert, WICBitmapCacheOnLoad)?.cast()
        }
    }

    fn earlier(&self, c: &Canvas, cases: &[Case]) -> Result<()> {
        if cases.is_empty() {
            return Ok(());
        }
        let (x, width) = (MARGIN + 24.0, WIDTH - 48.0);
        let top = PAPER_TOP + PAPER_HEIGHT;
        c.line(point(x, top), point(x + width, top), 1.0, 0xCDBF9F, true)?;
        c.text("EARLIER", Font { spacing: 0.8, ..font(SIGN, 10.0, 600) }, x, top + 9.0, width, Align::Left, 1, FAINT)?;
        for (i, case) in cases.iter().enumerate() {
            let y = top + 26.0 + i as f32 * ROW;
            let label = match case.kind {
                Kind::Sound => "ding",
                Kind::Flash => "black window",
                Kind::Focus => "took focus",
            };
            let since = ago_short(SystemTime::now().duration_since(case.when).unwrap_or_default());
            c.text(label, font(TEXT, 12.0, 400), x, y, 92.0, Align::Left, 1, FAINT)?;
            let (name, left, room) = (font(TEXT, 12.5, 600), x + 92.0, width - 92.0 - 44.0);
            c.text(&case.who, name, left, y - 0.3, room, Align::Left, 1, INK)?;
            if let Some(ran) = &case.ran {
                let used = c.width_of(&case.who, name)? + 7.0;
                // Two or three letters would be no help.
                if room - used > 30.0 {
                    c.text(ran, font(TEXT, 12.0, 400), left + used, y, room - used, Align::Left, 1, SOFT)?;
                }
            }
            c.text(&since, font(TEXT, 12.0, 400), x, y, width, Align::Right, 1, FAINT)?;
        }
        Ok(())
    }

    fn buttons(&self, c: &Canvas, case: &Case, look: &Look, y: f32) -> Result<Vec<(Button, D2D_RECT_F)>> {
        let mut out = vec![];
        let mut right = MARGIN + WIDTH - 14.0;
        let mut all = vec![(Button::Copy, if look.copied { "Copied" } else { "Copy picture" })];
        if case.path.is_some() {
            all.push((Button::ShowFile, "Show file"));
        }
        if let Some(remedy) = case.remedy {
            all.push((Button::Remedy, remedy.label()));
        }
        for (button, label) in all {
            let f = font(TEXT, 12.0, 600);
            let w = c.width_of(label, f)? + 20.0;
            let x = if button == Button::Remedy { MARGIN + 14.0 } else { right - w };
            let r = rect(x, y + 4.0, w, 23.0);
            if look.hover == Some(button) {
                c.fill(r, 5.0, 0xF6E6C4, 1.0)?;
            }
            c.text(label, f, r.left, r.top + 3.0, w, Align::Center, 1, MANILA_DARK)?;
            let s = c.scale;
            out.push((
                button,
                D2D_RECT_F { left: r.left * s, top: r.top * s, right: r.right * s, bottom: r.bottom * s },
            ));
            right -= w + 4.0;
        }
        Ok(out)
    }

    fn quiet(&self, c: &Canvas, hotkey: &str, height: f32) -> Result<()> {
        self.paper(c, height)?;
        let me = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
        self.mugshot(c, &Icon::File(me), "on duty")?;
        let (x, width) = (MARGIN + 162.0, WIDTH - 162.0 - 24.0);
        let y = PAPER_TOP;
        c.text(
            "THE DETECTIVE IS IN",
            Font { spacing: 0.8, ..font(SIGN, 11.5, 600) },
            x,
            y + 17.0,
            width,
            Align::Left,
            1,
            FAINT,
        )?;
        c.text("All quiet", font(DISPLAY, 29.0, 700), x, y + 33.0, width, Align::Left, 1, INK)?;
        let help = format!("Next time something dings, flashes or grabs your focus, press {hotkey}.");
        c.text(&help, font(TEXT, 13.0, 400), x, y + 76.0, width, Align::Left, 3, SOFT)
    }

    /// Encodes a picture as PNG.
    pub fn png(&self, p: &Picture) -> Result<Vec<u8>> {
        unsafe {
            let stream: IStream = CreateStreamOnHGlobal(Default::default(), true)?;
            let encoder = self.wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
            let mut frame = None;
            encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
            let frame = frame.unwrap();
            frame.Initialize(None)?;
            frame.SetSize(p.width, p.height)?;
            let source: IWICBitmapSource = self
                .wic
                .CreateBitmapFromMemory(p.width, p.height, &GUID_WICPixelFormat32bppPBGRA, p.width * 4, &p.pixels)?
                .cast()?;
            let convert = self.wic.CreateFormatConverter()?;
            convert.Initialize(
                &source,
                &GUID_WICPixelFormat32bppBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )?;
            frame.WriteSource(&convert, std::ptr::null())?;
            frame.Commit()?;
            encoder.Commit()?;
            let mut end = 0;
            stream.Seek(0, windows::Win32::System::Com::STREAM_SEEK_END, Some(&mut end))?;
            stream.Seek(0, STREAM_SEEK_SET, None)?;
            let mut out = vec![0u8; end as usize];
            stream.Read(out.as_mut_ptr().cast(), end as u32, None).ok()?;
            Ok(out)
        }
    }
}

fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}
