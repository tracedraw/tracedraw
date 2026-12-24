//! The Color Eyedropper's samples of the window's own pixels (#3040): a
//! click where no object gives a colour (the desk around the page, the
//! empty page), or any click in the window after Sample from Screen
//! (the panels, the toolbars, the palettes too), takes the colour shown
//! there. The window is read back once
//! (a screenshot of its last frame) and the pixel under the click,
//! averaged over the bar's sample size, is the colour sampled; it then
//! goes where a sampled colour goes (`App::took_sampled_color`). See
//! `docs/behavior/eyedroppers.md`.
//!
//! On Windows, a colour picker's eyedropper (Edit Fill, Outline Pen and
//! the popup pickers) samples the screen globally: a low-level mouse hook
//! and a transparent shield window over the whole virtual screen catch
//! the pointer everywhere, over TraceDraw and over other programs alike
//! (#4083). The pointer is the pipette, the readout box beside it shows
//! the colour under it, its name when a palette has one, its R, G, B
//! values and its hex code, and a click anywhere takes that colour for
//! the picker without reaching the window under the pointer. The Color
//! Eyedropper tool itself keeps its original behaviour and does not use
//! this desktop hook.

use crate::app::App;
use tracedraw_core::Color;

/// The tag of the window read-back asked for a sample.
pub const TAG: &str = "eyedropper_screen_sample";

/// A sample of the window's pixels on its way.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenSample {
    /// The click, interface points in the window.
    pub at: egui::Pos2,
    /// Shift was held: the colour is for the outline.
    pub outline: bool,
    /// The read-back was asked for.
    pub asked: bool,
}

/// What a left-button event of the desktop hook does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CaptureStep {
    /// Let the event reach the window under the pointer, as before.
    Pass,
    /// Take the event and wait for the button to come up.
    Swallow,
    /// Take the event and sample the screen at screen pixel (`x`, `y`).
    Sample { x: i32, y: i32, shift: bool },
}

/// The click outside the window being sampled: the press's place and
/// whether Shift was held. Down and up of one click are swallowed so the
/// other program under the pointer does not receive them.
#[derive(Default)]
struct ClickCapture {
    down: Option<(i32, i32, bool)>,
}

impl ClickCapture {
    /// Handle one left-button event of the hook. `down` is true for the
    /// press; every press is taken so the click reaches no window under
    /// the pointer, TraceDraw's own included.
    fn button(&mut self, down: bool, x: i32, y: i32, shift: bool) -> CaptureStep {
        if down {
            self.down = Some((x, y, shift));
            CaptureStep::Swallow
        } else if let Some((_, _, held_shift)) = self.down.take() {
            CaptureStep::Sample {
                x,
                y,
                shift: held_shift || shift,
            }
        } else {
            // A stray release with no press taken: leave it as it was.
            CaptureStep::Pass
        }
    }
}

/// Where the readout box of `width` x `height` pixels goes beside the
/// pointer at screen pixel (`x`, `y`), inside the screen rectangle
/// (`left`, `top`, `right`, `bottom`): below and right of the pointer, on
/// the other side near the screen's edge.
fn preview_place(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
) -> (i32, i32) {
    let mut px = x + 18;
    let mut py = y + 20;
    if px + width > right {
        px = x - width - 8;
    }
    if py + height > bottom {
        py = y - height - 8;
    }
    (
        px.clamp(left, (right - width).max(left)),
        py.clamp(top, (bottom - height).max(top)),
    )
}

/// The colour of `image` (the window read back, `ppp` pixels a point)
/// under `at`, averaged over a box of `n` x `n` pixels anchored at the
/// pixel under it and clipped to the image; `None` outside it.
pub fn pixel_average(image: &egui::ColorImage, at: egui::Pos2, ppp: f32, n: u32) -> Option<Color> {
    let [w, h] = image.size;
    let x = (at.x * ppp).floor();
    let y = (at.y * ppp).floor();
    if !x.is_finite() || !y.is_finite() || x < 0.0 || y < 0.0 {
        return None;
    }
    let (x, y) = (x as usize, y as usize);
    if x >= w || y >= h {
        return None;
    }
    let n = n.max(1) as usize;
    let (mut r, mut g, mut b, mut count) = (0u32, 0u32, 0u32, 0u32);
    for yy in y..(y + n).min(h) {
        for xx in x..(x + n).min(w) {
            let c = image.pixels[yy * w + xx];
            r += c.r() as u32;
            g += c.g() as u32;
            b += c.b() as u32;
            count += 1;
        }
    }
    let avg = |v: u32| ((v + count / 2) / count) as u8;
    Some(Color::rgb8(avg(r), avg(g), avg(b)))
}

/// Whether the pointer was let go outside the window this frame (a press
/// in the window dragged out of it: the system still reports where).
pub fn let_go_outside(ctx: &egui::Context) -> bool {
    let window = ctx.viewport_rect();
    ctx.input(|i| i.pointer.primary_released() && i.pointer.latest_pos().is_some_and(|p| !window.contains(p)))
}

/// The colour the screen shows at screen pixel (`x`, `y`), averaged over a
/// box of `n` x `n` pixels. Only where the system lets a program read the
/// screen (Windows); `None` elsewhere.
pub fn desktop_color_at_point(x: i32, y: i32, n: u32) -> Option<Color> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC, CLR_INVALID};
        // SAFETY: plain calls with a valid device context; the screen's
        // device context is released before returning.
        unsafe {
            let dc = GetDC(0);
            if dc == 0 {
                return None;
            }
            let n = n.clamp(1, 15) as i32;
            let half = (n - 1) / 2;
            let (mut r, mut g, mut b, mut count) = (0u32, 0u32, 0u32, 0u32);
            for dy in -half..(n - half) {
                for dx in -half..(n - half) {
                    let c = GetPixel(dc, x + dx, y + dy);
                    if c == CLR_INVALID {
                        continue;
                    }
                    r += c & 0xff;
                    g += (c >> 8) & 0xff;
                    b += (c >> 16) & 0xff;
                    count += 1;
                }
            }
            ReleaseDC(0, dc);
            if count == 0 {
                return None;
            }
            let avg = |v: u32| ((v + count / 2) / count) as u8;
            Some(Color::rgb8(avg(r), avg(g), avg(b)))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (x, y, n);
        None
    }
}

/// The colour the screen shows under the system pointer, averaged over a
/// box of `n` x `n` pixels: outside the window too, the desktop and other
/// programs (#4083). Only where the system lets a program read the screen
/// (Windows); `None` elsewhere.
pub fn desktop_color_at_cursor(n: u32) -> Option<Color> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut at = POINT { x: 0, y: 0 };
        // SAFETY: GetCursorPos writes the cursor's screen position, in
        // physical pixels, to the valid out-pointer.
        if unsafe { GetCursorPos(&mut at) } == 0 {
            return None;
        }
        desktop_color_at_point(at.x, at.y, n)
    }
    #[cfg(not(windows))]
    {
        let _ = n;
        None
    }
}

/// The mouse hook and overlay that make a colour picker's eyedropper a
/// global screen sampler (Windows only).
#[cfg(windows)]
mod desktop_hook {
    use super::{preview_place, CaptureStep, ClickCapture};
    use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
    use std::sync::{Mutex, OnceLock};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        CreateBitmap, CreateCompatibleDC, CreateDIBSection, CreateFontW, CreateSolidBrush,
        DeleteDC, DeleteObject, DrawTextW, FillRect, GetDC, GetDeviceCaps, ReleaseDC,
        SelectObject, SetBkMode, SetTextColor, AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO,
        BITMAPINFOHEADER, BLENDFUNCTION, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
        DEFAULT_CHARSET, DIB_RGB_COLORS, DT_CALCRECT, DT_LEFT, DT_NOPREFIX,
        DT_SINGLELINE, DT_TOP, FW_BOLD, FW_NORMAL, HDC, HFONT, LOGPIXELSY,
        OUT_DEFAULT_PRECIS, TRANSPARENT,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, CreateIconIndirect, CreateWindowExW, DefWindowProcW, DestroyWindow,
        GetCursorPos, GetForegroundWindow, GetSystemMetrics,
        GetWindowThreadProcessId, ICONINFO, IDC_CROSS, IsWindowVisible, LoadCursorW,
        RegisterClassW, SetCursor, SetLayeredWindowAttributes, SetTimer, SetWindowsHookExW,
        ShowWindow, UnhookWindowsHookEx, UpdateLayeredWindow, HCURSOR, LWA_ALPHA,
        MSLLHOOKSTRUCT, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA,
        WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
        WS_EX_TRANSPARENT, WS_POPUP, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN,
        WM_MBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
        WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_TIMER, WM_XBUTTONDOWN, WM_XBUTTONUP,
    };

    /// The installed hook, 0 when none.
    static HOOK: AtomicIsize = AtomicIsize::new(0);
    /// The press being tracked.
    static CAPTURE: Mutex<ClickCapture> = Mutex::new(ClickCapture { down: None });
    /// The screen point of the click just finished, for the interface to
    /// sample on its next frame.
    static PENDING: Mutex<Option<(i32, i32, bool)>> = Mutex::new(None);
    /// The interface context woken after a click.
    static WAKE: OnceLock<egui::Context> = OnceLock::new();
    /// The readout box beside the pointer, 0 when none.
    static OVERLAY: AtomicIsize = AtomicIsize::new(0);
    /// The transparent window over the whole screen while sampling,
    /// 0 when none.
    static SHIELD: AtomicIsize = AtomicIsize::new(0);
    /// The pipette pointer shown over the whole screen, 0 until made.
    static PIPETTE_CURSOR: AtomicIsize = AtomicIsize::new(0);
    /// The sample size the readout averages over.
    static PREVIEW_SAMPLE: AtomicU32 = AtomicU32::new(1);
    /// The readout box's fonts for the screen's DPI, kept between paints.
    static READOUT_FONTS: Mutex<(i32, isize, isize)> = Mutex::new((0, 0, 0));

    /// The off-screen bitmap the readout box is drawn into and presented
    /// from in one piece, so a fast move never shows old or missing parts.
    struct Surface {
        dc: HDC,
        bitmap: isize,
        old_bitmap: isize,
        bits: usize,
        width: i32,
        height: i32,
    }
    static SURFACE: Mutex<Option<Surface>> = Mutex::new(None);

    impl Surface {
        fn destroy(self) {
            // SAFETY: the device context and bitmap were created here and
            // the old bitmap is still selected into the context.
            unsafe {
                if self.old_bitmap != 0 {
                    SelectObject(self.dc, self.old_bitmap);
                }
                if self.bitmap != 0 {
                    DeleteObject(self.bitmap);
                }
                if self.dc != 0 {
                    DeleteDC(self.dc);
                }
            }
        }
    }

    fn clear_surface() {
        let old = match SURFACE.lock() {
            Ok(mut s) => s.take(),
            Err(e) => e.into_inner().take(),
        };
        if let Some(surface) = old {
            surface.destroy();
        }
    }

    /// Make the off-screen bitmap `width` x `height` with a memory device
    /// context, reusing the one kept when the size is the same.
    fn make_surface(width: i32, height: i32) -> Option<Surface> {
        let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        // SAFETY: creates a memory context and a top-down 32-bit bitmap
        // for it, with plain parameters.
        unsafe {
            let dc = CreateCompatibleDC(0);
            if dc == 0 {
                return None;
            }
            let bitmap = CreateDIBSection(0, &bmi, DIB_RGB_COLORS, &mut bits, 0, 0);
            if bitmap == 0 || bits.is_null() {
                if bitmap != 0 {
                    DeleteObject(bitmap);
                }
                DeleteDC(dc);
                return None;
            }
            let old_bitmap = SelectObject(dc, bitmap);
            Some(Surface {
                dc,
                bitmap,
                old_bitmap,
                bits: bits as usize,
                width,
                height,
            })
        }
    }

    /// What the readout box shows: its colour in COLORREF (0x00BBGGRR),
    /// the colour's name when it has one, and its value lines and hex.
    struct Readout {
        rgb: u32,
        name: String,
        lines: Vec<String>,
    }
    static READOUT: Mutex<Readout> = Mutex::new(Readout {
        rgb: 0,
        name: String::new(),
        lines: Vec::new(),
    });
    /// The names of the palettes shown, by RGB (0x00BBGGRR), set by the
    /// interface each frame while a sampler is on.
    static NAMES: Mutex<Vec<(u32, String)>> = Mutex::new(Vec::new());

    /// The readout box's colours: the dark panel, its border and its text.
    const BOX_FILL: u32 = 0x002B2B2B;
    const BOX_BORDER: u32 = 0x00505050;
    const BOX_TEXT: u32 = 0x00E0E0E0;
    /// Timer that hides or shows the shield as TraceDraw gains or loses
    /// the front.
    const SHIELD_TIMER: usize = 1;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Whether TraceDraw is the program in front: the mouse is taken
    /// only then, so another program keeps working when the user
    /// switched to it.
    fn foreground_is_app() -> bool {
        let fg = unsafe { GetForegroundWindow() };
        if fg == 0 {
            return false;
        }
        let mut pid = 0u32;
        // SAFETY: GetWindowThreadProcessId writes the process id to the
        // valid out-pointer.
        unsafe { GetWindowThreadProcessId(fg, &mut pid) };
        pid == std::process::id()
    }

    /// The screen's dots per inch, for the readout box's sizes.
    fn screen_dpi() -> i32 {
        // SAFETY: reads the screen device context's resolution and
        // releases it before returning.
        unsafe {
            let dc = GetDC(0);
            if dc == 0 {
                return 96;
            }
            let dpi = GetDeviceCaps(dc, LOGPIXELSY as i32);
            ReleaseDC(0, dc);
            if dpi > 0 { dpi } else { 96 }
        }
    }

    /// The pipette pointer for the shield, drawn like the one inside the
    /// drawing at the screen's DPI and handed to the system as a cursor;
    /// the system crosshair where no bitmap can be made.
    fn pipette_cursor() -> HCURSOR {
        let made = PIPETTE_CURSOR.load(Ordering::Acquire);
        if made != 0 {
            return made as HCURSOR;
        }
        let ppp = (screen_dpi() as f32 / 96.0).max(1.0);
        let Some(img) = crate::ui::cursors::bitmap(crate::ui::cursors::ToolCursor::Pipette, ppp)
        else {
            return unsafe { LoadCursorW(0, IDC_CROSS) };
        };
        let w = i32::from(img.size[0]);
        let h = i32::from(img.size[1]);
        if w <= 0 || h <= 0 || img.rgba.len() < (w as usize) * (h as usize) * 4 {
            return unsafe { LoadCursorW(0, IDC_CROSS) };
        }
        // A 32-bit top-down DIB colour bitmap with premultiplied BGRA and
        // an all-zero monochrome mask: the system takes the alpha from the
        // colour bitmap for a cursor made this way.
        let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let color = unsafe { CreateDIBSection(0, &bmi, DIB_RGB_COLORS, &mut bits, 0, 0) };
        if color == 0 || bits.is_null() {
            if color != 0 {
                unsafe { DeleteObject(color) };
            }
            return unsafe { LoadCursorW(0, IDC_CROSS) };
        }
        let count = (w as usize) * (h as usize);
        let px = unsafe { std::slice::from_raw_parts_mut(bits as *mut u8, count * 4) };
        for i in 0..count {
            let r = u32::from(img.rgba[i * 4]);
            let g = u32::from(img.rgba[i * 4 + 1]);
            let b = u32::from(img.rgba[i * 4 + 2]);
            let a = u32::from(img.rgba[i * 4 + 3]);
            px[i * 4] = ((b * a + 127) / 255) as u8;
            px[i * 4 + 1] = ((g * a + 127) / 255) as u8;
            px[i * 4 + 2] = ((r * a + 127) / 255) as u8;
            px[i * 4 + 3] = a as u8;
        }
        let mask = unsafe { CreateBitmap(w, h, 1, 1, std::ptr::null()) };
        if mask == 0 {
            unsafe { DeleteObject(color) };
            return unsafe { LoadCursorW(0, IDC_CROSS) };
        }
        let info = ICONINFO {
            fIcon: 0,
            xHotspot: u32::from(img.hotspot[0]),
            yHotspot: u32::from(img.hotspot[1]),
            hbmMask: mask,
            hbmColor: color,
        };
        let cursor = unsafe { CreateIconIndirect(&info) };
        unsafe {
            DeleteObject(color);
            DeleteObject(mask);
        }
        if cursor == 0 {
            return unsafe { LoadCursorW(0, IDC_CROSS) };
        }
        PIPETTE_CURSOR.store(cursor, Ordering::Release);
        cursor
    }

    fn readout_font(dpi: i32, bold: bool) -> HFONT {
        let height = -((11.0 * dpi as f32 / 72.0).round() as i32).max(1);
        let face = wide("Segoe UI");
        let weight = if bold { FW_BOLD } else { FW_NORMAL } as i32;
        // SAFETY: creates a GDI font from plain parameters and a valid
        // NUL-terminated face name.
        unsafe {
            CreateFontW(
                height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                OUT_DEFAULT_PRECIS as u32,
                CLIP_DEFAULT_PRECIS as u32,
                CLEARTYPE_QUALITY as u32,
                0,
                face.as_ptr(),
            )
        }
    }

    /// The width and height `text` takes drawn with `font` on `dc`.
    fn measure_line(dc: HDC, font: HFONT, text: &str) -> (i32, i32) {
        let w = wide(text);
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: selects the font into the valid device context, measures
        // the text with DrawTextW and puts the old font back.
        unsafe {
            let old = SelectObject(dc, font);
            DrawTextW(
                dc,
                w.as_ptr(),
                -1,
                &mut r,
                (DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX) as u32,
            );
            SelectObject(dc, old);
        }
        (r.right - r.left, r.bottom - r.top)
    }

    /// The readout box's normal and bold fonts for `dpi`, created once.
    fn readout_fonts(dpi: i32) -> (HFONT, HFONT) {
        let mut cache = match READOUT_FONTS.lock() {
            Ok(c) => c,
            Err(e) => e.into_inner(),
        };
        if cache.0 != dpi || cache.1 == 0 || cache.2 == 0 {
            let normal = readout_font(dpi, false);
            let bold = readout_font(dpi, true);
            if normal != 0 && bold != 0 {
                // SAFETY: the old fonts belong to this cache and are still
                // selected nowhere.
                unsafe {
                    if cache.1 != 0 {
                        DeleteObject(cache.1 as HFONT);
                    }
                    if cache.2 != 0 {
                        DeleteObject(cache.2 as HFONT);
                    }
                }
                *cache = (dpi, normal as isize, bold as isize);
            }
        }
        (cache.1 as HFONT, cache.2 as HFONT)
    }

    fn readout_pad() -> i32 {
        ((5.0 * screen_dpi() as f32 / 96.0).round() as i32).max(2)
    }

    fn readout_swatch() -> i32 {
        ((14.0 * screen_dpi() as f32 / 96.0).round() as i32).max(8)
    }

    /// The readout box's size for `state` on `dc`.
    fn readout_size(dc: HDC, state: &Readout) -> (i32, i32) {
        let (normal, bold) = readout_fonts(screen_dpi());
        let mut text_w = 0;
        let mut text_h = 0;
        if !state.name.is_empty() {
            let (w, h) = measure_line(dc, bold, &state.name);
            text_w = text_w.max(w);
            text_h += h;
        }
        for line in &state.lines {
            let (w, h) = measure_line(dc, normal, line);
            text_w = text_w.max(w);
            text_h += h;
        }
        let pad = readout_pad();
        let swatch = readout_swatch();
        (
            (pad * 3 + swatch + text_w).max(1),
            (pad * 2 + text_h.max(swatch)).max(1),
        )
    }

    fn fill_solid(dc: HDC, left: i32, top: i32, right: i32, bottom: i32, color: u32) {
        if right <= left || bottom <= top {
            return;
        }
        let r = RECT {
            left,
            top,
            right,
            bottom,
        };
        // SAFETY: fills the rectangle on the valid device context with a
        // brush created and deleted here.
        unsafe {
            let brush = CreateSolidBrush(color);
            if brush != 0 {
                FillRect(dc, &r, brush);
                DeleteObject(brush);
            }
        }
    }

    /// Draw one line at (`x`, `y`); its height, to place the next one.
    fn draw_readout_line(dc: HDC, font: HFONT, x: i32, y: i32, text: &str) -> i32 {
        let (w, h) = measure_line(dc, font, text);
        let wide_text = wide(text);
        let mut r = RECT {
            left: x,
            top: y,
            right: x + w.max(1),
            bottom: y + h.max(1),
        };
        // SAFETY: draws the text with the font selected into the valid
        // device context and puts the old font back.
        unsafe {
            let old = SelectObject(dc, font);
            DrawTextW(
                dc,
                wide_text.as_ptr(),
                -1,
                &mut r,
                (DT_LEFT | DT_TOP | DT_SINGLELINE | DT_NOPREFIX) as u32,
            );
            SelectObject(dc, old);
        }
        h
    }

    unsafe extern "system" fn overlay_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        // The readout box is drawn off screen and presented in one piece;
        // it needs no paint message of its own.
        // SAFETY: messages go to the default window procedure, as for any
        // window.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    /// Draw the readout box into `surface`.
    fn paint_surface(surface: &Surface, state: &Readout) {
        let dc = surface.dc;
        let w = surface.width;
        let h = surface.height;
        let (normal, bold) = readout_fonts(screen_dpi());
        let pad = readout_pad();
        let swatch = readout_swatch();
        // The panel, its border, the swatch and its border.
        fill_solid(dc, 0, 0, w, h, BOX_FILL);
        fill_solid(dc, 0, 0, w, 1, BOX_BORDER);
        fill_solid(dc, 0, h - 1, w, h, BOX_BORDER);
        fill_solid(dc, 0, 0, 1, h, BOX_BORDER);
        fill_solid(dc, w - 1, 0, w, h, BOX_BORDER);
        fill_solid(
            dc,
            pad - 1,
            pad - 1,
            pad + swatch + 1,
            pad + swatch + 1,
            BOX_BORDER,
        );
        fill_solid(dc, pad, pad, pad + swatch, pad + swatch, state.rgb);
        // The name and the value lines.
        // SAFETY: plain text colour and background mode on the valid
        // device context.
        unsafe {
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, BOX_TEXT);
        }
        let x = pad * 2 + swatch;
        let mut y = pad;
        if !state.name.is_empty() {
            y += draw_readout_line(dc, bold, x, y, &state.name);
        }
        for line in &state.lines {
            y += draw_readout_line(dc, normal, x, y, line);
        }
        // The GDI drawing leaves the alpha byte unset; the box is opaque.
        let count = (w.max(0) as usize) * (h.max(0) as usize);
        // SAFETY: `bits` points to the bitmap's `w` x `h` 32-bit pixels.
        let px = unsafe { std::slice::from_raw_parts_mut(surface.bits as *mut u8, count * 4) };
        for i in 0..count {
            px[i * 4 + 3] = 255;
        }
    }

    /// Draw the box if its colour, text or size changed, and present it at
    /// screen pixel (`px`, `py`) in one update of the layered window.
    fn present_readout(hwnd: HWND, px: i32, py: i32, width: i32, height: i32, changed: bool) {
        let mut guard = match SURFACE.lock() {
            Ok(s) => s,
            Err(e) => e.into_inner(),
        };
        let mut size_changed = false;
        if let Some(surface) = guard.as_ref() {
            if surface.width != width || surface.height != height {
                size_changed = true;
            }
        } else {
            size_changed = true;
        }
        if size_changed {
            let old = guard.take();
            if let Some(surface) = old {
                surface.destroy();
            }
            *guard = make_surface(width, height);
        }
        let Some(surface) = guard.as_ref() else {
            return;
        };
        if changed || size_changed {
            let state = match READOUT.lock() {
                Ok(s) => s,
                Err(e) => e.into_inner(),
            };
            paint_surface(surface, &state);
        }
        let dst = POINT { x: px, y: py };
        let size = SIZE {
            cx: width,
            cy: height,
        };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: presents `surface` into the layered window at the new
        // place in one call, so no part of the old box is left behind.
        unsafe {
            let screen = GetDC(0);
            UpdateLayeredWindow(
                hwnd,
                screen,
                &dst,
                &size,
                surface.dc,
                &src,
                0,
                &blend,
                ULW_ALPHA,
            );
            if screen != 0 {
                ReleaseDC(0, screen);
            }
        }
    }

    fn create_overlay() -> HWND {
        let hwnd = OVERLAY.load(Ordering::Acquire);
        if hwnd != 0 {
            return hwnd;
        }
        let class = wide("TraceDrawEyedropperPreview");
        let title = wide("TraceDraw eyedropper");
        // SAFETY: registers this process's window class once and creates
        // its topmost, click-through, no-activate readout window.
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(overlay_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: module,
                hIcon: 0,
                hCursor: 0,
                hbrBackground: 0,
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT
                    | WS_EX_LAYERED,
                class.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                0,
                0,
                module,
                std::ptr::null(),
            );
            if hwnd != 0 {
                OVERLAY.store(hwnd, Ordering::Release);
            }
            hwnd
        }
    }

    /// Hide the readout box.
    fn hide_preview() {
        let hwnd = OVERLAY.load(Ordering::Acquire);
        if hwnd != 0 && unsafe { IsWindowVisible(hwnd) } != 0 {
            // SAFETY: the handle is this module's readout window.
            unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
    }

    /// The palette name of colour `rgb` (0x00BBGGRR), empty when none.
    fn readout_name(rgb: u32) -> String {
        match NAMES.lock() {
            Ok(names) => names
                .iter()
                .find(|(k, _)| *k == rgb)
                .map(|(_, n)| n.clone())
                .unwrap_or_default(),
            Err(e) => e.into_inner()
                .iter()
                .find(|(k, _)| *k == rgb)
                .map(|(_, n)| n.clone())
                .unwrap_or_default(),
        }
    }

    /// Move the readout box beside `pt` and show the colour under it. The
    /// shield's window procedure keeps the crosshair pointer.
    fn show_preview(pt: POINT) {
        let n = PREVIEW_SAMPLE.load(Ordering::Relaxed).max(1);
        let (rgb, name, lines) = match super::desktop_color_at_point(pt.x, pt.y, n) {
            Some(c) => {
                let [r, g, b] = c.to_rgb8();
                let rgb = u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16);
                let lines = vec![
                    format!("R: {r}"),
                    format!("G: {g}"),
                    format!("B: {b}"),
                    format!("#{r:02X}{g:02X}{b:02X}"),
                ];
                (rgb, readout_name(rgb), lines)
            }
            None => (0x00303030, String::new(), Vec::new()),
        };
        let mut changed = false;
        {
            let mut state = match READOUT.lock() {
                Ok(s) => s,
                Err(e) => e.into_inner(),
            };
            if state.rgb != rgb || state.name != name || state.lines != lines {
                state.rgb = rgb;
                state.name = name;
                state.lines = lines;
                changed = true;
            }
        }
        let hwnd = OVERLAY.load(Ordering::Acquire);
        if hwnd == 0 {
            return;
        }
        // SAFETY: plain screen metrics and window calls on this module's
        // readout window; the box's place stays inside the screen.
        unsafe {
            let was_visible = IsWindowVisible(hwnd) != 0;
            let dc = GetDC(hwnd);
            let (w, h) = if dc != 0 {
                let size = {
                    let state = match READOUT.lock() {
                        Ok(s) => s,
                        Err(e) => e.into_inner(),
                    };
                    readout_size(dc, &state)
                };
                ReleaseDC(hwnd, dc);
                size
            } else {
                (120, 90)
            };
            let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let right = left + GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let bottom = top + GetSystemMetrics(SM_CYVIRTUALSCREEN);
            let (px, py) = preview_place(pt.x, pt.y, w, h, left, top, right, bottom);
            if !was_visible {
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
            present_readout(hwnd, px, py, w, h, changed || !was_visible);
        }
    }

    /// Set the palette names the readout box looks colours up in.
    pub(super) fn set_readout_names(names: Vec<(u32, String)>) {
        match NAMES.lock() {
            Ok(mut slot) => *slot = names,
            Err(e) => *e.into_inner() = names,
        }
    }

    /// Hide the shield when TraceDraw is not the program in front, so the
    /// other program keeps working; show it again when TraceDraw is back.
    fn sync_shield() {
        let hwnd = SHIELD.load(Ordering::Acquire);
        if hwnd == 0 {
            return;
        }
        let front = foreground_is_app();
        let visible = unsafe { IsWindowVisible(hwnd) } != 0;
        if front && !visible {
            // SAFETY: shows the shield without taking the focus.
            unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        }
        if front {
            // SAFETY: the cursor was made for this module's shield.
            unsafe { SetCursor(pipette_cursor()) };
            preview_at_cursor();
        } else if visible {
            hide_preview();
            // SAFETY: hides the shield so the pointer reaches the other
            // program.
            unsafe { ShowWindow(hwnd, SW_HIDE) };
        }
    }

    unsafe extern "system" fn shield_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_SETCURSOR => {
                // SAFETY: sets this window's pointer to the pipette.
                unsafe { SetCursor(pipette_cursor()) };
                1
            }
            WM_MOUSEMOVE => {
                // SAFETY: sets this window's pointer to the pipette.
                unsafe { SetCursor(pipette_cursor()) };
                // SAFETY: messages not handled here go to the default
                // window procedure, as for any window.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_MOUSEACTIVATE => 3,
            WM_TIMER => {
                let visible = unsafe { IsWindowVisible(hwnd) } != 0;
                sync_shield();
                if visible && foreground_is_app() {
                    preview_at_cursor();
                }
                0
            }
            // SAFETY: messages not handled here go to the default window
            // procedure, as for any window.
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn create_shield() -> HWND {
        let hwnd = SHIELD.load(Ordering::Acquire);
        if hwnd != 0 {
            return hwnd;
        }
        let class = wide("TraceDrawEyedropperShield");
        let title = wide("TraceDraw eyedropper shield");
        let left = unsafe { GetSystemMetrics(SM_XVIRTUALSCREEN) };
        let top = unsafe { GetSystemMetrics(SM_YVIRTUALSCREEN) };
        let w = unsafe { GetSystemMetrics(SM_CXVIRTUALSCREEN) }.max(1);
        let h = unsafe { GetSystemMetrics(SM_CYVIRTUALSCREEN) }.max(1);
        // SAFETY: registers this process's window class once and creates
        // its almost invisible topmost shield window.
        unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(shield_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: module,
                hIcon: 0,
                hCursor: pipette_cursor(),
                hbrBackground: 0,
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                class.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                left,
                top,
                w,
                h,
                0,
                0,
                module,
                std::ptr::null(),
            );
            if hwnd == 0 {
                return 0;
            }
            SetLayeredWindowAttributes(hwnd, 0, 1, LWA_ALPHA);
            SetTimer(hwnd, SHIELD_TIMER, 50, None);
            SHIELD.store(hwnd, Ordering::Release);
            sync_shield();
            hwnd
        }
    }

    /// Show the preview at the system pointer while TraceDraw is in front.
    fn preview_at_cursor() {
        let mut at = POINT { x: 0, y: 0 };
        // SAFETY: GetCursorPos writes the pointer's screen pixel to the
        // valid out-pointer.
        if unsafe { GetCursorPos(&mut at) } == 0 || !foreground_is_app() {
            hide_preview();
        } else {
            show_preview(at);
        }
    }

    unsafe extern "system" fn mouse_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        let message = wparam as u32;
        if code >= 0 && lparam != 0 {
            // SAFETY: lparam points to an MSLLHOOKSTRUCT for this call.
            let info = unsafe { *(lparam as *const MSLLHOOKSTRUCT) };
            let fg = foreground_is_app();
            if !fg {
                hide_preview();
                // SAFETY: calls the next hook with the arguments passed in.
                return unsafe { CallNextHookEx(0, code, wparam, lparam) };
            }
            if message == WM_MOUSEMOVE {
                // The move goes on to the shield, which covers the whole
                // screen: no window sees the move, and the box follows
                // the pointer without a timer between them.
                show_preview(info.pt);
            } else if matches!(
                message,
                WM_RBUTTONDOWN
                    | WM_RBUTTONUP
                    | WM_MBUTTONDOWN
                    | WM_MBUTTONUP
                    | WM_XBUTTONDOWN
                    | WM_XBUTTONUP
                    | WM_MOUSEWHEEL
                    | WM_MOUSEHWHEEL
            ) {
                show_preview(info.pt);
                return 1;
            } else if message == WM_LBUTTONDOWN || message == WM_LBUTTONUP {
                let down = message == WM_LBUTTONDOWN;
                // SAFETY: GetAsyncKeyState only reads the key's state.
                let shift = unsafe { GetAsyncKeyState(i32::from(VK_SHIFT)) } < 0;
                let step = {
                    let mut state = match CAPTURE.lock() {
                        Ok(s) => s,
                        Err(e) => e.into_inner(),
                    };
                    state.button(down, info.pt.x, info.pt.y, shift)
                };
                match step {
                    CaptureStep::Pass => {}
                    CaptureStep::Swallow => return 1,
                    CaptureStep::Sample { x, y, shift } => {
                        if let Ok(mut slot) = PENDING.lock() {
                            *slot = Some((x, y, shift));
                        }
                        if let Some(ctx) = WAKE.get() {
                            ctx.request_repaint();
                        }
                        return 1;
                    }
                }
            }
        }
        // SAFETY: calls the next hook with the arguments passed in.
        unsafe { CallNextHookEx(0, code, wparam, lparam) }
    }

    /// Whether the hook is installed.
    pub(super) fn is_active() -> bool {
        HOOK.load(Ordering::Acquire) != 0
    }

    /// Install the hook while a colour picker's eyedropper `active` (the
    /// mouse is taken over the whole screen while TraceDraw is the
    /// program in front), or remove it.
    pub(super) fn set_active(active: bool, ctx: &egui::Context, sample: u32) {
        // Tests never touch the desktop's mouse.
        if cfg!(test) {
            return;
        }
        PREVIEW_SAMPLE.store(sample.max(1), Ordering::Relaxed);
        if active {
            // Make the pipette pointer before the shield first asks for
            // it, so the first move shows it at once.
            let _ = pipette_cursor();
            let _ = WAKE.set(ctx.clone());
            if HOOK.load(Ordering::Acquire) != 0 {
                create_shield();
                create_overlay();
                sync_shield();
                return;
            }
            // SAFETY: the hook procedure stays in this module for the
            // program's life; the module handle is the executable's, and
            // a low-level hook also takes no module.
            let hook = unsafe {
                let module = GetModuleHandleW(std::ptr::null());
                let hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), module, 0);
                if hook == 0 {
                    SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_proc), 0, 0)
                } else {
                    hook
                }
            };
            if hook == 0 {
                log::warn!("screen sample: the mouse hook could not be installed");
                return;
            }
            if let Ok(mut state) = CAPTURE.lock() {
                state.down = None;
            }
            HOOK.store(hook, Ordering::Release);
            create_shield();
            create_overlay();
            preview_at_cursor();
        } else {
            let hook = HOOK.swap(0, Ordering::AcqRel);
            if hook != 0 {
                // SAFETY: the handle came from SetWindowsHookExW above.
                unsafe { UnhookWindowsHookEx(hook) };
            }
            let shield = SHIELD.swap(0, Ordering::AcqRel);
            if shield != 0 {
                // SAFETY: the handle is this module's shield window.
                unsafe { DestroyWindow(shield) };
            }
            let overlay = OVERLAY.swap(0, Ordering::AcqRel);
            if overlay != 0 {
                // SAFETY: the handle is this module's preview window.
                unsafe { DestroyWindow(overlay) };
            }
            clear_surface();
            if let Ok(mut state) = CAPTURE.lock() {
                state.down = None;
            }
            if let Ok(mut slot) = PENDING.lock() {
                *slot = None;
            }
        }
    }

    /// Take the click sampled outside the window, if one waits.
    pub(super) fn take() -> Option<(i32, i32, bool)> {
        match PENDING.lock() {
            Ok(mut slot) => slot.take(),
            Err(poisoned) => {
                let mut slot = poisoned.into_inner();
                slot.take()
            }
        }
    }
}

/// Whether the desktop picker sampler is active (Windows only).
pub fn desktop_picker_active() -> bool {
    #[cfg(windows)]
    {
        desktop_hook::is_active()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// The click sampled outside the window, if one waits (Windows only).
fn take_desktop_pick() -> Option<(i32, i32, bool)> {
    #[cfg(windows)]
    {
        desktop_hook::take()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Set the palette names the readout box shows for colours (Windows only).
fn set_desktop_readout_names(names: Vec<(u32, String)>) {
    #[cfg(windows)]
    {
        desktop_hook::set_readout_names(names);
    }
    #[cfg(not(windows))]
    {
        let _ = names;
    }
}

/// Install or remove the desktop mouse hook (Windows only).
fn set_desktop_pick_active(active: bool, ctx: &egui::Context, sample: u32) {
    #[cfg(windows)]
    {
        desktop_hook::set_active(active, ctx, sample);
    }
    #[cfg(not(windows))]
    {
        let _ = (active, ctx, sample);
    }
}

impl App {
    /// The Color Eyedropper took a colour at screen pixel (`x`, `y`),
    /// outside the window: it goes where a sampled colour goes.
    pub fn sample_desktop_at(&mut self, x: i32, y: i32, outline: bool) {
        self.eyedropper_screen = false;
        match desktop_color_at_point(x, y, self.eyedropper_sample) {
            Some(c) => self.took_sampled_color(c, outline),
            None => self.status = crate::i18n::tr("status.screen_sample_failed"),
        }
    }

    /// The Color Eyedropper let go outside the window: the colour the
    /// screen shows there goes where a sampled colour goes; where the
    /// system does not let it be read, the status bar says so (#4083).
    pub fn sample_desktop(&mut self, outline: bool) {
        self.eyedropper_screen = false;
        match desktop_color_at_cursor(self.eyedropper_sample) {
            Some(c) => self.took_sampled_color(c, outline),
            None => self.status = crate::i18n::tr("status.screen_sample_failed"),
        }
    }

    /// Whether a Color Eyedropper click at `p` samples the window's pixel
    /// rather than an object: it samples (it does not apply) and no
    /// object under it gives a colour (#3040).
    pub fn eyedropper_wants_screen(&self, p: tracedraw_core::geometry::Point, shift: bool, resample: bool) -> bool {
        let apply = self.eyedropper_apply && self.eyedropper_color.is_some() && !resample;
        !apply && !self.mask.picking && self.sample_color_at(p, shift).is_none()
    }

    /// Sample the window's pixel at `at` (interface points): the read-back
    /// is asked for on the next frame.
    pub fn ask_screen_sample(&mut self, at: egui::Pos2, outline: bool) {
        self.screen_sample = Some(ScreenSample {
            at,
            outline,
            asked: false,
        });
    }

    /// A colour taken anywhere on the screen for the colour picker that
    /// waits for one.
    fn deliver_desktop_pick(&mut self, ctx: &egui::Context, color: Option<Color>) {
        match color {
            Some(c) => {
                crate::ui::color_picker::finish_pick(ctx, Some(c));
                ctx.request_repaint();
            }
            None => {
                crate::ui::color_picker::finish_pick(ctx, None);
                self.status = crate::i18n::tr("status.screen_sample_failed");
            }
        }
    }

    /// Each frame: take a click sampled on the screen, and keep the
    /// desktop mouse hook and overlay installed only while a colour
    /// picker's eyedropper waits with the window focused.
    fn desktop_pick_frame(&mut self, ctx: &egui::Context) {
        let picker = crate::ui::color_picker::picking(ctx);
        if let Some((x, y, _shift)) = take_desktop_pick() {
            if picker {
                let color = desktop_color_at_point(x, y, 1);
                self.deliver_desktop_pick(ctx, color);
            }
        }
        let active = picker;
        if active {
            let mut names: Vec<(u32, String)> = Vec::new();
            for (n, c) in self
                .palette
                .iter()
                .chain(self.palettes.iter().flat_map(|p| p.colors.iter()))
            {
                if n.is_empty() {
                    continue;
                }
                let [r, g, b] = c.to_rgb8();
                let key = u32::from(r) | (u32::from(g) << 8) | (u32::from(b) << 16);
                if !names.iter().any(|(k, _)| *k == key) {
                    names.push((key, crate::palette::shown_color_name(n, *c)));
                }
            }
            set_desktop_readout_names(names);
        }
        set_desktop_pick_active(active, ctx, 1);
    }

    /// Each frame: ask for the window's read-back a sample waits for, and
    /// take the colour from it once it came. Sample from Screen ends with
    /// the sample; a read-back that never comes (a renderer that cannot
    /// read back) is given up after a few frames, saying so.
    pub fn screen_sample_frame(&mut self, ctx: &egui::Context) {
        self.desktop_pick_frame(ctx);
        let Some(mut s) = self.screen_sample else {
            return;
        };
        if !s.asked {
            s.asked = true;
            self.screen_sample = Some(s);
            self.screen_sample_frames = 0;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(TAG)));
            ctx.request_repaint();
            return;
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot {
                    user_data, image, ..
                } if user_data
                    .data
                    .as_ref()
                    .and_then(|d| d.downcast_ref::<&str>())
                    .is_some_and(|tag| *tag == TAG) =>
                {
                    Some(image.clone())
                }
                _ => None,
            })
        });
        let Some(image) = image else {
            self.screen_sample_frames += 1;
            if self.screen_sample_frames > 30 {
                self.screen_sample = None;
                self.eyedropper_screen = false;
                self.status = crate::i18n::tr("status.screen_sample_failed");
            } else {
                ctx.request_repaint();
            }
            return;
        };
        self.screen_sample = None;
        self.eyedropper_screen = false;
        let ppp = ctx.pixels_per_point();
        match pixel_average(&image, s.at, ppp, self.eyedropper_sample) {
            Some(c) => self.took_sampled_color(c, s.outline),
            None => self.status = crate::i18n::tr("status.screen_sample_failed"),
        }
    }

    /// Sample from Screen: the next click anywhere in the window, on the
    /// panels and bars too, samples the colour shown there. A cover over
    /// the whole window takes that click, so the button or field under it
    /// is not pressed; Esc ends it.
    pub fn screen_pick_cover(&mut self, ctx: &egui::Context) {
        if !self.eyedropper_screen || self.screen_sample.is_some() {
            return;
        }
        if self.tool != crate::tools::Tool::ColorEyedropper
            || ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.eyedropper_screen = false;
            return;
        }
        let rect = ctx.viewport_rect();
        egui::Area::new(egui::Id::new("screen_sample_cover"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(ctx, |ui| {
                let resp = ui.allocate_rect(rect, egui::Sense::click_and_drag());
                ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                // Pressed here and let go outside the window: the desktop's
                // colour there (#4083).
                if resp.drag_stopped() && let_go_outside(ui.ctx()) {
                    let shift = ui.input(|i| i.modifiers.shift);
                    self.sample_desktop(shift);
                } else if resp.clicked() || resp.drag_stopped() {
                    if let Some(at) = resp.interact_pointer_pos() {
                        let shift = ui.input(|i| i.modifiers.shift);
                        self.ask_screen_sample(at, shift);
                    }
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(w: usize, h: usize, f: impl Fn(usize, usize) -> egui::Color32) -> egui::ColorImage {
        let mut img = egui::ColorImage::new([w, h], vec![egui::Color32::BLACK; w * h]);
        for y in 0..h {
            for x in 0..w {
                img.pixels[y * w + x] = f(x, y);
            }
        }
        img
    }

    #[test]
    fn the_pixel_under_the_point_is_read_at_the_screens_scale() {
        let img = image(20, 10, |x, _| {
            if x < 10 {
                egui::Color32::from_rgb(200, 0, 0)
            } else {
                egui::Color32::from_rgb(0, 0, 200)
            }
        });
        // Two pixels a point: point (6, 2) is pixel (12, 4), blue.
        assert_eq!(pixel_average(&img, egui::pos2(6.0, 2.0), 2.0, 1), Some(Color::rgb8(0, 0, 200)));
        assert_eq!(pixel_average(&img, egui::pos2(6.0, 2.0), 1.0, 1), Some(Color::rgb8(200, 0, 0)));
        // A 2x2 box across the edge averages both.
        assert_eq!(pixel_average(&img, egui::pos2(9.0, 0.0), 1.0, 2), Some(Color::rgb8(100, 0, 100)));
        // Outside the window: nothing.
        assert_eq!(pixel_average(&img, egui::pos2(30.0, 2.0), 1.0, 1), None);
        assert_eq!(pixel_average(&img, egui::pos2(-1.0, 2.0), 1.0, 1), None);
    }

    /// Every click anywhere on the screen is swallowed and samples the
    /// screen where it was let go; a release with no press taken is left.
    #[test]
    fn a_click_anywhere_on_the_screen_is_taken_and_not_passed_on() {
        let mut capture = ClickCapture::default();
        assert_eq!(capture.button(true, 100, 200, false), CaptureStep::Swallow);
        assert_eq!(
            capture.button(false, 104, 203, false),
            CaptureStep::Sample {
                x: 104,
                y: 203,
                shift: false
            }
        );
        // Also over TraceDraw's own window, panels and dialogs.
        assert_eq!(capture.button(true, 10, 20, true), CaptureStep::Swallow);
        assert_eq!(
            capture.button(false, 12, 22, true),
            CaptureStep::Sample {
                x: 12,
                y: 22,
                shift: true
            }
        );
        // Shift held at the press takes the colour for the outline.
        assert_eq!(capture.button(true, 5, 6, true), CaptureStep::Swallow);
        assert_eq!(
            capture.button(false, 7, 8, false),
            CaptureStep::Sample {
                x: 7,
                y: 8,
                shift: true
            }
        );
        // A release with no press taken is left alone.
        assert_eq!(capture.button(false, 1, 1, false), CaptureStep::Pass);
    }

    /// A colour picked anywhere on the screen goes to the colour picker
    /// that waits for one (the eyedropper of Edit Fill or a popup picker).
    #[test]
    fn a_colour_picked_on_the_screen_goes_to_the_waiting_picker() {
        let ctx = crate::theme::ui_context();
        let id = egui::Id::new("test_outside_picker");
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let _ = crate::ui::color_picker::pick_for(ui.ctx(), id, true);
        });
        out.textures_delta.clear();
        assert!(crate::ui::color_picker::picking(&ctx));
        let mut app = App::headless();
        app.deliver_desktop_pick(&ctx, Some(Color::rgb8(12, 34, 56)));
        let mut got = None;
        let mut out = ctx.run_ui(Default::default(), |ui| {
            got = crate::ui::color_picker::pick_for(ui.ctx(), id, false);
        });
        out.textures_delta.clear();
        assert_eq!(got, Some(Color::rgb8(12, 34, 56)));
        // Something other than a colour ends the wait with no pick.
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let _ = crate::ui::color_picker::pick_for(ui.ctx(), id, true);
        });
        out.textures_delta.clear();
        app.deliver_desktop_pick(&ctx, None);
        let mut got = None;
        let mut out = ctx.run_ui(Default::default(), |ui| {
            got = crate::ui::color_picker::pick_for(ui.ctx(), id, false);
        });
        out.textures_delta.clear();
        assert_eq!(got, None);
        assert!(!crate::ui::color_picker::picking(&ctx));
    }

    /// The readout box sits below and right of the pointer, on the other
    /// side near the screen's edge, always inside the screen.
    #[test]
    fn the_preview_box_stays_inside_the_screen() {
        assert_eq!(preview_place(100, 100, 24, 24, 0, 0, 1920, 1080), (118, 120));
        assert_eq!(preview_place(1910, 100, 24, 24, 0, 0, 1920, 1080), (1878, 120));
        assert_eq!(preview_place(100, 1070, 24, 24, 0, 0, 1920, 1080), (118, 1038));
        assert_eq!(preview_place(1910, 1070, 24, 24, 0, 0, 1920, 1080), (1878, 1038));
        assert_eq!(preview_place(-1910, 50, 24, 24, -1920, 0, 0, 1080), (-1892, 70));
        assert_eq!(preview_place(-1940, 50, 24, 24, -1920, 0, 0, 1080), (-1920, 70));
        // A wide, tall readout box goes to the other side near the edges.
        assert_eq!(preview_place(100, 100, 120, 90, 0, 0, 1920, 1080), (118, 120));
        assert_eq!(preview_place(1810, 1000, 120, 90, 0, 0, 1920, 1080), (1682, 902));
    }

    /// A click on the desk with the Color Eyedropper asks for the window's
    /// read-back and takes the pixel's colour from it, on to the selection
    /// as a sampled colour goes; Sample from Screen covers the window and
    /// its click samples there too (#3040).
    #[test]
    fn a_click_off_the_objects_samples_the_window() {
        crate::i18n::set_language("en");
        let mut app = App::headless();
        app.show_welcome = false;
        app.set_tool(crate::tools::Tool::ColorEyedropper);
        let page = app.page_rect();
        // Far off the page: no object there.
        let desk = tracedraw_core::geometry::Point::new(page.x1 + 500.0, page.y1 + 500.0);
        assert!(app.eyedropper_wants_screen(desk, false, false));
        app.ask_screen_sample(egui::pos2(3.0, 4.0), false);
        let ctx = crate::theme::ui_context();
        let run = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| app.screen_sample_frame(ui.ctx()));
            out.textures_delta.clear();
        };
        run(&mut app, Vec::new());
        assert!(app.screen_sample.is_some_and(|s| s.asked), "the read-back asked for");
        let img = image(10, 10, |x, y| {
            if (x, y) == (3, 4) {
                egui::Color32::from_rgb(10, 120, 230)
            } else {
                egui::Color32::GRAY
            }
        });
        let shot = egui::Event::Screenshot {
            viewport_id: egui::ViewportId::ROOT,
            user_data: egui::UserData::new(TAG),
            image: std::sync::Arc::new(img),
        };
        run(&mut app, vec![shot]);
        assert!(app.screen_sample.is_none());
        assert_eq!(app.eyedropper_color, Some(Color::rgb8(10, 120, 230)));
        assert!(app.eyedropper_apply, "on to Apply, as any sample");
        // A read-back that never comes is given up, saying so.
        app.eyedropper_apply = false;
        app.ask_screen_sample(egui::pos2(1.0, 1.0), false);
        for _ in 0..40 {
            run(&mut app, Vec::new());
        }
        assert!(app.screen_sample.is_none());
        assert!(!app.status.is_empty());
    }
}
