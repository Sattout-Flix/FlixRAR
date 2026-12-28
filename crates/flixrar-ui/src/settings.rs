//! `native_settings.json`, the same file the other window of FlixRAR writes.
use flixrar_core::{ArchiveFormat, CompressionLevel};
use serde_json::Value;
use std::path::PathBuf;

fn file() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|b| PathBuf::from(b).join("FlixRAR").join("native_settings.json"))
}

/// What the user has set, with what it is before that.
#[derive(Clone)]
pub struct Prefs {
    /// The window begins where it was closed.
    pub last_folder: bool,
    pub recent_on: bool,
    /// The archives opened last, the newest first.
    pub recent: Vec<String>,
    /// The folder is shown when an extraction is done.
    pub open_after: bool,
    /// Where the dialog for extracting begins; empty for where it was last.
    pub extract_dir: String,
    /// File types that are not extracted.
    pub block_on: bool,
    pub block: String,
    pub format: ArchiveFormat,
    pub level: CompressionLevel,
    /// 0 for all that the computer has.
    pub threads: usize,
    /// Other programs go first.
    pub calm: bool,
    pub save_dir: String,
    /// The lines the right-click menu does not have.
    pub menu_off: Vec<String>,
    pub menu_flat: bool,
    pub menu_icons: bool,
    /// The groups of file types that open with FlixRAR, and more types the user has named.
    pub types: Vec<String>,
    pub more_types: String,
}

/// What can harm a computer as soon as it is opened.
const RISKY: &str = "exe com scr pif bat cmd lnk vbs js jse wsf hta msi ps1";

pub const FORMATS: [ArchiveFormat; 6] = [ArchiveFormat::Zip, ArchiveFormat::SevenZ, ArchiveFormat::Rar, ArchiveFormat::TarGz, ArchiveFormat::Tar, ArchiveFormat::TarZst];
pub const LEVELS: [(CompressionLevel, &str); 4] = [(CompressionLevel::Store, "Store"), (CompressionLevel::Fast, "Fast"), (CompressionLevel::Normal, "Normal"), (CompressionLevel::Maximum, "Max")];

impl Prefs {
    pub fn load() -> Self {
        Self::of(&load())
    }

    fn of(all: &serde_json::Map<String, Value>) -> Self {
        let on = |key: &str, first: bool| all.get(key).and_then(Value::as_bool).unwrap_or(first);
        let text = |key: &str, first: &str| all.get(key).and_then(Value::as_str).unwrap_or(first).to_owned();
        let list = |key: &str| all.get(key).and_then(Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect::<Vec<_>>());
        Self {
            last_folder: on("last_folder", false),
            recent_on: on("recent_on", true),
            recent: list("recent").unwrap_or_default(),
            open_after: on("open_after", false),
            extract_dir: text("extract_dir", ""),
            block_on: on("block_on", false),
            block: text("block", RISKY),
            format: FORMATS.into_iter().find(|f| f.label() == text("format", "ZIP")).unwrap_or(ArchiveFormat::Zip),
            level: LEVELS.iter().find(|l| l.1 == text("level", "Normal")).map_or(CompressionLevel::Normal, |l| l.0),
            threads: all.get("threads").and_then(Value::as_u64).map_or(0, |n| n.min(64) as usize),
            calm: on("calm", false),
            save_dir: text("save_dir", ""),
            menu_off: list("menu_off").unwrap_or_else(|| vec!["test".to_owned()]),
            menu_flat: on("menu_flat", false),
            menu_icons: on("menu_icons", true),
            types: list("types").unwrap_or_else(crate::file_types::usual),
            more_types: text("more_types", ""),
        }
    }

    /// The types that are not extracted, when that is on.
    pub fn blocked(&self) -> Vec<String> {
        if self.block_on { extensions(&self.block) } else { Vec::new() }
    }
}

/// "*.exe, .Com bat" as the types it names.
pub fn extensions(text: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || ",;،؛|".contains(c)) {
        let word = word.trim_start_matches(['*', '.']).to_lowercase();
        if (1..=12).contains(&word.len()) && word.bytes().all(|b| b.is_ascii_alphanumeric()) && !all.contains(&word) {
            all.push(word);
        }
    }
    all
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_never_set_is_as_it_was_before() {
        let p = Prefs::of(&serde_json::Map::new());
        assert!(!p.last_folder && !p.block_on && !p.calm && !p.menu_flat && p.menu_icons && p.blocked().is_empty());
        assert_eq!((p.format, p.level, p.threads), (ArchiveFormat::Zip, CompressionLevel::Normal, 0));
        assert_eq!(p.menu_off, ["test"]);
        let all = serde_json::json!({"block_on": true, "block": "*.EXE;.bat، com  exe ../x", "format": "7Z", "level": "Max", "threads": 4, "menu_off": []});
        let p = Prefs::of(all.as_object().unwrap());
        assert_eq!(p.blocked(), ["exe", "bat", "com"]);
        assert_eq!((p.format, p.level, p.threads), (ArchiveFormat::SevenZ, CompressionLevel::Maximum, 4));
        assert!(p.menu_off.is_empty());
    }
}
