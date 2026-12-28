//! Archives open with FlixRAR on a double press and show its icon.
//!
//! Windows keeps a program that the user has picked for a type, and lets no other program change
//! that. For such types only the user can pick FlixRAR, on the page of [`choose_in_windows`].
use std::path::Path;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};

/// What FlixRAR opens. All but .iso are taken: that one Windows opens as a drive, so there
/// FlixRAR is only offered.
const EXTS: [&str; 18] = [
    ".zip", ".rar", ".7z", ".tar", ".gz", ".tgz", ".zst", ".tzst", ".xz", ".txz", ".bz2", ".tbz2", ".tbz", ".cab", ".001", ".r00", ".z01", ".iso",
];

const APP: &str = r"Software\Classes\Applications\flixrar-desktop.exe";
const CAPABILITIES: &str = r"Software\FlixRAR\Capabilities";
/// What opened a type for this user before.
const BEFORE: &str = r"Software\FlixRAR\Before";

fn taken() -> impl Iterator<Item = &'static str> {
    EXTS.into_iter().filter(|e| *e != ".iso")
}

/// The file type of one extension, for example `FlixRAR.zip`.
fn prog_id(ext: &str) -> String {
    format!("FlixRAR{ext}")
}

fn put(root: &RegKey, key: &str, name: &str, value: &str) -> std::io::Result<()> {
    root.create_subkey(key)?.0.set_value(name, &value)
}

fn take(root: &RegKey, exe: &Path) -> std::io::Result<()> {
    let exe = exe.to_string_lossy();
    let (icon, open) = (format!("{exe},0"), format!("\"{exe}\" \"%1\""));
    put(root, APP, "FriendlyAppName", "FlixRAR")?;
    put(root, &format!(r"{APP}\DefaultIcon"), "", &icon)?;
    put(root, &format!(r"{APP}\shell\open\command"), "", &open)?;
    for ext in EXTS {
        let id = prog_id(ext);
        let base = format!(r"Software\Classes\{id}");
        put(root, &format!(r"{APP}\SupportedTypes"), ext, "")?;
        put(root, &base, "", &format!("FlixRAR {} archive", ext[1..].to_uppercase()))?;
        put(root, &format!(r"{base}\DefaultIcon"), "", &icon)?;
        put(root, &format!(r"{base}\shell\open\command"), "", &open)?;
        put(root, &format!(r"Software\Classes\{ext}\OpenWithProgids"), &id, "")?;
        put(root, &format!(r"{CAPABILITIES}\FileAssociations"), ext, &id)?;
    }
    // With these it is in the list of Settings > Default apps.
    put(root, CAPABILITIES, "ApplicationName", "FlixRAR")?;
    put(root, CAPABILITIES, "ApplicationDescription", "FlixRAR archive manager")?;
    put(root, CAPABILITIES, "ApplicationIcon", &icon)?;
    put(root, r"Software\RegisteredApplications", "FlixRAR", CAPABILITIES)?;
    for ext in taken() {
        let key = root.create_subkey(format!(r"Software\Classes\{ext}"))?.0;
        let now: String = key.get_value("").unwrap_or_default();
        if now != prog_id(ext) {
            if !now.is_empty() {
                put(root, BEFORE, ext, &now)?;
            }
            key.set_value("", &prog_id(ext))?;
        }
    }
    Ok(())
}

/// Takes away all of the above. What another program has set since then stays.
fn give_back(root: &RegKey) {
    for ext in EXTS {
        let id = prog_id(ext);
        if let Ok(key) = root.open_subkey_with_flags(format!(r"Software\Classes\{ext}"), KEY_ALL_ACCESS) {
            if key.get_value::<String, _>("").is_ok_and(|now| now == id) {
                let before = root.open_subkey(BEFORE).and_then(|k| k.get_value::<String, _>(ext));
                let _ = match before {
                    Ok(before) => key.set_value("", &before),
                    Err(_) => key.delete_value(""),
                };
            }
            if let Ok(offers) = key.open_subkey_with_flags("OpenWithProgids", KEY_ALL_ACCESS) {
                let _ = offers.delete_value(&id);
            }
        }
        let _ = root.delete_subkey_all(format!(r"Software\Classes\{id}"));
    }
    for key in [APP, CAPABILITIES, BEFORE] {
        let _ = root.delete_subkey_all(key);
    }
    if let Ok(all) = root.open_subkey_with_flags(r"Software\RegisteredApplications", KEY_ALL_ACCESS) {
        let _ = all.delete_value("FlixRAR");
    }
}

pub fn set(on: bool) -> Result<(), String> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let result = if on { std::env::current_exe().and_then(|exe| take(&user, &exe)).map_err(|e| e.to_string()) } else { give_back(&user); Ok(()) };
    use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    // SAFETY: this event has no data. Explorer reads the types and icons anew.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
    result
}

pub fn on() -> bool {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(CAPABILITIES).is_ok()
}

/// The taken types that Windows opens with another program, or asks the user about, as "ZIP".
pub fn others() -> Vec<String> {
    taken().filter(|ext| opens_with(ext).is_some_and(|id| id != prog_id(ext))).map(|ext| ext[1..].to_uppercase()).collect()
}

fn opens_with(ext: &str) -> Option<String> {
    use windows_sys::Win32::UI::Shell::{ASSOCF_NONE, ASSOCSTR_PROGID, AssocQueryStringW};
    let ext: Vec<u16> = ext.encode_utf16().chain([0]).collect();
    let mut id = [0u16; 260];
    let mut len = id.len() as u32;
    // SAFETY: the extension ends in zero, and `len` is the room in `id`.
    let result = unsafe { AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_PROGID, ext.as_ptr(), std::ptr::null(), id.as_mut_ptr(), &mut len) };
    (result == 0).then(|| String::from_utf16_lossy(&id[..(len as usize).saturating_sub(1).min(id.len())]))
}

/// The page of Windows where the user picks what opens with FlixRAR.
pub fn choose_in_windows() {
    crate::work::shell_open(Path::new("ms-settings:defaultapps?registeredAppUser=FlixRAR"), "open");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_are_taken_and_given_back() {
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let place = format!(r"Software\FlixRAR-test-{}", std::process::id());
        let root = user.create_subkey(&place).unwrap().0;
        put(&root, r"Software\Classes\.rar", "", "Other.rar").unwrap();
        let opens = |ext: &str| root.open_subkey(format!(r"Software\Classes\{ext}")).and_then(|k| k.get_value::<String, _>("")).ok();
        // Twice, as an update does.
        for _ in 0..2 {
            take(&root, Path::new(r"C:\Flix RAR\flixrar-desktop.exe")).unwrap();
        }
        assert_eq!((opens(".zip"), opens(".rar"), opens(".iso")), (Some("FlixRAR.zip".into()), Some("FlixRAR.rar".into()), None));
        assert_eq!(opens(r"FlixRAR.zip\DefaultIcon").unwrap(), r"C:\Flix RAR\flixrar-desktop.exe,0");
        assert_eq!(opens(r"FlixRAR.zip\shell\open\command").unwrap(), r#""C:\Flix RAR\flixrar-desktop.exe" "%1""#);

        put(&root, r"Software\Classes\.7z", "", "Newer.7z").unwrap();
        give_back(&root);
        assert_eq!((opens(".zip"), opens(".rar"), opens(".7z")), (None, Some("Other.rar".into()), Some("Newer.7z".into())));
        assert_eq!((opens("FlixRAR.zip"), root.open_subkey(CAPABILITIES).is_ok()), (None, false));
        user.delete_subkey_all(&place).unwrap();
    }
}
