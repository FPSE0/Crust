//! Tells about a new version in the middle of the screen: its number, what changed and a button that opens the settings where it is installed.

use crate::toast::rounded;
use crate::update::{Release, VERSION};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Graphics::GdiPlus::{
    FontStyleRegular, GdipCreateBitmapFromScan0, GdipCreateFont, GdipCreateFontFamilyFromName, GdipCreateFromHDC, GdipCreateLineBrush,
    GdipCreateSolidFill, GdipDeleteBrush, GdipDeleteFont, GdipDeleteFontFamily, GdipDeleteGraphics, GdipDeletePath, GdipDisposeImage,
    GdipDrawString, GdipFillPath, GdipGetImageGraphicsContext, GdipMeasureString, GdipSetSmoothingMode, GdipSetTextRenderingHint,
    GdiplusShutdown, GdiplusStartup, GdiplusStartupInput, GpGraphics, PointF, RectF, SmoothingModeAntiAlias, TextRenderingHintAntiAlias,
    UnitPixel, WrapModeTileFlipXY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForSystem;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, PCWSTR, Result, w};

// Sizes are for a 96 DPI screen and scaled when used.
const WIDTH: i32 = 420;
const PAD: i32 = 24;
const ICON: i32 = 36;
const BUTTON: (i32, i32) = (104, 34);
/// Room for the shadow on every side.
const SHADOW: i32 = 24;

const WM_MOUSELEAVE: u32 = 0x02A3;

#[derive(Clone, Copy, PartialEq)]
enum Button {
    Later,
    Update,
}

/// Shows it on this thread until the user picks a button.
pub fn show(release: &Release) {
    if let Err(e) = unsafe { run(release) } {
        crate::log(&format!("New version window: {}", e.message()));
    }
}

unsafe extern "system" fn on_message(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

unsafe fn run(release: &Release) -> Result<()> {
    unsafe {
        let class = w!("CrustNewVersion");
        if FindWindowW(class, PCWSTR::null()).is_ok() {
            return Ok(());
        }
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class,
            ..Default::default()
        });
        // It never takes the keyboard away from what the user is doing.
        let style = WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let window = CreateWindowExW(style, class, w!("New version of Crust"), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)?;
        // Not in clips, like the notifications.
        let _ = SetWindowDisplayAffinity(window, WDA_EXCLUDEFROMCAPTURE);

        let mut gdi_plus = 0;
        let input = GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() };
        GdiplusStartup(&mut gdi_plus, &input, std::ptr::null_mut());
        let result = talk(window, release);
        GdiplusShutdown(gdi_plus);
        let _ = DestroyWindow(window);
        result
    }
}

unsafe fn talk(window: HWND, release: &Release) -> Result<()> {
    unsafe {
        let dpi = GetDpiForSystem() as i32;
        let mut hover = None;
        let mut buttons = present(window, dpi, release, hover)?;
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        SetTimer(Some(window), 1, 3000, None);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let (x, y) = (message.lParam.0 as i16 as i32, (message.lParam.0 >> 16) as i16 as i32);
            let under = buttons.iter().find(|(_, r)| PtInRect(r, POINT { x, y }).as_bool()).map(|b| b.0);
            let new_hover = match message.message {
                WM_MOUSEMOVE => {
                    let mut leave = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
                    let _ = TrackMouseEvent(&mut leave);
                    under
                }
                WM_MOUSELEAVE => None,
                // Out of the way of a game. It comes back at the next start.
                WM_TIMER if crate::game::current().is_some() => return Ok(()),
                WM_LBUTTONUP if under.is_some() => {
                    if under == Some(Button::Update) {
                        crate::open_update();
                    }
                    return Ok(());
                }
                _ => {
                    DispatchMessageW(&message);
                    continue;
                }
            };
            if new_hover != hover {
                hover = new_hover;
                buttons = present(window, dpi, release, hover)?;
            }
        }
        Ok(())
    }
}

/// Draws it and puts it in the middle of the screen. Returns where the buttons are.
unsafe fn present(window: HWND, dpi: i32, release: &Release, hover: Option<Button>) -> Result<[(Button, RECT); 2]> {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let result = draw(dc, dpi, release, hover).and_then(|(bitmap, size, buttons)| {
            let old = SelectObject(dc, bitmap.into());
            let to = POINT { x: (GetSystemMetrics(SM_CXSCREEN) - size.cx) / 2, y: (GetSystemMetrics(SM_CYSCREEN) - size.cy) / 2 };
            let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
            let shown = UpdateLayeredWindow(window, None, Some(&to), Some(&size), Some(dc), Some(&POINT::default()), COLORREF(0), Some(&blend), ULW_ALPHA);
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
            shown.map(|()| buttons)
        });
        let _ = DeleteDC(dc);
        result
    }
}

struct Text {
    graphics: *mut GpGraphics,
    dpi: i32,
}

impl Text {
    /// Draws text, on several lines if needed, and returns its size. A color of 0 only measures it.
    unsafe fn put(&self, text: &str, size: i32, bold: bool, color: u32, x: f32, y: f32, width: f32) -> (f32, f32) {
        unsafe {
            let (mut family, mut font, mut bounds) = (std::ptr::null_mut(), std::ptr::null_mut(), RectF::default());
            GdipCreateFontFamilyFromName(if bold { w!("Segoe UI Semibold") } else { w!("Segoe UI") }, std::ptr::null_mut(), &mut family);
            GdipCreateFont(family, (size * self.dpi / 96) as f32, FontStyleRegular.0, UnitPixel, &mut font);
            GdipDeleteFontFamily(family);
            let (text, room) = (HSTRING::from(text), RectF { X: x, Y: y, Width: width, Height: 4000.0 });
            GdipMeasureString(self.graphics, &text, -1, font, &room, std::ptr::null(), &mut bounds, &mut 0, &mut 0);
            if color != 0 {
                let mut brush = std::ptr::null_mut();
                GdipCreateSolidFill(color, &mut brush);
                GdipDrawString(self.graphics, &text, -1, font, &room, std::ptr::null(), brush as _);
                GdipDeleteBrush(brush as _);
            }
            GdipDeleteFont(font);
            (bounds.Width, bounds.Height)
        }
    }
}

unsafe fn fill(graphics: *mut GpGraphics, [x, y, w, h]: [f32; 4], round: f32, (from, to): (u32, u32), across: bool) {
    unsafe {
        let mut brush = std::ptr::null_mut();
        let (a, b) = if across { ((x - 1.0, y), (x + w + 1.0, y)) } else { ((x, y - 1.0), (x, y + h + 1.0)) };
        GdipCreateLineBrush(&PointF { X: a.0, Y: a.1 }, &PointF { X: b.0, Y: b.1 }, from, to, WrapModeTileFlipXY, &mut brush);
        let path = rounded(x, y, w, h, round);
        GdipFillPath(graphics, brush as _, path);
        GdipDeletePath(path);
        GdipDeleteBrush(brush as _);
    }
}

unsafe fn draw(dc: HDC, dpi: i32, release: &Release, hover: Option<Button>) -> Result<(HBITMAP, SIZE, [(Button, RECT); 2])> {
    unsafe {
        let px = |n: i32| (n * dpi / 96) as f32;
        let edge = px(SHADOW);
        let (left, inner) = (edge + px(PAD), px(WIDTH - 2 * PAD));
        let (list_top, dot) = (edge + px(112), px(16));

        // The list decides the height.
        let mut graphics = std::ptr::null_mut();
        GdipCreateFromHDC(dc, &mut graphics);
        let measure = Text { graphics, dpi };
        let heights: Vec<f32> = release.changes.iter().map(|c| measure.put(c, 14, false, 0, 0.0, 0.0, inner - dot).1 + px(6)).collect();
        GdipDeleteGraphics(graphics);
        let (width, height) = (px(WIDTH), list_top - edge + heights.iter().sum::<f32>() + px(14 + BUTTON.1 + PAD));

        let size = SIZE { cx: (width + 2.0 * edge).ceil() as i32, cy: (height + 2.0 * edge).ceil() as i32 };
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

        // The same look as the notifications: a soft shadow, a dark card and a fine edge.
        let layers = edge - px(5);
        for grow in (1..=layers as i32).map(|n| (n * n) as f32 / layers) {
            let area = [edge - grow, edge - grow + px(5), width + 2.0 * grow, height + 2.0 * grow];
            fill(graphics, area, px(14) + grow, (0x05000000, 0x05000000), false);
        }
        fill(graphics, [edge, edge, width, height], px(14), (0xFF2B2B2F, 0xFF1E1E21), false);
        fill(graphics, [edge + 1.0, edge + 1.0, width - 2.0, height - 2.0], px(14) - 1.0, (0xFF19191C, 0xFF111113), false);

        let text = Text { graphics, dpi };
        let beside = left + px(ICON + 14);
        text.put(&format!("Crust {} is here", release.version), 18, true, 0xFFFFFFFF, beside, edge + px(PAD - 5), inner);
        text.put(&format!("You have {VERSION}"), 13, false, 0xFF8E8E94, beside, edge + px(PAD + 20), inner);
        let mut y = list_top;
        if !release.changes.is_empty() {
            text.put("What's new", 13, true, 0xFF8E8E94, left - px(2), edge + px(84), inner);
        }
        for (change, height) in release.changes.iter().zip(&heights) {
            fill(graphics, [left + px(2), y + px(8), px(5), px(5)], px(5) / 2.0, (0xFFF0702C, 0xFFF0702C), false);
            text.put(change, 14, false, 0xFFE8E8EA, left + dot, y, inner - dot);
            y += height;
        }

        let top = edge + height - px(PAD + BUTTON.1);
        let (w, h) = (px(BUTTON.0), px(BUTTON.1));
        let right = edge + width - px(PAD);
        let areas = [(Button::Later, right - 2.0 * w - px(10)), (Button::Update, right - w)];
        for (button, x) in areas {
            let over = hover == Some(button);
            let (label, colors, front) = match button {
                Button::Later => ("Later", if over { (0xFF34343A, 0xFF34343A) } else { (0xFF25252A, 0xFF25252A) }, 0xFFE8E8EA),
                Button::Update => ("Update now", if over { (0xFFFFA25C, 0xFFF26A3A) } else { (0xFFF78B3C, 0xFFE8501F) }, 0xFFFFFFFF),
            };
            fill(graphics, [x, top, w, h], px(8), colors, true);
            let (wide, high) = text.put(label, 14, true, 0, 0.0, 0.0, 1000.0);
            text.put(label, 14, true, front, x + (w - wide) / 2.0, top + (h - high) / 2.0, 1000.0);
        }
        GdipDeleteGraphics(graphics);
        GdipDisposeImage(image as _);

        if let Ok(icon) = crate::load_icon(1, px(ICON) as i32) {
            let old = SelectObject(dc, bitmap.into());
            let _ = DrawIconEx(dc, left as i32, (edge + px(PAD - 2)) as i32, icon, px(ICON) as i32, px(ICON) as i32, 0, None, DI_NORMAL);
            SelectObject(dc, old);
            let _ = DestroyIcon(icon);
        }
        let place = |x: f32| RECT { left: x as i32, top: top as i32, right: (x + w) as i32, bottom: (top + h) as i32 };
        Ok((bitmap, size, areas.map(|(b, x)| (b, place(x)))))
    }
}
