//! Files dragged from outside onto the window, as the webview takes them (wry's drop target):
//! the window is an OLE drop target for files (CF_HDROP), taken as a copy. Where they are
//! while they are over it, that they left, and what they are when let go, are kept here and
//! the window is told at once (FILES), on its own thread, as OLE calls the target there.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ffi::c_void;
use windows_sys::core::{GUID, HRESULT};
use windows_sys::Win32::Foundation::{HWND, POINT, POINTL};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
use windows_sys::Win32::System::Ole::{OleInitialize, OleUninitialize, RegisterDragDrop, RevokeDragDrop, CF_HDROP, DROPEFFECT_COPY, DROPEFFECT_NONE};
use windows_sys::Win32::UI::Shell::DragQueryFileW;
use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_APP};

use crate::dom::Files;

/// The window is told that files came, moved, left or were let go.
pub(crate) const FILES: u32 = WM_APP + 2;

thread_local! {
    static TOLD: RefCell<VecDeque<Files>> = const { RefCell::new(VecDeque::new()) };
}

/// What the files did since the window was told, in pixels of the window.
pub(crate) fn take() -> Vec<Files> {
    TOLD.with(|t| t.borrow_mut().drain(..).collect())
}

const IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
const IDROPTARGET: GUID = GUID::from_u128(0x00000122_0000_0000_c000_000000000046);
const E_NOINTERFACE: HRESULT = 0x8000_4002_u32 as i32;

#[repr(C)]
struct Vtbl {
    query_interface: unsafe extern "system" fn(*mut Target, *const GUID, *mut *mut c_void) -> HRESULT,
    add_ref: unsafe extern "system" fn(*mut Target) -> u32,
    release: unsafe extern "system" fn(*mut Target) -> u32,
    drag_enter: unsafe extern "system" fn(*mut Target, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
    drag_over: unsafe extern "system" fn(*mut Target, u32, POINTL, *mut u32) -> HRESULT,
    drag_leave: unsafe extern "system" fn(*mut Target) -> HRESULT,
    drop: unsafe extern "system" fn(*mut Target, *mut c_void, u32, POINTL, *mut u32) -> HRESULT,
}

#[repr(C)]
struct Target {
    vtbl: *const Vtbl,
    refs: Cell<u32>,
    window: HWND,
    /// What is dragged holds files.
    files: Cell<bool>,
}

static VTBL: Vtbl = Vtbl { query_interface, add_ref, release, drag_enter, drag_over, drag_leave, drop: dropped };

/// STGMEDIUM, with its handle as a pointer, whatever kind it is.
#[repr(C)]
struct Medium {
    tymed: u32,
    handle: *mut c_void,
    release: *mut c_void,
}

#[link(name = "ole32")]
extern "system" {
    fn ReleaseStgMedium(medium: *mut Medium);
}

/// OLE begun on this thread, ended when it goes: after the window did.
pub(crate) struct Ole(bool);

impl Drop for Ole {
    fn drop(&mut self) {
        if self.0 {
            unsafe { OleUninitialize() };
        }
    }
}

/// The window takes files dropped on it, while OLE is there.
pub(crate) fn register(window: HWND) -> Ole {
    unsafe {
        let ole = Ole(OleInitialize(std::ptr::null()) >= 0);
        let target = Box::into_raw(Box::new(Target { vtbl: &VTBL, refs: Cell::new(1), window, files: Cell::new(false) }));
        RegisterDragDrop(window, target.cast());
        // OLE keeps its own hold on it while the window takes files.
        release(target);
        ole
    }
}

/// The window is going: it takes no more.
pub(crate) fn revoke(window: HWND) {
    unsafe { RevokeDragDrop(window) };
}

unsafe extern "system" fn query_interface(this: *mut Target, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    let iid = &*iid;
    let same = |g: &GUID| g.data1 == iid.data1 && g.data2 == iid.data2 && g.data3 == iid.data3 && g.data4 == iid.data4;
    if same(&IUNKNOWN) || same(&IDROPTARGET) {
        *out = this.cast();
        add_ref(this);
        0
    } else {
        *out = std::ptr::null_mut();
        E_NOINTERFACE
    }
}

unsafe extern "system" fn add_ref(this: *mut Target) -> u32 {
    let t = &*this;
    t.refs.set(t.refs.get() + 1);
    t.refs.get()
}

unsafe extern "system" fn release(this: *mut Target) -> u32 {
    let left = {
        let t = &*this;
        t.refs.set(t.refs.get() - 1);
        t.refs.get()
    };
    if left == 0 {
        drop(Box::from_raw(this));
    }
    left
}

/// Whether what is dragged holds files: it gives them as CF_HDROP.
unsafe fn has_files(data: *mut c_void) -> bool {
    let vtbl = *(data as *const *const usize);
    let query: unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> HRESULT = std::mem::transmute(*vtbl.add(5));
    query(data, &format()) == 0
}

fn format() -> FORMATETC {
    FORMATETC { cfFormat: CF_HDROP, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL as u32 }
}

/// The paths of the files dragged.
unsafe fn paths(data: *mut c_void) -> Vec<String> {
    let vtbl = *(data as *const *const usize);
    let get: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut Medium) -> HRESULT = std::mem::transmute(*vtbl.add(3));
    let mut medium: Medium = std::mem::zeroed();
    if get(data, &format(), &mut medium) < 0 {
        return Vec::new();
    }
    if medium.tymed != TYMED_HGLOBAL as u32 || medium.handle.is_null() {
        ReleaseStgMedium(&mut medium);
        return Vec::new();
    }
    let hdrop = medium.handle;
    let n = DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0);
    let out = (0..n)
        .map(|i| {
            let len = DragQueryFileW(hdrop, i, std::ptr::null_mut(), 0);
            let mut buf = vec![0u16; len as usize + 1];
            DragQueryFileW(hdrop, i, buf.as_mut_ptr(), len + 1);
            String::from_utf16_lossy(&buf[..len as usize])
        })
        .collect();
    ReleaseStgMedium(&mut medium);
    out
}

/// Tells the window, in its own pixels.
unsafe fn tell(t: &Target, what: impl FnOnce(f32, f32) -> Files, at: POINTL) {
    let mut p = POINT { x: at.x, y: at.y };
    ScreenToClient(t.window, &mut p);
    TOLD.with(|told| told.borrow_mut().push_back(what(p.x as f32, p.y as f32)));
    SendMessageW(t.window, FILES, 0, 0);
}

unsafe extern "system" fn drag_enter(this: *mut Target, data: *mut c_void, _keys: u32, at: POINTL, effect: *mut u32) -> HRESULT {
    let t = &*this;
    t.files.set(has_files(data));
    *effect = if t.files.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
    if t.files.get() {
        tell(t, Files::Over, at);
    }
    0
}

unsafe extern "system" fn drag_over(this: *mut Target, _keys: u32, at: POINTL, effect: *mut u32) -> HRESULT {
    let t = &*this;
    *effect = if t.files.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
    if t.files.get() {
        tell(t, Files::Over, at);
    }
    0
}

unsafe extern "system" fn drag_leave(this: *mut Target) -> HRESULT {
    let t = &*this;
    if t.files.replace(false) {
        TOLD.with(|told| told.borrow_mut().push_back(Files::Leave));
        SendMessageW(t.window, FILES, 0, 0);
    }
    0
}

unsafe extern "system" fn dropped(this: *mut Target, data: *mut c_void, _keys: u32, at: POINTL, effect: *mut u32) -> HRESULT {
    let t = &*this;
    if !t.files.replace(false) {
        *effect = DROPEFFECT_NONE;
        return 0;
    }
    *effect = DROPEFFECT_COPY;
    let all = paths(data);
    tell(t, move |x, y| Files::Drop(all, x, y), at);
    0
}
