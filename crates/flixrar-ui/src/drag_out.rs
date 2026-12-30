#![cfg(windows)]

//! Windows drag-out.
//!
//! `do_drag` starts a shell drag (OLE) that carries the files as CF_HDROP. They may be made only
//! once they are let go somewhere, so that the drag begins at once however many they are.
//! `copy_files` puts the same list on the clipboard, as a fallback.
//!
//! Both must run on the UI thread: OLE needs that thread's window and message loop.

use core::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

type HResult = i32;
type ULong = u32;
type HGlobal = *mut c_void;
pub type Ready = Box<dyn FnOnce() -> bool>;

const S_OK: HResult = 0;
const E_NOINTERFACE: HResult = 0x8000_4002u32 as i32;
const DRAGDROP_S_DROP: HResult = 0x0004_0100;
const DRAGDROP_S_CANCEL: HResult = 0x0004_0101;
/// Any other answer of `give_feedback` ends the drag at once.
const DRAGDROP_S_USEDEFAULTCURSORS: HResult = 0x0004_0102;
const CF_HDROP: u16 = 15;
const TYMED_HGLOBAL: u32 = 1;
const DROPEFFECT_COPY: u32 = 1;
const MK_LBUTTON: u32 = 1;
/// How long what is under the pointer has to say whether it takes the files.
const ANSWER: Duration = Duration::from_millis(400);
const GMEM_MOVEABLE_ZEROINIT: u32 = 0x0042;

#[repr(C)]
struct FormatEtc {
    cf_format: u16,
    ptd: *const c_void,
    dw_aspect: u32,
    lindex: i32,
    tymed: u32,
}

#[repr(C)]
union StgMediumUnion {
    h_global: HGlobal,
}

#[repr(C)]
struct StgMedium {
    tymed: u32,
    u: StgMediumUnion,
    p_unk_for_release: *mut c_void,
}

/// SHDRAGIMAGE; x and y are where in the picture the pointer is.
#[repr(C)]
struct ShDragImage {
    width: i32,
    height: i32,
    x: i32,
    y: i32,
    picture: *mut c_void,
    key: u32,
}

#[repr(C)]
struct DropFiles {
    p_files: u32,
    pt_x: i32,
    pt_y: i32,
    f_nc: i32,
    f_wide: i32,
}

#[repr(C)]
struct IDropSourceVtbl {
    query_interface:
        unsafe extern "system" fn(*mut c_void, *const [u8; 16], *mut *mut c_void) -> HResult,
    add_ref: unsafe extern "system" fn(*mut c_void) -> ULong,
    release: unsafe extern "system" fn(*mut c_void) -> ULong,
    query_continue_drag: unsafe extern "system" fn(*mut c_void, i32, u32) -> HResult,
    give_feedback: unsafe extern "system" fn(*mut c_void, u32) -> HResult,
}

#[repr(C)]
struct DropSource {
    vtbl: *const IDropSourceVtbl,
    refcount: AtomicU32,
    /// What would be done with the files where the pointer is; 0 where nothing takes them.
    effect: Cell<u32>,
    /// When the files were let go, while nothing takes them yet.
    let_go: Cell<Option<Instant>>,
    /// Makes the files, when they are let go; false when there are none after all.
    ready: RefCell<Option<Ready>>,
}

const IID_IUNKNOWN: [u8; 16] = [
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];
const IID_IDATAOBJECT: [u8; 16] = [
    0x0e, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];
const CLSID_DRAG_DROP_HELPER: [u8; 16] = [
    0x8a, 0x27, 0x57, 0x46, 0x1b, 0x41, 0xd2, 0x11, 0x83, 0x9a, 0x00, 0xc0, 0x4f, 0xd9, 0x18, 0xd0,
];
const IID_IDRAGSOURCEHELPER: [u8; 16] = [
    0x86, 0xf7, 0x5b, 0xde, 0x7a, 0x47, 0xd2, 0x11, 0x83, 0x9d, 0x00, 0xc0, 0x4f, 0xd9, 0x18, 0xd0,
];
const IID_IDROPSOURCE: [u8; 16] = [
    0x21, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];

fn query_continue_result(escape_pressed: bool, left_button_down: bool) -> HResult {
    if escape_pressed {
        DRAGDROP_S_CANCEL
    } else if !left_button_down {
        DRAGDROP_S_DROP
    } else {
        S_OK
    }
}

// IDropSource

unsafe extern "system" fn drop_source_query_interface(
    this: *mut c_void,
    riid: *const [u8; 16],
    ppv: *mut *mut c_void,
) -> HResult {
    if this.is_null() || riid.is_null() || ppv.is_null() {
        return E_NOINTERFACE;
    }
    // SAFETY: COM supplies valid pointers for the lifetime of this callback.
    let requested = unsafe { &*riid };
    if requested != &IID_IUNKNOWN && requested != &IID_IDROPSOURCE {
        unsafe { *ppv = std::ptr::null_mut() };
        return E_NOINTERFACE;
    }
    unsafe {
        *ppv = this;
        drop_source_add_ref(this);
    }
    S_OK
}

unsafe extern "system" fn drop_source_add_ref(this: *mut c_void) -> ULong {
    if this.is_null() {
        return 0;
    }
    let source = this.cast::<DropSource>();
    // SAFETY: `this` is a live DropSource COM interface pointer.
    unsafe { (*source).refcount.fetch_add(1, Ordering::Relaxed) + 1 }
}

unsafe extern "system" fn drop_source_release(this: *mut c_void) -> ULong {
    if this.is_null() {
        return 0;
    }
    let source = this.cast::<DropSource>();
    // SAFETY: `this` is a live DropSource COM interface pointer.
    let refs = unsafe { (*source).refcount.fetch_sub(1, Ordering::Release) - 1 };
    if refs == 0 {
        std::sync::atomic::fence(Ordering::Acquire);
        // SAFETY: the final COM reference owns the Box created below.
        unsafe { drop(Box::from_raw(source)) };
    }
    refs
}

unsafe extern "system" fn drop_source_query_continue_drag(
    this: *mut c_void,
    escape_pressed: i32,
    key_state: u32,
) -> HResult {
    let result = query_continue_result(escape_pressed != 0, key_state & MK_LBUTTON != 0);
    if result != DRAGDROP_S_DROP {
        return result;
    }
    // SAFETY: `this` is a live DropSource, held by the caller until this returns.
    let source = unsafe { &*this.cast::<DropSource>() };
    if source.effect.get() == 0 {
        // A quick hand lets go before the place it came to was asked: the drag goes on for a
        // moment, so that it is.
        let since = source.let_go.get().unwrap_or_else(Instant::now);
        source.let_go.set(Some(since));
        return if since.elapsed() < ANSWER { S_OK } else { DRAGDROP_S_CANCEL };
    }
    let ready = source.ready.borrow_mut().take();
    if ready.is_none_or(|make| make()) { DRAGDROP_S_DROP } else { DRAGDROP_S_CANCEL }
}

unsafe extern "system" fn drop_source_give_feedback(
    this: *mut c_void,
    effect: u32,
) -> HResult {
    // SAFETY: `this` is a live DropSource.
    unsafe { &*this.cast::<DropSource>() }.effect.set(effect);
    DRAGDROP_S_USEDEFAULTCURSORS
}

static DROP_SOURCE_VTABLE: IDropSourceVtbl = IDropSourceVtbl {
    query_interface: drop_source_query_interface,
    add_ref: drop_source_add_ref,
    release: drop_source_release,
    query_continue_drag: drop_source_query_continue_drag,
    give_feedback: drop_source_give_feedback,
};

#[link(name = "ole32")]
unsafe extern "system" {
    fn OleInitialize(pvreserved: *mut c_void) -> HResult;
    fn OleUninitialize();
    fn CoCreateInstance(class: *const [u8; 16], outer: *mut c_void, context: u32, iid: *const [u8; 16], out: *mut *mut c_void) -> HResult;
    fn DoDragDrop(
        pdataobj: *mut c_void,
        pdropsource: *mut c_void,
        dwokeffects: u32,
        pdweffect: *mut u32,
    ) -> HResult;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn DeleteObject(object: *mut c_void) -> i32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn DragQueryFileW(drop: *mut c_void, file: u32, name: *mut u16, room: u32) -> u32;
    fn SHCreateDataObject(folder: *const c_void, count: u32, items: *const c_void, inner: *mut c_void, iid: *const [u8; 16], out: *mut *mut c_void) -> HResult;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn OpenClipboard(hwnd_new_owner: *mut c_void) -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, mem: *mut c_void) -> *mut c_void;
    fn CloseClipboard() -> i32;
    fn GetClipboardData(format: u32) -> *mut c_void;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> HGlobal;
    fn GlobalLock(mem: HGlobal) -> *mut c_void;
    fn GlobalUnlock(mem: HGlobal) -> i32;
    fn GlobalFree(mem: HGlobal) -> HGlobal;
}

struct OleApartment {
    owned: bool,
}

impl OleApartment {
    fn initialize() -> Result<Self, String> {
        // SAFETY: OLE is set up on the calling thread and cleared in Drop.
        let result = unsafe { OleInitialize(std::ptr::null_mut()) };
        if result < 0 {
            return Err(format!("OleInitialize failed: 0x{:08x}", result as u32));
        }
        // S_FALSE means the thread already had OLE. Do not clear it then.
        Ok(Self {
            owned: result == S_OK,
        })
    }
}

impl Drop for OleApartment {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: this thread set OLE up above.
            unsafe { OleUninitialize() }
        }
    }
}

fn make_hdrop(paths: &[PathBuf]) -> Result<Vec<u8>, String> {
    if paths.is_empty() {
        return Err("no files selected for drag-out".to_owned());
    }
    if paths.iter().any(|path| !path.is_absolute()) {
        return Err("drag-out paths must be absolute".to_owned());
    }

    let header = DropFiles {
        p_files: std::mem::size_of::<DropFiles>() as u32,
        pt_x: 0,
        pt_y: 0,
        f_nc: 0,
        f_wide: 1,
    };
    let mut data = Vec::new();
    let header_bytes = unsafe {
        std::slice::from_raw_parts(
            (&header as *const DropFiles).cast::<u8>(),
            std::mem::size_of::<DropFiles>(),
        )
    };
    data.extend_from_slice(header_bytes);
    for path in paths {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        for unit in wide {
            data.extend_from_slice(&unit.to_le_bytes());
        }
    }
    data.extend_from_slice(&[0, 0]);
    Ok(data)
}

/// A moveable HGLOBAL that holds `data`. The owner of the block frees it.
fn hglobal_from_bytes(data: &[u8]) -> HGlobal {
    // SAFETY: the block is filled right away and sized before the copy.
    unsafe {
        let hglobal = GlobalAlloc(GMEM_MOVEABLE_ZEROINIT, data.len());
        if hglobal.is_null() {
            return std::ptr::null_mut();
        }
        let locked = GlobalLock(hglobal);
        if locked.is_null() {
            GlobalFree(hglobal);
            return std::ptr::null_mut();
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), locked.cast::<u8>(), data.len());
        GlobalUnlock(hglobal);
        hglobal
    }
}

/// The files on the clipboard, as Ctrl+C in Explorer puts them there.
pub fn pasted_files() -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut all = Vec::new();
    // SAFETY: the list belongs to the clipboard, and is only read while that is open. Each name
    // is given as many letters as it was said to have, and the zero after them.
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return all;
        }
        let list = GetClipboardData(u32::from(CF_HDROP));
        if !list.is_null() {
            for n in 0..DragQueryFileW(list, u32::MAX, std::ptr::null_mut(), 0) {
                let mut name = vec![0u16; DragQueryFileW(list, n, std::ptr::null_mut(), 0) as usize + 1];
                let len = DragQueryFileW(list, n, name.as_mut_ptr(), name.len() as u32) as usize;
                all.push(std::ffi::OsString::from_wide(&name[..len.min(name.len())]).into());
            }
        }
        CloseClipboard();
    }
    all
}

/// Puts the files on the clipboard as CF_HDROP, so Ctrl+V works in Explorer.
pub fn copy_files(paths: &[PathBuf]) -> Result<(), String> {
    let bytes = make_hdrop(paths)?;
    let _apartment = OleApartment::initialize()?;
    // SAFETY: follows the documented clipboard ownership rules below.
    unsafe {
        let mut opened = false;
        for _ in 0..10 {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if !opened {
            return Err("Cannot open the clipboard.".to_owned());
        }
        let hglobal = hglobal_from_bytes(&bytes);
        if hglobal.is_null() {
            CloseClipboard();
            return Err("GlobalAlloc failed".to_owned());
        }
        EmptyClipboard();
        let result = SetClipboardData(u32::from(CF_HDROP), hglobal);
        CloseClipboard();
        if result.is_null() {
            GlobalFree(hglobal);
            return Err("SetClipboardData failed".to_owned());
        }
    }
    Ok(())
}

/// A shell data object with the files, as Explorer has them; it also keeps the picture.
unsafe fn data_object(bytes: &[u8]) -> Result<*mut c_void, String> {
    let mut data = std::ptr::null_mut();
    // SAFETY: `data` is writable, and the object made is released by the caller.
    unsafe {
        if SHCreateDataObject(std::ptr::null(), 0, std::ptr::null(), std::ptr::null_mut(), &IID_IDATAOBJECT, &mut data) < 0 || data.is_null() {
            return Err("SHCreateDataObject failed".to_owned());
        }
        let list = hglobal_from_bytes(bytes);
        let format = FormatEtc { cf_format: CF_HDROP, ptd: std::ptr::null(), dw_aspect: 1, lindex: -1, tymed: TYMED_HGLOBAL };
        let medium = StgMedium { tymed: TYMED_HGLOBAL, u: StgMediumUnion { h_global: list }, p_unk_for_release: std::ptr::null_mut() };
        let set: unsafe extern "system" fn(*mut c_void, *const FormatEtc, *const StgMedium, i32) -> HResult = std::mem::transmute(method(data, 7));
        // The object owns the list from here.
        if list.is_null() || set(data, &format, &medium, 1) < 0 {
            GlobalFree(list);
            release(data);
            return Err("SetData failed".to_owned());
        }
    }
    Ok(data)
}

/// A method of a COM object, by its place in the table.
unsafe fn method(object: *mut c_void, n: usize) -> *const c_void {
    // SAFETY: a COM object begins with a pointer to its table, which has that many methods.
    unsafe { *(*object.cast::<*const *const c_void>()).add(n) }
}

unsafe fn release(object: *mut c_void) {
    // SAFETY: Release is the third method of every COM object.
    unsafe {
        let release: unsafe extern "system" fn(*mut c_void) -> ULong = std::mem::transmute(method(object, 2));
        release(object);
    }
}

/// The picture goes with the pointer. Without it the drag is as good, so nothing is told.
unsafe fn put_picture(data: *mut c_void, (picture, w, h): (*mut c_void, i32, i32)) {
    // SAFETY: the helper takes the picture when it says so; else it is still ours to delete.
    unsafe {
        let mut helper = std::ptr::null_mut();
        if CoCreateInstance(&CLSID_DRAG_DROP_HELPER, std::ptr::null_mut(), 1, &IID_IDRAGSOURCEHELPER, &mut helper) >= 0 && !helper.is_null() {
            let image = ShDragImage { width: w, height: h, x: -12, y: -8, picture, key: 0xFFFF_FFFF };
            let set: unsafe extern "system" fn(*mut c_void, *const ShDragImage, *mut c_void) -> HResult = std::mem::transmute(method(helper, 3));
            let taken = set(helper, &image, data) >= 0;
            release(helper);
            if taken {
                return;
            }
        }
        DeleteObject(picture);
    }
}

/// Starts a shell drag of the files. Call this on the UI thread.
pub fn do_drag(paths: &[PathBuf], picture: Option<(*mut c_void, i32, i32)>, ready: Option<Ready>) -> Result<(), String> {
    let bytes = make_hdrop(paths)?;
    let _apartment = OleApartment::initialize()?;

    // SAFETY: COM refcounts both objects; each reference we take is released before this returns.
    unsafe {
        let data = data_object(&bytes)?;
        if let Some(picture) = picture {
            put_picture(data, picture);
        }
        let source = Box::into_raw(Box::new(DropSource {
            vtbl: &DROP_SOURCE_VTABLE,
            refcount: AtomicU32::new(1),
            effect: Cell::new(0),
            let_go: Cell::new(None),
            ready: RefCell::new(ready),
        }))
        .cast::<c_void>();

        let mut effect = 0;
        let result = DoDragDrop(data, source, DROPEFFECT_COPY, &mut effect);

        release(data);
        drop_source_release(source);

        if result < 0 {
            Err(format!("DoDragDrop failed: 0x{:08x}", result as u32))
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    /// The files are made when they are let go where they are taken, and only then.
    #[test]
    fn files_are_made_when_let_go() {
        use super::*;
        let made = std::rc::Rc::new(Cell::new(0));
        let let_go = |effect: u32, there: bool| {
            let count = made.clone();
            let source = DropSource { vtbl: &DROP_SOURCE_VTABLE, refcount: AtomicU32::new(1), effect: Cell::new(0), let_go: Cell::new(None), ready: RefCell::new(Some(Box::new(move || { count.set(count.get() + 1); there }))) };
            let this = (&raw const source).cast_mut().cast::<c_void>();
            // SAFETY: `source` lives until the last of these calls is over.
            unsafe {
                drop_source_give_feedback(this, effect);
                assert_eq!(drop_source_query_continue_drag(this, 0, MK_LBUTTON), S_OK);
                let mut said = drop_source_query_continue_drag(this, 0, 0);
                while said == S_OK {
                    std::thread::sleep(Duration::from_millis(20));
                    said = drop_source_query_continue_drag(this, 0, 0);
                }
                said
            }
        };
        assert_eq!(let_go(0, true), DRAGDROP_S_CANCEL);
        assert_eq!(made.get(), 0);
        assert_eq!(let_go(DROPEFFECT_COPY, true), DRAGDROP_S_DROP);
        assert_eq!(let_go(DROPEFFECT_COPY, false), DRAGDROP_S_CANCEL);
        assert_eq!(made.get(), 2);
    }

    /// A folder of Windows takes a big folder of which nothing is there until it is let go.
    #[test]
    fn a_folder_takes_what_is_made_when_let_go() {
        use super::*;
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn SHCreateItemFromParsingName(name: *const u16, context: *mut c_void, iid: *const [u8; 16], out: *mut *mut c_void) -> HResult;
        }
        const IID_ISHELLITEM: [u8; 16] = [0x1e, 0x6d, 0x82, 0x43, 0x18, 0xe7, 0xee, 0x42, 0xbc, 0x55, 0xa1, 0xe2, 0x61, 0xc3, 0x7b, 0xfe];
        const BHID_SFUIOBJECT: [u8; 16] = [0x25, 0xe2, 0x81, 0x39, 0x59, 0xf5, 0xd3, 0x11, 0x8e, 0x3a, 0x00, 0xc0, 0x4f, 0x68, 0x37, 0xd5];
        const IID_IDROPTARGET: [u8; 16] = [0x22, 0x01, 0, 0, 0, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0x46];
        let dir = std::env::temp_dir().join(format!("flixrar-drop-{}", std::process::id()));
        let (from, to) = (dir.join("from/مجلد"), dir.join("to"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        let _ole = OleApartment::initialize().unwrap();
        // SAFETY: each object is used by the table of its own interface, and released once.
        unsafe {
            let data = data_object(&make_hdrop(&[from.clone()]).unwrap()).unwrap();
            let name: Vec<u16> = to.as_os_str().encode_wide().chain([0]).collect();
            let (mut item, mut target) = (std::ptr::null_mut(), std::ptr::null_mut());
            assert_eq!(SHCreateItemFromParsingName(name.as_ptr(), std::ptr::null_mut(), &IID_ISHELLITEM, &mut item), S_OK);
            let bind: unsafe extern "system" fn(*mut c_void, *mut c_void, *const [u8; 16], *const [u8; 16], *mut *mut c_void) -> HResult = std::mem::transmute(method(item, 3));
            let bound = bind(item, std::ptr::null_mut(), &BHID_SFUIOBJECT, &IID_IDROPTARGET, &mut target);
            assert_eq!(bound, S_OK, "0x{bound:08x}");
            // POINTL goes by value, as eight bytes.
            type Take = unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u64, *mut u32) -> HResult;
            let (enter, let_go): (Take, Take) = (std::mem::transmute(method(target, 3)), std::mem::transmute(method(target, 6)));
            let mut effect = DROPEFFECT_COPY;
            assert_eq!(enter(target, data, MK_LBUTTON, 0, &mut effect), S_OK);
            assert_eq!(effect, DROPEFFECT_COPY, "taken before the files are there");
            for n in 0..300 {
                std::fs::create_dir_all(from.join(format!("d{}", n % 9))).unwrap();
                std::fs::write(from.join(format!("d{}/{n}.txt", n % 9)), "x").unwrap();
            }
            assert_eq!(let_go(target, data, 0, 0, &mut effect), S_OK);
            for object in [target, item, data] {
                release(object);
            }
        }
        // Windows may go on copying after it took them.
        let count = || (0..9).filter_map(|d| std::fs::read_dir(to.join(format!("مجلد/d{d}"))).ok()).map(Iterator::count).sum::<usize>();
        let began = std::time::Instant::now();
        while count() < 300 && began.elapsed().as_secs() < 15 {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!(count(), 300);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Whole drags, onto a window of this test under the pointer for a moment, with files that
    /// take a while to be made. They need a screen, so they are run by hand: `-- --ignored`.
    #[test]
    #[ignore]
    fn a_whole_drag_waits_for_the_files() {
        whole_drag(false);
    }

    /// Let go at the very moment the pointer comes over what takes the files.
    #[test]
    #[ignore]
    fn a_quick_drag_is_taken_too() {
        whole_drag(true);
    }

    fn whole_drag(quick: bool) {
        use super::*;
        use std::sync::atomic::AtomicBool;
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetKeyboardState;
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        // SAFETY: the window and the keys are of this thread alone.
        unsafe {
            let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
            let mut at = POINT { x: 0, y: 0 };
            GetCursorPos(&mut at);
            let make = |style| CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.as_ptr(), std::ptr::null(), WS_POPUP | 0x100 | style, at.x - 300, at.y - 300, 600, 600, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null());
            // Under it one that takes nothing, so that no window of another program is ever asked.
            let under = make(WS_VISIBLE);
            let window = make(if quick { 0 } else { WS_VISIBLE });
            let _ole = flixui::files::register(window);
            let mut keys = [0u8; 256];
            keys[1] = 0x80;
            SetKeyboardState(keys.as_ptr());
            // Lets go after a while: a timer of this thread, which the drag's own loop runs.
            unsafe extern "system" fn up(window: *mut c_void, _: u32, timer: usize, _: u32) {
                unsafe {
                    KillTimer(window, timer);
                    SetWindowPos(window, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                    SetKeyboardState([0u8; 256].as_ptr());
                }
            }
            SetTimer(window, 7, 500, Some(up));
            static MADE: AtomicBool = AtomicBool::new(false);
            MADE.store(false, Ordering::SeqCst);
            let ready: Ready = Box::new(move || {
                std::thread::spawn(|| {
                    std::thread::sleep(std::time::Duration::from_millis(700));
                    MADE.store(true, Ordering::SeqCst);
                });
                SetTimer(window, 8, 20, None);
                flixui::host::wait_for(|| MADE.load(Ordering::SeqCst))
            });
            let result = do_drag(&[PathBuf::from("C:\\Windows")], flixui::drag::picture("Windows", true, true), Some(ready));
            let told = flixui::files::take();
            flixui::files::revoke(window);
            DestroyWindow(window);
            DestroyWindow(under);
            result.unwrap();
            assert!(MADE.load(Ordering::SeqCst), "the files were made");
            assert!(told.iter().any(|f| matches!(f, flixui::dom::Files::Drop(all, ..) if all == &["C:\\Windows"])), "and taken");
        }
    }

    /// Windows' own object gives back the list it was given, and takes the picture.
    #[test]
    fn the_object_holds_files_and_picture() {
        use super::*;
        let _ole = OleApartment::initialize().unwrap();
        let bytes = make_hdrop(&[PathBuf::from("C:\\a\\صور")]).unwrap();
        // SAFETY: as in `do_drag`; the list is read while it is locked, then freed.
        unsafe {
            let data = data_object(&bytes).unwrap();
            put_picture(data, flixui::drag::picture("صور", true, true).unwrap());
            let format = FormatEtc { cf_format: CF_HDROP, ptd: std::ptr::null(), dw_aspect: 1, lindex: -1, tymed: TYMED_HGLOBAL };
            let mut medium: StgMedium = std::mem::zeroed();
            let get: unsafe extern "system" fn(*mut c_void, *const FormatEtc, *mut StgMedium) -> HResult = std::mem::transmute(method(data, 3));
            assert_eq!(get(data, &format, &mut medium), S_OK);
            let list = GlobalLock(medium.u.h_global);
            assert_eq!(std::slice::from_raw_parts(list.cast::<u8>(), bytes.len()), bytes);
            GlobalUnlock(medium.u.h_global);
            GlobalFree(medium.u.h_global);
            let name: Vec<u16> = "DragImageBits\0".encode_utf16().collect();
            let kind = windows_sys::Win32::System::DataExchange::RegisterClipboardFormatW(name.as_ptr());
            let ask: unsafe extern "system" fn(*mut c_void, *const FormatEtc) -> HResult = std::mem::transmute(method(data, 5));
            assert_eq!(ask(data, &FormatEtc { cf_format: kind as u16, ..format }), S_OK);
            release(data);
        }
    }

    use super::{DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, S_OK, make_hdrop, query_continue_result};

    /// In a process of its own, with a clipboard of its own: the user's is left alone.
    #[test]
    fn copied_files_can_be_pasted() {
        const INSIDE: &str = "FLIXRAR_CLIPBOARD_TEST";
        if std::env::var_os(INSIDE).is_none() {
            let done = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["drag_out::tests::copied_files_can_be_pasted", "--exact", "--test-threads=1"])
                .env(INSIDE, "1")
                .output()
                .unwrap();
            assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stdout));
            return;
        }
        #[link(name = "user32")]
        unsafe extern "system" {
            fn CreateWindowStationW(name: *const u16, flags: u32, access: u32, security: *const u8) -> *mut u8;
            fn SetProcessWindowStation(station: *mut u8) -> i32;
        }
        // SAFETY: the station is one that no program of the user has, and this process has no window.
        unsafe {
            let station = CreateWindowStationW(std::ptr::null(), 0, 0x37F, std::ptr::null());
            assert!(!station.is_null() && SetProcessWindowStation(station) != 0);
        }
        // Windows keeps what an earlier run left there: the names are new each time.
        let files = [std::path::PathBuf::from(format!(r"C:\Temp\صور\أ{}.txt", std::process::id())), std::path::PathBuf::from(r"C:\b c.zip")];
        super::copy_files(&files).unwrap();
        assert_eq!(super::pasted_files(), files);
    }

    #[test]
    fn escape_cancels_drag() {
        assert_eq!(query_continue_result(true, true), DRAGDROP_S_CANCEL);
    }

    #[test]
    fn releasing_the_initiating_button_drops() {
        assert_eq!(query_continue_result(false, false), DRAGDROP_S_DROP);
    }

    #[test]
    fn held_button_continues_drag() {
        assert_eq!(query_continue_result(false, true), S_OK);
    }

    #[test]
    fn hdrop_requires_at_least_one_absolute_path() {
        assert!(make_hdrop(&[]).is_err());
        assert!(make_hdrop(&[std::path::PathBuf::from("relative.txt")]).is_err());
    }

    #[test]
    fn hdrop_accepts_unicode_and_nested_absolute_paths() {
        let path = std::path::PathBuf::from(r"C:\Temp\資料\folder\file.txt");
        let bytes = make_hdrop(&[path]).unwrap();
        assert!(bytes.len() > std::mem::size_of::<super::DropFiles>() + 2);
        assert_eq!(&bytes[bytes.len() - 2..], &[0, 0]);
    }

    #[test]
    fn hdrop_lists_each_path_as_wide_nul_strings() {
        let paths = [
            std::path::PathBuf::from(r"C:\Temp\a.txt"),
            std::path::PathBuf::from(r"C:\Temp\b.txt"),
        ];
        let bytes = make_hdrop(&paths).unwrap();
        let head = std::mem::size_of::<super::DropFiles>();
        let strings = (r"C:\Temp\a.txt".len() + 1 + r"C:\Temp\b.txt".len() + 1) * 2;
        assert_eq!(bytes.len(), head + strings + 2);
        assert_eq!(i32::from_ne_bytes(bytes[16..20].try_into().unwrap()), 1);
    }
}
