//! The window of the page: without Windows' frame but with its shadow and round
//! corners, dragged where the page says, its pixels painted by Skia.
use crate::dom::El;
use crate::scene::Scene;
use crate::style::Cursor;
use skia_safe::{surfaces, Surface};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_OBJECT_0, WPARAM};
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The size the page was made for, and the least it fits into, in its own pixels.
pub const PANEL: (u32, u32) = (1040, 660);
pub const LEAST: (u32, u32) = (860, 560);

/// The size a small window has and keeps (0 when the window is one that is sized).
static SMALL: [std::sync::atomic::AtomicU32; 2] = [const { std::sync::atomic::AtomicU32::new(0) }; 2];

static WAITS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The window about to be opened waits a moment to be seen: work that is done by then ends
/// without a flash of it.
pub fn open_late() {
    WAITS.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// The window about to be opened is a small one of this size, which no one sizes.
pub fn open_small(w: u32, h: u32) {
    SMALL[0].store(w, std::sync::atomic::Ordering::Relaxed);
    SMALL[1].store(h, std::sync::atomic::Ordering::Relaxed);
}

fn is_small() -> bool {
    SMALL[0].load(std::sync::atomic::Ordering::Relaxed) != 0
}

fn least() -> (u32, u32) {
    let load = |n: usize| SMALL[n].load(std::sync::atomic::Ordering::Relaxed);
    if is_small() { (load(0), load(1)) } else { LEAST }
}

/// A screen without its taskbar, at 100 %, and its scaling.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub w: f64,
    pub h: f64,
    pub scale: f64,
}

impl Room {
    pub fn of(window: HWND) -> Option<(Self, RECT)> {
        let mut about = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..unsafe { std::mem::zeroed() } };
        if unsafe { GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut about) } == 0 {
            return None;
        }
        let (r, scale) = (about.rcWork, unsafe { GetDpiForWindow(window) }.max(96) as f64 / 96.0);
        Some((Self { w: (r.right - r.left) as f64 / scale, h: (r.bottom - r.top) as f64 / scale, scale }, r))
    }

    fn suits(self) -> f64 {
        let (w, h) = (PANEL.0 as f64, PANEL.1 as f64);
        let least = (0.95 / self.scale).clamp(0.62, 0.72);
        (self.w * 0.62 / w).min(self.h * 0.72 / h).clamp(least, 1.0).max((self.h * 0.5 / h).min(1.5))
    }

    pub fn zoom(self, size: u32) -> f64 {
        (self.suits() * size as f64 / 100.0).min(self.w / least().0 as f64).min(self.h / least().1 as f64)
    }

    pub fn pixels(self, (w, h): (u32, u32), zoom: f64) -> (i32, i32) {
        let side = |n: u32, least: u32, most: f64| ((n as f64 * zoom).min(most).max(least as f64 * zoom) * self.scale).round() as i32;
        (side(w, least().0, self.w * 0.96), side(h, least().1, self.h * 0.94))
    }
}

/// A picture to paint the page in: in the screen's own bytes, as the browser has it (and only
/// there does Skia give letters the colored edges of ClearType); with the contrast and gamma
/// that words get there.
pub fn canvas_for(w: i32, h: i32) -> Option<Surface> {
    canvas_with(w, h, letters())
}

/// As canvas_for, for a picture that is laid over others: no colored edges on what is
/// see-through, as the browser has none in its layers.
pub fn canvas_over(w: i32, h: i32) -> Option<Surface> {
    canvas_with(w, h, skia_safe::PixelGeometry::Unknown)
}

/// How the edges of letters are smoothed, as Windows is set (ClearType) and the browser
/// follows it: with the screen's own red, green and blue in this order, or gray.
fn letters() -> skia_safe::PixelGeometry {
    let ask = |what: u32| {
        let mut is = 0u32;
        (unsafe { SystemParametersInfoW(what, 0, (&raw mut is).cast(), 0) } != 0).then_some(is)
    };
    match (ask(SPI_GETFONTSMOOTHING), ask(SPI_GETFONTSMOOTHINGTYPE), ask(SPI_GETFONTSMOOTHINGORIENTATION)) {
        (Some(on), Some(FE_FONTSMOOTHINGCLEARTYPE), order) if on != 0 => {
            if order == Some(FE_FONTSMOOTHINGORIENTATIONBGR) { skia_safe::PixelGeometry::BGRH } else { skia_safe::PixelGeometry::RGBH }
        }
        _ => skia_safe::PixelGeometry::Unknown,
    }
}

fn canvas_with(w: i32, h: i32, letters: skia_safe::PixelGeometry) -> Option<Surface> {
    let number = |name: &str, or: f32| std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or);
    let props = skia_safe::SurfaceProps::new_with_text_properties(skia_safe::SurfacePropsFlags::default(), letters, number("FLIXUI_CONTRAST", 1.0), number("FLIXUI_GAMMA", 2.2));
    surfaces::raster(&skia_safe::ImageInfo::new((w, h), skia_safe::ColorType::BGRA8888, skia_safe::AlphaType::Premul, None), None, Some(&props))
}

/// The page's picture as the screen takes it: blue, green, red, in bytes.
pub fn screen_pixels(surface: &mut Surface, out: &mut Vec<u8>) {
    let (w, h) = (surface.width(), surface.height());
    out.resize((w * h * 4) as usize, 0);
    let info = skia_safe::ImageInfo::new((w, h), skia_safe::ColorType::BGRA8888, skia_safe::AlphaType::Premul, None);
    surface.read_pixels(&info, out, (w * 4) as usize, (0, 0));
}

/// As screen_pixels, only within this rect of a canvas `w` × `h`; the rest of
/// `out` stays as it was.
pub fn canvas_pixels_in(canvas: &skia_safe::Canvas, out: &mut [u8], w: i32, h: i32, r: &skia_safe::Rect) {
    let (left, top) = ((r.left.floor() as i32).clamp(0, w), (r.top.floor() as i32).clamp(0, h));
    let (right, bottom) = ((r.right.ceil() as i32).clamp(0, w), (r.bottom.ceil() as i32).clamp(0, h));
    if right <= left || bottom <= top || out.len() != (w * h * 4) as usize {
        return;
    }
    let info = skia_safe::ImageInfo::new((right - left, bottom - top), skia_safe::ColorType::BGRA8888, skia_safe::AlphaType::Premul, None);
    let at = ((top * w + left) * 4) as usize;
    let _ = canvas.read_pixels(&info, &mut out[at..], (w * 4) as usize, (left, top));
}

/// What the window asks of the program.
pub struct Page {
    pub scene: Scene,
    /// The page as it is now; called again after anything was done in it.
    pub render: Rc<dyn Fn() -> El>,
    /// How large the words are, in percent.
    pub size: Rc<dyn Fn() -> u32>,
    /// Dark or light, as the page is now: the window's edge and ground follow it.
    pub dark: Rc<dyn Fn() -> bool>,
    /// The window's size in the page's pixels, as it was left.
    pub opened: (u32, u32),
    /// Called with a new size someone dragged the window to, in the page's pixels.
    pub sized: Rc<dyn Fn(u32, u32)>,
    /// Set by what was done in the page when it is to be built again.
    pub dirty: Rc<std::cell::Cell<bool>>,
    /// What moves by itself: called 20 times a second, with the time now and
    /// when the window was last touched, in milliseconds, and whether it is in
    /// front. True while it still moves; it is called again after the next touch.
    pub animate: Rc<dyn Fn(f64, f64, bool) -> bool>,
    /// The window was gone back to: what may have changed meanwhile is read again.
    pub focused: Rc<dyn Fn()>,
    /// A key with Ctrl, before anything in the page has it (true), or one without that the
    /// page did not take (false): true if it was the window's.
    pub key: Rc<dyn Fn(u32, bool) -> bool>,
}

struct Host {
    page: Page,
    /// The words' size and whether it is dark, as the window was last made for them.
    size: u32,
    dark: bool,
    surface: Option<Surface>,
    tracking: bool,
    zoom: f64,
    before: (i32, i32),
    /// The whole picture is to be painted again: after the size or the scale changed.
    whole: bool,
    started: std::time::Instant,
    touched: f64,
    ticking: bool,
    /// A key with Alt was taken by the page: the letter Windows makes of it is not to ring.
    took_alt: bool,
    framing: bool,
    /// Windows moves or sizes the window: its own loop runs, which knows only timers.
    sizing: bool,
    /// The pointer moved something the page follows (the light around the picture):
    /// it is built again at the next frame, once for all the moves till then.
    owed: bool,
    /// The picture in the bytes the screen takes.
    screen: Vec<u8>,
    /// What the window itself is to do once the page is let go (`with`).
    follows: Follows,
}

/// What a change of the page asks of the window. Windows answers these by calling the
/// window's procedure again, at once, so they are never done while the page is held.
#[derive(Default)]
struct Follows {
    /// Its edge dark or light.
    dark: Option<bool>,
    /// Its place and size.
    place: Option<(i32, i32, i32, i32)>,
}

/// The window's own data: Windows may call its procedure while it is at work already.
type Held = RefCell<Host>;

thread_local! {
    /// What Windows told while the page was held, to be done after: painted, sized, asked to build again.
    static LATE: Cell<(bool, bool, bool)> = const { Cell::new((false, false, false)) };
}

/// Does something with the page, and then what follows from it in the window. None when
/// the page is held already, by a call that this one came in the middle of.
fn with<R>(window: HWND, held: &Held, f: impl FnOnce(&mut Host) -> R) -> Option<R> {
    let (out, follows) = {
        let mut host = held.try_borrow_mut().ok()?;
        let out = f(&mut host);
        (out, std::mem::take(&mut host.follows))
    };
    if let Some(dark) = follows.dark {
        edges(window, dark);
    }
    if let Some((x, y, cx, cy)) = follows.place {
        unsafe { SetWindowPos(window, std::ptr::null_mut(), x, y, cx, cy, SWP_NOZORDER | SWP_NOACTIVATE) };
    }
    let (paint, size, wake) = LATE.take();
    if size {
        if let Ok(mut host) = held.try_borrow_mut() {
            host.fit(window);
        }
    }
    unsafe {
        if paint || size {
            InvalidateRect(window, std::ptr::null(), 0);
        }
        if wake {
            PostMessageW(window, WAKE, 0, 0);
            PostMessageW(window, crate::files::FILES, 0, 0);
        }
    }
    Some(out)
}

/// What came while the page was held is done after.
fn later(paint: bool, size: bool, wake: bool) {
    let l = LATE.get();
    LATE.set((l.0 | paint, l.1 | size, l.2 | wake));
}

const TICK: usize = 1;
/// The window that waited is shown.
const APPEAR: usize = 90;
/// While something moves: as often as the screen shows a picture, about.
const FRAME: usize = 2;
/// A while after the last paint: what was kept to paint faster goes.
const REST: usize = 3;
/// While a field is typed in: when its caret shows or hides.
const BLINK: usize = 4;
/// A while after the window was last painted, what scrolls far is kept to slide (layer.rs).
const PREPARE: usize = 5;
/// A while after what slid came to rest, all of it is painted again as it is.
const SETTLE: usize = 6;
/// The pointer rests on what has a title (tip.rs).
const TITLE: usize = 7;
/// The next frame, when the screen is about to show one: sent by the loop.
const FRAME_NOW: u32 = WM_APP + 3;

thread_local! {
    /// What wakes the loop for the next frame, and whether one is waited for.
    static FRAMES: std::cell::Cell<HANDLE> = const { std::cell::Cell::new(std::ptr::null_mut()) };
    static FRAMING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The next frame in time with the screen: a little after it next shows a
/// picture, in 100 ns before now as a waitable timer takes it.
fn next_frame() -> i64 {
    use windows_sys::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    let (mut now, mut freq) = (0i64, 0i64);
    unsafe {
        QueryPerformanceCounter(&mut now);
        QueryPerformanceFrequency(&mut freq);
    }
    let mut info: DWM_TIMING_INFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<DWM_TIMING_INFO>() as u32;
    let ok = unsafe { DwmGetCompositionTimingInfo(std::ptr::null_mut(), &mut info) } == 0;
    let (period, shown) = (info.qpcRefreshPeriod as i64, info.qpcVBlank as i64);
    if !ok || freq <= 0 || period <= 0 || period > freq / 20 {
        return -160_000;
    }
    // A millisecond after the next picture, and not sooner than half of one from now.
    let mut next = shown + period * ((now - shown).div_euclid(period) + 1) + freq / 1000;
    while next - now < freq / 2000 {
        next += period;
    }
    -((next - now) as i128 * 10_000_000 / freq as i128) as i64
}

const CLASS: &str = "FlixRARWindow";

/// The open window, for what another thread has made ready (wake).
static WINDOW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// Asked from another thread: build the page again.
const WAKE: u32 = WM_APP + 1;

/// Something to be done when the page is not held.
const OUTSIDE: u32 = WM_APP + 9;

thread_local! {
    static WAITING: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
}

/// Does this soon on the window's thread, when neither the page nor what it is built from is
/// held: what runs its own loop of messages, as a drag out of the window does.
pub fn outside(f: impl FnOnce() + 'static) {
    WAITING.with(|w| w.borrow_mut().push(Box::new(f)));
    unsafe { PostMessageW(OPEN.get(), OUTSIDE, 0, 0) };
}

/// The button that was pressed in the window counts as let go, away from everything: a drag
/// out of it took the button, and Windows does not tell the window when it comes up.
pub fn let_go() {
    unsafe { SendMessageW(OPEN.get(), WM_LBUTTONUP, 0, 0xFFFF_FFFF) };
}

/// The window's name, on the taskbar.
pub fn set_title(title: &str) {
    unsafe { SetWindowTextW(OPEN.get(), wide(title).as_ptr()) };
}

/// Has the open window build its page again, from any thread: something it
/// shows, as a picture drawn on the side, is ready.
pub fn wake() {
    let w = WINDOW.load(std::sync::atomic::Ordering::Relaxed);
    if w != 0 {
        unsafe { PostMessageW(w as HWND, WAKE, 0, 0) };
    }
}

/// The last window went, and no other was opened since.
static GONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn gone() -> bool {
    GONE.load(std::sync::atomic::Ordering::SeqCst)
}

/// One is being opened, though there is no window yet.
#[allow(dead_code)]
pub(crate) fn coming() {
    GONE.store(false, std::sync::atomic::Ordering::SeqCst);
}

/// Whether the open window is down on the taskbar.
pub fn small() -> bool {
    let w = window();
    !w.is_null() && unsafe { IsIconic(w) } != 0
}

/// The open window, for the program (as the owner of its dialogs); null when none is.
pub fn window() -> HWND {
    WINDOW.load(std::sync::atomic::Ordering::Relaxed) as HWND
}

thread_local! {
    /// The window that is open on this thread, for its own buttons.
    static OPEN: std::cell::Cell<HWND> = const { std::cell::Cell::new(std::ptr::null_mut()) };
}

/// Closes the window, as its ✕ does.
pub fn close() {
    let w = OPEN.get();
    if !w.is_null() {
        unsafe { PostMessageW(w, WM_CLOSE, 0, 0) };
    }
}

/// Makes the window fill the screen, or gives it back its size.
pub fn toggle_maximize() {
    let w = OPEN.get();
    if !w.is_null() {
        let command = if unsafe { IsZoomed(w) } != 0 { SC_RESTORE } else { SC_MAXIMIZE };
        unsafe { PostMessageW(w, WM_SYSCOMMAND, command as usize, 0) };
    }
}

/// Puts the window down on the taskbar, as its — does.
pub fn minimize() {
    let w = OPEN.get();
    if !w.is_null() {
        // Asked, not done at once: the page that asks is still at work on the press.
        unsafe { PostMessageW(w, WM_SYSCOMMAND, SC_MINIMIZE as usize, 0) };
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Opens the window and runs its messages until it is closed.
pub fn run(title: &str, page: Page) {
    unsafe {
        windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = GetModuleHandleW(std::ptr::null());
        let class = wide(CLASS);
        let mut c: WNDCLASSEXW = std::mem::zeroed();
        c.cbSize = size_of::<WNDCLASSEXW>() as u32;
        c.lpfnWndProc = Some(procedure);
        c.hInstance = instance;
        c.lpszClassName = class.as_ptr();
        c.hCursor = LoadCursorW(std::ptr::null_mut(), IDC_ARROW);
        c.hIcon = LoadIconW(instance, 1 as _);
        RegisterClassExW(&c);
        let mut host = Host { size: (page.size)(), dark: (page.dark)(), page, surface: None, tracking: false, zoom: 1.0, before: (0, 0), whole: true, started: std::time::Instant::now(), touched: 0.0, ticking: false, took_alt: false, framing: false, sizing: false, owed: false, screen: Vec::new(), follows: Follows::default() };
        // What scrolls far slides as a picture of its own, as the browser composites it.
        host.page.scene.set_layers(std::env::var_os("FLIXUI_NOLAYER").is_none());
        let dark = host.dark;
        let held: Rc<Held> = Rc::new(RefCell::new(host));
        // The window has its own hold on it, till it is destroyed.
        let given = Rc::into_raw(held.clone());
        let window = CreateWindowExW(0, class.as_ptr(), wide(title).as_ptr(), if is_small() { WS_OVERLAPPEDWINDOW & !WS_MAXIMIZEBOX } else { WS_OVERLAPPEDWINDOW }, CW_USEDEFAULT, CW_USEDEFAULT, 800, 600, std::ptr::null_mut(), std::ptr::null_mut(), instance, given as _);
        if window.is_null() {
            drop(Rc::from_raw(given));
            return;
        }
        OPEN.set(window);
        WINDOW.store(window as usize, std::sync::atomic::Ordering::Relaxed);
        // What was told since the page was first built, when there was no window to wake.
        PostMessageW(window, WAKE, 0, 0);
        // Files dragged from outside, as onto the webview.
        let _ole = crate::files::register(window);
        let round = DWMWCP_ROUND;
        DwmSetWindowAttribute(window, DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&raw const round).cast(), 4);
        edges(window, dark);
        let margins = MARGINS { cxLeftWidth: 0, cxRightWidth: 0, cyTopHeight: 1, cyBottomHeight: 0 };
        DwmExtendFrameIntoClientArea(window, &margins);
        // As large as it was left, in the middle of the screen.
        if let Some((room, area)) = Room::of(window) {
            let (w, h) = with(window, &held, |host| {
                host.zoom = room.zoom(host.size);
                room.pixels(host.page.opened, host.zoom)
            }).unwrap_or((PANEL.0 as i32, PANEL.1 as i32));
            let x = area.left + ((area.right - area.left) - w) / 2;
            let y = area.top + ((area.bottom - area.top) - h) / 2;
            SetWindowPos(window, std::ptr::null_mut(), x, y, w, h, SWP_NOZORDER | SWP_FRAMECHANGED);
        }
        // Frames in time with the screen: a timer to wait on with the messages.
        let timer = windows_sys::Win32::System::Threading::CreateWaitableTimerExW(std::ptr::null(), std::ptr::null(), windows_sys::Win32::System::Threading::CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, windows_sys::Win32::System::Threading::TIMER_ALL_ACCESS);
        FRAMES.set(timer);
        if WAITS.load(std::sync::atomic::Ordering::Relaxed) {
            SetTimer(window, APPEAR, 400, None);
        } else {
            ShowWindow(window, SW_SHOW);
        }
        with(window, &held, |host| host.keep_moving(window));
        // From here only the window holds it: it goes with it.
        drop(held);
        while turn() {}
        FRAMES.set(std::ptr::null_mut());
        FRAMING.set(false);
        if !timer.is_null() {
            CloseHandle(timer);
        }
    }
    // Skia keeps glyphs and pictures for the next paint: there is none.
    skia_safe::graphics::purge_all_caches();
}

/// Does what messages there are, then waits for more or for the next frame; false when the
/// program is to end.
unsafe fn turn() -> bool {
    let mut msg: MSG = std::mem::zeroed();
    while PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) != 0 {
        if msg.message == WM_QUIT {
            return false;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    let timer = FRAMES.get();
    if FRAMING.get() && !timer.is_null() {
        if MsgWaitForMultipleObjectsEx(1, &timer, u32::MAX, QS_ALLINPUT, MWMO_INPUTAVAILABLE) == WAIT_OBJECT_0 {
            FRAMING.set(false);
            let open = OPEN.get();
            if !open.is_null() {
                SendMessageW(open, FRAME_NOW, 0, 0);
            }
        }
    } else {
        WaitMessage();
    }
    true
}

/// Keeps the window alive until `done` says so; false when the program is to end instead. Only
/// from what runs `outside`. The mouse is the window's again: a drag had it.
pub fn wait_for(mut done: impl FnMut() -> bool) -> bool {
    unsafe {
        ReleaseCapture();
        while !done() {
            if !turn() {
                // The loop this one is in is to end, too.
                PostQuitMessage(0);
                return false;
            }
        }
    }
    true
}

/// The window's edge and its frame, dark or light.
fn edges(window: HWND, dark: bool) {
    unsafe {
        let on = dark as i32;
        DwmSetWindowAttribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&raw const on).cast(), 4);
        let edge: u32 = if dark { 0x0050_4337 } else { 0x00D6_C9C2 };
        DwmSetWindowAttribute(window, DWMWA_BORDER_COLOR as u32, (&raw const edge).cast(), 4);
    }
}

fn client(window: HWND) -> (i32, i32) {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(window, &mut r) };
    (r.right - r.left, r.bottom - r.top)
}

fn xy(l: LPARAM) -> (f32, f32) {
    ((l & 0xFFFF) as i16 as f32, ((l >> 16) & 0xFFFF) as i16 as f32)
}

impl Host {
    fn scale(&self, window: HWND) -> f32 {
        (self.zoom * unsafe { GetDpiForWindow(window) }.max(96) as f64 / 96.0) as f32
    }

    fn fit(&mut self, window: HWND) {
        // By the screen alone, not by how large the words are chosen to be.
        let fine = unsafe { GetDpiForWindow(window) } >= 144;
        if self.page.scene.fine.replace(fine) != fine {
            self.surface = None;
        }
        let (w, h) = client(window);
        if w > 0 && h > 0 {
            let scale = self.scale(window);
            self.page.scene.resize(w as f32, h as f32, scale);
            self.whole = true;
        }
    }

    fn draw(&mut self, window: HWND, dc: HDC) {
        let (w, h) = client(window);
        if w <= 0 || h <= 0 {
            return;
        }
        let fresh = self.surface.as_ref().is_none_or(|s| s.width() != w || s.height() != h);
        if fresh {
            self.surface = self.page.scene.canvas(w, h);
        }
        let mut damage = self.page.scene.take_damage();
        let Some(surface) = self.surface.as_mut() else { return };
        let canvas = surface.canvas();
        let ground = if self.dark { skia_safe::Color::from_rgb(0x0b, 0x0d, 0x12) } else { skia_safe::Color::from_rgb(0xf3, 0xf4, 0xf7) };
        self.page.scene.ground.set(ground);
        // The picture stays: only where the page looks different is it painted again.
        // And only there is it made into the screen's pixels.
        if fresh || self.whole {
            canvas.clear(ground);
            self.page.scene.paint(canvas);
            self.whole = false;
            screen_pixels(surface, &mut self.screen);
        } else {
            if self.screen.len() != (w * h * 4) as usize {
                screen_pixels(surface, &mut self.screen);
            }
            // A box that scrolls and has no layer yet: made now, where it is scrolled to,
            // painted as it is there; laid on the screen at once, so what was to be
            // painted there is not.
            let screen = &mut self.screen;
            if self.page.scene.layer_wanted() && self.page.scene.prepare_layer(surface.canvas()) {
                if let Some((_, at)) = self.page.scene.layer_of() {
                    let area = skia_safe::Rect::from_xywh(at.0 as f32 - 1.0, at.1 as f32 - 1.0, at.2 as f32 + 2.0, at.3 as f32 + 2.0);
                    damage.retain(|d| !skia_safe::Contains::contains(&area, *d));
                }
                self.page.scene.compose_layer(screen, w, h);
            }
            self.page.scene.paint_layer(surface.canvas(), screen, w, h);
            self.page.scene.paint_parts_then(surface.canvas(), &damage, ground, |canvas, part| canvas_pixels_in(canvas, screen, w, h, part));
        }
        {
            {
                let bytes = &self.screen;
                let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
                info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                info.bmiHeader.biWidth = w;
                info.bmiHeader.biHeight = -h;
                info.bmiHeader.biPlanes = 1;
                info.bmiHeader.biBitCount = 32;
                info.bmiHeader.biCompression = BI_RGB;
                unsafe { SetDIBitsToDevice(dc, 0, 0, w as u32, h as u32, 0, 0, 0, h as u32, bytes.as_ptr().cast(), &info, DIB_RGB_COLORS) };
            }
        }
    }

    fn now(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1e3
    }

    /// Someone did something in the window: what moves after a touch moves again.
    fn touch(&mut self, window: HWND) {
        self.touched = self.now();
        self.tick_on(window);
    }

    /// The page is asked what goes on as time goes, until it needs that no more.
    fn tick_on(&mut self, window: HWND) {
        if !self.ticking {
            self.ticking = true;
            unsafe { SetTimer(window, TICK, 50, None) };
        }
    }

    /// While something in the page moves, it is moved each frame, as the screen
    /// shows them; then it rests.
    fn keep_moving(&mut self, window: HWND) {
        if self.page.scene.moving() && !self.framing {
            self.framing = true;
            self.next_frame(window);
        }
    }

    /// The next frame waited for: in time with the screen, or by a timer while
    /// Windows runs its own loop or the screen's time is not known.
    fn next_frame(&mut self, window: HWND) {
        let timer = FRAMES.get();
        if self.sizing || timer.is_null() {
            unsafe { SetTimer(window, FRAME, 16, None) };
            return;
        }
        let due = next_frame();
        unsafe { windows_sys::Win32::System::Threading::SetWaitableTimer(timer, &due, 0, None, std::ptr::null(), 0) };
        FRAMING.set(true);
    }

    /// A frame: the page built again if the pointer moved what it follows, what
    /// moves a step further, and shown at once; then the next, or rest.
    fn frame(window: HWND, held: &Held) {
        let more = with(window, held, |host| {
            if std::mem::take(&mut host.owed) {
                host.refresh();
            }
            let more = host.page.scene.tick();
            // A list that scrolled under a rectangle chose otherwise.
            if host.page.dirty.take() {
                host.refresh();
            }
            host.show(window);
            more
        });
        let Some(more) = more else { return };
        unsafe { UpdateWindow(window) };
        with(window, held, |host| host.framed(window, more));
    }

    /// A frame was shown: the next is waited for while something moves.
    fn framed(&mut self, window: HWND, more: bool) {
        if more {
            self.next_frame(window);
        } else {
            self.framing = false;
            FRAMING.set(false);
            unsafe { KillTimer(window, FRAME) };
        }
        self.settle_later(window);
    }

    /// What slid and rests is painted again as it is a little later, unless it slides on.
    fn settle_later(&mut self, window: HWND) {
        if self.page.scene.take_unsettled() {
            unsafe { SetTimer(window, SETTLE, 250, None) };
        }
    }

    /// The caret blinks on, from now: the next time it shows or hides is waited for.
    fn caret(&mut self, window: HWND) {
        match self.page.scene.blink_wait() {
            Some(ms) => unsafe { SetTimer(window, BLINK, ms, None) },
            None => unsafe { KillTimer(window, BLINK) as usize },
        };
    }

    /// What looks different is shown: Windows is asked to paint again only
    /// where it is, or everywhere when all of it is to be painted.
    fn show(&mut self, window: HWND) {
        if self.whole || self.surface.is_none() {
            unsafe { InvalidateRect(window, std::ptr::null(), 0) };
            return;
        }
        for r in self.page.scene.damage.iter().chain(&self.page.scene.layer_pending()) {
            let rc = RECT { left: r.left.floor() as i32, top: r.top.floor() as i32, right: r.right.ceil() as i32, bottom: r.bottom.ceil() as i32 };
            unsafe { InvalidateRect(window, &rc, 0) };
        }
    }

    /// Built again from the program's state, after something was done in it.
    fn refresh(&mut self) {
        let root = (self.page.render)();
        let colored = self.page.scene.colored();
        self.page.scene.set(root);
        // All words get other edges: on a canvas of the other kind.
        if self.page.scene.colored() != colored {
            self.surface = None;
        }
        self.follow();
    }

    /// The words were made larger or smaller, or the page dark or light: the window follows,
    /// as src/panel.rs does (FIT): larger words need a larger window at least.
    fn follow(&mut self) {
        let window = OPEN.get();
        if window.is_null() {
            return;
        }
        let dark = (self.page.dark)();
        if dark != self.dark {
            self.dark = dark;
            self.follows.dark = Some(dark);
            self.whole = true;
        }
        let size = (self.page.size)();
        if size == self.size {
            return;
        }
        self.size = size;
        let Some((room, area)) = Room::of(window) else { return };
        self.zoom = room.zoom(size);
        self.fit(window);
        let by = self.scale(window) as f64;
        let mut r: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetWindowRect(window, &mut r) };
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let (cx, cy) = (w.max((least().0 as f64 * by).round() as i32), h.max((least().1 as f64 * by).round() as i32));
        if (cx, cy) != (w, h) && unsafe { IsIconic(window) == 0 && IsZoomed(window) == 0 } {
            let x = ((r.left + r.right - cx) / 2).min(area.right - cx).max(area.left);
            let y = ((r.top + r.bottom - cy) / 2).min(area.bottom - cy).max(area.top);
            self.follows.place = Some((x, y, cx, cy));
        }
    }

    /// Built again if what was done asks for it, and shown.
    fn done(&mut self, window: HWND) {
        if self.page.dirty.take() {
            self.refresh();
        }
        self.show(window);
        self.keep_moving(window);
    }
}


unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(l as *const CREATESTRUCTW);
        SetWindowLongPtrW(window, GWLP_USERDATA, create.lpCreateParams as isize);
        return DefWindowProcW(window, message, w, l);
    }
    let given = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Held;
    if given.is_null() {
        return DefWindowProcW(window, message, w, l);
    }
    // A hold of this call's own: the window may go while it is at work.
    Rc::increment_strong_count(given);
    let held = Rc::from_raw(given);
    if message == WM_DESTROY {
        crate::files::revoke(window);
        crate::tip::gone();
        OPEN.set(std::ptr::null_mut());
        GONE.store(true, std::sync::atomic::Ordering::SeqCst);
        WINDOW.store(0, std::sync::atomic::Ordering::Relaxed);
        SetWindowLongPtrW(window, GWLP_USERDATA, 0);
        drop(Rc::from_raw(given));
        PostQuitMessage(0);
        return 0;
    }
    match handle(window, &held, message, w, l) {
        Some(done) => done,
        None => DefWindowProcW(window, message, w, l),
    }
}

/// What the window does with a message; None when Windows does with it what it always does.
/// The page is held (`with`) only while no call of Windows' can come back here.
unsafe fn handle(window: HWND, held: &Held, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    match message {
        // All of the window is the page's; when it fills the screen, Windows' edge stays off it.
        WM_NCCALCSIZE if w != 0 => {
            if IsZoomed(window) != 0 {
                let dpi = GetDpiForWindow(window);
                let frame = GetSystemMetricsForDpi(SM_CXFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                let params = &mut *(l as *mut NCCALCSIZE_PARAMS);
                let r = &mut params.rgrc[0];
                r.left += frame;
                r.top += frame;
                r.right -= frame;
                r.bottom -= frame;
            }
            Some(0)
        }
        WM_NCHITTEST => {
            let (sx, sy) = xy(l);
            let mut p = POINT { x: sx as i32, y: sy as i32 };
            ScreenToClient(window, &mut p);
            let (cw, ch) = client(window);
            if IsZoomed(window) == 0 && !is_small() {
                let dpi = GetDpiForWindow(window);
                let edge = GetSystemMetricsForDpi(SM_CXFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                let (left, right, top, bottom) = (p.x < edge, p.x >= cw - edge, p.y < edge, p.y >= ch - edge);
                let hit = match (left, right, top, bottom) {
                    (true, _, true, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, true, _, true) => HTBOTTOMRIGHT,
                    (true, ..) => HTLEFT,
                    (_, true, ..) => HTRIGHT,
                    (_, _, true, _) => HTTOP,
                    (.., true) => HTBOTTOM,
                    _ => HTCLIENT,
                };
                if hit != HTCLIENT {
                    return Some(hit as LRESULT);
                }
            }
            let drags = with(window, held, |host| host.page.scene.drags(p.x as f32, p.y as f32)).unwrap_or(false);
            Some(if drags { HTCAPTION } else { HTCLIENT } as LRESULT)
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(l as *mut MINMAXINFO);
            let by = with(window, held, |host| host.scale(window))? as f64;
            info.ptMinTrackSize = POINT { x: (least().0 as f64 * by).round() as i32, y: (least().1 as f64 * by).round() as i32 };
            Some(0)
        }
        WM_SIZE => {
            let done = with(window, held, |host| {
                if w as u32 != SIZE_MINIMIZED {
                    host.fit(window);
                    host.show(window);
                    host.keep_moving(window);
                } else {
                    // Not seen: what was kept to slide goes, and the picture, and are made again when it is.
                    host.page.scene.forget_layer();
                    host.page.scene.trim();
                    host.surface = None;
                    host.screen = Vec::new();
                }
            });
            if done.is_none() {
                later(true, true, false);
            }
            Some(0)
        }
        WM_DPICHANGED => {
            let r = &*(l as *const RECT);
            SetWindowPos(window, std::ptr::null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            // Measured again, as src/panel.rs does: what suits the screen it came to.
            let room = Room::of(window);
            if with(window, held, |host| {
                if let Some((room, _)) = room {
                    host.zoom = room.zoom(host.size);
                }
                host.fit(window);
                host.show(window);
            }).is_none() {
                later(true, true, false);
            }
            Some(0)
        }
        WM_ENTERSIZEMOVE => {
            with(window, held, |host| {
                let mut r: RECT = std::mem::zeroed();
                GetWindowRect(window, &mut r);
                host.before = (r.right - r.left, r.bottom - r.top);
                // Windows' own loop runs now: frames by a timer till it ends.
                host.sizing = true;
                if host.framing {
                    host.next_frame(window);
                }
            });
            None
        }
        WM_EXITSIZEMOVE => {
            with(window, held, |host| {
                host.sizing = false;
                if host.framing {
                    KillTimer(window, FRAME);
                    host.next_frame(window);
                }
                let mut r: RECT = std::mem::zeroed();
                GetWindowRect(window, &mut r);
                let now = (r.right - r.left, r.bottom - r.top);
                // Pushed to the side or the top of the screen, it keeps the size it had for the next time.
                if now != host.before && IsZoomed(window) == 0 && IsWindowArranged(window) == 0 {
                    let by = host.scale(window) as f64;
                    (host.page.sized)((now.0 as f64 / by).round() as u32, (now.1 as f64 / by).round() as u32);
                }
            });
            None
        }
        WM_ERASEBKGND => Some(1),
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(window, &mut ps);
            let done = with(window, held, |host| host.draw(window, dc));
            EndPaint(window, &ps);
            if done.is_none() {
                later(true, false, false);
            }
            SetTimer(window, REST, 3000, None);
            SetTimer(window, PREPARE, 400, None);
            Some(0)
        }
        crate::files::FILES => {
            let done = with(window, held, |host| {
                let told = crate::files::take();
                if told.is_empty() {
                    return;
                }
                for what in told {
                    host.page.scene.files(what);
                }
                host.done(window);
            });
            if done.is_none() {
                later(false, false, true);
            }
            Some(0)
        }
        OUTSIDE => {
            for f in WAITING.with(|w| std::mem::take(&mut *w.borrow_mut())) {
                f();
            }
            PostMessageW(window, WAKE, 0, 0);
            Some(0)
        }
        // The buttons at the side of a mouse, as the keys Browser Back and Browser Forward.
        WM_XBUTTONUP => {
            let code = if (w >> 16) & 0xFFFF == 1 { 0xA6 } else { 0xA7 };
            with(window, held, |host| {
                if (host.page.key)(code, false) {
                    host.done(window);
                }
            });
            Some(1)
        }
        WAKE => {
            let done = with(window, held, |host| {
                host.refresh();
                host.show(window);
                host.keep_moving(window);
                // What it brought may go by itself after a while, as a word at the foot does.
                host.tick_on(window);
            });
            if done.is_none() {
                later(false, false, true);
            }
            Some(0)
        }
        WM_TIMER if w == APPEAR => {
            KillTimer(window, APPEAR);
            ShowWindow(window, SW_SHOW);
            SetForegroundWindow(window);
            Some(0)
        }
        WM_TIMER if w == REST => {
            KillTimer(window, REST);
            with(window, held, |host| host.page.scene.trim());
            Some(0)
        }
        WM_TIMER if w == FRAME => {
            KillTimer(window, FRAME);
            Host::frame(window, held);
            Some(0)
        }
        FRAME_NOW => {
            if with(window, held, |host| host.framing) == Some(true) {
                Host::frame(window, held);
            }
            Some(0)
        }
        WM_TIMER if w == PREPARE => {
            KillTimer(window, PREPARE);
            with(window, held, |host| {
                if !host.page.scene.moving() {
                    if let Some(surface) = host.surface.as_mut() {
                        host.page.scene.prepare_layer(surface.canvas());
                    }
                }
            });
            Some(0)
        }
        WM_TIMER if w == SETTLE => {
            KillTimer(window, SETTLE);
            with(window, held, |host| {
                if host.page.scene.moving() {
                    SetTimer(window, SETTLE, 250, None);
                } else if host.page.scene.settle_layer() {
                    host.show(window);
                }
            });
            Some(0)
        }
        WM_TIMER if w == BLINK => {
            with(window, held, |host| {
                if host.page.scene.blink() {
                    host.show(window);
                }
                host.caret(window);
            });
            Some(0)
        }
        WM_TIMER if w == TICK => {
            let front = GetForegroundWindow() == window;
            with(window, held, |host| {
                let more = (host.page.animate)(host.now(), host.touched, front);
                if host.page.dirty.get() {
                    host.done(window);
                }
                if !more {
                    KillTimer(window, TICK);
                    host.ticking = false;
                }
            });
            Some(0)
        }
        WM_SETFOCUS => {
            with(window, held, |host| {
                host.touch(window);
                (host.page.focused)();
                if host.page.scene.window_focus(true) {
                    host.show(window);
                    host.caret(window);
                }
            });
            None
        }
        WM_CHAR => {
            // A letter typed, into the field that has the focus.
            let typed = with(window, held, |host| {
                let typed = host.page.scene.typed(w as u16);
                if typed {
                    host.done(window);
                    host.caret(window);
                }
                typed
            });
            typed.filter(|t| *t).map(|_| 0)
        }
        // While the Start menu is kept open (the program's src/hold.rs).
        WM_MOUSEACTIVATE if GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE != 0 => Some(MA_NOACTIVATE as LRESULT),
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let ctrl = message == WM_KEYDOWN && self::held(0x11) && !self::held(0x12) && !self::held(0x5B) && !self::held(0x5C);
            let taken = with(window, held, |host| {
                host.touch(window);
                host.page.scene.note_typing();
                if ctrl && (host.page.key)(w as u32, true) {
                    host.done(window);
                    return true;
                }
                // What has the focus takes the keys: a select's list open, a field, a box that
                // waits for keys; with Alt too (WM_SYSKEYDOWN), else Windows does what Alt does.
                if host.page.scene.key(w as u32) {
                    host.took_alt = message == WM_SYSKEYDOWN;
                    host.done(window);
                    host.caret(window);
                    return true;
                }
                if message == WM_KEYDOWN && !self::held(0x11) && !self::held(0x12) && (host.page.key)(w as u32, false) {
                    host.done(window);
                    return true;
                }
                false
            });
            if taken == Some(true) {
                return Some(0);
            }
            None
        }
        WM_KEYUP | WM_SYSKEYUP => {
            let taken = with(window, held, |host| {
                let taken = host.page.scene.key_up(w as u32);
                if taken {
                    host.done(window);
                }
                taken
            });
            if taken == Some(true) {
                return Some(0);
            }
            None
        }
        WM_SYSCHAR if with(window, held, |host| std::mem::take(&mut host.took_alt)) == Some(true) => Some(0),
        WM_KILLFOCUS => {
            crate::tip::hide(window, TITLE);
            with(window, held, |host| {
                // As the browser's list does, it shuts when the window is left for another; the
                // field typed in tells its change, and its caret hides.
                let shut = host.page.scene.close_popup() | host.page.scene.cancel_drag();
                let left = host.page.scene.window_focus(false);
                if host.page.dirty.get() || shut || left {
                    host.done(window);
                }
                host.caret(window);
            });
            None
        }
        WM_MOUSEMOVE => {
            let title = with(window, held, |host| {
                host.touch(window);
                if !host.tracking {
                    let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: window, dwHoverTime: 0 };
                    TrackMouseEvent(&mut t);
                    host.tracking = true;
                }
                let (x, y) = xy(l);
                let changed = host.page.scene.moved(x, y);
                if host.page.dirty.take() {
                    // Built again at the next frame, as the browser hands on moves once a
                    // frame: as many moves as come till then, one page, one paint.
                    host.owed = true;
                    if !host.framing {
                        host.framing = true;
                        host.next_frame(window);
                    }
                }
                if changed {
                    host.show(window);
                    host.keep_moving(window);
                }
                host.page.scene.title()
            });
            if let Some(title) = title {
                crate::tip::over(window, TITLE, title);
            }
            Some(0)
        }
        WM_TIMER if w == TITLE => {
            crate::tip::timed(window, TITLE);
            Some(0)
        }
        WM_MOUSELEAVE => {
            crate::tip::over(window, TITLE, None);
            with(window, held, |host| {
                host.tracking = false;
                if host.page.scene.left() {
                    host.show(window);
                    host.keep_moving(window);
                }
            });
            Some(0)
        }
        WM_LBUTTONDOWN => {
            crate::tip::hide(window, TITLE);
            SetCapture(window);
            let (x, y) = xy(l);
            with(window, held, |host| {
                host.page.scene.pressed(x, y);
                host.done(window);
                host.caret(window);
            });
            Some(0)
        }
        WM_LBUTTONUP => {
            ReleaseCapture();
            let (x, y) = xy(l);
            with(window, held, |host| {
                host.page.scene.released(x, y);
                if host.page.dirty.take() {
                    host.refresh();
                }
                if let Some((x, y)) = host.page.scene.pointer {
                    host.page.scene.moved(x, y);
                }
                host.show(window);
                host.keep_moving(window);
            });
            Some(0)
        }
        WM_MOUSEWHEEL => {
            crate::tip::hide(window, TITLE);
            let (sx, sy) = xy(l);
            let mut p = POINT { x: sx as i32, y: sy as i32 };
            ScreenToClient(window, &mut p);
            // A wheel's notches glide, as the browser's do; a touchpad's small steps follow the fingers.
            let delta = ((w >> 16) & 0xFFFF) as i16;
            with(window, held, |host| {
                let by = -(delta as f32 / 120.0) * 100.0 * host.scale(window);
                let moved = if delta % 120 == 0 { host.page.scene.wheel_notch(p.x as f32, p.y as f32, by) } else { host.page.scene.wheel(p.x as f32, p.y as f32, by) };
                if moved {
                    host.page.scene.moved(p.x as f32, p.y as f32);
                    host.show(window);
                    host.keep_moving(window);
                }
                host.settle_later(window);
            });
            Some(0)
        }
        WM_SETCURSOR if (l & 0xFFFF) as u32 == HTCLIENT => {
            let mut p: POINT = std::mem::zeroed();
            GetCursorPos(&mut p);
            ScreenToClient(window, &mut p);
            let shape = match with(window, held, |host| host.page.scene.cursor(p.x as f32, p.y as f32)).unwrap_or_default() {
                Cursor::Pointer => IDC_HAND,
                Cursor::Text => IDC_IBEAM,
                Cursor::Cross => IDC_CROSS,
                Cursor::Grab | Cursor::Grabbing => IDC_SIZEALL,
                Cursor::Default => IDC_ARROW,
            };
            SetCursor(LoadCursorW(std::ptr::null_mut(), shape));
            Some(1)
        }
        _ => None,
    }
}

thread_local! {
    /// Keys held, as a test says (virtual-key codes), in place of the keyboard's.
    static HELD: std::cell::RefCell<Option<Vec<u16>>> = const { std::cell::RefCell::new(None) };
}

/// Whether a key is held down now (a virtual-key code: 0x10 Shift, 0x11 Ctrl, 0x12 Alt).
pub fn held(vk: u16) -> bool {
    if let Some(keys) = HELD.with(|h| h.borrow().clone()) {
        return keys.contains(&vk);
    }
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(vk as i32) < 0 }
}

/// Whether a key is down at this moment, whichever program it is for.
pub fn pressed(vk: u16) -> bool {
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(vk as i32) < 0 }
}

/// For a test: the keys held from now, in place of the keyboard's.
pub fn hold_keys(keys: &[u16]) {
    HELD.with(|h| *h.borrow_mut() = Some(keys.to_vec()));
}

/// The words on the clipboard, if it holds words.
pub fn clipboard() -> Option<String> {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let mut out = None;
        let data = GetClipboardData(CF_UNICODETEXT);
        if !data.is_null() {
            let at = GlobalLock(data) as *const u16;
            if !at.is_null() {
                // Another program put it there: its end may be missing.
                let (most, mut n) = (GlobalSize(data) / 2, 0);
                while n < most && *at.add(n) != 0 {
                    n += 1;
                }
                out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(at, n)));
                GlobalUnlock(data);
            }
        }
        CloseClipboard();
        out
    }
}

/// Puts words on the clipboard.
pub fn set_clipboard(text: &str) {
    use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows_sys::Win32::Foundation::GlobalFree;
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return;
        }
        EmptyClipboard();
        let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2);
        if !memory.is_null() {
            let at = GlobalLock(memory) as *mut u16;
            let mut given = false;
            if !at.is_null() {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), at, wide.len());
                GlobalUnlock(memory);
                given = !SetClipboardData(CF_UNICODETEXT, memory).is_null();
            }
            // Ours still, unless the clipboard took it.
            if !given {
                GlobalFree(memory);
            }
        }
        CloseClipboard();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How large the words may be (src/settings.rs).
    const SIZES: (u32, u32) = (80, 150);

    /// The screens people have: width and height, scaling.
    const SCREENS: [(u32, u32, f64); 11] = [(1366, 768, 1.0), (1366, 768, 1.25), (1920, 1080, 1.0), (1920, 1080, 1.25), (1920, 1080, 1.5), (2560, 1440, 1.0), (2560, 1440, 1.25), (3840, 2160, 1.0), (3840, 2160, 1.5), (3840, 2160, 2.0), (5120, 1440, 1.0)];

    fn room((w, h, scale): (u32, u32, f64)) -> Room {
        Room { w: w as f64 / scale, h: h as f64 / scale - 48.0, scale }
    }

    #[test]
    fn the_window_suits_the_screen() {
        for s in SCREENS {
            let (r, (w, h, scale)) = (room(s), s);
            let (z, (pw, ph)) = (r.zoom(100), r.pixels(PANEL, r.zoom(100)));
            println!("{w}x{h} at {scale}: zoom {z:.2}, {pw}x{ph}");
            assert!((pw as f64) < 0.9 * w as f64 && (ph as f64) < 0.92 * h as f64 && z * scale >= 0.7);
        }
        // A tall screen gets a window of half its height at least.
        assert_eq!(Room { w: 5120.0, h: 1404.0, scale: 1.0 }.zoom(100), 702.0 / PANEL.1 as f64);
    }

    #[test]
    fn the_smallest_window_fits_with_words_of_any_size() {
        for s in SCREENS {
            for size in SIZES.0..=SIZES.1 {
                let (r, z) = (room(s), room(s).zoom(size));
                let (w, h) = r.pixels((10, 10), z);
                assert!(w as f64 <= r.w * r.scale + 1.0 && h as f64 <= r.h * r.scale + 1.0, "{s:?} at {size}: {w}x{h}");
                assert!((w as f64 / z / r.scale - LEAST.0 as f64).abs() < 1.5);
            }
        }
    }

    #[test]
    fn it_opens_as_it_was_left_and_on_the_screen() {
        let r = Room { w: 5120.0, h: 1392.0, scale: 1.0 };
        assert_eq!(r.pixels((1700, 1000), 1.0), (1700, 1000));
        assert_eq!(r.pixels((9000, 9000), 1.0), (4915, 1308));
    }
}
