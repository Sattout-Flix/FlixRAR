use crate::i18n::Language;
use serde::Serialize;

#[path = "../../flixrar-shell/src/registration.rs"]
mod shell_registration;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContextMenuStatus {
    pub supported: bool,
    pub enabled: bool,
    pub executable: Option<String>,
}

/// Types the app offers to open. It never takes over a default on its own.
const ARCHIVE_EXTS: [&str; 18] = [
    ".zip", ".rar", ".7z", ".tar", ".gz", ".tgz", ".zst", ".tzst", ".xz", ".txz", ".bz2", ".tbz2", ".tbz", ".cab", ".iso", ".001", ".r00", ".z01",
];

/// Per-user file type of one extension, for example `FlixRAR.zip`. Windows
/// needs it to list the app under Settings > Default apps.
fn prog_id(ext: &str) -> String {
    format!("FlixRAR{ext}")
}

/// Removes every key this module can write.
fn remove_all(hkcu: &winreg::RegKey) {
    shell_registration::unregister(hkcu);
    let _ = hkcu.delete_subkey_all(r"Software\Classes\Applications\flixrar-desktop.exe");
    // Only this app's value is removed from OpenWithProgids, other programs keep theirs.
    for ext in ARCHIVE_EXTS {
        let _ = hkcu.delete_subkey_all(format!(r"Software\Classes\{}", prog_id(ext)));
        if let Ok(owp) = hkcu.open_subkey_with_flags(
            format!(r"Software\Classes\{ext}\OpenWithProgids"),
            winreg::enums::KEY_ALL_ACCESS,
        ) {
            let _ = owp.delete_value(prog_id(ext));
        }
    }
    let _ = hkcu.delete_subkey_all(r"Software\FlixRAR\Capabilities");
    if let Ok(reg) = hkcu.open_subkey_with_flags(
        r"Software\RegisteredApplications",
        winreg::enums::KEY_ALL_ACCESS,
    ) {
        let _ = reg.delete_value("FlixRAR");
    }
}

pub fn status() -> ContextMenuStatus {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let enabled = shell_registration::is_registered(&hkcu);
    let executable = std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().into_owned());

    ContextMenuStatus {
        supported: true,
        enabled,
        executable,
    }
}

/// Turns the Explorer menus on or off and stores the language they use.
pub fn set_enabled(
    enable: bool,
    lang: Language,
    _rar_exe: Option<&str>,
) -> Result<ContextMenuStatus, String> {
    use winreg::RegKey;
    use winreg::enums::HKEY_CURRENT_USER;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    remove_all(&hkcu);
    if !enable {
        return Ok(status());
    }

    let exe_path = std::env::current_exe()
        .map_err(|e| format!("unable to resolve current executable: {e}"))?;
    shell_registration::register(&hkcu, &exe_path, lang.code())?;
    let exe_str = exe_path.to_string_lossy().into_owned();
    let icon_val = format!("{exe_str},0");

    // Register in the Windows "Open with..." menu for supported archive extensions.
    let (app_key, _) = hkcu
        .create_subkey(r"Software\Classes\Applications\flixrar-desktop.exe")
        .map_err(|e| e.to_string())?;
    app_key
        .set_value("FriendlyAppName", &"FlixRAR")
        .map_err(|e| e.to_string())?;
    let (app_icon, _) = hkcu
        .create_subkey(r"Software\Classes\Applications\flixrar-desktop.exe\DefaultIcon")
        .map_err(|e| e.to_string())?;
    app_icon.set_value("", &icon_val).map_err(|e| e.to_string())?;
    let (app_cmd, _) = hkcu
        .create_subkey(r"Software\Classes\Applications\flixrar-desktop.exe\shell\open\command")
        .map_err(|e| e.to_string())?;
    app_cmd
        .set_value("", &format!("\"{exe_str}\" \"%1\""))
        .map_err(|e| e.to_string())?;
    let (supported, _) = hkcu
        .create_subkey(r"Software\Classes\Applications\flixrar-desktop.exe\SupportedTypes")
        .map_err(|e| e.to_string())?;
    for ext in ARCHIVE_EXTS {
        supported.set_value(ext, &"").map_err(|e| e.to_string())?;
    }

    // One file type per extension. Windows Settings > Default apps needs it, and
    // it gives the file the FlixRAR icon after the user picks the app.
    for ext in ARCHIVE_EXTS {
        let pid = prog_id(ext);
        let base = format!(r"Software\Classes\{pid}");
        let (type_key, _) = hkcu.create_subkey(&base).map_err(|e| e.to_string())?;
        type_key
            .set_value("", &format!("{pid} archive"))
            .map_err(|e| e.to_string())?;
        let (type_icon, _) = hkcu
            .create_subkey(format!(r"{base}\DefaultIcon"))
            .map_err(|e| e.to_string())?;
        type_icon.set_value("", &icon_val).map_err(|e| e.to_string())?;
        let (type_cmd, _) = hkcu
            .create_subkey(format!(r"{base}\shell\open\command"))
            .map_err(|e| e.to_string())?;
        type_cmd
            .set_value("", &format!("\"{exe_str}\" \"%1\""))
            .map_err(|e| e.to_string())?;
        // Offer FlixRAR in "Open with" without taking the current default.
        let (offer, _) = hkcu
            .create_subkey(format!(r"Software\Classes\{ext}\OpenWithProgids"))
            .map_err(|e| e.to_string())?;
        offer.set_value(&pid, &"").map_err(|e| e.to_string())?;
    }

    // These two keys make the app appear in Settings > Default apps.
    let (registered, _) = hkcu
        .create_subkey(r"Software\RegisteredApplications")
        .map_err(|e| e.to_string())?;
    registered
        .set_value("FlixRAR", &r"Software\FlixRAR\Capabilities")
        .map_err(|e| e.to_string())?;
    let (caps, _) = hkcu
        .create_subkey(r"Software\FlixRAR\Capabilities")
        .map_err(|e| e.to_string())?;
    caps.set_value("ApplicationName", &"FlixRAR")
        .map_err(|e| e.to_string())?;
    caps.set_value("ApplicationDescription", &"FlixRAR archive manager")
        .map_err(|e| e.to_string())?;
    let (file_types, _) = hkcu
        .create_subkey(r"Software\FlixRAR\Capabilities\FileAssociations")
        .map_err(|e| e.to_string())?;
    for ext in ARCHIVE_EXTS {
        file_types
            .set_value(ext, &prog_id(ext))
            .map_err(|e| e.to_string())?;
    }

    Ok(status())
}
