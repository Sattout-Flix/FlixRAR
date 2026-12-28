//! `native_settings.json`, the same file the other window of FlixRAR writes.
use serde_json::Value;
use std::path::PathBuf;

fn file() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|b| PathBuf::from(b).join("FlixRAR").join("native_settings.json"))
}

fn load() -> serde_json::Map<String, Value> {
    file()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn get(key: &str) -> Option<Value> {
    load().get(key).cloned()
}

pub fn text(key: &str) -> Option<String> {
    get(key).and_then(|v| v.as_str().map(str::to_owned))
}

pub fn save(key: &str, value: Value) {
    let Some(path) = file() else { return };
    let mut all = load();
    all.insert(key.to_owned(), value);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, Value::Object(all).to_string());
}

/// Whether Windows shows programs dark.
pub fn system_dark() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme"))
        .map(|light| light == 0)
        .unwrap_or(true)
}
