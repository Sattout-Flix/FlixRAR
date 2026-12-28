pub mod cab_fmt;
pub mod iso_fmt;
mod lzw;
pub mod old_fmt;
pub mod rar_fmt;
pub mod sevenz_fmt;
pub mod tar_fmt;
pub mod zip_fmt;
pub(crate) mod zip_names;
pub mod zip_utf8;
pub mod zstd_fmt;

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

use crate::model::{ArchiveEntry, ArchiveFormat, ArchiveListing};
use crate::security::normalize_archive_entry_path;
use crate::volume::VolumeSet;
use crate::FlixRarError;

/// Source item collected from disk for archiving.
#[derive(Debug, Clone)]
pub struct InputItem {
    pub disk_path: PathBuf,
    pub archive_path: String,
    pub is_dir: bool,
    pub size: u64,
}

/// Recursively scan input paths with `walkdir` into clean relative archive entries.
///
/// An older archive at `output_path` is skipped when it is inside one of the input folders, so it
/// is not packed into the archive that replaces it. A split archive is written to numbered parts
/// and does not replace that file, so the file is kept.
pub fn collect_input_items(
    inputs: &[PathBuf],
    output_path: &Path,
    volume_size: Option<u64>,
) -> Result<(Vec<InputItem>, u64), FlixRarError> {
    if inputs.is_empty() {
        return Err(FlixRarError::InvalidInput(
            "at least one input file or folder is required".to_owned(),
        ));
    }

    let old_archive = match volume_size {
        Some(_) => None,
        None => fs::canonicalize(output_path).ok(),
    };
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    let mut total_bytes = 0u64;

    for raw_input in inputs {
        if !raw_input.exists() {
            return Err(FlixRarError::InvalidInput(format!(
                "input path does not exist: {}",
                raw_input.display()
            )));
        }

        let base_parent = raw_input.parent().unwrap_or_else(|| Path::new(""));
        if raw_input.is_file() {
            let file_name = raw_input
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or_else(|| FlixRarError::InvalidInput("invalid input filename".to_owned()))?;
            let archive_path = normalize_archive_entry_path(file_name)?;
            if seen.insert(archive_path.clone()) {
                let size = fs::metadata(raw_input)?.len();
                total_bytes = total_bytes.saturating_add(size);
                items.push(InputItem {
                    disk_path: raw_input.clone(),
                    archive_path,
                    is_dir: false,
                    size,
                });
            }
            continue;
        }

        // Directory: walk recursively including the root folder name.
        for entry_res in WalkDir::new(raw_input).follow_links(false) {
            let entry = entry_res.map_err(|e| FlixRarError::Io(e.into()))?;
            // The name is compared first because resolving the path of every file is slow.
            if let Some(old) = &old_archive
                && old.file_name() == Some(entry.file_name())
                && entry.file_type().is_file()
                && fs::canonicalize(entry.path()).is_ok_and(|p| p == *old)
            {
                continue;
            }
            let rel = entry
                .path()
                .strip_prefix(base_parent)
                .unwrap_or(entry.path());
            let rel_str = rel.to_string_lossy().replace('\\', "/");
            let archive_path = normalize_archive_entry_path(&rel_str)?;
            if archive_path.is_empty() {
                continue;
            }
            if !seen.insert(archive_path.clone()) {
                continue;
            }
            let is_dir = entry.file_type().is_dir();
            let size = if is_dir {
                0
            } else {
                entry.metadata().map(|m| m.len()).unwrap_or(0)
            };
            total_bytes = total_bytes.saturating_add(size);
            items.push(InputItem {
                disk_path: entry.path().to_path_buf(),
                archive_path,
                is_dir,
                size,
            });
        }
    }

    Ok((items, total_bytes))
}

/// Build an `ArchiveEntry` cleanly from normalized metadata.
pub fn make_entry(
    raw_path: &str,
    is_dir: bool,
    size: u64,
    compressed_size: Option<u64>,
    modified: Option<String>,
    encrypted: bool,
    method: Option<String>,
    crc32: Option<u32>,
) -> Result<ArchiveEntry, FlixRarError> {
    let norm = normalize_archive_entry_path(raw_path)?;
    let (parent, name) = split_parent_name(&norm);
    let ratio = match (is_dir, size, compressed_size) {
        (false, s, Some(c)) if s > 0 => {
            let pct = (1.0 - (c as f64 / s as f64)) * 100.0;
            Some((pct * 10.0).round() / 10.0)
        }
        (false, 0, Some(0)) => Some(0.0),
        _ => None,
    };

    Ok(ArchiveEntry {
        path: norm,
        name,
        parent,
        is_dir,
        size,
        compressed_size,
        ratio,
        modified,
        encrypted,
        method,
        crc32,
    })
}

/// Names the file that could not be read: "access denied" alone does not help.
pub(crate) fn unreadable(path: &Path, error: std::io::Error) -> FlixRarError {
    FlixRarError::Unreadable { path: path.display().to_string(), error: error.to_string() }
}

pub fn split_parent_name(path: &str) -> (String, String) {
    match path.rsplit_once('/') {
        Some((parent, name)) => (parent.to_owned(), name.to_owned()),
        None => (String::new(), path.to_owned()),
    }
}

pub fn build_listing(
    archive_path: &Path,
    format: ArchiveFormat,
    entries: Vec<ArchiveEntry>,
) -> Result<ArchiveListing, FlixRarError> {
    let vol_set = crate::volume::resolve_volume_set(archive_path)?;
    build_listing_from_volumes(&vol_set, format, entries)
}

pub fn build_listing_from_volumes(
    vol_set: &VolumeSet,
    format: ArchiveFormat,
    entries: Vec<ArchiveEntry>,
) -> Result<ArchiveListing, FlixRarError> {
    let archive_size = vol_set.total_size;
    let volume_count = vol_set.volume_count();
    let mut total_uncompressed = 0u64;
    let mut total_compressed = 0u64;
    let mut folder_count = 0usize;
    // Many archives name only the files: a folder is counted when anything is in it, too.
    let mut folders = std::collections::HashSet::new();
    let mut has_encrypted_entries = false;

    for e in &entries {
        let path = e.path.trim_end_matches('/');
        let mut up = if e.is_dir { Some(path) } else { path.rsplit_once('/').map(|p| p.0) };
        while let Some(dir) = up.filter(|d| !d.is_empty() && folders.insert(*d)) {
            up = dir.rsplit_once('/').map(|p| p.0);
        }
        if e.is_dir {
            folder_count += 1;
        } else {
            total_uncompressed = total_uncompressed.saturating_add(e.size);
            total_compressed = total_compressed.saturating_add(e.compressed_size.unwrap_or(0));
        }
        if e.encrypted {
            has_encrypted_entries = true;
        }
    }

    if total_compressed == 0 && !entries.is_empty() {
        total_compressed = archive_size;
    }

    let entry_count = entries.len().saturating_sub(folder_count);
    let folder_count = folders.len();
    let format_label = if volume_count > 1 {
        format!("{} • {} vol", format.label(), volume_count)
    } else {
        format.label().to_owned()
    };

    Ok(ArchiveListing {
        archive_path: vol_set.first_volume.clone(),
        format,
        format_label,
        archive_size,
        volume_count,
        total_uncompressed,
        total_compressed,
        entry_count,
        folder_count,
        has_encrypted_entries,
        name_encoding: None,
        entries,
    })
}

/// Stands before a file type among the chosen paths: files of that type are left out.
/// No path has it, as Windows forbids it in names.
const LEFT_OUT: char = '\0';

/// To be added to the chosen paths, so that files of this type ("exe") are not extracted.
pub fn leave_out(extension: &str) -> String {
    format!("{LEFT_OUT}{extension}")
}

/// Check if an entry path matches any selected entry or folder prefix, and is of no type that
/// is left out.
pub fn matches_selection(entry_path: &str, selected: &[String]) -> bool {
    let (mut any, mut hit) = (false, false);
    for sel in selected {
        if let Some(extension) = sel.strip_prefix(LEFT_OUT) {
            // Windows drops dots and spaces at the end: "a.exe." becomes a program, too.
            let name = entry_path.trim_end_matches(['.', ' ']);
            if name.rsplit_once('.').is_some_and(|(_, e)| e.eq_ignore_ascii_case(extension)) {
                return false;
            }
        } else {
            any = true;
            let sel = sel.trim_end_matches('/');
            hit = hit || entry_path.strip_prefix(sel).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        }
    }
    hit || !any
}

pub fn format_unix_timestamp(secs: u64) -> Option<String> {
    chrono::DateTime::from_timestamp(secs as i64, 0)
        .map(|dt| dt.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M:%S").to_string())
}
