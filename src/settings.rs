//! The settings window: groups on the left, their names and values on the right, drawn by the app itself. It exists only while open.

use crate::config::{self, Config, Hotkey};
use crate::update::{self, Release};
use std::cell::{Cell, RefCell};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::{
    FillModeAlternate, GdipAddPathArc, GdipClosePathFigure, GdipCreateBitmapFromHBITMAP, GdipCreateTexture, GdipDisposeImage, GdipScaleTextureTransform, GdipTranslateTextureTransform, GpPath, MatrixOrderPrepend, WrapModeClamp, GdipCreateFontFromDC, GdipCreateFromHDC, GdipCreateLineBrush, GdipCreatePath, GdipCreatePen1,
    GdipCreateSolidFill, GdipDeleteBrush, GdipDeleteFont, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen, GdipDrawLine,
    GdipDrawPath, GdipDrawString, GdipFillEllipse, GdipFillPath, GdipSetInterpolationMode, GdipSetSmoothingMode, GdipSetTextRenderingHint, GdipStringFormatGetGenericTypographic, GdiplusShutdown, GdiplusStartup,
    GdiplusStartupInput, GpGraphics, InterpolationModeHighQualityBicubic, PointF, RectF, SmoothingModeAntiAlias, TextRenderingHintAntiAliasGridFit, UnitPixel,
    WrapModeTileFlipXY,
};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, Result, w};

// The windows crate has it under the common controls, which nothing else here needs.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// The new version is downloaded.
const WM_FETCHED: u32 = WM_APP;

// Colours as 0xRRGGBB.
const BACK: u32 = 0x111113;
const SIDE: u32 = 0x0C0C0E;
/// Behind the rows that belong together.
const GROUP: u32 = 0x18181B;
const LINE: u32 = 0x25252A;
const SELECTED: u32 = 0x1F1F23;
const TEXT: u32 = 0xE8E8EA;
const WHITE: u32 = 0xFFFFFF;
const DIM: u32 = 0x8E8E94;
const TRACK: u32 = 0x3A3A3F;
/// The middle of the orange in the app's icon.
const ACCENT: u32 = 0xF0702C;
/// What is filled with the accent goes softly from the first to the second.
const SOFT: (u32, u32) = (0xF78B3C, 0xE8501F);
/// A filled button under the mouse.
const BRIGHT: (u32, u32) = (0xFFA25C, 0xF26A3A);
const ERROR: u32 = 0xFF7070;

// Positions are for a 96 DPI screen and scaled when used.
/// The size the controls are placed for. They move when the window is another size.
const WIDTH: i32 = 620;
const HEIGHT: i32 = 528;
/// The smallest size where everything still fits.
const MIN: (i32, i32) = (580, 528);
const HEADER_HEIGHT: i32 = 56;
const SIDE_WIDTH: i32 = 168;
const LEFT: i32 = 192;
/// Free space at the right side.
const MARGIN: i32 = 20;
/// Free space between the edge of a group and its rows.
const INSET: i32 = 14;

/// Rows that belong together: their title, and where the first one starts and each one ends.
type Group = (&'static str, &'static [i32]);
/// Every page: its name, its icon and its groups.
const PAGES: [(&str, &str, &[Group]); 5] = [
    ("Recording", "\u{E714}", &[("Replay", &[84, 146]), ("Video", &[180, 258, 298, 338, 378, 418, 458])]),
    ("Clips", "\u{E8B2}", &[]),
    ("Sound", "\u{E720}", &[("Game", &[84, 124]), ("Microphone", &[158, 198, 238, 300, 340]), ("Crust", &[374, 436])]),
    ("Hotkeys", "\u{E765}", &[("Clips", &[84, 124, 164, 204]), ("Crust", &[238, 278])]),
    ("App", "\u{E713}", &[("Files", &[84, 124, 164]), ("Start", &[198, 238, 278]), ("Update", &[312, 352])]),
];
const RECORDING: usize = 0;
const CLIPS: usize = 1;
const SOUND: usize = 2;
const HOTKEYS: usize = 3;
const APP: usize = 4;
/// Controls with this are on every page.
const ALL: usize = 5;
/// The narrowest a clip's card gets, the space between two and the room under the picture.
const CARD: i32 = 170;
const GAP: i32 = 14;
const CAPTION: i32 = 48;
/// Where the first row of clips starts.
const CLIPS_TOP: i32 = 84;
/// The size clips' pictures are made in.
const PICTURE: (i32, i32) = (288, 162);
/// How close to the edge the mouse resizes the window.
const EDGE: i32 = 6;
const CLEARS: &str = "clears the replay so far and ends a recording. Its file is kept.";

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
    GameOnly,
    Mic,
    MicDevice,
    MicVolume,
    MicFile,
    OwnVolume,
    SaveKey,
    RecordKey,
    OnOffKey,
    DiscordKey,
    Startup,
    Auto,
    Browse,
    Storage,
    /// Looks for a new version, then installs it.
    Update,
    /// Plays a clip of the list.
    Play(usize),
    /// Copies it for Discord.
    ForDiscord(usize),
    /// Asks first, then moves it to the Recycle Bin.
    Delete(usize),
    /// Moves only the Discord copy of a clip there.
    DeleteCopy(usize),
    Folder,
    Save,
    Cancel,
}

use Item::*;

/// Every control, its page and its clickable area (left, top, right, bottom), in Tab order.
const ITEMS: [(Item, usize, [i32; 4]); 31] = [
    (Page(RECORDING), ALL, [10, 64, 158, 100]),
    (Page(CLIPS), ALL, [10, 102, 158, 138]),
    (Page(SOUND), ALL, [10, 140, 158, 176]),
    (Page(HOTKEYS), ALL, [10, 178, 158, 214]),
    (Page(APP), ALL, [10, 216, 158, 252]),
    (Length, RECORDING, [206, 118, 586, 142]),
    (Bitrate, RECORDING, [206, 232, 586, 256]),
    (Quality, RECORDING, [426, 264, 586, 292]),
    (Resolution, RECORDING, [426, 304, 586, 332]),
    (Rate, RECORDING, [426, 344, 586, 372]),
    (Stretch, RECORDING, [550, 384, 586, 412]),
    (Hevc, RECORDING, [550, 424, 586, 452]),
    (GameOnly, SOUND, [550, 90, 586, 118]),
    (Mic, SOUND, [550, 164, 586, 192]),
    (MicDevice, SOUND, [316, 204, 586, 232]),
    (MicVolume, SOUND, [206, 272, 586, 296]),
    (MicFile, SOUND, [550, 306, 586, 334]),
    (OwnVolume, SOUND, [206, 408, 586, 432]),
    (RecordKey, HOTKEYS, [446, 90, 586, 118]),
    (SaveKey, HOTKEYS, [446, 130, 586, 158]),
    (DiscordKey, HOTKEYS, [446, 170, 586, 198]),
    (OnOffKey, HOTKEYS, [446, 244, 586, 272]),
    (Browse, APP, [316, 90, 586, 118]),
    (Storage, APP, [426, 130, 586, 158]),
    (Startup, APP, [550, 204, 586, 232]),
    (Auto, APP, [550, 244, 586, 272]),
    (Update, APP, [446, 318, 586, 346]),
    (Folder, CLIPS, [470, 14, 560, 42]),
    (Save, ALL, [508, 476, 600, 508]),
    (Cancel, ALL, [420, 476, 500, 508]),
    (Close, ALL, [572, 10, 608, 46]),
];

/// Where everything is in a window of this size.
#[derive(Clone, Copy)]
struct Layout {
    width: i32,
    height: i32,
    /// How far the clips are scrolled down.
    scroll: i32,
    /// Whether there is something to show under the settings: Save and Cancel, or an error.
    footer: bool,
}

impl Layout {
    fn right(self) -> i32 {
        self.width - MARGIN
    }

    /// The end of the space for clips.
    fn bottom(self) -> i32 {
        if self.footer { self.height - 60 } else { self.height }
    }

    fn area(self, item: Item) -> [i32; 4] {
        let (dx, dy) = (self.width - WIDTH, self.height - HEIGHT);
        if let Play(n) | ForDiscord(n) | Delete(n) | DeleteCopy(n) = item {
            let [l, t, r, b] = self.card(n);
            let icons = b - CAPTION + 9;
            return match item {
                Delete(_) => [r - 26, icons, r, icons + 28],
                ForDiscord(_) => [r - 54, icons, r - 28, icons + 28],
                DeleteCopy(_) => [r - 82, icons, r - 56, icons + 28],
                _ => [l, t, r, b],
            };
        }
        let [l, t, r, b] = ITEMS.iter().find(|(i, ..)| *i == item).unwrap().2;
        match item {
            Page(_) => [l, t, r, b],
            Save | Cancel => [l + dx, t + dy, r + dx, b + dy],
            // These get wider.
            Length | Bitrate | MicDevice | MicVolume | OwnVolume | Browse => [l, t, r + dx, b],
            _ => [l + dx, t, r + dx, b],
        }
    }

    fn columns(self) -> i32 {
        ((self.right() - LEFT + GAP) / (CARD + GAP)).max(1)
    }

    fn card_size(self) -> (i32, i32) {
        let width = (self.right() - LEFT + GAP) / self.columns() - GAP;
        (width, width * 9 / 16 + CAPTION)
    }

    /// A clip with its name under it.
    fn card(self, n: usize) -> [i32; 4] {
        let (width, height) = self.card_size();
        let (column, row) = (n as i32 % self.columns(), n as i32 / self.columns());
        let (l, t) = (LEFT + column * (width + GAP), CLIPS_TOP + row * (height + GAP) - self.scroll);
        [l, t, l + width, t + height]
    }

    fn max_scroll(self, clips: usize) -> i32 {
        let rows = (clips as i32 + self.columns() - 1) / self.columns();
        (CLIPS_TOP + rows * (self.card_size().1 + GAP) - self.bottom()).max(0)
    }

    /// Where the middle of a slider's knob can be: left and right end.
    fn track(self, item: Item) -> (i32, i32) {
        let [l, _, r, _] = self.area(item);
        (l + 7, r - 7)
    }
}

/// The settings being edited.
#[derive(Clone, PartialEq, Debug)]
struct Draft {
    config: Config,
    /// Ids and names, looked up when the page is opened.
    microphones: Vec<(String, String)>,
}

impl Draft {
    fn new(config: &Config) -> Self {
        Draft { config: config.clone(), microphones: Vec::new() }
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
            GameOnly => c.game_only = !c.game_only,
            Mic => c.mic = !c.mic,
            MicFile if c.mic => c.mic_file = !c.mic_file,
            OwnVolume => {
                c.own_volume = nudge(c.own_volume, 5).clamp(*config::OWN_VOLUMES.start(), *config::OWN_VOLUMES.end())
            }
            Startup => c.autostart = !c.autostart,
            Auto => c.auto_on_off = !c.auto_on_off,
            MicDevice if c.mic => {
                // The first choice is the one chosen in Windows.
                let at = self.microphones.iter().position(|m| m.0 == c.mic_device).map_or(0, |n| n + 1);
                let at = if up { (at + 1).min(self.microphones.len()) } else { at.saturating_sub(1) };
                c.mic_device = if at == 0 { String::new() } else { self.microphones[at - 1].0.clone() };
            }
            MicVolume if c.mic => {
                c.mic_volume = nudge(c.mic_volume, 5).clamp(*config::MIC_VOLUMES.start(), *config::MIC_VOLUMES.end())
            }
            _ => {}
        }
    }

    /// Sets a slider from a mouse position.
    fn slide(&mut self, item: Item, x: i32, (left, right): (i32, i32)) {
        let part = ((x - left) as f32 / (right - left) as f32).clamp(0.0, 1.0);
        let value = |r: std::ops::RangeInclusive<u32>| (*r.start() as f32 + part * (r.end() - r.start()) as f32).round() as u32;
        match item {
            Length => self.config.replay_seconds = value(config::SECONDS).next_multiple_of(5).min(*config::SECONDS.end()),
            Bitrate => self.config.bitrate_mbps = value(BITRATES),
            MicVolume if self.config.mic => self.config.mic_volume = value(config::MIC_VOLUMES) / 5 * 5,
            OwnVolume => self.config.own_volume = value(config::OWN_VOLUMES) / 5 * 5,
            _ => {}
        }
    }

    /// Where the slider knob is, from 0 to 1.
    fn part(&self, item: Item) -> f32 {
        let (value, range) = match item {
            Length => (self.config.replay_seconds, config::SECONDS),
            MicVolume => (self.config.mic_volume, config::MIC_VOLUMES),
            OwnVolume => (self.config.own_volume, config::OWN_VOLUMES),
            _ => (self.config.bitrate_mbps, BITRATES),
        };
        (value - range.start()) as f32 / (range.end() - range.start()) as f32
    }

    fn label(&self, item: Item) -> String {
        let c = &self.config;
        match item {
            Length => format!("{}:{:02}", c.replay_seconds / 60, c.replay_seconds % 60),
            Bitrate => format!("{} Mbps", c.bitrate_mbps),
            MicDevice if c.mic_device.is_empty() => "Windows default".into(),
            MicDevice => self.microphones.iter().find(|m| m.0 == c.mic_device).map_or("Not plugged in", |m| &m.1).into(),
            MicVolume => format!("{}%", c.mic_volume),
            OwnVolume if c.own_volume == 0 => "Off".into(),
            OwnVolume => format!("{}%", c.own_volume),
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

/// Splits "VALORANT 2026-12-28 08-36-38" into the game and a friendly time. None for a renamed clip.
fn name_and_time(name: &str, today: (i32, i32, i32)) -> Option<(&str, String)> {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut parts = name.rsplitn(3, ' ');
    let (time, date, game) = (parts.next()?, parts.next()?, parts.next()?);
    let numbers = |s: &str| s.split('-').map(|n| n.parse::<i32>().ok()).collect::<Option<Vec<_>>>();
    let [year, month, day] = numbers(date)?[..] else { return None };
    let [hour, minute, _] = numbers(time)?[..] else { return None };
    let name = MONTHS.get(usize::try_from(month - 1).ok()?)?;
    let day = match days(today) - days((year, month, day)) {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ if year == today.0 => format!("{name} {day}"),
        _ => format!("{name} {day}, {year}"),
    };
    Some((game, format!("{day}  {hour:02}:{minute:02}")))
}

/// Counts days, so two dates can be compared.
fn days((year, month, day): (i32, i32, i32)) -> i32 {
    // Years start in March here, so a leap day is the last one.
    let (y, m) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day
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

/// A picture of a clip, freed when it is no longer near the visible ones.
struct Picture(HBITMAP);

// A bitmap can be used from any thread, one at a time.
unsafe impl Send for Picture {}

impl Drop for Picture {
    fn drop(&mut self) {
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

/// Clips with their pictures. None is one that is still being made.
type Pictures = Arc<Mutex<Vec<(PathBuf, Option<Picture>)>>>;

/// Windows makes the picture, the same one as in its folders.
fn picture(clip: &Path, dpi: i32) -> Result<Picture> {
    let size = SIZE { cx: PICTURE.0 * dpi / 96, cy: PICTURE.1 * dpi / 96 };
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(clip), None)?;
        item.GetImage(size, SIIGBF_THUMBNAILONLY).map(Picture)
    }
}

/// How far the user is with getting a new version.
#[derive(Clone, PartialEq)]
enum News {
    Unknown,
    Looking,
    Newest,
    Ready(Release),
    Fetching,
}

fn make_fonts(dpi: i32) -> [HFONT; 5] {
    [(16, 600, "Segoe UI"), (14, 400, "Segoe UI"), (12, 400, "Segoe UI"), (18, 600, "Segoe UI"), (16, 400, "Segoe MDL2 Assets")].map(|(size, weight, face)| {
        let mut f = LOGFONTW { lfHeight: -size * dpi / 96, lfWeight: weight, ..Default::default() };
        // ClearType gives thin icons coloured edges.
        f.lfQuality = if face == "Segoe UI" { CLEARTYPE_QUALITY } else { ANTIALIASED_QUALITY };
        for (to, from) in f.lfFaceName.iter_mut().zip(face.encode_utf16()) {
            *to = from;
        }
        unsafe { CreateFontIndirectW(&f) }
    })
}

struct Form {
    window: HWND,
    dpi: i32,
    /// The size in pixels.
    size: Cell<(i32, i32)>,
    scroll: Cell<i32>,
    /// What the mouse is on.
    hover: Cell<Option<Item>>,
    gdi_plus: usize,
    fonts: [HFONT; 5],
    /// The group that is open.
    page: Cell<usize>,
    file: PathBuf,
    /// What is saved now.
    original: RefCell<Config>,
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
    pictures: Pictures,
    /// The clip whose delete button was clicked once.
    deleting: Cell<Option<usize>>,
    /// Which clips have a Discord copy.
    copies: RefCell<Vec<bool>>,
    /// Changed by the thread that downloads, with what went wrong.
    news: Arc<Mutex<(News, String)>>,
    on_active: Box<dyn Fn(bool)>,
    on_done: Box<dyn Fn(bool)>,
}

thread_local! {
    // Shared out as Rc, because the folder picker delivers more messages to this window while open.
    static FORM: RefCell<Option<Rc<Form>>> = const { RefCell::new(None) };
}

fn form() -> Option<Rc<Form>> {
    FORM.with_borrow(|f| f.clone())
}

/// Shows the window. `on_active` tells whether the user is in it, and `on_done` is called with
/// true when new settings were saved, and with false when the window closed.
pub fn open(
    file: &Path,
    config: &Config,
    on_active: impl Fn(bool) + 'static,
    on_done: impl Fn(bool) + 'static,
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
        // From the file, because the size may have changed since the app read it.
        let size = config::load(file, false).map_or((WIDTH as u32, HEIGHT as u32), |c| c.window_size);
        let width = (size.0.min(9999) as i32 * dpi / 96).clamp(MIN.0 * dpi / 96, desk.right - desk.left);
        let height = (size.1.min(9999) as i32 * dpi / 96).clamp(MIN.1 * dpi / 96, desk.bottom - desk.top);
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
        let window = CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("CrustSettings"),
            w!("Crust settings"),
            // Windows only resizes a window with a thick frame. WM_NCCALCSIZE hides the frame.
            WS_POPUP | WS_SYSMENU | WS_THICKFRAME | WS_MAXIMIZEBOX,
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

        FORM.set(Some(Rc::new(Form {
            window,
            dpi,
            size: Cell::new((width, height)),
            scroll: Cell::new(0),
            hover: Cell::new(None),
            gdi_plus,
            fonts: make_fonts(dpi),
            page: Cell::new(RECORDING),
            file: file.into(),
            original: RefCell::new(config.clone()),
            draft: RefCell::new(Draft::new(config)),
            error: RefCell::default(),
            focus: Cell::new(None),
            keyboard: Cell::new(false),
            dragging: Cell::new(None),
            listening: Cell::new(None),
            clips: RefCell::default(),
            pictures: Pictures::default(),
            deleting: Cell::new(None),
            copies: RefCell::new(Vec::new()),
            news: Arc::new(Mutex::new((News::Unknown, String::new()))),
            on_active: Box::new(on_active),
            on_done: Box::new(on_done),
        })));
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
    }
    Ok(())
}

/// Goes to the update button and looks for the new version, when the window is open.
pub fn show_update() {
    if let Some(f) = form() {
        f.page.set(APP);
        // A version that was found already waits for the user's click.
        if !matches!(f.news.lock().unwrap().0, News::Ready(_)) {
            f.update();
        }
        f.redraw();
    }
}

/// Whether the user is in the settings.
pub fn is_active() -> bool {
    form().is_some_and(|f| f.window == unsafe { GetForegroundWindow() })
}

fn color(rgb: u32) -> COLORREF {
    COLORREF((rgb & 0xFF) << 16 | rgb & 0xFF00 | rgb >> 16)
}

const CENTER: DRAW_TEXT_FORMAT = DRAW_TEXT_FORMAT(DT_CENTER.0 | DT_VCENTER.0 | DT_SINGLELINE.0);

/// Draws one frame of the window.
struct Painter<'a> {
    form: &'a Form,
    at: Layout,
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

    /// The outline of a box with round corners.
    fn round_path(&self, [l, t, r, b]: [i32; 4], radius: i32) -> *mut GpPath {
        let [l, t, r, b] = [l, t, r, b].map(|n| self.px(n) as f32);
        let d = (self.px(radius) * 2) as f32;
        let mut path = std::ptr::null_mut();
        unsafe {
            GdipCreatePath(FillModeAlternate, &mut path);
            for (x, y, start) in [(l, t, 180.0), (r - d, t, 270.0), (r - d, b - d, 0.0), (l, b - d, 90.0)] {
                GdipAddPathArc(path, x, y, d, d, start, 90.0);
            }
            GdipClosePathFigure(path);
        }
        path
    }

    /// A box with round corners, filled or as an outline.
    fn round(&self, area: [i32; 4], radius: i32, rgb: u32, filled: bool) {
        let path = self.round_path(area, radius);
        unsafe {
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

    /// A box with round corners, filled from one color at its left to another at its right.
    fn soft(&self, area @ [l, _, r, _]: [i32; 4], radius: i32, (left, right): (u32, u32)) {
        // A bit wider than the box, or its first column gets the last color.
        let [from, to] = [self.px(l) - 1, self.px(r) + 1].map(|x| PointF { X: x as f32, Y: 0.0 });
        let path = self.round_path(area, radius);
        unsafe {
            let mut brush = std::ptr::null_mut();
            GdipCreateLineBrush(&from, &to, 0xFF000000 | left, 0xFF000000 | right, WrapModeTileFlipXY, &mut brush);
            GdipFillPath(self.graphics, brush as _, path);
            GdipDeleteBrush(brush as _);
            GdipDeletePath(path);
        }
    }

    /// Text in the font that is selected now, going from one color at a point to another at a second one.
    fn soft_text(&self, text: &str, (from, to): (PointF, PointF), (first, last): (u32, u32)) {
        unsafe {
            let (mut font, mut format, mut brush) = (std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());
            GdipCreateFontFromDC(self.dc, &mut font);
            GdipStringFormatGetGenericTypographic(&mut format);
            GdipCreateLineBrush(&from, &to, 0xFF000000 | first, 0xFF000000 | last, WrapModeTileFlipXY, &mut brush);
            GdipSetTextRenderingHint(self.graphics, TextRenderingHintAntiAliasGridFit);
            let place = RectF { X: from.X, Y: from.Y, Width: 200.0, Height: 100.0 };
            GdipDrawString(self.graphics, &HSTRING::from(text), -1, font, &place, format, brush as _);
            GdipDeleteBrush(brush as _);
            GdipDeleteFont(font);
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
            self.soft_text("rust", (from, to), (0xFFC04D, 0xE8401C));
        }
    }

    fn hover(&self, item: Item) -> bool {
        self.form.hover.get() == Some(item)
    }

    fn name(&self, item: Item, name: &str, rgb: u32) {
        let [l, t, _, b] = self.at.area(item);
        self.text(name, [LEFT + INSET, t, l - 4, b], PLAIN, rgb, DT_VCENTER | DT_SINGLELINE);
    }

    /// A name and value with a slider under them, and maybe a small note with its color in between.
    fn slider(&self, item: Item, name: &str, draft: &Draft, note: Option<(&str, u32)>) {
        let [l, t, r, b] = self.at.area(item);
        let usable = item != MicVolume || draft.config.mic;
        let (rgb, knob_rgb) = if usable { (TEXT, WHITE) } else { (DIM, DIM) };
        let top = if note.is_some() { t - 42 } else { t - 24 };
        self.text(name, [l, top, r - 80, top + 20], PLAIN, rgb, DT_LEFT);
        self.text(&draft.label(item), [r - 80, top, r, top + 20], PLAIN, rgb, DT_RIGHT);
        if let Some((note, rgb)) = note {
            self.text(note, [l, top + 20, r, top + 38], SMALL, rgb, DT_SINGLELINE | DT_END_ELLIPSIS);
        }
        let y = (t + b) / 2;
        let (left, right) = self.at.track(item);
        let knob = left + (draft.part(item) * (right - left) as f32) as i32;
        self.fill([l, y - 1, r, y + 2], TRACK);
        if usable {
            self.soft([l, y - 1, knob, y + 2], 1, SOFT);
        }
        self.circle(knob, y, 7, knob_rgb);
    }

    fn group_title(&self, title: &str, top: i32) {
        self.text(title, [LEFT + 2, top - 24, self.at.right(), top - 4], SMALL, DIM, DT_VCENTER | DT_SINGLELINE);
    }

    fn stepper(&self, item: Item, name: &str, draft: &Draft) {
        let [l, t, r, b] = self.at.area(item);
        let usable = item != MicDevice || draft.config.mic;
        let rgb = if usable { TEXT } else { DIM };
        let arrows = if !usable { TRACK } else if self.hover(item) { WHITE } else { DIM };
        self.name(item, name, rgb);
        self.text(&draft.label(item), [l + 24, t, r - 24, b], PLAIN, rgb, CENTER | DT_END_ELLIPSIS);
        let y = (t + b) / 2;
        self.lines(&[(l + 20, y - 4), (l + 16, y), (l + 20, y + 4)], arrows);
        self.lines(&[(r - 6, y - 4), (r - 2, y), (r - 6, y + 4)], arrows);
    }

    fn switch(&self, item: Item, name: &str, usable: bool, on: bool) {
        let [l, t, r, b] = self.at.area(item);
        self.name(item, name, if usable { TEXT } else { DIM });
        let y = (t + b) / 2;
        if on {
            self.soft([l, y - 9, r, y + 9], 9, SOFT);
        } else {
            self.round([l, y - 9, r, y + 9], 9, TRACK, true);
        }
        self.circle(if on { r - 9 } else { l + 9 }, y, 6, if !usable { BACK } else if on { 0xFFFFFF } else { DIM });
    }

    /// A folder or a hotkey, which can be clicked to change it.
    fn link(&self, item: Item, name: &str, value: &str) {
        self.name(item, name, TEXT);
        let listening = self.form.listening.get() == Some(item);
        let (value, rgb) = if listening { ("Press the new keys", DIM) } else { (value, TEXT) };
        if item == Browse {
            self.text(value, self.at.area(item), PLAIN, if self.hover(item) { WHITE } else { ACCENT }, DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_PATH_ELLIPSIS);
        } else {
            let [l, t, r, b] = self.at.area(item);
            self.round([l, t + 1, r, b - 1], 6, if listening { ACCENT } else if self.hover(item) { DIM } else { TRACK }, false);
            self.text(value, self.at.area(item), PLAIN, rgb, CENTER);
        }
    }

    /// This version, and what can be done to get a newer one.
    fn update(&self) {
        self.name(Update, &format!("Version {}", update::VERSION), TEXT);
        let (news, problem) = self.form.news.lock().unwrap().clone();
        let (text, usable) = match &news {
            News::Unknown => ("Check for updates".into(), true),
            News::Looking => ("Checking...".into(), false),
            News::Newest => ("This is the newest".into(), false),
            News::Ready(r) => (format!("Update to {}", r.version), true),
            News::Fetching => ("Updating...".into(), false),
        };
        let area @ [l, t, r, b] = self.at.area(Update);
        let (hover, button) = (usable && self.hover(Update), [l, t + 1, r, b - 1]);
        if matches!(news, News::Ready(_)) {
            self.soft(button, 6, if hover { BRIGHT } else { SOFT });
            self.text(&text, area, PLAIN, WHITE, CENTER);
        } else {
            self.round(button, 6, if hover { DIM } else { TRACK }, false);
            self.text(&text, area, PLAIN, if usable { TEXT } else { DIM }, CENTER);
        }
        let (note, rgb) = match news {
            _ if !problem.is_empty() => (problem, ERROR),
            News::Ready(_) => (format!("Updating {CLEARS}"), DIM),
            _ => return,
        };
        self.text(&note, [LEFT + 2, t + 40, r, t + 76], SMALL, rgb, DT_WORDBREAK | DT_END_ELLIPSIS);
    }

    /// The picture of a clip, or an empty box until there is one.
    fn picture(&self, clip: &Path, area: [i32; 4]) {
        self.round(area, 7, SELECTED, true);
        let pictures = self.form.pictures.lock().unwrap();
        let Some((_, Some(picture))) = pictures.iter().find(|p| p.0 == clip) else { return };
        unsafe {
            let mut size = BITMAP::default();
            GetObjectW(picture.0.into(), size_of::<BITMAP>() as i32, Some(&mut size as *mut _ as _));
            // Fills the box. What does not fit is cut off at both sides, because not every video is 16:9.
            let [l, t, r, b] = area.map(|n| self.px(n) as f32);
            let (width, height) = (size.bmWidth as f32, size.bmHeight as f32);
            let scale = ((r - l) / width).max((b - t) / height);
            let (x, y) = (l + (r - l - width * scale) / 2.0, t + (b - t - height * scale) / 2.0);
            let (mut image, mut brush) = (std::ptr::null_mut(), std::ptr::null_mut());
            GdipCreateBitmapFromHBITMAP(picture.0, HPALETTE::default(), &mut image);
            GdipCreateTexture(image as _, WrapModeClamp, &mut brush);
            GdipTranslateTextureTransform(brush, x, y, MatrixOrderPrepend);
            GdipScaleTextureTransform(brush, scale, scale, MatrixOrderPrepend);
            let path = self.round_path(area, 7);
            GdipFillPath(self.graphics, brush as _, path);
            GdipDeletePath(path);
            GdipDeleteBrush(brush as _);
            GdipDisposeImage(image as _);
        }
    }

    fn clips(&self, draft: &Draft) {
        let clips = self.form.clips.borrow();
        let today = unsafe { GetLocalTime() };
        let today = (today.wYear as i32, today.wMonth as i32, today.wDay as i32);
        for (n, path) in clips.iter().enumerate() {
            let [l, t, r, b] = self.at.card(n);
            if b < 0 || t > self.at.bottom() {
                continue;
            }
            let below = b - CAPTION;
            self.picture(path, [l, t, r, below]);
            if self.hover(Play(n)) {
                let (x, y) = ((l + r) / 2, (t + below) / 2);
                self.circle(x, y, 17, SIDE);
                self.text("\u{E768}", [x - 16, y - 17, x + 18, y + 17], ICON, WHITE, CENTER);
            }
            let file = path.file_stem().unwrap_or_default().to_string_lossy();
            let (name, time) = name_and_time(&file, today).unwrap_or((&file, String::new()));
            // The small line also tells what the icon under the mouse does.
            let asking = self.form.deleting.get() == Some(n);
            let (copy, delete) = (self.hover(ForDiscord(n)), self.hover(Delete(n)));
            let (has_copy, delete_copy) = (self.form.copies.borrow().get(n) == Some(&true), self.hover(DeleteCopy(n)));
            let (small, rgb) = match () {
                _ if asking => ("Click again to delete", ERROR),
                _ if delete => ("Delete", ERROR),
                _ if delete_copy => ("Delete copy", ERROR),
                _ if copy => ("Copy for Discord", ACCENT),
                _ => (time.as_str(), DIM),
            };
            let line = DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
            let end = if has_copy { r - 86 } else { r - 58 };
            self.text(name, [l, below + 5, end, below + 25], PLAIN, TEXT, line);
            self.text(small, [l, below + 25, end, below + 42], SMALL, rgb, line);
            if has_copy {
                // The copy icon with a small cross on its corner.
                let area = self.at.area(DeleteCopy(n));
                let rgb = if delete_copy { ERROR } else { DIM };
                self.text("\u{E8C8}", area, ICON, rgb, CENTER);
                let (x, y) = (area[2] - 7, area[3] - 8);
                self.circle(x, y, 6, BACK);
                self.lines(&[(x - 3, y - 3), (x + 3, y + 3)], rgb);
                self.lines(&[(x + 3, y - 3), (x - 3, y + 3)], rgb);
            }
            self.text("\u{E8C8}", self.at.area(ForDiscord(n)), ICON, if copy { ACCENT } else { DIM }, CENTER);
            self.text("\u{E74D}", self.at.area(Delete(n)), ICON, if asking || delete { ERROR } else { DIM }, CENTER);
        }
        match clips.len() {
            0 => {}
            1 => self.group_title("1 clip", CLIPS_TOP - self.at.scroll),
            n => self.group_title(&format!("{n} clips"), CLIPS_TOP - self.at.scroll),
        }
        // Clips scroll under the header and the buttons.
        self.fill([SIDE_WIDTH, 0, self.at.width + 1, HEADER_HEIGHT], BACK);
        self.fill([SIDE_WIDTH, self.at.bottom(), self.at.width + 1, self.at.height + 1], BACK);
        let max = self.at.max_scroll(clips.len());
        if max > 0 {
            let (top, space) = (HEADER_HEIGHT, self.at.bottom() - HEADER_HEIGHT - 6);
            let length = (space * space / (space + max)).max(24);
            let y = top + (space - length) * self.at.scroll / max;
            self.round([self.at.width - 9, y, self.at.width - 5, y + length], 2, TRACK, true);
        }
        if clips.is_empty() {
            let text = format!("No clips yet. {} saves one.", draft.label(SaveKey));
            self.text(&text, [LEFT, HEADER_HEIGHT, self.at.right(), self.at.bottom()], PLAIN, DIM, CENTER);
        }
        let rgb = if self.hover(Folder) { WHITE } else { ACCENT };
        self.text("Open folder", self.at.area(Folder), PLAIN, rgb, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
    }

    fn sidebar(&self) {
        self.fill([0, 0, SIDE_WIDTH, self.at.height + 1], SIDE);
        self.fill([SIDE_WIDTH - 1, 0, SIDE_WIDTH, self.at.height + 1], LINE);
        self.title();
        for (n, (name, icon, _)) in PAGES.iter().enumerate() {
            let a @ [l, t, r, b] = self.at.area(Page(n));
            let open = self.form.page.get() == n;
            if open {
                self.round(a, 7, SELECTED, true);
            }
            if open {
                unsafe { SelectObject(self.dc, self.form.fonts[ICON].into()) };
                // The icons are 16 high.
                let (x, y) = (self.px(l + 12) as f32, self.px((t + b) / 2 - 8) as f32);
                self.soft_text(icon, (PointF { X: x, Y: y }, PointF { X: x, Y: y + self.px(16) as f32 }), SOFT);
            } else {
                self.text(icon, [l + 12, t, l + 32, b], ICON, DIM, DT_VCENTER | DT_SINGLELINE);
            }
            self.text(name, [l + 40, t, r, b], PLAIN, if open || self.hover(Page(n)) { WHITE } else { DIM }, DT_VCENTER | DT_SINGLELINE);
        }
    }

    fn paint(&self) {
        let draft = self.form.draft.borrow();
        let page = self.form.page.get();
        self.fill([0, 0, self.at.width + 1, self.at.height + 1], BACK);
        if page == CLIPS {
            self.clips(&draft);
        }
        self.sidebar();
        self.text(PAGES[page].0, [LEFT, 0, LEFT + 200, HEADER_HEIGHT], HEADING, TEXT, DT_VCENTER | DT_SINGLELINE);
        let (x, rgb) = (self.at.area(Close)[0] + 13, if self.hover(Close) { WHITE } else { DIM });
        self.lines(&[(x, 23), (x + 10, 33)], rgb);
        self.lines(&[(x + 10, 23), (x, 33)], rgb);
        let right = self.at.right();
        for (name, rows) in PAGES[page].2 {
            let (top, bottom) = (rows[0], rows[rows.len() - 1]);
            self.group_title(name, top);
            self.round([LEFT, top, right, bottom], 8, GROUP, true);
            for y in &rows[1..rows.len() - 1] {
                self.fill([LEFT + INSET, *y, right - INSET, y + 1], LINE);
            }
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
                self.switch(GameOnly, "Game sound only", true, draft.config.game_only);
                self.switch(Mic, "Record microphone", true, draft.config.mic);
                self.stepper(MicDevice, "Input", &draft);
                self.slider(MicVolume, "Volume", &draft, None);
                self.switch(MicFile, "Separate file", draft.config.mic, draft.config.mic && draft.config.mic_file);
                self.slider(OwnVolume, "Notification sounds", &draft, None);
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
                self.update();
            }
            _ => {}
        }
        if self.at.footer {
            self.footer();
        }
        if let (true, Some(item)) = (self.form.keyboard.get(), self.form.focus.get()) {
            let [l, t, r, b] = self.at.area(item);
            self.round([l - 3, t - 1, r + 3, b + 1], 6, TEXT, false);
        }
    }

    fn footer(&self) {
        let error = self.form.error.borrow();
        let saving = format!("Saving {CLEARS}");
        let (note, rgb, top) = if !error.is_empty() {
            (error.as_str(), ERROR, 60)
        } else {
            (saving.as_str(), DIM, 52)
        };
        self.text(note, [LEFT, self.at.height - top, self.at.area(Cancel)[0] - 4, self.at.height - 10], SMALL, rgb, DT_WORDBREAK | DT_END_ELLIPSIS);
        if !self.form.changed() {
            return;
        }
        self.text("Cancel", self.at.area(Cancel), PLAIN, if self.hover(Cancel) { DIM } else { WHITE }, CENTER);
        self.soft(self.at.area(Save), 7, if self.hover(Save) { BRIGHT } else { SOFT });
        self.text("Save", self.at.area(Save), PLAIN, WHITE, CENTER);
    }
}

impl Form {
    fn layout(&self) -> Layout {
        // Rounded up, because sizes in pixels are rounded down.
        let unscaled = |n: i32| (n * 96 + self.dpi - 1) / self.dpi;
        let (width, height) = self.size.get();
        let footer = self.changed() || !self.error.borrow().is_empty();
        Layout { width: unscaled(width), height: unscaled(height), scroll: self.scroll.get(), footer }
    }

    /// Whether there is something to save.
    fn changed(&self) -> bool {
        self.draft.borrow().config != *self.original.borrow()
    }

    /// The controls that can be used now.
    fn items(&self) -> Vec<(Item, [i32; 4])> {
        let (at, page) = (self.layout(), self.page.get());
        let fixed = ITEMS.iter().filter(|(i, p, _)| (*p == page || *p == ALL) && (self.changed() || !matches!(i, Save | Cancel)));
        let mut items: Vec<_> = fixed.map(|(i, ..)| (*i, at.area(*i))).collect();
        if page == CLIPS {
            for n in 0..self.clips.borrow().len() {
                items.extend([Play(n), ForDiscord(n), Delete(n)].map(|i| (i, at.area(i))));
                if self.copies.borrow().get(n) == Some(&true) {
                    items.push((DeleteCopy(n), at.area(DeleteCopy(n))));
                }
            }
        }
        items
    }

    fn hit(&self, (x, y): (i32, i32)) -> Option<(Item, [i32; 4])> {
        let clips = HEADER_HEIGHT..self.layout().bottom();
        // The last one, because the icons are on top of their card.
        self.items().into_iter().rfind(|(i, [l, t, r, b])| {
            (*l..*r).contains(&x) && (*t..*b).contains(&y) && (!matches!(i, Play(_) | ForDiscord(_) | Delete(_) | DeleteCopy(_)) || clips.contains(&y))
        })
    }

    fn look_for_microphones(&self) {
        self.draft.borrow_mut().microphones = crate::audio::microphones().unwrap_or_default();
    }

    fn look_for_copies(&self) {
        self.copies.replace(self.clips.borrow().iter().map(|c| crate::small::copy_name(c).exists()).collect());
    }

    fn look_for_clips(&self) {
        self.clips.replace(crate::small::clips(&self.original.borrow().output));
        self.look_for_copies();
        // The list may have moved.
        self.deleting.set(None);
        self.scroll_to(self.scroll.get());
    }

    fn scroll_to(&self, scroll: i32) {
        if self.page.get() != CLIPS {
            return;
        }
        let at = self.layout();
        let clips = self.clips.borrow();
        self.scroll.set(scroll.clamp(0, at.max_scroll(clips.len())));
        let at = self.layout();
        // One row more at both sides, so scrolling shows them right away.
        let near = -at.card_size().1..at.bottom() + at.card_size().1;
        let near: Vec<_> = clips.iter().enumerate().filter(|(n, _)| near.contains(&at.card(*n)[1])).map(|(_, c)| c.clone()).collect();
        self.make_pictures(&near);
        self.redraw();
    }

    /// Makes the missing pictures on a thread of its own, because a sleeping drive takes seconds to wake up.
    fn make_pictures(&self, clips: &[PathBuf]) {
        let mut pictures = self.pictures.lock().unwrap();
        pictures.retain(|p| clips.contains(&p.0));
        let missing: Vec<_> = clips.iter().filter(|c| !pictures.iter().any(|p| p.0 == **c)).cloned().collect();
        if missing.is_empty() {
            return;
        }
        pictures.extend(missing.iter().map(|c| (c.clone(), None)));
        let (pictures, window, dpi) = (self.pictures.clone(), self.window.0 as usize, self.dpi);
        std::thread::spawn(move || unsafe {
            let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            for clip in missing {
                // Only this thread is left when the window has closed.
                if Arc::strong_count(&pictures) == 1 {
                    break;
                }
                let made = picture(&clip, dpi);
                let mut pictures = pictures.lock().unwrap();
                match made {
                    Ok(made) => {
                        if let Some(p) = pictures.iter_mut().find(|p| p.0 == clip) {
                            p.1 = Some(made);
                        }
                    }
                    // Tried again the next time, since a clip may still be being written.
                    Err(_) => pictures.retain(|p| p.0 != clip),
                }
                drop(pictures);
                let _ = InvalidateRect(Some(HWND(window as _)), None, false);
            }
            if ready {
                CoUninitialize();
            }
        });
    }

    /// Looks for a new version, or downloads the one that was found. On a thread, because it takes seconds.
    fn update(&self) {
        let mut news = self.news.lock().unwrap();
        let release = match &news.0 {
            News::Unknown => None,
            // The app starts again after an update.
            News::Ready(_) if self.changed() => {
                news.1 = "Save or cancel your changes first.".into();
                return;
            }
            News::Ready(r) => Some(r.clone()),
            _ => return,
        };
        *news = (if release.is_some() { News::Fetching } else { News::Looking }, String::new());
        let (news, window) = (self.news.clone(), self.window.0 as usize);
        std::thread::spawn(move || {
            let window = Some(HWND(window as _));
            let result = match &release {
                None => update::look().map(|found| found.map_or(News::Newest, News::Ready)),
                Some(r) => update::fetch(r).map(|()| News::Fetching),
            };
            let fetched = release.is_some() && result.is_ok();
            *news.lock().unwrap() = result.map_or_else(
                |e| {
                    crate::log(&format!("Update: {e}"));
                    let what = if release.is_some() { "update. Try again, or get it from the GitHub page." } else { "check. Is the internet working?" };
                    (release.map_or(News::Unknown, News::Ready), format!("Could not {what}"))
                },
                |news| (news, String::new()),
            );
            unsafe {
                if fetched {
                    let _ = PostMessageW(window, WM_FETCHED, WPARAM(0), LPARAM(0));
                }
                let _ = InvalidateRect(window, None, false);
            }
        });
    }

    /// Puts the downloaded version in place and starts it.
    fn install(&self) {
        match update::install() {
            Ok(()) => crate::restart_updated(),
            Err(e) => {
                crate::log(&format!("Update: {e}"));
                *self.news.lock().unwrap() = (News::Unknown, "Could not replace Crust.exe in its folder.".into());
                self.redraw();
            }
        }
    }

    fn redraw(&self) {
        let _ = unsafe { InvalidateRect(Some(self.window), None, false) };
    }

    fn paint(&self) {
        unsafe {
            let mut info = PAINTSTRUCT::default();
            let screen = BeginPaint(self.window, &mut info);
            // Drawn off screen first, so it does not flicker.
            let (width, height) = self.size.get();
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let old = SelectObject(dc, bitmap.into());
            SetBkMode(dc, TRANSPARENT);
            let old_font = SelectObject(dc, self.fonts[0].into());
            let mut graphics = std::ptr::null_mut();
            GdipCreateFromHDC(dc, &mut graphics);
            GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
            GdipSetInterpolationMode(graphics, InterpolationModeHighQualityBicubic);
            Painter { form: self, at: self.layout(), dc, graphics }.paint();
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
        let hit = self.hit((x, y));
        self.focus.set(hit.map(|h| h.0));
        self.redraw();
        if hit.is_none() {
            self.deleting.set(None);
        }
        match hit {
            Some((item @ (Length | Bitrate | MicVolume | OwnVolume), _)) => {
                self.dragging.set(Some(item));
                let track = self.layout().track(item);
                self.draft.borrow_mut().slide(item, x, track);
                unsafe { SetCapture(self.window) };
            }
            Some((item @ (Quality | Resolution | Rate | Storage | MicDevice), [l, _, r, _])) => {
                self.draft.borrow_mut().step(item, x > (l + r) / 2);
            }
            Some((item, _)) => self.press(item),
            None => {}
        }
    }

    fn mouse_move(&self, (x, y): (i32, i32)) {
        if let Some(item) = self.dragging.get() {
            let track = self.layout().track(item);
            self.draft.borrow_mut().slide(item, x, track);
            return self.redraw();
        }
        let hover = self.hit((x, y)).map(|h| h.0);
        if self.hover.replace(hover) != hover {
            if self.page.get() == CLIPS {
                // One may have been finished meanwhile.
                self.look_for_copies();
            }
            self.redraw();
        }
        // Asks for WM_MOUSELEAVE.
        let mut track = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.window, dwHoverTime: 0 };
        let _ = unsafe { TrackMouseEvent(&mut track) };
    }

    fn mouse_up(&self) {
        if let Some(item) = self.dragging.take() {
            let _ = unsafe { ReleaseCapture() };
            if item == OwnVolume {
                // Lets the user hear how loud it is now.
                let volume = self.draft.borrow().config.own_volume;
                std::thread::spawn(move || crate::sound::play(crate::sound::SAVED, volume));
            }
        }
    }

    fn press(&self, item: Item) {
        // Anything but the same clip's bin is a no.
        let deleting = self.deleting.take();
        match item {
            Delete(n) if deleting == Some(n) => {
                let clip = self.clips.borrow()[n].clone();
                let [game, microphone] = crate::mp4::part_names(&clip);
                let files = [clip.clone(), crate::small::copy_name(&clip), game, microphone];
                *self.error.borrow_mut() = recycle(self.window, &files).err().unwrap_or_default();
                self.look_for_clips();
                self.focus.set(None);
            }
            Delete(n) => self.deleting.set(Some(n)),
            // No need to ask, because another one can be made.
            DeleteCopy(n) => {
                let copy = crate::small::copy_name(&self.clips.borrow()[n]);
                *self.error.borrow_mut() = recycle(self.window, &[copy]).err().unwrap_or_default();
                self.look_for_copies();
                self.hover.set(None);
                self.focus.set(None);
            }
            Close => self.close(),
            // Back to what is saved. The window stays open, like after saving.
            Cancel => {
                self.draft.borrow_mut().config = self.original.borrow().clone();
                self.error.borrow_mut().clear();
                self.news.lock().unwrap().1.clear();
                // The button is gone now.
                self.focus.set(None);
                self.hover.set(None);
            }
            Save => self.save(),
            Page(n) => {
                self.page.set(n);
                if n == SOUND {
                    self.look_for_microphones();
                }
                if n == CLIPS {
                    self.scroll.set(0);
                    self.look_for_clips();
                }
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
                let folder = self.original.borrow().output.clone();
                let _ = std::fs::create_dir_all(&folder);
                crate::open(&folder);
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
            Update => self.update(),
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
            (VK_ESCAPE, _) => return self.close(),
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
                if let item @ (Play(_) | ForDiscord(_) | Delete(_) | DeleteCopy(_)) = items[at] {
                    // Scrolls to it.
                    let layout = self.layout();
                    let [_, t, _, b] = layout.area(item);
                    let by = (b + GAP - layout.bottom()).max(0).min(t - CLIPS_TOP) + (t - CLIPS_TOP).min(0);
                    self.scroll_to(layout.scroll + by);
                }
            }
            (VK_LEFT | VK_RIGHT, Some(item @ (Length | Quality | Resolution | Rate | Bitrate | MicVolume | OwnVolume | MicDevice | Storage))) => {
                self.draft.borrow_mut().step(item, vk == VK_RIGHT)
            }
            (VK_SPACE | VK_RETURN, Some(item @ (Page(_) | Stretch | Hevc | GameOnly | Mic | MicFile | Startup | Auto | SaveKey | RecordKey | OnOffKey | DiscordKey | Browse | Update | Play(_) | ForDiscord(_) | Delete(_) | DeleteCopy(_) | Folder | Cancel | Close | Save))) => {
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
        let mut config = self.draft.borrow().config.clone();
        // Nothing changed, so there is no reason to clear the replay.
        if !self.changed() {
            return;
        }
        if let Some(size) = self.new_size(&config) {
            config.window_size = size;
        }
        match self.check(&config).and_then(|()| config::save(&self.file, &config)) {
            // The window stays open, so more can be changed.
            Ok(()) => {
                self.error.borrow_mut().clear();
                self.draft.borrow_mut().config = config.clone();
                self.original.replace(config);
                // The button is gone now.
                self.focus.set(None);
                self.hover.set(None);
                if self.page.get() == CLIPS {
                    self.look_for_clips();
                }
                (self.on_done)(true);
            }
            Err(e) => *self.error.borrow_mut() = e,
        }
        self.redraw();
    }

    /// The size to remember, if it changed. Filling the screen is not remembered.
    fn new_size(&self, c: &Config) -> Option<(u32, u32)> {
        let at = self.layout();
        let size = (at.width as u32, at.height as u32);
        (size != c.window_size && !unsafe { IsZoomed(self.window) }.as_bool()).then_some(size)
    }

    fn close(&self) {
        // Only the size, so everything else in the file stays as it was.
        if let Ok(mut c) = config::load(&self.file, false) {
            if let Some(size) = self.new_size(&c) {
                c.window_size = size;
                let _ = config::save(&self.file, &c);
            }
        }
        FORM.set(None);
        unsafe {
            let _ = DestroyWindow(self.window);
            for f in self.fonts {
                let _ = DeleteObject(f.into());
            }
            GdiplusShutdown(self.gdi_plus);
        }
        (self.on_done)(false);
    }
}

/// Moves the files that are there to the Recycle Bin. Windows asks first if the drive has none.
fn recycle(owner: HWND, wanted: &[PathBuf]) -> std::result::Result<(), String> {
    let mut files = Vec::new();
    for file in wanted.iter().filter(|f| f.exists()) {
        files.extend(file.as_os_str().encode_wide());
        files.push(0);
    }
    if files.is_empty() {
        return Ok(());
    }
    files.push(0);
    let mut job = SHFILEOPSTRUCTW {
        hwnd: owner,
        wFunc: FO_DELETE,
        pFrom: windows::core::PCWSTR(files.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    let result = unsafe { SHFileOperationW(&mut job) };
    if result != 0 && !job.fAnyOperationsAborted.as_bool() && wanted[0].exists() {
        return Err("Could not delete it. Close it in other apps and try again.".into());
    }
    Ok(())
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
    match message {
        WM_NCCALCSIZE if wparam.0 != 0 => return LRESULT(0),
        // -1 keeps Windows from drawing the hidden frame.
        WM_NCACTIVATE => return unsafe { DefWindowProcW(window, message, wparam, LPARAM(-1)) },
        _ => {}
    }
    let Some(f) = form() else { return default() };
    match message {
        WM_PAINT => f.paint(),
        WM_ERASEBKGND => return LRESULT(1),
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => f.mouse_down(f.point(lparam)),
        WM_MOUSEMOVE => f.mouse_move(f.point(lparam)),
        WM_MOUSELEAVE => {
            f.hover.set(None);
            f.redraw();
        }
        WM_MOUSEWHEEL => {
            f.hover.set(None);
            f.scroll_to(f.scroll.get() - (wparam.0 >> 16) as i16 as i32 * 80 / 120);
        }
        WM_LBUTTONUP | WM_CAPTURECHANGED => f.mouse_up(),
        WM_KEYDOWN => f.key(VIRTUAL_KEY(wparam.0 as u16)),
        // Alt combinations and F10 arrive here. Alt+F4 still closes the window otherwise.
        WM_SYSKEYDOWN if f.listening.get().is_some() => f.key(VIRTUAL_KEY(wparam.0 as u16)),
        WM_ACTIVATE => {
            let active = wparam.0 & 0xFFFF != 0;
            (f.on_active)(active);
            // A microphone may have been plugged in meanwhile.
            if active && f.page.get() == SOUND {
                f.look_for_microphones();
                f.redraw();
            }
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
        WM_SIZE if wparam.0 as u32 != SIZE_MINIMIZED => {
            f.size.set((lparam.0 as u16 as i32, (lparam.0 >> 16) as u16 as i32));
            f.scroll_to(f.scroll.get());
            f.redraw();
        }
        WM_GETMINMAXINFO => {
            let limits = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
            limits.ptMinTrackSize = POINT { x: MIN.0 * f.dpi / 96, y: MIN.1 * f.dpi / 96 };
            // Without this a full window would cover the taskbar.
            let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if unsafe { GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut screen) }.as_bool() {
                let (all, work) = (screen.rcMonitor, screen.rcWork);
                limits.ptMaxPosition = POINT { x: work.left - all.left, y: work.top - all.top };
                limits.ptMaxSize = POINT { x: work.right - work.left, y: work.bottom - work.top };
            }
        }
        // The edges resize the window. The header moves it, except for its buttons.
        WM_NCHITTEST => {
            let mut corner = RECT::default();
            let _ = unsafe { GetWindowRect(window, &mut corner) };
            let (x, y) = (lparam.0 as i16 as i32 - corner.left, (lparam.0 >> 16) as i16 as i32 - corner.top);
            let full = unsafe { IsZoomed(window) }.as_bool();
            let edge = if full { 0 } else { EDGE * f.dpi / 96 };
            let (left, right) = (x < edge, x >= corner.right - corner.left - edge);
            let (top, bottom) = (y < edge, y >= corner.bottom - corner.top - edge);
            let side = match (left, right, top, bottom) {
                (true, _, true, _) => HTTOPLEFT,
                (_, true, true, _) => HTTOPRIGHT,
                (true, _, _, true) => HTBOTTOMLEFT,
                (_, true, _, true) => HTBOTTOMRIGHT,
                (true, ..) => HTLEFT,
                (_, true, ..) => HTRIGHT,
                (_, _, true, _) => HTTOP,
                (_, _, _, true) => HTBOTTOM,
                _ => 0,
            };
            if side != 0 {
                return LRESULT(side as isize);
            }
            let point = (x * 96 / f.dpi, y * 96 / f.dpi);
            let header = point.1 < HEADER_HEIGHT && f.hit(point).is_none();
            return LRESULT(if header { HTCAPTION } else { HTCLIENT } as isize);
        }
        WM_FETCHED => f.install(),
        WM_CLOSE => f.close(),
        _ => return default(),
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NORMAL: Layout = Layout { width: WIDTH, height: HEIGHT, scroll: 0, footer: true };

    #[test]
    fn clip_names_split_into_game_and_time() {
        let read = |name| name_and_time(name, (2027, 1, 1));
        assert_eq!(read("My Game 2027-01-01 08-36-38"), Some(("My Game", "Today  08:36".into())));
        assert_eq!(read("My Game 2026-12-31 08-36-38"), Some(("My Game", "Yesterday  08:36".into())));
        assert_eq!(read("My Game 2026-12-28 08-36-38"), Some(("My Game", "Dec 28, 2026  08:36".into())));
        for renamed in ["my best ace", "ace", "a 2026-00-10 08-36-38", "a 2026-13-10 08-36-38", "a b-c-d 1-2-3", ""] {
            assert_eq!(read(renamed), None, "{renamed}");
        }
        assert_eq!(days((2028, 3, 1)) - days((2028, 2, 28)), 2);
        assert_eq!(days((2027, 3, 1)) - days((2027, 2, 28)), 1);
    }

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
            game_only: false,
            mic: false,
            mic_volume: 100,
            mic_device: String::new(),
            mic_file: false,
            own_volume: 100,
            save_key: key(0x46),
            record_key: key(0x78),
            on_off_key: key(0x77),
            discord_key: key(0x76),
            autostart: false,
            auto_on_off: false,
            output: "X:\\clips".into(),
            window_size: (620, 528),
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
            let (left, right) = NORMAL.track(item);
            for (x, value) in [(-500, range.start()), (left, range.start()), (right, range.end()), (9999, range.end())] {
                d.slide(item, x, (left, right));
                assert_eq!(if item == Length { d.config.replay_seconds } else { d.config.bitrate_mbps }, *value);
            }
        }
        d.slide(Length, 9999, (0, 100));
        d.step(Length, true);
        assert_eq!(d.label(Length), "20:00");
        let (left, right) = NORMAL.track(Length);
        for x in left..right {
            d.slide(Length, x, (left, right));
            assert_eq!(d.config.replay_seconds % 5, 0);
        }
    }

    #[test]
    fn microphones_start_with_the_windows_default() {
        let mut d = draft();
        d.microphones = vec![("1".into(), "One".into()), ("2".into(), "Two".into())];
        d.step(MicDevice, true);
        assert_eq!(d.label(MicDevice), "Windows default", "the microphone is off");
        d.config.mic = true;
        let names = [true, true, true, false, false, false].map(|up| {
            d.step(MicDevice, up);
            d.label(MicDevice)
        });
        assert_eq!(names, ["One", "Two", "Two", "One", "Windows default", "Windows default"]);
        d.config.mic_device = "gone".into();
        assert_eq!(d.label(MicDevice), "Not plugged in");
        d.step(MicDevice, true);
        assert_eq!(d.label(MicDevice), "One");
    }

    #[test]
    fn microphone_volume_needs_the_microphone_on() {
        let mut d = draft();
        d.slide(MicVolume, 9999, (0, 100));
        assert_eq!(d.label(MicVolume), "100%");
        d.step(Mic, true);
        d.slide(MicVolume, 9999, (0, 100));
        d.step(MicVolume, true);
        assert_eq!(d.label(MicVolume), "300%");
        d.slide(MicVolume, 0, (0, 100));
        assert_eq!(d.label(MicVolume), "0%");
        d.slide(OwnVolume, 52, (0, 100));
        assert_eq!(d.label(OwnVolume), "50%");
        d.slide(OwnVolume, 0, (0, 100));
        assert_eq!(d.label(OwnVolume), "Off");
    }

    #[test]
    fn controls_do_not_overlap() {
        for (width, height) in [MIN, (WIDTH, HEIGHT), (751, 528), (1100, 900), (2560, 1400)] {
            let at = Layout { width, height, ..NORMAL };
            let mut items: Vec<_> = ITEMS.iter().map(|(i, p, _)| (*i, *p, at.area(*i))).collect();
            // The icons are on top of their own card, so the cards are checked apart.
            items.extend((0..6).flat_map(|n| [ForDiscord(n), Delete(n), DeleteCopy(n)]).map(|i| (i, ALL + 1, at.area(i))));
            items.extend((0..6).map(|n| (Play(n), ALL + 2, at.area(Play(n)))));
            for (n, (a, page, [l, t, r, b])) in items.iter().enumerate() {
                assert!(*l >= 0 && *t >= 0 && l < r && t < b && *r <= width && (*page > ALL || *b <= height), "{a:?}");
                for (c, page2, [l2, t2, r2, b2]) in &items[n + 1..] {
                    let apart = page != page2 && (*page != ALL && *page2 != ALL || *page2 > ALL);
                    assert!(apart || r <= l2 || r2 <= l || b <= t2 || b2 <= t, "{a:?} overlaps {c:?} at {width}x{height}");
                }
            }
            for (i, page, [l, t, r, b]) in items.iter().filter(|i| i.1 < ALL && i.0 != Folder) {
                let inside = PAGES[*page].2.iter().any(|(_, rows)| rows.windows(2).any(|w| w[0] < *t && *b < w[1]));
                assert!(inside && *l >= LEFT + INSET && *r <= at.right() - INSET, "{i:?} is not in a row");
            }
            // The last clip can be scrolled into view.
            let end = Layout { scroll: at.max_scroll(50), ..at };
            assert!(end.card(49)[3] <= end.bottom());
        }
    }
}
