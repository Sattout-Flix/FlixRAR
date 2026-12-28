pub mod change;
pub mod detect;
pub mod details;
pub mod formats;
pub mod model;
pub mod naming;
pub mod ops;
pub mod preview;
pub mod progress;
pub mod security;
pub mod volume;
pub(crate) mod unpack;
mod zip_split;
mod zone_mark;

use thiserror::Error;

pub use change::{Changes, can_change, change_archive, convert_archive};
pub use details::{ArchiveDetails, archive_details, text_of};
pub use detect::{archive_folder_stem, detect_by_extension, detect_format};
pub use naming::new_archive_stem;
pub use model::{
    ArchiveEntry, ArchiveFormat, ArchiveListing, CompressionLevel, CreateOptions, ExtractOptions,
    ExtractTarget, NameEncoding, OperationSummary, PreviewContent, TestSummary,
};
pub use ops::{
    add_entries_to_archive, create_archive, extract_archive, extract_keep_both, list_archive, list_archive_with,
    preview_entry, preview_entry_with, resolve_extract_destination, save_with_utf8_names,
    test_archive, zip_bomb_ratio,
};
pub use progress::{CancelToken, ProgressEvent, ProgressTracker};
pub use security::{
    has_hidden_direction, normalize_archive_entry_path, sanitize_extract_path, visible_name,
};
pub use volume::{
    MIN_VOLUME_SIZE, MultiVolumeReader, MultiVolumeWriter, VolumeKind, VolumeSet,
    format_volume_size, parse_volume_size, resolve_volume_set, strip_split_output_suffix,
    strip_volume_suffix,
};

static THREADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How many threads work at once from now on, where the caller names no number; 0 for as many as
/// the computer runs.
pub fn limit_threads(most: usize) {
    THREADS.store(most, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn threads() -> usize {
    match THREADS.load(std::sync::atomic::Ordering::Relaxed) {
        0 => std::thread::available_parallelism().map_or(1, |n| n.get()),
        most => most,
    }
}

#[derive(Debug, Error)]
pub enum FlixRarError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("7z archive error: {0}")]
    SevenZ(String),

    #[error("RAR archive error: {0}")]
    Rar(String),

    #[error("unsupported archive format: {0}")]
    UnsupportedFormat(String),

    #[error("unsafe path blocked (Zip-Slip protection) for entry '{entry}': {reason}")]
    UnsafePath { entry: String, reason: String },

    /// A file to compress could not be opened or read.
    #[error("cannot read '{path}': {error}")]
    Unreadable { path: String, error: String },

    #[error("password required to open or extract this archive")]
    PasswordRequired,

    #[error("incorrect password for encrypted archive")]
    InvalidPassword,

    #[error("entry not found inside archive: {0}")]
    EntryNotFound(String),

    #[error("destination file already exists: {0}")]
    AlreadyExists(String),

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("operation cancelled by user")]
    Cancelled,

    #[error("{0}")]
    Other(String),
}
