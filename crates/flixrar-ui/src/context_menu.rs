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

/// Tells the menu which lines it has and how it looks, as the settings say.
pub fn set_look() -> Result<(), String> {
    let p = crate::settings::Prefs::load();
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    shell_registration::set_look(&hkcu, &p.menu_off.join(","), p.menu_flat, p.menu_icons).map_err(|e| format!("registry write error: {e}"))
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

    shell_registration::unregister(&hkcu);
    if !enable {
        return Ok(status());
    }

    let exe_path = std::env::current_exe()
        .map_err(|e| format!("unable to resolve current executable: {e}"))?;
    shell_registration::register(&hkcu, &exe_path, lang.code())?;
    set_look()?;

    Ok(status())
}
