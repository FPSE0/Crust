//! A small notification that slides in at the top right of the screen and fades away by itself.

use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::{
    FillModeAlternate, FontStyleRegular, GdipAddPathArc, GdipClosePathFigure, GdipCreateBitmapFromScan0, GdipCreateFont,
    GdipCreateFontFamilyFromName, GdipCreateFromHDC, GdipCreateLineBrush, GdipCreatePath, GdipCreatePen2, GdipCreateSolidFill,
    GdipDeleteBrush, GdipDeleteFont, GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath, GdipDeletePen, GdipDisposeImage,
    GdipDrawPath, GdipDrawString, GdipFillPath, GdipGetImageGraphicsContext, GdipMeasureString, GdipSetSmoothingMode,
    GdipSetTextRenderingHint, GdiplusShutdown, GdiplusStartup, GdiplusStartupInput, GpPath, PointF, RectF,
    SmoothingModeAntiAlias, TextRenderingHintAntiAlias, UnitPixel, WrapModeTileFlipXY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

// Sizes are for a 96 DPI screen and scaled when used.
const HEIGHT: i32 = 44;
const ICON: i32 = 20;
const PAD: i32 = 16;
const GAP: i32 = 10;
/// Between the two parts of the text.
const SPACE: i32 = 4;
const ROUND: i32 = 12;
/// Room for the shadow on every side.
const SHADOW: i32 = 20;
const RIGHT: i32 = 20;
/// Low enough to stay clear of the buttons of a window.
const TOP: i32 = 100;
const SLIDE: f32 = 28.0;

// In seconds.
const IN: f32 = 0.30;
const HOLD: f32 = 1.70;
/// Time enough to click it.
const HOLD_CLICKABLE: f32 = 4.0;
/// Shown once a day at most, so it stays a bit longer.
const HOLD_UPDATE: f32 = 8.0;
const OUT: f32 = 0.25;

/// What a click on it does.
pub enum Click {
    /// Shows this file in its folder.
    Clip(PathBuf),
    /// Opens the settings where the new version can be installed.
    Update,
}

/// Shows it on its own thread. What comes after a `|` in the text is dimmed. `icon` is a number from `icon/app.res`.
pub fn show(text: &'static str, icon: usize, click: Option<Click>) -> JoinHandle<()> {
    std::thread::spawn(move || {
        if let Err(e) = unsafe { run(text, icon, click) } {
            crate::log(&format!("Notification: {}", e.message()));
        }
    })
}

/// How visible it is (0 to 1) and how far it still is from its place (1 to 0) at a time.
fn pose(t: f32, hold: f32) -> (f32, f32) {
    if t < IN {
        let left = 1.0 - (t / IN).max(0.0);
        (1.0 - left * left, left * left * left)
    } else if t < IN + hold {
        (1.0, 0.0)
    } else {
        let gone = ((t - IN - hold) / OUT).min(1.0);
        (1.0 - gone * gone, 0.5 * gone * gone * gone)
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

unsafe fn run(text: &str, icon: usize, click: Option<Click>) -> Result<()> {
    unsafe {
        let mut gdi_plus = 0;
        let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        GdiplusStartup(&mut gdi_plus, &input, std::ptr::null_mut());
        let dc = CreateCompatibleDC(None);
        let result = draw(dc, text, icon).and_then(|(bitmap, size)| {
            let old = SelectObject(dc, bitmap.into());
            let result = animate(dc, size, click);
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            result
        });
        let _ = DeleteDC(dc);
        GdiplusShutdown(gdi_plus);
        result
    }
}

unsafe fn rounded(x: f32, y: f32, width: f32, height: f32, radius: f32) -> *mut GpPath {
    let mut path = std::ptr::null_mut();
    unsafe {
        GdipCreatePath(FillModeAlternate, &mut path);
        let (d, r, b) = (radius * 2.0, x + width, y + height);
        for (x, y, start) in [(x, y, 180.0), (r - d, y, 270.0), (r - d, b - d, 0.0), (x, b - d, 90.0)] {
            GdipAddPathArc(path, x, y, d, d, start, 90.0);
        }
        GdipClosePathFigure(path);
    }
    path
}

/// Draws it once. The animation only moves and fades the finished picture.
unsafe fn draw(dc: HDC, text: &str, icon: usize) -> Result<(HBITMAP, SIZE)> {
    unsafe {
        let dpi = GetDpiForSystem() as i32;
        let px = |n: i32| n * dpi / 96;
        let (title, detail) = text.split_once('|').unwrap_or((text, ""));

        let mut graphics = std::ptr::null_mut();
        GdipCreateFromHDC(dc, &mut graphics);
        let texts = [(title, w!("Segoe UI Semibold"), 0xFFFFFFFF), (detail, w!("Segoe UI"), 0xFF9A9AA2)].map(|(text, name, color)| {
            let (mut family, mut font, mut bounds) = (std::ptr::null_mut(), std::ptr::null_mut(), RectF::default());
            GdipCreateFontFamilyFromName(name, std::ptr::null_mut(), &mut family);
            GdipCreateFont(family, px(14) as f32, FontStyleRegular.0, UnitPixel, &mut font);
            GdipDeleteFontFamily(family);
            let (text, room) = (HSTRING::from(text), RectF { X: 0.0, Y: 0.0, Width: 2000.0, Height: 200.0 });
            GdipMeasureString(graphics, &text, -1, font, &room, std::ptr::null(), &mut bounds, &mut 0, &mut 0);
            (text, font, color, bounds)
        });
        GdipDeleteGraphics(graphics);

        let text_width = texts[0].3.Width + if detail.is_empty() { 0.0 } else { px(SPACE) as f32 + texts[1].3.Width };
        let (width, height) = (px(PAD + ICON + GAP + PAD) + text_width.ceil() as i32, px(HEIGHT));
        let edge = px(SHADOW);
        let size = SIZE { cx: width + 2 * edge, cy: height + 2 * edge };
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut pixels, None, 0)?;

        const PREMULTIPLIED: i32 = 0xE200B;
        let mut image = std::ptr::null_mut();
        GdipCreateBitmapFromScan0(size.cx, size.cy, size.cx * 4, PREMULTIPLIED, Some(pixels as _), &mut image);
        GdipGetImageGraphicsContext(image as _, &mut graphics);
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        GdipSetTextRenderingHint(graphics, TextRenderingHintAntiAlias);

        let (x, y, w, h, round) = (edge as f32, edge as f32, width as f32, height as f32, px(ROUND) as f32);
        // Many faint layers, each a bit bigger, look like one soft shadow a little below it.
        let down = px(5) as f32;
        let mut shade = std::ptr::null_mut();
        GdipCreateSolidFill(0x04000000, &mut shade);
        let layers = (edge - px(5)) as f32;
        // Closer together near the middle, so the outer edge can't be seen.
        for grow in (1..=layers as i32).map(|n| (n * n) as f32 / layers) {
            let path = rounded(x - grow, y - grow + down, w + 2.0 * grow, h + 2.0 * grow, round + grow);
            GdipFillPath(graphics, shade as _, path);
            GdipDeletePath(path);
        }
        GdipDeleteBrush(shade as _);

        // A little lighter at the top, as if light falls on it.
        let from_top = |top, bottom| {
            let mut brush = std::ptr::null_mut();
            let (from, to) = (PointF { X: 0.0, Y: y - 1.0 }, PointF { X: 0.0, Y: y + h + 1.0 });
            GdipCreateLineBrush(&from, &to, top, bottom, WrapModeTileFlipXY, &mut brush);
            brush
        };
        let (back, light, mut line) = (from_top(0xFF1D1D20, 0xFF121214), from_top(0x38FFFFFF, 0x14FFFFFF), std::ptr::null_mut());
        let body = rounded(x, y, w, h, round);
        GdipFillPath(graphics, back as _, body);
        let border = rounded(x + 0.5, y + 0.5, w - 1.0, h - 1.0, round - 0.5);
        GdipCreatePen2(light as _, 1.0, UnitPixel, &mut line);
        GdipDrawPath(graphics, line, border);
        GdipDeletePen(line);
        GdipDeletePath(border);
        GdipDeletePath(body);
        GdipDeleteBrush(light as _);
        GdipDeleteBrush(back as _);

        let mut left = (edge + px(PAD + ICON + GAP)) as f32;
        for (text, font, color, bounds) in texts {
            let mut front = std::ptr::null_mut();
            GdipCreateSolidFill(color, &mut front);
            let place = RectF { X: left, Y: y + (h - bounds.Height) / 2.0, Width: bounds.Width + 2.0, Height: bounds.Height + 2.0 };
            GdipDrawString(graphics, &text, -1, font, &place, std::ptr::null(), front as _);
            left += bounds.Width + px(SPACE) as f32;
            GdipDeleteBrush(front as _);
            GdipDeleteFont(font);
        }
        GdipDeleteGraphics(graphics);
        GdipDisposeImage(image as _);

        if let Ok(icon) = crate::load_icon(icon, px(ICON)) {
            let old = SelectObject(dc, bitmap.into());
            let (left, top) = (edge + px(PAD), edge + (height - px(ICON)) / 2);
            let _ = DrawIconEx(dc, left, top, icon, px(ICON), px(ICON), 0, None, DI_NORMAL);
            SelectObject(dc, old);
            let _ = DestroyIcon(icon);
        }
        Ok((bitmap, size))
    }
}
unsafe fn animate(dc: HDC, size: SIZE, click: Option<Click>) -> Result<()> {
    unsafe {
        let class = w!("CrustNotification");
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_HAND)?,
            lpszClassName: class,
            ..Default::default()
        });
        // A new one takes the place of the last one, also one from the process that just turned Crust on or off.
        let replaced = FindWindowW(class, PCWSTR::null()).ok();
        // It never takes the keyboard away from the game.
        let mut style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        // Clicks go through it to a game, so shooting can't open a folder.
        let click = click.filter(|_| crate::game::current().is_none());
        if click.is_none() {
            style |= WS_EX_TRANSPARENT;
        }
        let hold = match click {
            Some(Click::Clip(_)) => HOLD_CLICKABLE,
            Some(Click::Update) => HOLD_UPDATE,
            None => HOLD,
        };
        let window = CreateWindowExW(style, class, w!("Crust"), WS_POPUP, 0, 0, size.cx, size.cy, None, None, Some(instance), None)?;

        // Seen on the monitor, but not in clips. Windows before 10 version 2004 can't, and then it is in them.
        let _ = SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE);

        let scale = GetDpiForSystem() as f32 / 96.0;
        let top = ((TOP - SHADOW) as f32 * scale) as i32;
        let home = GetSystemMetrics(SM_CXSCREEN) - size.cx - ((RIGHT - SHADOW) as f32 * scale) as i32;
        let start = Instant::now();
        // It does not slide in again when one is there already.
        let begin = if replaced.is_some() { IN } else { 0.0 };
        let mut last = None;
        loop {
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
                if let (WM_LBUTTONUP, Some(click)) = (message.message, &click) {
                    match click {
                        Click::Clip(clip) => {
                            let _ = std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", clip.display())).spawn();
                        }
                        Click::Update => crate::open_update(),
                    }
                    let _ = DestroyWindow(window);
                }
            }
            let t = begin + start.elapsed().as_secs_f32();
            if t >= IN + hold + OUT || !IsWindow(Some(window)).as_bool() {
                break;
            }
            let (visible, away) = pose(t, hold);
            let now = ((visible * 255.0) as u8, home + (away * SLIDE * scale) as i32);
            if last != Some(now) {
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    SourceConstantAlpha: now.0,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                    ..Default::default()
                };
                let (to, from) = (POINT { x: now.1, y: top }, POINT::default());
                UpdateLayeredWindow(window, None, Some(&to), Some(&size), Some(dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA)?;
                if last.is_none() {
                    let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
                    if let Some(old) = replaced {
                        let _ = PostMessageW(Some(old), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                last = Some(now);
            }
            if now == (255, home) && t < IN + hold {
                // Asleep while it stands still. A message wakes it when a new one replaces it.
                let left = ((IN + hold - t) * 1000.0) as u32 + 1;
                MsgWaitForMultipleObjects(None, false, left, QS_ALLINPUT);
            } else {
                // In step with the monitor while it moves, but at most about 120 times a second.
                std::thread::sleep(Duration::from_millis(6));
                let _ = DwmFlush();
            }
        }
        let _ = DestroyWindow(window);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slides_in_waits_and_leaves_without_jumps() {
        let total = IN + HOLD + OUT;
        assert_eq!(pose(0.0, HOLD), (0.0, 1.0));
        assert_eq!(pose(IN + 0.1, HOLD), (1.0, 0.0));
        assert_eq!(pose(total + 1.0, HOLD).0, 0.0);
        let step = 1.0 / 60.0;
        for i in 0..(total / step) as i32 {
            let (a, b) = (pose(i as f32 * step, HOLD), pose((i + 1) as f32 * step, HOLD));
            assert!((a.0 - b.0).abs() < 0.2 && (a.1 - b.1).abs() < 0.2, "jump at {i}");
        }
    }
}