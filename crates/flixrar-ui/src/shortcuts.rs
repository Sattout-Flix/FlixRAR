//! The program's shortcuts on the desktop and in the Start menu.
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows_sys::core::{GUID, HRESULT};

#[derive(Clone, Copy, PartialEq)]
pub enum Where {
    Desktop,
    StartMenu,
}

fn file(at: Where) -> Option<PathBuf> {
    Some(match at {
        Where::Desktop => crate::browse::own_folder("Desktop", "Desktop")?.join("FlixRAR.lnk"),
        // Where setup puts it.
        Where::StartMenu => PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Start Menu\Programs\FlixRAR\FlixRAR.lnk"),
    })
}

pub fn there(at: Where) -> bool {
    file(at).is_some_and(|f| f.exists())
}

/// Puts the shortcut there or takes it away. False when that did not work.
pub fn set(at: Where, on: bool) -> bool {
    let Some(file) = file(at) else { return false };
    if !on {
        return !file.exists() || std::fs::remove_file(&file).is_ok();
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    file.parent().is_some_and(|dir| std::fs::create_dir_all(dir).is_ok()) && make(&exe, &file)
}

const SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_C000_000000000046);
const I_SHELL_LINK_W: GUID = GUID::from_u128(0x000214F9_0000_0000_C000_000000000046);
const I_PERSIST_FILE: GUID = GUID::from_u128(0x0000010B_0000_0000_C000_000000000046);

pub type Release = unsafe extern "system" fn(*mut c_void) -> u32;

/// The function at this place in a COM object's table.
pub unsafe fn at<F: Copy>(object: *mut c_void, place: usize) -> F {
    // SAFETY: the caller names a place of the interface that the object has, and its true type.
    unsafe { std::mem::transmute_copy(&*(*object.cast::<*const *const c_void>()).add(place)) }
}

fn make(exe: &Path, file: &Path) -> bool {
    type Query = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT;
    type SetPath = unsafe extern "system" fn(*mut c_void, *const u16) -> HRESULT;
    type Save = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> HRESULT;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let (exe, file, dir) = (wide(exe), wide(file), wide(exe.parent().unwrap_or(exe)));
    // SAFETY: the texts end in zero and outlive the calls. The places are those of IUnknown (0 to
    // 2), IShellLinkW (SetWorkingDirectory 9, SetPath 20) and IPersistFile (Save 6). Every object
    // is released once, and COM is left as often as it was entered.
    unsafe {
        let entered = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let (mut link, mut saver) = (std::ptr::null_mut(), std::ptr::null_mut());
        let mut ok = CoCreateInstance(&SHELL_LINK, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &I_SHELL_LINK_W, &mut link) >= 0 && !link.is_null();
        if ok {
            ok = at::<SetPath>(link, 20)(link, exe.as_ptr()) >= 0
                && at::<SetPath>(link, 9)(link, dir.as_ptr()) >= 0
                && at::<Query>(link, 0)(link, &I_PERSIST_FILE, &mut saver) >= 0;
            if ok {
                ok = at::<Save>(saver, 6)(saver, file.as_ptr(), 1) >= 0;
                at::<Release>(saver, 2)(saver);
            }
            at::<Release>(link, 2)(link);
        }
        if entered {
            CoUninitialize();
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_shortcut_is_made() {
        let file = std::env::temp_dir().join(format!("flixrar-اختصار-{}.lnk", std::process::id()));
        assert!(super::make(&std::env::current_exe().unwrap(), &file));
        let data = std::fs::read(&file).unwrap();
        std::fs::remove_file(&file).unwrap();
        // The mark every shortcut begins with, and the program's name in it.
        assert_eq!(data[..4], [0x4C, 0, 0, 0]);
        let name = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        let wide: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(data.windows(wide.len()).any(|w| w == wide));
    }
}
