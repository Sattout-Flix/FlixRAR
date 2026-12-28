//! What an archive says about itself, beside the files it holds.
use std::path::Path;

use zip::ZipArchive;

use crate::formats::rar_fmt;
use crate::volume::{MultiVolumeReader, resolve_volume_set};
use crate::{ArchiveFormat, FlixRarError, detect_format};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArchiveDetails {
    pub comment: String,
    /// The files are packed as one: smaller, but one of them needs those before it.
    pub solid: bool,
    /// A .rar carries what it can be repaired with.
    pub recovery: bool,
    /// A .rar that no program changes any more.
    pub locked: bool,
}

pub fn archive_details(path: &Path) -> Result<ArchiveDetails, FlixRarError> {
    match detect_format(path)? {
        ArchiveFormat::Rar => rar_fmt::details(path),
        ArchiveFormat::Zip => {
            let zip = ZipArchive::new(MultiVolumeReader::open(&resolve_volume_set(path)?)?)?;
            Ok(ArchiveDetails { comment: text_of(zip.comment()), ..Default::default() })
        }
        _ => Ok(ArchiveDetails::default()),
    }
}

/// The text of a comment or a file. Old programs wrote it in the letters of their computer.
pub fn text_of(raw: &[u8]) -> String {
    let marked = std::str::from_utf8(raw).is_ok();
    let text = crate::formats::cab_fmt::decode_names(vec![(raw.to_vec(), marked)]).pop().unwrap_or_default();
    text.trim_end_matches('\0').replace("\r\n", "\n")
}
