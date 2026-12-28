//! How far the work is, on the program's button in the taskbar.
use crate::shortcuts::{Release, at};
use std::cell::{Cell, OnceCell};
use std::ffi::c_void;
use windows_sys::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx};
use windows_sys::core::{GUID, HRESULT};

const TASKBAR_LIST: GUID = GUID::from_u128(0x56FDF344_FD6D_11D0_958A_006097C9A090);
const I_TASKBAR_LIST_3: GUID = GUID::from_u128(0xEA1AFB91_9E28_4B86_90E9_9E9F8A5EEFAF);

#[derive(Clone, Copy, PartialEq)]
pub enum Shown {
    Nothing,
    /// Percent, and whether it waits.
    At(u8, bool),
}

struct List(*mut c_void);

impl Drop for List {
    fn drop(&mut self) {
        // SAFETY: the object is ours, and is let go once.
        unsafe { at::<Release>(self.0, 2)(self.0) };
    }
}

thread_local! {
    static LIST: OnceCell<Option<List>> = const { OnceCell::new() };
    static NOW: Cell<Shown> = const { Cell::new(Shown::Nothing) };
}

fn make() -> Option<List> {
    let mut list = std::ptr::null_mut();
    // SAFETY: COM stays entered on the window's own thread; HrInit is place 3 of ITaskbarList.
    unsafe {
        CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        if CoCreateInstance(&TASKBAR_LIST, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &I_TASKBAR_LIST_3, &mut list) < 0 || list.is_null() {
            return None;
        }
        let list = List(list);
        type Init = unsafe extern "system" fn(*mut c_void) -> HRESULT;
        (at::<Init>(list.0, 3)(list.0) >= 0).then_some(list)
    }
}

/// Only from the window's own thread.
pub fn show(what: Shown) {
    let window = flixui::host::window();
    if window.is_null() || NOW.get() == what {
        return;
    }
    NOW.set(what);
    LIST.with(|list| {
        let Some(list) = list.get_or_init(make) else { return };
        type SetValue = unsafe extern "system" fn(*mut c_void, *mut c_void, u64, u64) -> HRESULT;
        type SetState = unsafe extern "system" fn(*mut c_void, *mut c_void, i32) -> HRESULT;
        // SAFETY: SetProgressValue and SetProgressState are places 9 and 10 of ITaskbarList3.
        unsafe {
            if let Shown::At(percent, _) = what {
                at::<SetValue>(list.0, 9)(list.0, window.cast(), percent.into(), 100);
            }
            // None, normal, paused.
            let state = match what {
                Shown::Nothing => 0,
                Shown::At(_, false) => 2,
                Shown::At(_, true) => 8,
            };
            at::<SetState>(list.0, 10)(list.0, window.cast(), state);
        }
    });
}
