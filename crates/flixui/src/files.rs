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
use windows_sys::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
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
pub fn take() -> Vec<Files> {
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
    /// Shows the picture of what is dragged over the window, as Explorer does (IDropTargetHelper).
    helper: Cell<*mut c_void>,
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
pub struct Ole(bool);

impl Drop for Ole {
    fn drop(&mut self) {
        if self.0 {
            unsafe { OleUninitialize() };
        }
    }
}

/// The window takes files dropped on it, while OLE is there.
pub fn register(window: HWND) -> Ole {
    unsafe {
        let ole = Ole(OleInitialize(std::ptr::null()) >= 0);
        let target = Box::into_raw(Box::new(Target { vtbl: &VTBL, refs: Cell::new(1), window, files: Cell::new(false), helper: Cell::new(helper()) }));
        RegisterDragDrop(window, target.cast());
        // OLE keeps its own hold on it while the window takes files.
        release(target);
        ole
    }
}

/// The window is going: it takes no more.
pub fn revoke(window: HWND) {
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
        let t = Box::from_raw(this);
        if !t.helper.get().is_null() {
            let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(method(t.helper.get(), 2));
            release(t.helper.get());
        }
    }
    left
}

thread_local! {
    static OWN: Cell<bool> = const { Cell::new(false) };
}

/// Files are being dragged out of this window: they are not new to it, and it does not take them.
pub fn own(on: bool) {
    OWN.set(on);
}

unsafe fn helper() -> *mut c_void {
    const CLASS: GUID = GUID::from_u128(0x4657278a_411b_11d2_839a_00c04fd918d0);
    const HELPER: GUID = GUID::from_u128(0x4657278b_411b_11d2_839a_00c04fd918d0);
    let mut made = std::ptr::null_mut();
    CoCreateInstance(&CLASS, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &HELPER, &mut made);
    made
}

/// A method of a COM object, by its place in the table.
unsafe fn method(object: *mut c_void, n: usize) -> usize {
    *(*(object as *const *const usize)).add(n)
}

/// Tells the helper that something came (3), moves (5) or was let go (6), or that it left (4).
unsafe fn show(t: &Target, what: usize, data: *mut c_void, at: POINTL, effect: u32) {
    let h = t.helper.get();
    if h.is_null() {
        return;
    }
    let at = POINT { x: at.x, y: at.y };
    let m = method(h, what);
    match what {
        3 => std::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void, HWND, *mut c_void, *const POINT, u32) -> HRESULT>(m)(h, t.window, data, &at, effect),
        4 => std::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void) -> HRESULT>(m)(h),
        5 => std::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void, *const POINT, u32) -> HRESULT>(m)(h, &at, effect),
        _ => std::mem::transmute::<usize, unsafe extern "system" fn(*mut c_void, *mut c_void, *const POINT, u32) -> HRESULT>(m)(h, data, &at, effect),
    };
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
    t.files.set(!OWN.get() && has_files(data));
    *effect = if t.files.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
    show(t, 3, data, at, *effect);
    if t.files.get() {
        tell(t, Files::Over, at);
    }
    0
}

unsafe extern "system" fn drag_over(this: *mut Target, _keys: u32, at: POINTL, effect: *mut u32) -> HRESULT {
    let t = &*this;
    *effect = if t.files.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE };
    show(t, 5, std::ptr::null_mut(), at, *effect);
    if t.files.get() {
        tell(t, Files::Over, at);
    }
    0
}

unsafe extern "system" fn drag_leave(this: *mut Target) -> HRESULT {
    let t = &*this;
    show(t, 4, std::ptr::null_mut(), POINTL { x: 0, y: 0 }, 0);
    if t.files.replace(false) {
        TOLD.with(|told| told.borrow_mut().push_back(Files::Leave));
        SendMessageW(t.window, FILES, 0, 0);
    }
    0
}

unsafe extern "system" fn dropped(this: *mut Target, data: *mut c_void, _keys: u32, at: POINTL, effect: *mut u32) -> HRESULT {
    let t = &*this;
    show(t, 6, data, at, if t.files.get() { DROPEFFECT_COPY } else { DROPEFFECT_NONE });
    if !t.files.replace(false) {
        *effect = DROPEFFECT_NONE;
        return 0;
    }
    *effect = DROPEFFECT_COPY;
    let all = paths(data);
    tell(t, move |x, y| Files::Drop(all, x, y), at);
    0
}
