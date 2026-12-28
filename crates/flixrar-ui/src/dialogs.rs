use crate::i18n::{Language, tr_os as tr};
use std::path::{Path, PathBuf};

pub fn open_archive_dialog(lang: Language) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(tr(lang, "Open Archive — FlixRAR"))
        .add_filter(
            tr(lang, "Archives"),
            &["zip", "rar", "7z", "tar", "gz", "tgz", "zst", "tzst", "xz", "txz", "bz2", "tbz2", "tbz", "cab", "iso", "001", "r00", "z01"],
        )
        .add_filter(tr(lang, "All files"), &["*"])
        .pick_file()
}

pub fn pick_files_dialog(lang: Language) -> Vec<PathBuf> {
    rfd::FileDialog::new()
        .set_title(tr(lang, "Select Files to Compress"))
        .pick_files()
        .unwrap_or_default()
}

pub fn pick_folder_dialog(lang: Language, title_key: &str) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(tr(lang, title_key))
        .pick_folder()
}

/// `dir` is where the dialog opens; without it the system picks the folder.
pub fn save_archive_dialog(
    lang: Language,
    dir: Option<&Path>,
    default_name: &str,
    ext: &str,
) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new()
        .set_title(tr(lang, "Save Archive — FlixRAR"))
        .set_file_name(default_name)
        .add_filter(tr(lang, "Archive"), &[ext]);
    if let Some(dir) = dir {
        dialog = dialog.set_directory(dir);
    }
    dialog.save_file()
}

pub fn pick_rar_exe_dialog(lang: Language) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(tr(lang, "Select WinRAR Rar.exe"))
        .pick_file()
}
