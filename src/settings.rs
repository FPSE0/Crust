//! The settings window: groups on the left, their names and values on the right, drawn by the app itself. It exists only while open.

use crate::config::{self, Config, Hotkey};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::{
    FillModeAlternate, GdipAddPathArc, GdipClosePathFigure, GdipCreateFontFromDC, GdipCreateFromHDC, GdipCreateLineBrush, GdipCreatePath, GdipCreatePen1,
    GdipCreateSolidFill, GdipDeleteBrush, GdipDeleteFont, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen, GdipDrawLine,
    GdipDrawPath, GdipDrawString, GdipFillEllipse, GdipFillPath, GdipSetSmoothingMode, GdipSetTextRenderingHint, GdipStringFormatGetGenericTypographic, GdiplusShutdown, GdiplusStartup,
    GdiplusStartupInput, GpGraphics, PointF, RectF, SmoothingModeAntiAlias, TextRenderingHintAntiAliasGridFit, UnitPixel,
    WrapModeTileFlipXY,
};
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Result, w};

// Colours as 0xRRGGBB.
const BACK: u32 = 0x111113;
const SIDE: u32 = 0x0C0C0E;
const LINE: u32 = 0x222226;
const SELECTED: u32 = 0x1F1F23;
const TEXT: u32 = 0xE8E8EA;
const WHITE: u32 = 0xFFFFFF;
const DIM: u32 = 0x8E8E94;
const TRACK: u32 = 0x3A3A3F;
/// The middle of the orange in the app's icon.
const ACCENT: u32 = 0xF0702C;
const ERROR: u32 = 0xFF7070;

// Positions are for a 96 DPI screen and scaled when used.
const WIDTH: i32 = 620;
const HEIGHT: i32 = 528;
const HEADER_HEIGHT: i32 = 56;
const SIDE_WIDTH: i32 = 168;
const LEFT: i32 = 192;
const RIGHT: i32 = 600;

/// Every group: its name, its icon and where the lines between its rows are.
const PAGES: [(&str, &str, &[i32]); 5] = [
    ("Recording", "\u{E714}", &[132, 212, 256, 300, 344, 388]),
    ("Sound", "\u{E720}", &[108]),
    ("Hotkeys", "\u{E765}", &[108, 152, 196]),
    ("App", "\u{E713}", &[108, 152, 196]),
    ("Clips", "\u{E8B2}", &[]),
];
const RECORDING: usize = 0;
const SOUND: usize = 1;
const HOTKEYS: usize = 2;
const APP: usize = 3;
const CLIPS: usize = 4;
/// Controls with this are on every page.
const ALL: usize = 5;
/// How many of the newest clips are listed.
const LISTED: usize = 8;

// Fonts, in the order they are created.
const TITLE: usize = 0;
const PLAIN: usize = 1;
const SMALL: usize = 2;
const HEADING: usize = 3;
const ICON: usize = 4;

const BITRATES: std::ops::RangeInclusive<u32> = 1..=150;
const QUALITIES: [(u32, &str); 5] =
    [(5, "Very low"), (10, "Low"), (20, "Medium"), (28, "High"), (50, "Very high")];
const RATES: [u32; 4] = [30, 60, 120, 144];
/// None is the game's own size.
const SIZES: [Option<(u32, u32)>; 5] =
    [None, Some((1280, 720)), Some((1920, 1080)), Some((2560, 1440)), Some((3840, 2160))];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Item {
    /// Opens a group.
    Page(usize),
    Close,
    Stretch,
    Hevc,
    Length,
    Quality,
    Resolution,
    Rate,
    Bitrate,
    Mic,
    MicVolume,
    SaveKey,
    RecordKey,
    OnOffKey,
    DiscordKey,
    Startup,
    Auto,
    Browse,
    Storage,
    /// Plays a clip of the list.
    Play(usize),
    /// Copies it for Discord.
    ForDiscord(usize),
    Folder,
    Save,
    Cancel,
}

use Item::*;

/// Every control, its page and its clickable area (left, top, right, bottom), in Tab order.
const ITEMS: [(Item, usize, [i32; 4]); 42] = [
    (Page(RECORDING), ALL, [10, 64, 158, 100]),
    (Page(SOUND), ALL, [10, 102, 158, 138]),
    (Page(HOTKEYS), ALL, [10, 140, 158, 176]),
    (Page(APP), ALL, [10, 178, 158, 214]),
    (Page(CLIPS), ALL, [10, 216, 158, 252]),
    (Length, RECORDING, [191, 100, 601, 124]),
    (Bitrate, RECORDING, [191, 182, 601, 206]),
    (Quality, RECORDING, [440, 220, 600, 248]),
    (Resolution, RECORDING, [440, 264, 600, 292]),
    (Rate, RECORDING, [440, 308, 600, 336]),
    (Stretch, RECORDING, [564, 352, 600, 380]),
    (Hevc, RECORDING, [564, 396, 600, 424]),
    (Mic, SOUND, [564, 72, 600, 100]),
    (MicVolume, SOUND, [191, 144, 601, 168]),
    (RecordKey, HOTKEYS, [440, 72, 600, 100]),
    (SaveKey, HOTKEYS, [440, 116, 600, 144]),
    (DiscordKey, HOTKEYS, [440, 160, 600, 188]),
    (OnOffKey, HOTKEYS, [440, 204, 600, 232]),
    (Browse, APP, [330, 72, 600, 100]),
    (Storage, APP, [440, 116, 600, 144]),
    (Startup, APP, [564, 160, 600, 188]),
    (Auto, APP, [564, 204, 600, 232]),
    (Play(0), CLIPS, [192, 72, 460, 100]),
    (ForDiscord(0), CLIPS, [470, 72, 600, 100]),
    (Play(1), CLIPS, [192, 116, 460, 144]),
    (ForDiscord(1), CLIPS, [470, 116, 600, 144]),
    (Play(2), CLIPS, [192, 160, 460, 188]),
    (ForDiscord(2), CLIPS, [470, 160, 600, 188]),
    (Play(3), CLIPS, [192, 204, 460, 232]),
    (ForDiscord(3), CLIPS, [470, 204, 600, 232]),
    (Play(4), CLIPS, [192, 248, 460, 276]),
    (ForDiscord(4), CLIPS, [470, 248, 600, 276]),
    (Play(5), CLIPS, [192, 292, 460, 320]),
    (ForDiscord(5), CLIPS, [470, 292, 600, 320]),
    (Play(6), CLIPS, [192, 336, 460, 364]),
    (ForDiscord(6), CLIPS, [470, 336, 600, 364]),
    (Play(7), CLIPS, [192, 380, 460, 408]),
    (ForDiscord(7), CLIPS, [470, 380, 600, 408]),
    (Folder, CLIPS, [192, 424, 460, 452]),
    (Save, ALL, [508, 476, 600, 508]),
    (Cancel, ALL, [420, 476, 500, 508]),
    (Close, ALL, [572, 10, 608, 46]),
];

fn area(item: Item) -> [i32; 4] {
    ITEMS.iter().find(|(i, ..)| *i == item).unwrap().2
}

/// The controls that can be used while a page is open.
fn on_page(page: usize) -> impl Iterator<Item = (self::Item, [i32; 4])> {
    ITEMS.iter().filter(move |(_, p, _)| *p == page || *p == ALL).map(|(i, _, a)| (*i, *a))
}

/// The line a slider's knob moves along: left and right end.
fn track(item: Item) -> (i32, i32) {
    let [l, _, r, _] = area(item);
    (l + 8, r - 8)
}

/// The settings being edited.
#[derive(Clone, PartialEq, Debug)]
struct Draft {
    config: Config,
}

impl Draft {
    fn new(config: &Config) -> Self {
        Draft { config: config.clone() }
    }

    /// Moves a value one step, for the arrow buttons and arrow keys.
    fn step(&mut self, item: Item, up: bool) {
        let c = &mut self.config;
        let nudge = |value: u32, by: u32| if up { value + by } else { value.saturating_sub(by) };
        match item {
            Length => {
                c.replay_seconds = nudge(c.replay_seconds, 5).clamp(*config::SECONDS.start(), *config::SECONDS.end())
            }
            Bitrate => c.bitrate_mbps = nudge(c.bitrate_mbps, 1).clamp(*BITRATES.start(), *BITRATES.end()),
            Quality => c.bitrate_mbps = next(&QUALITIES.map(|q| q.0), c.bitrate_mbps, up),
            Rate => c.fps = next(&RATES, c.fps, up),
            Resolution => c.video_size = next(&SIZES, c.video_size, up),
            // The game's own size has nothing to stretch.
            Stretch if c.video_size.is_some() => c.stretch = !c.stretch,
            Hevc => c.hevc = !c.hevc,
            Storage => c.drive = up,
            Mic => c.mic = !c.mic,
            Startup => c.autostart = !c.autostart,
            Auto => c.auto_on_off = !c.auto_on_off,
            MicVolume if c.mic => {
                c.mic_volume = nudge(c.mic_volume, 5).clamp(*config::MIC_VOLUMES.start(), *config::MIC_VOLUMES.end())
            }
            _ => {}
        }
    }

    /// Sets a slider from a mouse position.
    fn slide(&mut self, item: Item, x: i32) {
        let (left, right) = track(item);
        let part = ((x - left) as f32 / (right - left) as f32).clamp(0.0, 1.0);
        let value = |r: std::ops::RangeInclusive<u32>| (*r.start() as f32 + part * (r.end() - r.start()) as f32).round() as u32;
        match item {
            Length => self.config.replay_seconds = value(config::SECONDS).next_multiple_of(5).min(*config::SECONDS.end()),
            Bitrate => self.config.bitrate_mbps = value(BITRATES),
            MicVolume if self.config.mic => self.config.mic_volume = value(config::MIC_VOLUMES) / 5 * 5,
            _ => {}
        }
    }

    /// Where the slider knob is, from 0 to 1.
    fn part(&self, item: Item) -> f32 {
        let (value, range) = match item {
            Length => (self.config.replay_seconds, config::SECONDS),
            MicVolume => (self.config.mic_volume, config::MIC_VOLUMES),
            _ => (self.config.bitrate_mbps, BITRATES),
        };
        (value - range.start()) as f32 / (range.end() - range.start()) as f32
    }

    fn label(&self, item: Item) -> String {
        let c = &self.config;
        match item {
            Length => format!("{}:{:02}", c.replay_seconds / 60, c.replay_seconds % 60),
            Bitrate => format!("{} Mbps", c.bitrate_mbps),
            MicVolume => format!("{}%", c.mic_volume),
            Quality => {
                QUALITIES.iter().find(|q| q.0 == c.bitrate_mbps).map_or("Custom", |q| q.1).into()
            }
            Rate => format!("{} FPS", c.fps),
            Storage => if c.drive { "Drive" } else { "RAM" }.into(),
            Resolution => size_name(c.video_size),
            SaveKey => c.save_key.text.clone(),
            RecordKey => c.record_key.text.clone(),
            OnOffKey => c.on_off_key.text.clone(),
            DiscordKey => c.discord_key.text.clone(),
            _ => String::new(),
        }
    }
}

fn size_name(size: Option<(u32, u32)>) -> String {
    match size {
        None => "In-game".into(),
        Some((3840, 2160)) => "4K".into(),
        size @ Some((_, h)) if SIZES.contains(&size) => format!("{h}p"),
        Some((w, h)) => format!("{w} x {h}"),
    }
}

/// The nearest listed value above or below. Stays put at the ends.
fn next<T: PartialOrd + Copy>(list: &[T], current: T, up: bool) -> T {
    let found = if up { list.iter().find(|v| **v > current) } else { list.iter().rev().find(|v| **v < current) };
    found.copied().unwrap_or(current)
}

struct Form {
    window: HWND,
    dpi: i32,
    gdi_plus: usize,
    fonts: [HFONT; 5],
    /// The group that is open.
    page: Cell<usize>,
    file: PathBuf,
    original: Config,
    draft: RefCell<Draft>,
    /// Shown in red at the bottom.
    error: RefCell<String>,
    focus: Cell<Option<Item>>,
    /// The focus outline shows only for people using the keyboard.
    keyboard: Cell<bool>,
    dragging: Cell<Option<Item>>,
    /// The hotkey box waiting for a key press.
    listening: Cell<Option<Item>>,
    /// The newest clips, looked up when their page is opened.
    clips: RefCell<Vec<PathBuf>>,
    on_active: Box<dyn Fn(bool)>,
    on_close: Box<dyn Fn(bool)>,
}

thread_local! {
    // Shared out as Rc, because the folder picker delivers more messages to this window while open.
    static FORM: RefCell<Option<Rc<Form>>> = const { RefCell::new(None) };
}

fn form() -> Option<Rc<Form>> {
    FORM.with_borrow(|f| f.clone())
}

/// Shows the window. `on_active` tells whether the user is in it, and `on_close` whether new settings were saved.
pub fn open(
    file: &Path,
    config: &Config,
    on_active: impl Fn(bool) + 'static,
    on_close: impl Fn(bool) + 'static,
) -> Result<()> {
    if let Some(f) = form() {
        let _ = unsafe { SetForegroundWindow(f.window) };
        return Ok(());
    }
    unsafe {
        // Shrinks to fit between the taskbar and the top of a small laptop screen.
        let mut desk = RECT::default();
        let flags = SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0);
        SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut desk as *mut _ as _), flags)?;
        let dpi = (GetDpiForSystem() as i32)
            .min((desk.bottom - desk.top) * 96 / HEIGHT)
            .min((desk.right - desk.left) * 96 / WIDTH);
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        // Fails harmlessly when it is already registered.
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            hIcon: LoadIconW(Some(instance), windows::core::PCWSTR(1 as _))?,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: w!("CrustSettings"),
            ..Default::default()
        });
        let (width, height) = (WIDTH * dpi / 96, HEIGHT * dpi / 96);
        let window = CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("CrustSettings"),
            w!("Crust settings"),
            WS_POPUP | WS_SYSMENU,
            (desk.left + desk.right - width) / 2,
            (desk.top + desk.bottom - height) / 2,
            width,
            height,
            None,
            None,
            Some(instance),
            None,
        )?;
        // Rounded corners on Windows 11. Older versions ignore it.
        let round = 2u32;
        let _ = DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE, &round as *const _ as _, 4);

        let mut gdi_plus = 0;
        let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        GdiplusStartup(&mut gdi_plus, &input, std::ptr::null_mut());

        let font = |size: i32, weight: i32, face: &str| {
            let mut f = LOGFONTW { lfHeight: -size * dpi / 96, lfWeight: weight, ..Default::default() };
            f.lfQuality = CLEARTYPE_QUALITY;
            for (to, from) in f.lfFaceName.iter_mut().zip(face.encode_utf16()) {
                *to = from;
            }
            CreateFontIndirectW(&f)
        };
        FORM.set(Some(Rc::new(Form {
            window,
            dpi,
            gdi_plus,
            fonts: [
                font(16, 600, "Segoe UI"),
                font(14, 400, "Segoe UI"),
                font(12, 400, "Segoe UI"),
                font(18, 600, "Segoe UI"),
                font(16, 400, "Segoe MDL2 Assets"),
            ],
            page: Cell::new(RECORDING),
            file: file.into(),
            original: config.clone(),
            draft: RefCell::new(Draft::new(config)),
            error: RefCell::default(),
            focus: Cell::new(None),
            keyboard: Cell::new(false),
            dragging: Cell::new(None),
            listening: Cell::new(None),
            clips: RefCell::default(),
            on_active: Box::new(on_active),
            on_close: Box::new(on_close),
        })));
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
    }
    Ok(())
}

fn color(rgb: u32) -> COLORREF {
    COLORREF((rgb & 0xFF) << 16 | rgb & 0xFF00 | rgb >> 16)
}

const CENTER: DRAW_TEXT_FORMAT = DRAW_TEXT_FORMAT(DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0);

/// Draws one frame of the window.
struct Painter<'a> {
    form: &'a Form,
    dc: HDC,
    graphics: *mut GpGraphics,
}

impl Painter<'_> {
    fn px(&self, n: i32) -> i32 {
        n * self.form.dpi / 96
    }

    fn fill(&self, [l, t, r, b]: [i32; 4], rgb: u32) {
        let rect = RECT { left: self.px(l), top: self.px(t), right: self.px(r), bottom: self.px(b) };
        unsafe {
            let brush = CreateSolidBrush(color(rgb));
            FillRect(self.dc, &rect, brush);
            let _ = DeleteObject(brush.into());
        }
    }

    /// A box with round corners, filled or as an outline.
    fn round(&self, [l, t, r, b]: [i32; 4], radius: i32, rgb: u32, filled: bool) {
        let [l, t, r, b] = [l, t, r, b].map(|n| self.px(n) as f32);
        let d = (self.px(radius) * 2) as f32;
        unsafe {
            let mut path = std::ptr::null_mut();
            GdipCreatePath(FillModeAlternate, &mut path);
            for (x, y, start) in [(l, t, 180.0), (r - d, t, 270.0), (r - d, b - d, 0.0), (l, b - d, 90.0)] {
                GdipAddPathArc(path, x, y, d, d, start, 90.0);
            }
            GdipClosePathFigure(path);
            if filled {
                let mut brush = std::ptr::null_mut();
                GdipCreateSolidFill(0xFF000000 | rgb, &mut brush);
                GdipFillPath(self.graphics, brush as _, path);
                GdipDeleteBrush(brush as _);
            } else {
                let mut pen = std::ptr::null_mut();
                GdipCreatePen1(0xFF000000 | rgb, 1.6 * self.form.dpi as f32 / 96.0, UnitPixel, &mut pen);
                GdipDrawPath(self.graphics, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }
    fn text(&self, text: &str, [l, t, r, b]: [i32; 4], font: usize, rgb: u32, format: DRAW_TEXT_FORMAT) {
        let mut rect = RECT { left: self.px(l), top: self.px(t), right: self.px(r), bottom: self.px(b) };
        let mut text: Vec<u16> = text.encode_utf16().collect();
        if text.is_empty() {
            return;
        }
        unsafe {
            SelectObject(self.dc, self.form.fonts[font].into());
            SetTextColor(self.dc, color(rgb));
            DrawTextW(self.dc, &mut text, &mut rect, format | DT_NOPREFIX);
        }
    }

    /// Smooth filled circle.
    fn circle(&self, x: i32, y: i32, radius: i32, rgb: u32) {
        let (x, y, r) = (self.px(x) as f32, self.px(y) as f32, self.px(radius) as f32);
        unsafe {
            let mut brush = std::ptr::null_mut();
            GdipCreateSolidFill(0xFF000000 | rgb, &mut brush);
            GdipFillEllipse(self.graphics, brush as _, x - r, y - r, r * 2.0, r * 2.0);
            GdipDeleteBrush(brush as _);
        }
    }

    /// Smooth connected lines.
    fn lines(&self, points: &[(i32, i32)], rgb: u32) {
        unsafe {
            let mut pen = std::ptr::null_mut();
            GdipCreatePen1(0xFF000000 | rgb, 1.6 * self.form.dpi as f32 / 96.0, UnitPixel, &mut pen);
            for p in points.windows(2) {
                let [a, b] = [p[0], p[1]].map(|(x, y)| (self.px(x) as f32, self.px(y) as f32));
                GdipDrawLine(self.graphics, pen, a.0, a.1, b.0, b.1);
            }
            GdipDeletePen(pen);
        }
    }

    /// The logo and the name, with "rust" in the colors of the logo.
    fn title(&self) {
        const LOGO: i32 = 24;
        const START: i32 = 20;
        let left = START + LOGO + 8;
        self.text("C", [left, 0, 300, HEADER_HEIGHT], TITLE, TEXT, DT_VCENTER | DT_SINGLELINE);
        unsafe {
            if let Ok(icon) = crate::load_icon(5, self.px(LOGO)) {
                let (x, y, size) = (self.px(START), self.px((HEADER_HEIGHT - LOGO) / 2), self.px(LOGO));
                let _ = DrawIconEx(self.dc, x, y, icon, size, size, 0, None, DI_NORMAL);
                let _ = DestroyIcon(icon);
            }
            // The title font is still selected.
            let mut c = SIZE::default();
            let _ = GetTextExtentPoint32W(self.dc, &[b'C' as u16], &mut c);
            let (x, y) = ((self.px(left) + c.cx) as f32, (self.px(HEADER_HEIGHT) - c.cy) as f32 / 2.0);
            let (from, to) = (PointF { X: x, Y: y }, PointF { X: x + self.px(34) as f32, Y: y + c.cy as f32 });
            let (mut font, mut format, mut brush) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            GdipCreateFontFromDC(self.dc, &mut font);
            GdipStringFormatGetGenericTypographic(&mut format);
            GdipCreateLineBrush(&from, &to, 0xFFFFC04D, 0xFFE8401C, WrapModeTileFlipXY, &mut brush);
            GdipSetTextRenderingHint(self.graphics, TextRenderingHintAntiAliasGridFit);
            let place = RectF { X: x, Y: y, Width: 200.0, Height: 100.0 };
            GdipDrawString(self.graphics, w!("rust"), -1, font, &place, format, brush as _);
            GdipDeleteBrush(brush as _);
            GdipDeleteFont(font);
        }
    }

    fn name(&self, item: Item, name: &str, rgb: u32) {
        let [_, t, _, b] = area(item);
        self.text(name, [LEFT, t, 436, b], PLAIN, rgb, DT_VCENTER | DT_SINGLELINE);
    }

    /// A name and value with a slider under them, and maybe a small note with its color in between.
    fn slider(&self, item: Item, name: &str, draft: &Draft, note: Option<(&str, u32)>) {
        let [_, t, _, b] = area(item);
        let usable = item != MicVolume || draft.config.mic;
        let (rgb, accent, knob_rgb) = if usable { (TEXT, ACCENT, WHITE) } else { (DIM, TRACK, DIM) };
        let top = if note.is_some() { t - 42 } else { t - 24 };
        self.text(name, [LEFT, top, 436, top + 20], PLAIN, rgb, DT_LEFT);
        self.text(&draft.label(item), [436, top, RIGHT, top + 20], PLAIN, rgb, DT_RIGHT);
        if let Some((note, rgb)) = note {
            self.text(note, [LEFT, top + 20, RIGHT, top + 38], SMALL, rgb, DT_LEFT);
        }
        let y = (t + b) / 2;
        let (left, right) = track(item);
        let knob = left + (draft.part(item) * (right - left) as f32) as i32;
        self.fill([left, y - 1, right, y + 2], TRACK);
        self.fill([left, y - 1, knob, y + 2], accent);
        self.circle(knob, y, 7, knob_rgb);
    }

    fn stepper(&self, item: Item, name: &str, draft: &Draft) {
        let a @ [l, t, r, b] = area(item);
        self.name(item, name, TEXT);
        self.text(&draft.label(item), a, PLAIN, TEXT, CENTER);
        let y = (t + b) / 2;
        self.lines(&[(l + 20, y - 4), (l + 16, y), (l + 20, y + 4)], DIM);
        self.lines(&[(r - 6, y - 4), (r - 2, y), (r - 6, y + 4)], DIM);
    }

    fn switch(&self, item: Item, name: &str, usable: bool, on: bool) {
        let [l, t, r, b] = area(item);
        self.name(item, name, if usable { TEXT } else { DIM });
        let y = (t + b) / 2;
        self.round([l, y - 9, r, y + 9], 9, if on { ACCENT } else { TRACK }, true);
        self.circle(if on { r - 9 } else { l + 9 }, y, 6, if !usable { BACK } else if on { 0xFFFFFF } else { DIM });
    }

    /// Orange values can be clicked to change them.
    fn link(&self, item: Item, name: &str, value: &str) {
        self.name(item, name, TEXT);
        let listening = self.form.listening.get() == Some(item);
        let (value, rgb) = if listening { ("Press the new keys", DIM) } else { (value, ACCENT) };
        if item == Browse {
            self.text(value, area(item), PLAIN, rgb, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_PATH_ELLIPSIS);
        } else {
            self.round(area(item), 6, if listening { ACCENT } else { TRACK }, false);
            self.text(value, area(item), PLAIN, rgb, CENTER);
        }
    }

    fn clips(&self, draft: &Draft) {
        let clips = self.form.clips.borrow();
        for (n, path) in clips.iter().enumerate() {
            let a @ [_, _, _, b] = area(Play(n));
            let name = path.file_stem().unwrap_or_default().to_string_lossy();
            self.text(&name, a, PLAIN, TEXT, DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
            self.text("Copy for Discord", area(ForDiscord(n)), PLAIN, ACCENT, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
            self.fill([LEFT, b + 8, RIGHT, b + 9], LINE);
        }
        if clips.is_empty() {
            let text = format!("No clips yet. {} saves one.", draft.label(SaveKey));
            self.text(&text, area(Play(0)), PLAIN, DIM, DT_VCENTER | DT_SINGLELINE);
        }
        self.text("Open recordings folder", area(Folder), PLAIN, ACCENT, DT_VCENTER | DT_SINGLELINE);
    }

    fn sidebar(&self) {
        self.fill([0, 0, SIDE_WIDTH, HEIGHT], SIDE);
        self.fill([SIDE_WIDTH - 1, 0, SIDE_WIDTH, HEIGHT], LINE);
        self.title();
        for (n, (name, icon, _)) in PAGES.iter().enumerate() {
            let a @ [l, t, r, b] = area(Page(n));
            let open = self.form.page.get() == n;
            if open {
                self.round(a, 7, SELECTED, true);
            }
            self.text(icon, [l + 12, t, l + 32, b], ICON, if open { ACCENT } else { DIM }, DT_VCENTER | DT_SINGLELINE);
            self.text(name, [l + 40, t, r, b], PLAIN, if open { WHITE } else { DIM }, DT_VCENTER | DT_SINGLELINE);
        }
    }

    fn paint(&self) {
        let draft = self.form.draft.borrow();
        let page = self.form.page.get();
        self.fill([0, 0, WIDTH, HEIGHT], BACK);
        self.sidebar();
        self.text(PAGES[page].0, [LEFT, 0, 500, HEADER_HEIGHT], HEADING, TEXT, DT_VCENTER | DT_SINGLELINE);
        self.lines(&[(585, 23), (595, 33)], DIM);
        self.lines(&[(595, 23), (585, 33)], DIM);
        for y in PAGES[page].2 {
            self.fill([LEFT, *y, RIGHT, y + 1], LINE);
        }

        let ram = draft.config.replay_seconds as u64 * draft.config.bitrate_mbps as u64 / 8;
        let ram = if draft.config.hevc { ram * 2 / 3 } else { ram };
        let (note, rgb) = if draft.config.drive {
            (" on the drive", DIM)
        } else if ram > crate::total_memory() / 8 {
            (", a lot for this PC. Lower the length or bit rate.", ERROR)
        } else {
            (" of RAM", DIM)
        };
        let ram = format!("Up to {ram} MB{note}");
        match page {
            RECORDING => {
                self.slider(Length, "Replay length", &draft, None);
                self.slider(Bitrate, "Bit rate", &draft, Some((&ram, rgb)));
                self.stepper(Quality, "Quality", &draft);
                self.stepper(Resolution, "Resolution", &draft);
                self.stepper(Rate, "Frame rate", &draft);
                // The game's own size has nothing to stretch.
                let usable = draft.config.video_size.is_some();
                self.switch(Stretch, "Stretch to fill", usable, usable && draft.config.stretch);
                self.switch(Hevc, "Smaller video (HEVC)", true, draft.config.hevc);
            }
            SOUND => {
                self.switch(Mic, "Record microphone", true, draft.config.mic);
                self.slider(MicVolume, "Microphone volume", &draft, None);
            }
            HOTKEYS => {
                self.link(RecordKey, "Start or stop recording", &draft.label(RecordKey));
                self.link(SaveKey, "Save replay", &draft.label(SaveKey));
                self.link(DiscordKey, "Copy last clip for Discord", &draft.label(DiscordKey));
                self.link(OnOffKey, "Turn on or off", &draft.label(OnOffKey));
            }
            APP => {
                self.link(Browse, "Save to", &draft.config.output.display().to_string());
                self.stepper(Storage, "Keep replay in", &draft);
                self.switch(Startup, "Start with Windows", true, draft.config.autostart);
                self.switch(Auto, "Turn on and off with games", true, draft.config.auto_on_off);
            }
            _ => self.clips(&draft),
        }

        let error = self.form.error.borrow();
        let (note, rgb) = if !error.is_empty() {
            (error.as_str(), ERROR)
        } else if draft.config != self.form.original {
            ("Saving clears the current replay. A recording in progress ends, and its file is kept.", DIM)
        } else {
            ("", DIM)
        };
        self.text(note, [LEFT, 468, 416, 518], SMALL, rgb, DT_WORDBREAK | DT_END_ELLIPSIS);
        self.text("Cancel", area(Cancel), PLAIN, WHITE, CENTER);
        self.round(area(Save), 7, ACCENT, true);
        self.text("Save", area(Save), PLAIN, WHITE, CENTER);

        if let (true, Some(item)) = (self.form.keyboard.get(), self.form.focus.get()) {
            let [l, t, r, b] = area(item);
            self.round([l - 3, t - 1, r + 3, b + 1], 6, TEXT, false);
        }
    }
}
impl Form {
    /// The controls that can be used now.
    fn items(&self) -> Vec<(Item, [i32; 4])> {
        let count = self.clips.borrow().len();
        on_page(self.page.get()).filter(|(i, _)| !matches!(i, Play(n) | ForDiscord(n) if *n >= count)).collect()
    }

    fn look_for_clips(&self) {
        let mut clips = crate::small::clips(&self.original.output);
        clips.truncate(LISTED);
        self.clips.replace(clips);
    }

    fn redraw(&self) {
        let _ = unsafe { InvalidateRect(Some(self.window), None, false) };
    }

    fn paint(&self) {
        unsafe {
            let mut info = PAINTSTRUCT::default();
            let screen = BeginPaint(self.window, &mut info);
            // Drawn off screen first, so it does not flicker.
            let (width, height) = (WIDTH * self.dpi / 96, HEIGHT * self.dpi / 96);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let old = SelectObject(dc, bitmap.into());
            SetBkMode(dc, TRANSPARENT);
            let old_font = SelectObject(dc, self.fonts[0].into());
            let mut graphics = std::ptr::null_mut();
            GdipCreateFromHDC(dc, &mut graphics);
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            Painter { form: self, dc, graphics }.paint();
            GdipDeleteGraphics(graphics);
            let _ = BitBlt(screen, 0, 0, width, height, Some(dc), 0, 0, SRCCOPY);
            SelectObject(dc, old_font);
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            let _ = EndPaint(self.window, &info);
        }
    }

    /// Mouse position in unscaled units.
    fn point(&self, lparam: LPARAM) -> (i32, i32) {
        let (x, y) = (lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32);
        (x * 96 / self.dpi, y * 96 / self.dpi)
    }

    fn mouse_down(&self, (x, y): (i32, i32)) {
        self.keyboard.set(false);
        self.listening.set(None);
        let hit = self.items().into_iter().find(|(_, [l, t, r, b])| (*l..*r).contains(&x) && (*t..*b).contains(&y));
        self.focus.set(hit.map(|h| h.0));
        self.redraw();
        match hit {
            Some((item @ (Length | Bitrate | MicVolume), _)) => {
                self.dragging.set(Some(item));
                self.draft.borrow_mut().slide(item, x);
                unsafe { SetCapture(self.window) };
            }
            Some((item @ (Quality | Resolution | Rate | Storage), [l, _, r, _])) => {
                self.draft.borrow_mut().step(item, x > (l + r) / 2);
            }
            Some((item, _)) => self.press(item),
            None => {}
        }
    }

    fn mouse_move(&self, x: i32) {
        if let Some(item) = self.dragging.get() {
            self.draft.borrow_mut().slide(item, x);
            self.redraw();
        }
    }

    fn mouse_up(&self) {
        if self.dragging.take().is_some() {
            let _ = unsafe { ReleaseCapture() };
        }
    }

    fn press(&self, item: Item) {
        match item {
            Close | Cancel => self.close(false),
            Save => self.save(),
            Page(n) => {
                if n == CLIPS {
                    self.look_for_clips();
                }
                self.page.set(n);
            }
            Play(n) => {
                let clip = self.clips.borrow()[n].clone();
                crate::open(&clip);
            }
            ForDiscord(n) => {
                let clip = self.clips.borrow()[n].display().to_string();
                if let Err(e) = crate::start_again(&["small", &clip]) {
                    *self.error.borrow_mut() = e;
                }
            }
            Folder => {
                let _ = std::fs::create_dir_all(&self.original.output);
                crate::open(&self.original.output);
            }
            Browse => {
                let current = self.draft.borrow().config.output.clone();
                // An error here also means the user pressed Cancel.
                if let Ok(folder) = pick_folder(self.window, &current) {
                    self.draft.borrow_mut().config.output = folder;
                }
            }
            SaveKey | RecordKey | OnOffKey | DiscordKey => {
                self.error.borrow_mut().clear();
                self.listening.set(Some(item));
            }
            _ => self.draft.borrow_mut().step(item, true),
        }
        self.redraw();
    }

    fn key(&self, vk: VIRTUAL_KEY) {
        if let Some(item) = self.listening.get() {
            return self.new_hotkey(item, vk);
        }
        let down = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
        match (vk, self.focus.get()) {
            (VK_ESCAPE, _) => return self.close(false),
            (VK_TAB, focus) => {
                let items: Vec<_> = self.items().into_iter().map(|(i, _)| i).collect();
                let count = items.len();
                let at = focus.and_then(|f| items.iter().position(|i| *i == f));
                let at = match (at, down(VK_SHIFT)) {
                    (None, false) => 0,
                    (None, true) => count - 1,
                    (Some(n), false) => (n + 1) % count,
                    (Some(n), true) => (n + count - 1) % count,
                };
                self.focus.set(Some(items[at]));
                self.keyboard.set(true);
            }
            (VK_LEFT | VK_RIGHT, Some(item @ (Length | Quality | Resolution | Rate | Bitrate | MicVolume | Storage))) => {
                self.draft.borrow_mut().step(item, vk == VK_RIGHT)
            }
            (VK_SPACE | VK_RETURN, Some(item @ (Page(_) | Stretch | Hevc | Mic | Startup | Auto | SaveKey | RecordKey | OnOffKey | DiscordKey | Browse | Play(_) | ForDiscord(_) | Folder | Cancel | Close | Save))) => {
                return self.press(item);
            }
            (VK_RETURN, _) => return self.save(),
            _ => {}
        }
        self.redraw();
    }

    fn new_hotkey(&self, item: Item, vk: VIRTUAL_KEY) {
        // Wait for the main key while Ctrl, Alt, Shift or the Windows key is held.
        if matches!(vk, VK_CONTROL | VK_MENU | VK_SHIFT | VK_LWIN | VK_RWIN) {
            return;
        }
        let bit = |k: VIRTUAL_KEY, bit: u32| if unsafe { GetKeyState(k.0 as i32) } < 0 { bit } else { 0 };
        if vk != VK_ESCAPE {
            match config::hotkey_from(bit(VK_MENU, 1) | bit(VK_CONTROL, 2) | bit(VK_SHIFT, 4), vk.0 as u32) {
                Ok(key) => {
                    let mut draft = self.draft.borrow_mut();
                    *match item {
                        SaveKey => &mut draft.config.save_key,
                        RecordKey => &mut draft.config.record_key,
                        DiscordKey => &mut draft.config.discord_key,
                        _ => &mut draft.config.on_off_key,
                    } = key;
                    self.error.borrow_mut().clear();
                }
                // Keep listening, so another key can be tried right away.
                Err(e) => {
                    *self.error.borrow_mut() = e;
                    return self.redraw();
                }
            }
        }
        self.listening.set(None);
        self.redraw();
    }

    fn check(&self, c: &Config) -> std::result::Result<(), String> {
        // An error is shown on the page where it can be fixed.
        let page = self.page.replace(HOTKEYS);
        let keys = [&c.save_key, &c.record_key, &c.on_off_key, &c.discord_key];
        if (1..keys.len()).any(|i| keys[..i].contains(&keys[i])) {
            return Err("The hotkeys must be different from each other.".into());
        }
        for Hotkey { text, modifiers, vk } in keys {
            // The app's own hotkeys are off while this window is open, so a failure means another app.
            unsafe {
                RegisterHotKey(Some(self.window), 1, HOT_KEY_MODIFIERS(*modifiers), *vk)
                    .map_err(|_| format!("{text} is already used by another app. Pick another."))?;
                let _ = UnregisterHotKey(Some(self.window), 1);
            }
        }
        self.page.set(APP);
        std::fs::create_dir_all(&c.output).map_err(|e| format!("Cannot use that folder: {e}"))?;
        self.page.set(page);
        Ok(())
    }

    fn save(&self) {
        let config = self.draft.borrow().config.clone();
        // Nothing changed, so there is no reason to clear the replay.
        if config == self.original {
            return self.close(false);
        }
        match self.check(&config).and_then(|()| config::save(&self.file, &config)) {
            Ok(()) => self.close(true),
            Err(e) => {
                *self.error.borrow_mut() = e;
                self.redraw();
            }
        }
    }

    fn close(&self, saved: bool) {
        FORM.set(None);
        unsafe {
            let _ = DestroyWindow(self.window);
            for f in self.fonts {
                let _ = DeleteObject(f.into());
            }
            GdiplusShutdown(self.gdi_plus);
        }
        (self.on_close)(saved);
    }
}

fn pick_folder(owner: HWND, current: &Path) -> Result<PathBuf> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(current), None) {
            let _ = dialog.SetFolder(&item);
        }
        dialog.Show(Some(owner))?;
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let text = name.to_string().unwrap_or_default();
        CoTaskMemFree(Some(name.0 as _));
        Ok(text.into())
    }
}

extern "system" fn on_message(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let default = || unsafe { DefWindowProcW(window, message, wparam, lparam) };
    let Some(f) = form() else { return default() };
    match message {
        WM_PAINT => f.paint(),
        WM_ERASEBKGND => return LRESULT(1),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => f.mouse_down(f.point(lparam)),
        WM_MOUSEMOVE => f.mouse_move(f.point(lparam).0),
        WM_LBUTTONUP | WM_CAPTURECHANGED => f.mouse_up(),
        WM_KEYDOWN => f.key(VIRTUAL_KEY(wparam.0 as u16)),
        // Alt combinations and F10 arrive here. Alt+F4 still closes the window otherwise.
        WM_SYSKEYDOWN if f.listening.get().is_some() => f.key(VIRTUAL_KEY(wparam.0 as u16)),
        WM_ACTIVATE => {
            let active = wparam.0 & 0xFFFF != 0;
            (f.on_active)(active);
            // A clip may have been saved or deleted meanwhile.
            if active && f.page.get() == CLIPS {
                f.look_for_clips();
                f.redraw();
            }
            return default();
        }
        WM_KILLFOCUS => {
            f.listening.set(None);
            f.redraw();
        }
        // The header moves the window, except for its close button.
        WM_NCHITTEST => {
            let mut corner = RECT::default();
            let _ = unsafe { GetWindowRect(window, &mut corner) };
            let (x, y) = (lparam.0 as i16 as i32 - corner.left, (lparam.0 >> 16) as i16 as i32 - corner.top);
            let scale = |n: i32| n * f.dpi / 96;
            let header = y < scale(HEADER_HEIGHT) && x < scale(area(Close)[0]);
            return LRESULT(if header { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_CLOSE => f.close(false),
        _ => return default(),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Draft {
        let key = |vk| config::hotkey_from(2, vk).unwrap();
        Draft::new(&Config {
            replay_seconds: 60,
            bitrate_mbps: 26,
            fps: 60,
            video_size: Some((1920, 1080)),
            stretch: true,
            hevc: false,
            drive: false,
            mic: false,
            mic_volume: 100,
            save_key: key(0x46),
            record_key: key(0x78),
            on_off_key: key(0x77),
            discord_key: key(0x76),
            autostart: false,
            auto_on_off: false,
            output: "X:\\clips".into(),
        })
    }

    #[test]
    fn arrows_go_to_the_nearest_choice_and_stop_at_the_ends() {
        let mut d = draft();
        assert_eq!(d.label(Quality), "Custom");
        d.step(Quality, true);
        assert_eq!((d.config.bitrate_mbps, d.label(Quality)), (28, "High".into()));
        d.step(Quality, false);
        assert_eq!(d.config.bitrate_mbps, 20);
        for _ in 0..5 {
            d.step(Rate, true);
        }
        assert_eq!(d.config.fps, 144);
    }

    #[test]
    fn resolutions_run_from_in_game_to_4k() {
        let mut d = draft();
        d.config.video_size = None;
        let mut names = vec![d.label(Resolution)];
        for _ in 0..5 {
            d.step(Resolution, true);
            names.push(d.label(Resolution));
        }
        assert_eq!(names, ["In-game", "720p", "1080p", "1440p", "4K", "4K"]);
    }

    #[test]
    fn stretch_works_with_every_fixed_size() {
        let mut d = draft();
        d.config.video_size = Some((3840, 2160));
        d.step(Stretch, true);
        assert!(!d.config.stretch);
        d.config.video_size = None;
        d.step(Stretch, true);
        assert!(!d.config.stretch, "not used with In-game");
    }

    #[test]
    fn sliders_stay_in_range() {
        let mut d = draft();
        for (item, range) in [(Length, config::SECONDS), (Bitrate, BITRATES)] {
            let (left, right) = track(item);
            for (x, value) in [(-500, range.start()), (left, range.start()), (right, range.end()), (9999, range.end())] {
                d.slide(item, x);
                assert_eq!(if item == Length { d.config.replay_seconds } else { d.config.bitrate_mbps }, *value);
            }
        }
        d.slide(Length, 9999);
        d.step(Length, true);
        assert_eq!(d.label(Length), "20:00");
        for x in track(Length).0..track(Length).1 {
            d.slide(Length, x);
            assert_eq!(d.config.replay_seconds % 5, 0);
        }
    }

    #[test]
    fn microphone_volume_needs_the_microphone_on() {
        let mut d = draft();
        d.slide(MicVolume, 9999);
        assert_eq!(d.label(MicVolume), "100%");
        d.step(Mic, true);
        d.slide(MicVolume, 9999);
        d.step(MicVolume, true);
        assert_eq!(d.label(MicVolume), "300%");
        d.slide(MicVolume, 0);
        assert_eq!(d.label(MicVolume), "0%");
    }

    #[test]
    fn controls_do_not_overlap() {
        for (n, (a, page, [l, t, r, b])) in ITEMS.iter().enumerate() {
            assert!(*l >= 0 && *t >= 0 && *r <= WIDTH && *b <= HEIGHT);
            for (c, page2, [l2, t2, r2, b2]) in &ITEMS[n + 1..] {
                let apart = page != page2 && *page != ALL && *page2 != ALL;
                assert!(apart || r <= l2 || r2 <= l || b <= t2 || b2 <= t, "{a:?} overlaps {c:?}");
            }
        }
    }
}
