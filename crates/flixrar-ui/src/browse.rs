//! The folders of the computer, for finding archives and files to compress.
use crate::i18n::Language;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetLogicalDrives, GetVolumeInformationW};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    File,
    Folder,
    Archive,
    Drive,
}

#[derive(Clone)]
pub struct Item {
    pub name: String,
    pub path: PathBuf,
    pub kind: Kind,
    pub size: u64,
    /// Of a drive.
    pub free: u64,
    pub date: String,
}

/// Windows's date, in this place's time: 2026-12-28 17:05.
pub fn local_date(filetime: u64) -> String {
    let ft = FILETIME { dwLowDateTime: filetime as u32, dwHighDateTime: (filetime >> 32) as u32 };
    let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
    let mut t = utc;
    // SAFETY: all three outlive the calls.
    let ok = unsafe { FileTimeToSystemTime(&ft, &mut utc) != 0 && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut t) != 0 };
    if !ok || filetime == 0 {
        return String::new();
    }
    format!("{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)
}

/// Whether FlixRAR opens it, by its name.
pub fn is_archive(path: &Path) -> bool {
    flixrar_core::detect_by_extension(path).is_ok()
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// All of a drive and what is free of it.
fn room(root: &Path) -> Option<(u64, u64)> {
    let (mut free, mut all) = (0u64, 0u64);
    // SAFETY: the path ends in zero, and the numbers outlive the call.
    let ok = unsafe { GetDiskFreeSpaceExW(wide(root).as_ptr(), &mut free, &mut all, std::ptr::null_mut()) };
    (ok != 0).then_some((all, free))
}

/// What is free for the user on the disk that holds `dir`, which need not be there yet.
pub fn free_space(dir: &Path) -> Option<u64> {
    room(dir.ancestors().find(|p| p.exists())?).map(|r| r.1)
}

fn label(root: &Path) -> String {
    let mut name = [0u16; 64];
    // SAFETY: the buffer has the length that is told.
    let ok = unsafe {
        GetVolumeInformationW(wide(root).as_ptr(), name.as_mut_ptr(), 64, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), 0)
    };
    let end = name.iter().position(|&c| c == 0).unwrap_or(0);
    if ok == 0 { String::new() } else { String::from_utf16_lossy(&name[..end]) }
}

/// Where the user's own folders are: they may have been moved to another drive.
pub fn own_folder(value: &str, usual: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("USERPROFILE")?);
    let set = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders")
        .and_then(|k| k.get_value::<String, _>(value))
        .ok()
        .map(|p| PathBuf::from(p.replace("%USERPROFILE%", &home.to_string_lossy())));
    set.into_iter().chain([home.join(usual)]).find(|p| p.is_dir())
}

/// The computer: the user's folders and the drives.
pub fn home(lang: Language) -> Vec<Item> {
    let ar = lang == Language::Ar;
    let own = [
        ("Desktop", "Desktop", "Desktop", "سطح المكتب"),
        ("{374DE290-123F-4565-9164-39C4925E467B}", "Downloads", "Downloads", "التنزيلات"),
        ("Personal", "Documents", "Documents", "المستندات"),
        ("My Pictures", "Pictures", "Pictures", "الصور"),
    ];
    let mut all: Vec<Item> = own
        .iter()
        .filter_map(|(value, usual, en, arabic)| {
            let path = own_folder(value, usual)?;
            Some(Item { name: if ar { *arabic } else { *en }.to_owned(), path, kind: Kind::Folder, size: 0, free: 0, date: String::new() })
        })
        .collect();
    // SAFETY: takes nothing.
    let drives = unsafe { GetLogicalDrives() };
    for n in (0..26u8).filter(|n| drives >> n & 1 == 1) {
        let letter = (b'A' + n) as char;
        let path = PathBuf::from(format!("{letter}:\\"));
        // A drive without a disc in it has no size.
        let Some((size, free)) = room(&path) else { continue };
        let mut name = label(&path);
        if name.is_empty() {
            name = if ar { "قرص" } else { "Drive" }.to_owned();
        }
        all.push(Item { name: format!("{name} \u{2066}({letter}:)\u{2069}"), path, kind: Kind::Drive, size, free, date: String::new() });
    }
    all
}

/// What a folder holds, without what Windows hides.
pub fn folder(dir: &Path) -> std::io::Result<Vec<Item>> {
    const HIDDEN: u32 = 2 | 4;
    Ok(std::fs::read_dir(dir)?
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            if meta.file_attributes() & HIDDEN != 0 {
                return None;
            }
            let path = e.path();
            // What a link leads to says whether it is a folder.
            let is_dir = if meta.is_symlink() { path.is_dir() } else { meta.is_dir() };
            let kind = match is_dir {
                true => Kind::Folder,
                false if is_archive(&path) => Kind::Archive,
                false => Kind::File,
            };
            Some(Item {
                name: e.file_name().to_string_lossy().into_owned(),
                size: if is_dir { 0 } else { meta.len() },
                free: 0,
                date: local_date(meta.last_write_time()),
                path,
                kind,
            })
        })
        .collect())
}
