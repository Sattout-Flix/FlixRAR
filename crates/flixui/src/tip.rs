//! The words of a `title`, in Windows' own small window by the pointer once it rests on it, as
//! the browser shows them.
use std::cell::{Cell, RefCell};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::UI::Controls::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// How long the pointer rests before they show, and how long they stay, in ms.
const WAIT: u32 = 500;
const STAY: u32 = 10_000;

thread_local! {
    static TIP: Cell<HWND> = const { Cell::new(std::ptr::null_mut()) };
    /// What the pointer is on, by its key, with its words; and whether they show.
    static ON: RefCell<Option<(u64, String)>> = const { RefCell::new(None) };
    static SHOWN: Cell<bool> = const { Cell::new(false) };
}

/// The pointer moved: it is on this now, or on nothing that has a title.
pub fn over(owner: HWND, timer: usize, on: Option<(u64, String)>) {
    let same = ON.with(|o| *o.borrow() == on);
    if same && (on.is_none() || SHOWN.get()) {
        return;
    }
    if !same {
        hide(owner, timer);
    }
    if on.is_some() {
        unsafe { SetTimer(owner, timer, WAIT, None) };
    }
    ON.with(|o| *o.borrow_mut() = on);
}

/// A press, a key, the wheel or another window: they go, till the pointer moves on to something.
pub fn hide(owner: HWND, timer: usize) {
    unsafe { KillTimer(owner, timer) };
    if SHOWN.replace(false) {
        let info = info(owner, std::ptr::null_mut(), 0);
        unsafe { SendMessageW(TIP.get(), TTM_TRACKACTIVATE, 0, (&raw const info) as isize) };
    }
}

/// The time is over: they show, or have been there long enough.
pub fn timed(owner: HWND, timer: usize) {
    if SHOWN.get() {
        return hide(owner, timer);
    }
    unsafe { KillTimer(owner, timer) };
    let Some((_, words)) = ON.with(|o| o.borrow().clone()) else { return };
    let mut at = POINT { x: 0, y: 0 };
    unsafe {
        if GetCursorPos(&mut at) == 0 || GetForegroundWindow() != owner {
            return;
        }
        let tip = made(owner);
        if tip.is_null() {
            return;
        }
        let rtl = words.chars().find(|c| c.is_alphabetic()).is_some_and(|c| ('\u{590}'..='\u{8ff}').contains(&c));
        let mut words: Vec<u16> = words.encode_utf16().take(1000).chain([0]).collect();
        let info = info(owner, words.as_mut_ptr(), if rtl { TTF_RTLREADING } else { 0 });
        SendMessageW(tip, TTM_SETTOOLINFOW, 0, (&raw const info) as isize);
        SendMessageW(tip, TTM_UPDATETIPTEXTW, 0, (&raw const info) as isize);
        // Under the pointer; Windows keeps it on the screen.
        let (x, y) = (at.x + 2, at.y + 20);
        SendMessageW(tip, TTM_TRACKPOSITION, 0, ((y as isize) << 16) | (x as isize & 0xffff));
        SendMessageW(tip, TTM_TRACKACTIVATE, 1, (&raw const info) as isize);
        SHOWN.set(true);
        SetTimer(owner, timer, STAY, None);
    }
}

/// The owner went, and its small window with it.
pub fn gone() {
    TIP.set(std::ptr::null_mut());
    SHOWN.set(false);
    ON.with(|o| *o.borrow_mut() = None);
}

fn info(owner: HWND, words: *mut u16, more: u32) -> TTTOOLINFOW {
    // Without its last two fields, as Windows' older controls want it too.
    let size = std::mem::offset_of!(TTTOOLINFOW, lParam) as u32;
    TTTOOLINFOW { cbSize: size, uFlags: TTF_TRACK | TTF_ABSOLUTE | more, hwnd: owner, uId: 1, rect: RECT { left: 0, top: 0, right: 0, bottom: 0 }, hinst: std::ptr::null_mut(), lpszText: words, lParam: 0, lpReserved: std::ptr::null_mut() }
}

unsafe fn made(owner: HWND) -> HWND {
    if TIP.get().is_null() {
        let which = INITCOMMONCONTROLSEX { dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32, dwICC: ICC_BAR_CLASSES };
        InitCommonControlsEx(&which);
        let tip = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TRANSPARENT, TOOLTIPS_CLASSW, std::ptr::null(), WS_POPUP | TTS_NOPREFIX | TTS_ALWAYSTIP, 0, 0, 0, 0, owner, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
        if !tip.is_null() {
            let mut none = [0u16];
            let info = info(owner, none.as_mut_ptr(), 0);
            SendMessageW(tip, TTM_ADDTOOLW, 0, (&raw const info) as isize);
            // Long ones in lines.
            SendMessageW(tip, TTM_SETMAXTIPWIDTH, 0, 600);
        }
        TIP.set(tip);
    }
    TIP.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Windows takes the size it is told, with its older controls and its newer ones.
    #[test]
    fn windows_makes_it() {
        unsafe {
            let name: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let owner = CreateWindowExW(0, name.as_ptr(), std::ptr::null(), WS_POPUP, 0, 0, 10, 10, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            let tip = made(owner);
            assert!(!tip.is_null());
            assert_eq!(SendMessageW(tip, TTM_GETTOOLCOUNT, 0, 0), 1);
            DestroyWindow(owner);
            gone();
        }
    }
}
