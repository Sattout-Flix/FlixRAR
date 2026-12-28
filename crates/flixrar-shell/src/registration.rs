//! Registry entries that load the menu DLL for the signed-in user. No admin rights needed.

use std::path::Path;
use winreg::RegKey;

const CLSID: &str = "{6F1B7A52-3C4D-4E8F-9A21-5B7C0D9E4F11}";

const HANDLERS: [&str; 4] = [
    // Right-click on a file and on a folder.
    r"Software\Classes\*\shellex\ContextMenuHandlers\FlixRAR",
    r"Software\Classes\Directory\shellex\ContextMenuHandlers\FlixRAR",
    // Dragging with the right button to a folder or a drive.
    r"Software\Classes\Directory\shellex\DragDropHandlers\FlixRAR",
    r"Software\Classes\Drive\shellex\DragDropHandlers\FlixRAR",
];

fn class_key() -> String {
    format!(r"Software\Classes\CLSID\{CLSID}")
}

pub fn is_registered(hkcu: &RegKey) -> bool {
    hkcu.open_subkey(HANDLERS[0]).is_ok()
}

/// `exe` is the desktop program; the DLL sits next to it.
pub fn register(hkcu: &RegKey, exe: &Path, language: &str) -> Result<(), String> {
    let dll = exe.with_file_name("flixrar_shell.dll");
    if !dll.is_file() {
        return Err(format!("missing file: {}", dll.display()));
    }
    let err = |e: std::io::Error| format!("registry write error: {e}");
    let (server, _) = hkcu.create_subkey(format!(r"{}\InprocServer32", class_key())).map_err(err)?;
    server.set_value("", &dll.to_string_lossy().as_ref()).map_err(err)?;
    server.set_value("ThreadingModel", &"Apartment").map_err(err)?;
    for key in HANDLERS {
        let (handler, _) = hkcu.create_subkey(key).map_err(err)?;
        handler.set_value("", &CLSID).map_err(err)?;
    }
    let (settings, _) = hkcu.create_subkey(r"Software\FlixRAR").map_err(err)?;
    settings.set_value("MenuLanguage", &language).map_err(err)
}

/// How the menu looks: the verbs that are left out, whether its lines stand in Explorer's own menu,
/// and whether they have icons.
pub fn set_look(hkcu: &RegKey, off: &str, flat: bool, icons: bool) -> std::io::Result<()> {
    let (settings, _) = hkcu.create_subkey(r"Software\FlixRAR")?;
    settings.set_value("MenuOff", &off)?;
    settings.set_value("MenuFlat", &if flat { "1" } else { "0" })?;
    settings.set_value("MenuIcons", &if icons { "1" } else { "0" })
}

pub fn unregister(hkcu: &RegKey) {
    for key in HANDLERS {
        let _ = hkcu.delete_subkey_all(key);
    }
    let _ = hkcu.delete_subkey_all(class_key());
}
