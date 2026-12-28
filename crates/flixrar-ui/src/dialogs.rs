use crate::i18n::{Language, tr_os as tr};
use std::path::{Path, PathBuf};

pub fn open_archive_dialog(lang: Language) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(tr(lang, "Open Archive — FlixRAR"))
        .add_filter(
            tr(lang, "Archives"),
            &["zip", "rar", "7z", "zipx", "tar", "gz", "tgz", "zst", "tzst", "xz", "txz", "bz2", "tbz2", "tbz", "lz", "tlz", "z", "taz", "lzh", "lha", "arj", "cab", "uue", "uu", "jar", "iso", "001", "r00", "z01"],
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

/// `dir` is where the dialog opens, when it is there.
pub fn pick_folder_dialog(lang: Language, title_key: &str, dir: Option<&Path>) -> Option<PathBuf> {
    let mut dialog = rfd::FileDialog::new().set_title(tr(lang, title_key));
    if let Some(dir) = dir.filter(|d| d.is_dir()) {
        dialog = dialog.set_directory(dir);
    }
    dialog.pick_folder()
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

/// The text of a comment.
pub fn pick_text_dialog(lang: Language) -> Option<PathBuf> {
    rfd::FileDialog::new().set_title(tr(lang, "Open")).add_filter("TXT", &["txt", "nfo", "diz", "md"]).add_filter(tr(lang, "All files"), &["*"]).pick_file()
}

pub fn pick_rar_exe_dialog(lang: Language) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_title(tr(lang, "Select WinRAR Rar.exe"))
        .pick_file()
}
