//! Names offered for new archives, shared by the app and the Explorer menus.

use std::path::{Path, PathBuf};

/// The file or folder name for one item, else the name of the folder that holds them.
pub fn new_archive_stem(inputs: &[PathBuf]) -> String {
    let stem = match inputs {
        [one] if one.is_dir() => one.file_name(),
        [one] => one.file_stem(),
        [first, ..] => first.parent().and_then(Path::file_name),
        [] => None,
    };
    stem.map_or_else(|| "Archive".to_owned(), |s| s.to_string_lossy().into_owned())
}
