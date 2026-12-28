//! The FlixRAR menus of Explorer.
//!
//! * `CLASSIC_CLSID`: the right-button drag menu, and the right-click menu of
//!   Windows 10 and of "Show more options" on Windows 11.
//! * `MODERN_CLSID`: the Windows 11 right-click menu, registered by the MSIX package.
//!
//! Both only start `flixrar-desktop.exe` next to this file, with the selected paths in a list file.

#![cfg(windows)]
#![allow(non_snake_case)]

use std::ffi::{OsString, c_void};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Ole::ReleaseStgMedium;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::Common::ITEMIDLIST;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_core::{
    BOOL, Error, GUID, HRESULT, IUnknown, Interface, PCWSTR, PSTR, PWSTR, Ref, Result, implement, w,
};

#[allow(dead_code)]
#[path = "../../flixrar-ui/src/arabic.rs"]
mod arabic;
#[allow(dead_code)]
#[path = "../../flixrar-ui/src/i18n.rs"]
mod i18n;
use i18n::{Language, tr_os, trf_os};

pub const CLASSIC_CLSID: GUID = GUID::from_u128(0x6F1B7A52_3C4D_4E8F_9A21_5B7C0D9E4F11);
pub const MODERN_CLSID: GUID = GUID::from_u128(0x6F1B7A53_3C4D_4E8F_9A21_5B7C0D9E4F11);

static LIVE: AtomicU32 = AtomicU32::new(0);
static LOCKS: AtomicU32 = AtomicU32::new(0);

/// Counts the objects, so the DLL is not unloaded while one is alive.
struct Alive;
impl Alive {
    fn new() -> Self {
        LIVE.fetch_add(1, Ordering::AcqRel);
        Alive
    }
}
impl Drop for Alive {
    fn drop(&mut self) {
        LIVE.fetch_sub(1, Ordering::AcqRel);
    }
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain([0]).collect()
}

fn reg_string(value: &str) -> Option<String> {
    let name = wide(value.as_ref());
    let mut buf = [0u16; 256];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: the buffers are valid and `size` is the length of `buf` in bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\FlixRAR"),
            PCWSTR(name.as_ptr()),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    (status == ERROR_SUCCESS).then(|| {
        let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    })
}

fn language() -> Language {
    reg_string("MenuLanguage")
        .and_then(|code| Language::from_code(&code))
        .unwrap_or_else(Language::detect)
}

/// Whether the lines are in a menu of their own, called FlixRAR. The Windows 11 menu always has it.
fn flat() -> bool {
    reg_string("MenuFlat").as_deref() == Some("1")
}

fn icons() -> bool {
    reg_string("MenuIcons").as_deref() != Some("0")
}

/// The DLL's own folder holds the program.
fn executable() -> Option<PathBuf> {
    let mut module = HMODULE::default();
    let mut buf = vec![0u16; 32768];
    // SAFETY: the address is inside this DLL and the buffer is as long as stated.
    let len = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(executable as *const () as *const u16),
            &mut module,
        )
        .ok()?;
        GetModuleFileNameW(Some(module), &mut buf) as usize
    };
    let exe = PathBuf::from(OsString::from_wide(&buf[..len])).with_file_name("flixrar-desktop.exe");
    exe.is_file().then_some(exe)
}

const ARCHIVE_EXTS: [&str; 29] = [
    "zip", "rar", "7z", "zipx", "tar", "gz", "tgz", "zst", "tzst", "xz", "txz", "bz2", "tbz2", "tbz", "lz", "tlz", "z", "taz", "lzh", "lha", "arj", "cab",
    "uue", "uu", "jar", "iso", "001", "r00", "z01",
];

fn is_archive(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ARCHIVE_EXTS.iter().any(|a| e.eq_ignore_ascii_case(a)))
        && !path.is_dir()
}

/// One menu line: its text and the `shell` verb it starts.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: String,
    pub verb: &'static str,
}

/// The lines of the menu for the selected paths. `drag` is true for the menu that
/// opens after dragging with the right button.
pub fn menu_items(lang: Language, paths: &[PathBuf], drag: bool) -> Vec<Item> {
    let mut items = Vec::new();
    if paths.is_empty() {
        return items;
    }
    // The user can turn lines off; the test is off until it is turned on.
    let off = reg_string("MenuOff").unwrap_or_else(|| "test".to_owned());
    let item = |verb, label: String| Item { verb, label };
    if paths.iter().all(|p| is_archive(p)) {
        if !drag && paths.len() == 1 {
            items.push(item("open", tr_os(lang, "Open with FlixRAR").to_owned()));
        }
        items.push(item("extract-to", tr_os(lang, "Extract files...").to_owned()));
        items.push(item("extract-here", tr_os(lang, "Extract Here").to_owned()));
        let folder = if paths.len() == 1 {
            let stem = flixrar_core::archive_folder_stem(&paths[0]);
            trf_os(lang, "Extract to {}", &[&format!("\"{stem}\\\"")])
        } else {
            tr_os(lang, "Extract to Folder").to_owned()
        };
        items.push(item("extract-folder", folder));
        if !drag {
            items.push(item("test", tr_os(lang, "Test Archive").to_owned()));
        }
    }
    let name = format!("{}.zip", flixrar_core::new_archive_stem(paths));
    items.push(item("add", tr_os(lang, "Add to archive...").to_owned()));
    items.push(item("quick", trf_os(lang, "Add to \"{}\"", &[&name])));
    if !drag {
        items.push(item("email-quick", trf_os(lang, "Compress to \"{}\" and email", &[&name])));
        items.push(item("email-add", tr_os(lang, "Compress and email...").to_owned()));
    }
    items.retain(|i| !off.split(',').any(|verb| verb == i.verb));
    items
}

fn start(verb: &str, paths: &[PathBuf], dest: Option<&Path>) -> Result<()> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let exe = executable().ok_or(E_FAIL)?;
    let list = std::env::temp_dir().join(format!(
        "flixrar-sel-{}-{}.txt",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let text: Vec<String> = paths.iter().map(|p| p.to_string_lossy().into_owned()).collect();
    std::fs::write(&list, text.join("\n")).map_err(|_| E_FAIL)?;
    let mut command = std::process::Command::new(&exe);
    command.args(["shell", verb]);
    if let Some(dest) = dest {
        command.arg("--dest").arg(dest);
    }
    command.arg("--list").arg(list);
    if let Some(dir) = paths.first().and_then(|p| p.parent()) {
        command.current_dir(dir);
    }
    command.spawn().map(|_| ()).map_err(|_| E_FAIL.into())
}

// ------------------------------------------------------------------ classic menu

/// Puts the lines in Explorer's menu, `flat` among its own, else in a menu called FlixRAR.
fn insert(menu: HMENU, index: u32, first: u32, items: &[Item], bitmap: HBITMAP, flat: bool) -> HRESULT {
    let count = items.len();
    if flat {
        for (i, item) in items.iter().enumerate() {
            let mut label = wide(item.label.replace('&', "&&").as_ref());
            let info = MENUITEMINFOW {
                cbSize: size_of::<MENUITEMINFOW>() as u32,
                fMask: MIIM_ID | MIIM_STRING | MIIM_BITMAP,
                wID: first + i as u32,
                dwTypeData: PWSTR(label.as_mut_ptr()),
                hbmpItem: bitmap,
                ..Default::default()
            };
            // SAFETY: the text ends in zero and outlives the call; Windows copies it.
            if unsafe { InsertMenuItemW(menu, index + i as u32, true, &info) }.is_err() {
                return E_FAIL;
            }
        }
        return HRESULT(count as i32);
    }
    // SAFETY: the strings end in zero and outlive the calls; Windows copies them.
    unsafe {
        let Ok(sub) = CreatePopupMenu() else { return E_FAIL };
        for (i, item) in items.iter().enumerate() {
            let label = wide(item.label.replace('&', "&&").as_ref());
            if AppendMenuW(sub, MF_STRING, (first + i as u32) as usize, PCWSTR(label.as_ptr())).is_err() {
                return E_FAIL;
            }
        }
        let mut title = wide("FlixRAR".as_ref());
        let info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_SUBMENU | MIIM_STRING | MIIM_BITMAP,
            hSubMenu: sub,
            dwTypeData: PWSTR(title.as_mut_ptr()),
            hbmpItem: bitmap,
            ..Default::default()
        };
        if InsertMenuItemW(menu, index, true, &info).is_err() {
            let _ = DestroyMenu(sub);
            return E_FAIL;
        }
    }
    // The success code tells Explorer how many command ids were used.
    HRESULT(count as i32)
}

/// The small program icon as a bitmap with transparency, for a menu line.
fn menu_bitmap() -> Option<HBITMAP> {
    let exe = wide(executable()?.as_os_str());
    let mut icon = HICON::default();
    // SAFETY: the path ends in zero, `icon` is writable, and every handle made here is freed.
    unsafe {
        if ExtractIconExW(PCWSTR(exe.as_ptr()), 0, None, Some(&mut icon), 1) == 0 {
            return None;
        }
        let side = GetSystemMetrics(SM_CXSMICON);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: side,
                biHeight: -side,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        let dc = CreateCompatibleDC(None);
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        if let Some(bitmap) = bitmap {
            let old = SelectObject(dc, bitmap.into());
            let _ = DrawIconEx(dc, 0, 0, icon, side, side, 0, None, DI_NORMAL);
            SelectObject(dc, old);
        }
        let _ = DeleteDC(dc);
        let _ = DestroyIcon(icon);
        bitmap
    }
}

#[derive(Default)]
struct Selection {
    paths: Vec<PathBuf>,
    /// The folder a drag ended in.
    target: Option<PathBuf>,
    items: Vec<Item>,
    /// An `HBITMAP`, kept as a number so the object can move between threads.
    bitmap: Option<usize>,
}

#[implement(IShellExtInit, IContextMenu)]
struct Classic {
    selection: Mutex<Selection>,
    _alive: Alive,
}

impl Drop for Classic {
    fn drop(&mut self) {
        if let Some(bitmap) = self.selection.get_mut().ok().and_then(|s| s.bitmap.take()) {
            // SAFETY: the bitmap belongs to this object.
            unsafe {
                let _ = DeleteObject(HBITMAP(bitmap as *mut c_void).into());
            }
        }
    }
}

fn dropped_paths(data: &IDataObject) -> Result<Vec<PathBuf>> {
    let format = FORMATETC {
        cfFormat: 15, // CF_HDROP
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    // SAFETY: CF_HDROP with a global memory handle is an HDROP; the medium is released after use.
    unsafe {
        let mut medium = data.GetData(&format)?;
        let drop = HDROP(medium.u.hGlobal.0);
        let count = DragQueryFileW(drop, u32::MAX, None);
        let mut paths = Vec::with_capacity(count as usize);
        for i in 0..count {
            let len = DragQueryFileW(drop, i, None) as usize;
            let mut buf = vec![0u16; len + 1];
            DragQueryFileW(drop, i, Some(&mut buf));
            paths.push(PathBuf::from(OsString::from_wide(&buf[..len])));
        }
        ReleaseStgMedium(&mut medium);
        Ok(paths)
    }
}

impl IShellExtInit_Impl for Classic_Impl {
    fn Initialize(&self, folder: *const ITEMIDLIST, data: Ref<IDataObject>, _: HKEY) -> Result<()> {
        let paths = dropped_paths(data.ok()?)?;
        let target = (!folder.is_null())
            .then(|| {
                let mut buf = [0u16; 260];
                // SAFETY: Explorer passes a valid item list; the buffer has MAX_PATH characters.
                unsafe { SHGetPathFromIDListW(folder, &mut buf) }.as_bool().then(|| {
                    let end = buf.iter().position(|c| *c == 0).unwrap_or(0);
                    PathBuf::from(OsString::from_wide(&buf[..end]))
                })
            })
            .flatten();
        let mut selection = self.selection.lock().map_err(|_| Error::from(E_FAIL))?;
        selection.paths = paths;
        selection.target = target;
        Ok(())
    }
}

impl IContextMenu_Impl for Classic_Impl {
    fn QueryContextMenu(&self, menu: HMENU, index: u32, first: u32, last: u32, flags: u32) -> HRESULT {
        if flags & CMF_DEFAULTONLY != 0 {
            return S_OK;
        }
        let Ok(mut selection) = self.selection.lock() else { return E_FAIL };
        let drag = selection.target.is_some();
        // The Windows 11 package already shows its menu for a right-click.
        if !drag && reg_string("ModernMenu").as_deref() == Some("1") {
            return S_OK;
        }
        selection.items = menu_items(language(), &selection.paths, drag);
        let count = selection.items.len() as u32;
        if count == 0 || first + count > last {
            return S_OK;
        }
        if selection.bitmap.is_none() && icons() {
            selection.bitmap = menu_bitmap().map(|b| b.0 as usize);
        }
        let bitmap = HBITMAP(selection.bitmap.unwrap_or(0) as *mut c_void);
        insert(menu, index, first, &selection.items, bitmap, flat())
    }

    fn InvokeCommand(&self, info: *const CMINVOKECOMMANDINFO) -> Result<()> {
        // SAFETY: Explorer passes a valid structure.
        let verb = unsafe { info.as_ref() }.ok_or(E_INVALIDARG)?.lpVerb.0 as usize;
        // A text verb (not used by this menu) is a pointer; an index is a small number.
        if verb > 0xFFFF {
            return Err(E_INVALIDARG.into());
        }
        let selection = self.selection.lock().map_err(|_| Error::from(E_FAIL))?;
        let item = selection.items.get(verb).ok_or(E_INVALIDARG)?;
        start(item.verb, &selection.paths, selection.target.as_deref())
    }

    fn GetCommandString(&self, _: usize, _: u32, _: *const u32, _: PSTR, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

// ------------------------------------------------------------------ Windows 11 menu

fn selected_paths(array: Ref<IShellItemArray>) -> Vec<PathBuf> {
    let Some(array) = array.as_ref() else { return Vec::new() };
    // SAFETY: COM calls on a valid array; each returned name is freed.
    unsafe {
        let count = array.GetCount().unwrap_or(0);
        (0..count)
            .filter_map(|i| {
                let name = array.GetItemAt(i).ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
                let path = PathBuf::from(OsString::from_wide(name.as_wide()));
                CoTaskMemFree(Some(name.0 as *const c_void));
                Some(path)
            })
            .collect()
    }
}

/// A copy the caller frees with `CoTaskMemFree`.
fn com_string(text: &str) -> Result<PWSTR> {
    let text = wide(text.as_ref());
    // SAFETY: the block is as long as the text that is copied into it.
    unsafe {
        let block = CoTaskMemAlloc(text.len() * 2) as *mut u16;
        if block.is_null() {
            return Err(E_OUTOFMEMORY.into());
        }
        std::ptr::copy_nonoverlapping(text.as_ptr(), block, text.len());
        Ok(PWSTR(block))
    }
}

/// The "FlixRAR" entry (`item` is `None`) or one line below it.
#[implement(IExplorerCommand)]
struct Modern {
    item: Option<usize>,
    _alive: Alive,
}

impl Modern {
    fn command(item: Option<usize>) -> IExplorerCommand {
        Modern { item, _alive: Alive::new() }.into()
    }

    fn line(&self, array: Ref<IShellItemArray>) -> Option<(Item, Vec<PathBuf>)> {
        let paths = selected_paths(array);
        let item = menu_items(language(), &paths, false).into_iter().nth(self.item?)?;
        Some((item, paths))
    }
}

/// The most lines `menu_items` can return.
const MAX_LINES: usize = 9;

impl IExplorerCommand_Impl for Modern_Impl {
    fn GetTitle(&self, array: Ref<IShellItemArray>) -> Result<PWSTR> {
        match self.item {
            None => com_string("FlixRAR"),
            Some(_) => com_string(&self.line(array).ok_or(E_FAIL)?.0.label),
        }
    }
    fn GetIcon(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        if !icons() {
            return Err(E_NOTIMPL.into());
        }
        com_string(&format!("{},0", executable().ok_or(E_FAIL)?.display()))
    }
    fn GetToolTip(&self, _: Ref<IShellItemArray>) -> Result<PWSTR> {
        Err(E_NOTIMPL.into())
    }
    fn GetCanonicalName(&self) -> Result<GUID> {
        Ok(GUID::zeroed())
    }
    fn GetState(&self, array: Ref<IShellItemArray>, _: BOOL) -> Result<u32> {
        let shown = match self.item {
            None => !selected_paths(array).is_empty(),
            Some(_) => self.line(array).is_some(),
        };
        Ok(if shown { ECS_ENABLED.0 } else { ECS_HIDDEN.0 } as u32)
    }
    fn Invoke(&self, array: Ref<IShellItemArray>, _: Ref<IBindCtx>) -> Result<()> {
        let (item, paths) = self.line(array).ok_or(E_FAIL)?;
        start(item.verb, &paths, None)
    }
    fn GetFlags(&self) -> Result<u32> {
        Ok(if self.item.is_none() { ECF_HASSUBCOMMANDS.0 } else { ECF_DEFAULT.0 } as u32)
    }
    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        if self.item.is_some() {
            return Err(E_NOTIMPL.into());
        }
        Ok(Lines { next: AtomicU32::new(0), _alive: Alive::new() }.into())
    }
}

#[implement(IEnumExplorerCommand)]
struct Lines {
    next: AtomicU32,
    _alive: Alive,
}

impl IEnumExplorerCommand_Impl for Lines_Impl {
    fn Next(&self, count: u32, out: *mut Option<IExplorerCommand>, fetched: *mut u32) -> HRESULT {
        if out.is_null() || (fetched.is_null() && count != 1) {
            return E_POINTER;
        }
        let mut done = 0;
        while done < count {
            let index = self.next.load(Ordering::Acquire) as usize;
            if index >= MAX_LINES {
                break;
            }
            // SAFETY: the caller's array holds `count` empty slots.
            unsafe { out.add(done as usize).write(Some(Modern::command(Some(index)))) };
            self.next.fetch_add(1, Ordering::AcqRel);
            done += 1;
        }
        if !fetched.is_null() {
            // SAFETY: checked for null.
            unsafe { fetched.write(done) };
        }
        if done == count { S_OK } else { S_FALSE }
    }
    fn Skip(&self, count: u32) -> Result<()> {
        self.next.fetch_add(count.min(MAX_LINES as u32), Ordering::AcqRel);
        Ok(())
    }
    fn Reset(&self) -> Result<()> {
        self.next.store(0, Ordering::Release);
        Ok(())
    }
    fn Clone(&self) -> Result<IEnumExplorerCommand> {
        let next = AtomicU32::new(self.next.load(Ordering::Acquire));
        Ok(Lines { next, _alive: Alive::new() }.into())
    }
}

// ------------------------------------------------------------------ COM entry points

#[implement(IClassFactory)]
struct Factory {
    modern: bool,
    _alive: Alive,
}

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, outer: Ref<IUnknown>, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        if !outer.is_null() {
            return Err(CLASS_E_NOAGGREGATION.into());
        }
        let object: IUnknown = if self.modern {
            Modern::command(None).into()
        } else {
            let classic = Classic { selection: Mutex::default(), _alive: Alive::new() };
            IShellExtInit::from(classic).into()
        };
        // SAFETY: COM passes a valid interface id and output pointer.
        unsafe { object.query(iid, out).ok() }
    }
    fn LockServer(&self, lock: BOOL) -> Result<()> {
        if lock.as_bool() {
            LOCKS.fetch_add(1, Ordering::AcqRel);
        } else {
            let _ = LOCKS.try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1));
        }
        Ok(())
    }
}

/// # Safety
/// Called by COM with valid pointers.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    if clsid.is_null() || iid.is_null() || out.is_null() {
        return E_POINTER;
    }
    // SAFETY: checked for null above.
    unsafe {
        *out = std::ptr::null_mut();
        let modern = match *clsid {
            CLASSIC_CLSID => false,
            MODERN_CLSID => true,
            _ => return CLASS_E_CLASSNOTAVAILABLE,
        };
        let factory: IClassFactory = Factory { modern, _alive: Alive::new() }.into();
        factory.query(iid, out)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if LIVE.load(Ordering::Acquire) == 0 && LOCKS.load(Ordering::Acquire) == 0 { S_OK } else { S_FALSE }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(paths: &[&str], drag: bool) -> Vec<String> {
        let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
        menu_items(Language::En, &paths, drag).into_iter().map(|i| i.label).collect()
    }

    #[test]
    fn drag_menu_of_a_file() {
        assert_eq!(labels(&[r"C:\x\MetFlix.exe"], true), ["Add to archive...", "Add to \"MetFlix.zip\""]);
    }

    #[test]
    fn right_click_menu_of_a_file() {
        assert_eq!(
            labels(&[r"C:\x\MetFlix.exe"], false),
            [
                "Add to archive...",
                "Add to \"MetFlix.zip\"",
                "Compress to \"MetFlix.zip\" and email",
                "Compress and email..."
            ]
        );
    }

    #[test]
    fn an_archive_also_has_extract_lines() {
        let lines = labels(&[r"C:\x\photos.rar"], false);
        // The test is off at first.
        assert_eq!(lines.len(), MAX_LINES - 1);
        assert!(lines.contains(&"Extract to \"photos\\\"".to_owned()));
    }

    #[test]
    fn the_lines_stand_alone_or_in_a_menu_of_their_own() {
        let items = menu_items(Language::En, &[PathBuf::from(r"C:\x\a & b.rar")], false);
        // SAFETY: the menus are made here and taken away at the end, the inner one with the outer.
        unsafe {
            let own = CreatePopupMenu().unwrap();
            assert_eq!(insert(own, 0, 100, &items, HBITMAP::default(), true).0, items.len() as i32);
            assert_eq!(GetMenuItemCount(Some(own)), items.len() as i32);
            assert_eq!(GetMenuItemID(own, 2), 102);
            let mut text = [0u16; 80];
            let len = GetMenuStringW(own, 3, Some(&mut text), MF_BYPOSITION);
            assert_eq!(String::from_utf16_lossy(&text[..len as usize]), "Extract to \"a && b\\\"");
            let grouped = CreatePopupMenu().unwrap();
            assert_eq!(insert(grouped, 0, 100, &items, HBITMAP::default(), false).0, items.len() as i32);
            assert_eq!(GetMenuItemCount(Some(grouped)), 1);
            assert_eq!(GetMenuItemCount(Some(GetSubMenu(grouped, 0))), items.len() as i32);
            DestroyMenu(own).unwrap();
            DestroyMenu(grouped).unwrap();
        }
    }

    /// Builds the menu through COM, as Explorer does.
    #[test]
    fn classic_menu_is_filled_through_com() {
        let file = std::env::temp_dir().join("flixrar-menu-test.txt");
        std::fs::write(&file, "x").unwrap();
        // SAFETY: COM is started on this thread, and every object is dropped before the end.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            {
                let mut factory: Option<IClassFactory> = None;
                DllGetClassObject(&CLASSIC_CLSID, &IClassFactory::IID, (&raw mut factory).cast())
                    .ok()
                    .unwrap();
                let init: IShellExtInit = factory.unwrap().CreateInstance(None).unwrap();
                let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(wide(file.as_os_str()).as_ptr()), None).unwrap();
                let data: IDataObject = item.BindToHandler(None, &BHID_DataObject).unwrap();
                init.Initialize(None, &data, None).unwrap();
                let menu: IContextMenu = init.cast().unwrap();
                let popup = CreatePopupMenu().unwrap();
                let used = menu.QueryContextMenu(popup, 0, 100, 200, 0);
                // Explorer's Windows 11 package may already own the right-click menu.
                if reg_string("ModernMenu").as_deref() != Some("1") {
                    assert_eq!(used.0, 4);
                    assert_eq!(GetMenuItemCount(Some(GetSubMenu(popup, 0))), 4);
                }
                DestroyMenu(popup).unwrap();
            }
            CoUninitialize();
        }
        let _ = std::fs::remove_file(file);
    }
}
