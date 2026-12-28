//! Archives open with FlixRAR on a double press and show its icon.
//!
//! Windows keeps a program that the user has picked for a type, and lets no other program change
//! that. For such types only the user can pick FlixRAR, on the page of [`choose_in_windows`].
use std::path::Path;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};

/// What FlixRAR opens, by the name of each kind.
pub const GROUPS: [(&str, &[&str]); 18] = [
    ("ZIP", &[".zip"]),
    ("RAR", &[".rar", ".r00"]),
    ("7Z", &[".7z"]),
    ("ZIPX", &[".zipx"]),
    ("TAR", &[".tar"]),
    ("GZ", &[".gz", ".tgz"]),
    ("BZ2", &[".bz2", ".tbz2", ".tbz"]),
    ("XZ", &[".xz", ".txz"]),
    ("ZST", &[".zst", ".tzst"]),
    ("LZ", &[".lz", ".tlz"]),
    ("Z", &[".z", ".taz"]),
    ("LZH", &[".lzh", ".lha"]),
    ("ARJ", &[".arj"]),
    ("CAB", &[".cab"]),
    ("UUE", &[".uue", ".uu"]),
    ("001", &[".001", ".z01"]),
    ("ISO", &[".iso"]),
    ("JAR", &[".jar"]),
];

/// The kinds that open with FlixRAR until the user says otherwise. Not .iso, which Windows opens
/// as a drive, and not .jar, which Java runs.
pub fn usual() -> Vec<String> {
    GROUPS.iter().map(|g| g.0).filter(|g| !matches!(*g, "ISO" | "JAR")).map(str::to_owned).collect()
}

/// Windows itself needs these as they are.
const NEVER: [&str; 24] = [
    "exe", "dll", "sys", "com", "scr", "pif", "bat", "cmd", "lnk", "url", "msi", "msix", "appx", "ps1", "vbs", "js", "reg", "cpl", "ico", "txt", "html", "htm", "pdf", "ini",
];

/// The types the user has named beside those above.
pub fn more(text: &str) -> Vec<String> {
    let known = |e: &str| GROUPS.iter().any(|g| g.1.iter().any(|k| &k[1..] == e));
    crate::settings::extensions(text).into_iter().filter(|e| !known(e) && !NEVER.contains(&e.as_str())).map(|e| format!(".{e}")).collect()
}

/// What was named there and cannot be taken.
pub fn refused(text: &str) -> Vec<String> {
    crate::settings::extensions(text).into_iter().filter(|e| NEVER.contains(&e.as_str())).collect()
}

/// The types FlixRAR is offered for, and those of them it opens.
struct Wanted {
    offered: Vec<String>,
    own: Vec<String>,
}

impl Wanted {
    fn of(kinds: &[String], more_types: &str) -> Self {
        let more = more(more_types);
        let exts = |of: &dyn Fn(&str) -> bool| GROUPS.iter().filter(|g| of(g.0)).flat_map(|g| g.1.iter().map(|e| (*e).to_owned())).chain(more.iter().cloned()).collect();
        Self { offered: exts(&|_| true), own: exts(&|g| kinds.iter().any(|k| k == g)) }
    }

    fn set() -> Self {
        let p = crate::settings::Prefs::load();
        Self::of(&p.types, &p.more_types)
    }
}

const APP: &str = r"Software\Classes\Applications\flixrar-desktop.exe";
const CAPABILITIES: &str = r"Software\FlixRAR\Capabilities";
/// What opened a type for this user before.
const BEFORE: &str = r"Software\FlixRAR\Before";

/// The file type of one extension, for example `FlixRAR.zip`.
fn prog_id(ext: &str) -> String {
    format!("FlixRAR{ext}")
}

fn put(root: &RegKey, key: &str, name: &str, value: &str) -> std::io::Result<()> {
    root.create_subkey(key)?.0.set_value(name, &value)
}

/// Every type FlixRAR has been offered for.
fn registered(root: &RegKey) -> Vec<String> {
    root.open_subkey(format!(r"{CAPABILITIES}\FileAssociations")).map(|k| k.enum_values().flatten().map(|v| v.0).collect()).unwrap_or_default()
}

fn take(root: &RegKey, exe: &Path, wanted: &Wanted) -> std::io::Result<()> {
    for ext in registered(root).iter().filter(|e| !wanted.offered.contains(e)) {
        forget(root, ext);
        if let Ok(all) = root.open_subkey_with_flags(format!(r"{CAPABILITIES}\FileAssociations"), KEY_ALL_ACCESS) {
            let _ = all.delete_value(ext);
        }
        if let Ok(all) = root.open_subkey_with_flags(format!(r"{APP}\SupportedTypes"), KEY_ALL_ACCESS) {
            let _ = all.delete_value(ext);
        }
    }
    let exe = exe.to_string_lossy();
    let (icon, open) = (format!("{exe},0"), format!("\"{exe}\" \"%1\""));
    put(root, APP, "FriendlyAppName", "FlixRAR")?;
    put(root, &format!(r"{APP}\DefaultIcon"), "", &icon)?;
    put(root, &format!(r"{APP}\shell\open\command"), "", &open)?;
    for ext in &wanted.offered {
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
    for ext in wanted.offered.iter().filter(|e| !wanted.own.contains(e)) {
        release(root, ext);
    }
    for ext in &wanted.own {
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

/// What opened the type before FlixRAR opens it again. What another program has set since stays.
fn release(root: &RegKey, ext: &str) {
    let Ok(key) = root.open_subkey_with_flags(format!(r"Software\Classes\{ext}"), KEY_ALL_ACCESS) else { return };
    if key.get_value::<String, _>("").is_ok_and(|now| now == prog_id(ext)) {
        let before = root.open_subkey(BEFORE).and_then(|k| k.get_value::<String, _>(ext));
        let _ = match before {
            Ok(before) => key.set_value("", &before),
            Err(_) => key.delete_value(""),
        };
    }
}

/// FlixRAR is not even offered for the type any more.
fn forget(root: &RegKey, ext: &str) {
    release(root, ext);
    let id = prog_id(ext);
    if let Ok(offers) = root.open_subkey_with_flags(format!(r"Software\Classes\{ext}\OpenWithProgids"), KEY_ALL_ACCESS) {
        let _ = offers.delete_value(&id);
    }
    let _ = root.delete_subkey_all(format!(r"Software\Classes\{id}"));
}

/// Takes away all of the above.
fn give_back(root: &RegKey) {
    let built_in = GROUPS.iter().flat_map(|g| g.1.iter().map(|e| (*e).to_owned()));
    for ext in registered(root).into_iter().chain(built_in) {
        forget(root, &ext);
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
    let result = if on { std::env::current_exe().and_then(|exe| take(&user, &exe, &Wanted::set())).map_err(|e| e.to_string()) } else { give_back(&user); Ok(()) };
    use windows_sys::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
    // SAFETY: this event has no data. Explorer reads the types and icons anew.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null()) };
    result
}

pub fn on() -> bool {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(CAPABILITIES).is_ok()
}

/// The types FlixRAR is to open that Windows opens with another program, or asks the user about.
pub fn others() -> Vec<String> {
    Wanted::set().own.into_iter().filter(|ext| opens_with(ext).is_some_and(|id| id != prog_id(ext))).collect()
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
        let exe = Path::new(r"C:\Flix RAR\flixrar-desktop.exe");
        let all = Wanted::of(&usual(), "cbz, .EPUB zip exe");
        // Twice, as an update does.
        for _ in 0..2 {
            take(&root, exe, &all).unwrap();
        }
        assert_eq!((opens(".zip"), opens(".rar"), opens(".iso")), (Some("FlixRAR.zip".into()), Some("FlixRAR.rar".into()), None));
        assert_eq!(opens(r"FlixRAR.zip\DefaultIcon").unwrap(), r"C:\Flix RAR\flixrar-desktop.exe,0");
        assert_eq!(opens(r"FlixRAR.zip\shell\open\command").unwrap(), r#""C:\Flix RAR\flixrar-desktop.exe" "%1""#);

        // The types the user has named, but not one that Windows needs.
        assert_eq!((opens(".cbz"), opens(".epub"), opens(".exe")), (Some("FlixRAR.cbz".into()), Some("FlixRAR.epub".into()), None));
        // Fewer types: what is let go opens as before, and is offered still if it is an archive.
        take(&root, exe, &Wanted::of(&["ZIP".into(), "7Z".into(), "ISO".into()], "epub")).unwrap();
        assert_eq!((opens(".zip"), opens(".rar"), opens(".iso"), opens(".arj")), (Some("FlixRAR.zip".into()), Some("Other.rar".into()), Some("FlixRAR.iso".into()), None));
        assert_eq!((opens(".cbz"), opens("FlixRAR.cbz"), opens(".epub")), (None, None, Some("FlixRAR.epub".into())));
        assert!(opens("FlixRAR.rar").is_some());

        put(&root, r"Software\Classes\.7z", "", "Newer.7z").unwrap();
        give_back(&root);
        assert_eq!((opens(".zip"), opens(".rar"), opens(".7z")), (None, Some("Other.rar".into()), Some("Newer.7z".into())));
        assert_eq!((opens(".epub"), opens("FlixRAR.epub"), opens(".iso")), (None, None, None));
        assert_eq!((opens("FlixRAR.zip"), root.open_subkey(CAPABILITIES).is_ok()), (None, false));
        user.delete_subkey_all(&place).unwrap();
    }
}
