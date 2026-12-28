use bzip2::read::MultiBzDecoder;
use flate2::Compression;
use flate2::read::MultiGzDecoder;
use flate2::write::GzEncoder;
use lzma_rust2::{LzipReader, XzReader};
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use tar::{Archive, Builder, EntryType};

use crate::formats::lzw::Unlzw;
use crate::formats::{
    build_listing_from_volumes, collect_input_items, format_unix_timestamp, make_entry,
    matches_selection, unreadable,
};
use crate::model::{
    ArchiveEntry, ArchiveFormat, ArchiveListing, CompressionLevel, OperationSummary, PreviewContent,
    TestSummary,
};
use crate::preview::{build_preview, max_preview_bytes_for_entry};
use crate::progress::{CancelReader, CancelToken, ProgressTracker, TrackedReader};
use crate::security::normalize_archive_entry_path;
use crate::unpack::{OutFile, Unpacker, time_of_unix};
use crate::volume::{ArchiveSink, MultiVolumeReader, VolumeSet, resolve_volume_set};
use crate::zone_mark::ZoneMark;
use crate::FlixRarError;

/// The most memory the XZ decoder may use. The header names the size of the dictionary, up to
/// 4 GiB, so a tiny file could ask for all of that. `xz -9` needs 64 MiB; this allows a
/// dictionary of 512 MiB and the buffers of the decoder.
const XZ_MEMORY_LIMIT_KB: u32 = 513 * 1024;

/// The name of the compression, for the formats that hold a single file and no tar.
fn single_file_method(format: ArchiveFormat) -> Option<&'static str> {
    match format {
        ArchiveFormat::Gz => Some("GZip"),
        ArchiveFormat::Xz => Some("XZ"),
        ArchiveFormat::Bz2 => Some("BZip2"),
        ArchiveFormat::Zst => Some("Zstandard"),
        ArchiveFormat::Lz => Some("LZip"),
        ArchiveFormat::Z => Some("LZW"),
        _ => None,
    }
}

/// Opens the unpacked data: the tar stream, or the file itself in a single-file format.
/// `cancel` is checked where the archive is read, so it also stops data that is only skipped.
/// The unpacked size is not known before the end, so `tracker` counts what is read.
pub fn open_decoder<'a>(
    vol_set: &VolumeSet,
    format: ArchiveFormat,
    tracker: Option<&'a ProgressTracker>,
    cancel: &'a CancelToken,
) -> Result<Box<dyn Read + 'a>, FlixRarError> {
    let archive = CancelReader::new(MultiVolumeReader::open(vol_set)?, cancel);
    let archive: Box<dyn Read + 'a> = match tracker {
        Some(tracker) => {
            tracker.set_totals(0, vol_set.total_size);
            Box::new(TrackedReader::new(archive, tracker, cancel))
        }
        None => Box::new(archive),
    };
    let input = BufReader::with_capacity(64 * 1024, archive);
    Ok(match format {
        ArchiveFormat::Tar => Box::new(input),
        // A .gz may be several, one after the other.
        ArchiveFormat::TarGz | ArchiveFormat::Gz => Box::new(MultiGzDecoder::new(input)),
        ArchiveFormat::TarZst | ArchiveFormat::Zst => Box::new(zstd::stream::read::Decoder::with_buffer(input)?),
        ArchiveFormat::TarXz | ArchiveFormat::Xz => {
            Box::new(XzReader::new_mem_limit(input, true, XZ_MEMORY_LIMIT_KB))
        }
        // Parallel tools write many bzip2 streams one after the other.
        ArchiveFormat::TarBz2 | ArchiveFormat::Bz2 => Box::new(MultiBzDecoder::new(input)),
        ArchiveFormat::TarLz | ArchiveFormat::Lz => Box::new(LzipReader::new(input)),
        ArchiveFormat::TarZ | ArchiveFormat::Z => Box::new(Unlzw::new(input)),
        _ => return Err(FlixRarError::UnsupportedFormat(vol_set.first_volume.display().to_string())),
    })
}

/// Reads what follows the end mark of the tar. The checksum of the compressed data comes last,
/// so without this a damaged or cut archive could pass.
fn check_tail(archive: Archive<impl Read>) -> io::Result<()> {
    io::copy(&mut archive.into_inner(), &mut io::sink()).map(drop)
}

pub fn list_tar(path: &Path, format: ArchiveFormat) -> Result<ArchiveListing, FlixRarError> {
    let vol_set = resolve_volume_set(path)?;
    let entries = if let Some(method) = single_file_method(format) {
        let archive_size = vol_set.total_size;
        let inner_name = single_file_name(&vol_set.logical_archive_path, format);
        let e = make_entry(
            &inner_name,
            false,
            archive_size,
            Some(archive_size),
            None,
            false,
            Some(method.to_owned()),
            None,
        )?;
        vec![e]
    } else {
        read_tar_entries(open_decoder(&vol_set, format, None, &CancelToken::new())?)?
    };

    build_listing_from_volumes(&vol_set, format, entries)
}

fn read_tar_entries<R: Read>(reader: R) -> Result<Vec<ArchiveEntry>, FlixRarError> {
    let mut archive = Archive::new(reader);
    let mut out = Vec::new();

    for entry_res in archive.entries()? {
        let entry = entry_res?;
        let raw_path = entry.path()?.to_string_lossy().into_owned();
        if raw_path.is_empty() || raw_path == "." || raw_path == "./" {
            continue;
        }
        let header = entry.header();
        let kind = header.entry_type();
        let is_dir = kind.is_dir();
        let size = header.size().unwrap_or(0);
        let modified = header.mtime().ok().and_then(format_unix_timestamp);

        let norm = normalize_archive_entry_path(&raw_path)?;
        if norm.is_empty() {
            continue;
        }
        out.push(make_entry(
            &norm,
            is_dir,
            size,
            None,
            modified,
            false,
            Some("TAR".to_owned()),
            None,
        )?);
    }

    Ok(out)
}

pub fn create_tar_or_gz(
    inputs: &[std::path::PathBuf],
    output_path: &Path,
    format: ArchiveFormat,
    level: CompressionLevel,
    volume_size: Option<u64>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, FlixRarError> {
    cancel.check()?;

    match format {
        ArchiveFormat::Gz => {
            if inputs.len() != 1 || !inputs[0].is_file() {
                return Err(FlixRarError::InvalidInput(
                    "single-stream .gz requires exactly one input file (use .tar.gz for folders or multiple files)"
                        .to_owned(),
                ));
            }
            let src = &inputs[0];
            let total = fs::metadata(src)?.len();
            tracker.set_totals(1, total);
            tracker.set_current_file(src.file_name().unwrap_or_default().to_string_lossy());

            let sink = ArchiveSink::create(output_path, volume_size)?;
            let mut encoder = GzEncoder::new(sink, Compression::new(level.gzip_level()));
            let mut reader = TrackedReader::new(BufReader::new(File::open(src)?), tracker, cancel);
            io::copy(&mut reader, &mut encoder)?;
            let sink = encoder.finish()?;
            let (final_path, volume_count) = sink.commit()?;
            tracker.inc_files(1);
            tracker.finish();

            let snap = tracker.snapshot();
            Ok(OperationSummary {
                output_path: final_path,
                format,
                files_processed: 1,
                bytes_processed: total,
                elapsed_ms: snap.elapsed_ms,
                average_speed_mb_s: snap.speed_mb_s,
                volume_count,
                unmarked_files: 0,
                left_out: 0,
            })
        }
        ArchiveFormat::Tar | ArchiveFormat::TarGz => {
            let (items, total_bytes) = collect_input_items(inputs, output_path, volume_size)?;
            let file_count = items.iter().filter(|i| !i.is_dir).count() as u64;
            tracker.set_totals(file_count, total_bytes);

            let sink = ArchiveSink::create(output_path, volume_size)?;
            let (final_path, volume_count) = if format == ArchiveFormat::TarGz {
                let encoder = GzEncoder::new(sink, Compression::new(level.gzip_level()));
                let mut builder = Builder::new(encoder);
                write_tar_items(&mut builder, &items, tracker, cancel)?;
                let encoder = builder.into_inner()?;
                let sink = encoder.finish()?;
                sink.commit()?
            } else {
                let mut builder = Builder::new(sink);
                write_tar_items(&mut builder, &items, tracker, cancel)?;
                let sink = builder.into_inner()?;
                sink.commit()?
            };

            tracker.finish();
            let snap = tracker.snapshot();
            Ok(OperationSummary {
                output_path: final_path,
                format,
                files_processed: snap.files_done,
                bytes_processed: snap.bytes_done,
                elapsed_ms: snap.elapsed_ms,
                average_speed_mb_s: snap.speed_mb_s,
                volume_count,
                unmarked_files: 0,
                left_out: 0,
            })
        }
        _ => Err(FlixRarError::UnsupportedFormat(output_path.display().to_string())),
    }
}

pub fn write_tar_items<W: Write>(
    builder: &mut Builder<W>,
    items: &[crate::formats::InputItem],
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<(), FlixRarError> {
    for item in items {
        cancel.check()?;
        tracker.set_current_file(&item.archive_path);
        if item.is_dir {
            builder.append_dir(&item.archive_path, &item.disk_path)?;
        } else {
            let file = File::open(&item.disk_path).map_err(|e| unreadable(&item.disk_path, e))?;
            let mut file = TrackedReader::new(file, tracker, cancel);
            let meta = fs::metadata(&item.disk_path)?;
            let mut header = tar::Header::new_gnu();
            header.set_metadata(&meta);
            header.set_size(meta.len());
            header.set_cksum();
            builder.append_data(&mut header, &item.archive_path, &mut file)?;
            tracker.inc_files(1);
        }
    }
    Ok(())
}

pub fn extract_tar(
    archive_path: &Path,
    dest_dir: &Path,
    format: ArchiveFormat,
    selected: &[String],
    overwrite: bool,
    mark: &ZoneMark,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, FlixRarError> {
    cancel.check()?;
    let vol_set = resolve_volume_set(archive_path)?;
    let vol_count = vol_set.volume_count();
    let mut room = Unpacker::new(dest_dir, overwrite, mark, tracker, cancel)?;

    let mut decoder = open_decoder(&vol_set, format, Some(tracker), cancel)?;
    if single_file_method(format).is_none() {
        return extract_tar_stream(decoder, room, dest_dir, format, vol_count, selected);
    }
    let out_name = match format {
        ArchiveFormat::Zst => super::zstd_fmt::zst_inner_name(&vol_set.logical_archive_path),
        _ => single_file_name(&vol_set.logical_archive_path, format),
    };
    tracker.set_totals(1, vol_set.total_size);
    tracker.set_current_file(&out_name);
    let time = fs::metadata(&vol_set.first_volume).and_then(|m| m.modified()).ok();
    let place = room.place(&out_name)?;
    let bytes = write_plain(&room, &place.path, vol_set.total_size, None, time, &mut decoder)?;
    room.done();
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: dest_dir.to_path_buf(),
        format,
        files_processed: 1,
        bytes_processed: bytes,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
        volume_count: vol_count,
        unmarked_files: 0,
        left_out: 0,
    })
}

/// The progress counts the archive here, so the file is written past the tracker.
fn write_plain(
    room: &Unpacker<'_>,
    path: &Path,
    size: u64,
    whole: Option<u64>,
    time: Option<std::time::SystemTime>,
    data: &mut dyn Read,
) -> Result<u64, FlixRarError> {
    let mut out = OutFile::create(room.mark, path, size)?;
    // Checked here too: a small archive is read whole before the first file is written.
    let bytes = io::copy(&mut CancelReader::new(data, room.cancel), &mut out)?;
    room.cancel.check()?;
    if whole.is_some_and(|whole| whole != bytes) {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
    }
    out.finish(time)?;
    room.tracker.inc_files(1);
    Ok(bytes)
}

/// Where a symbolic link in `dir/name` leads, as a path in the archive.
fn link_source(name: &str, link: &str) -> Option<String> {
    if link.starts_with(['/', '\\']) {
        return None;
    }
    let mut parts: Vec<&str> = name.split('/').collect();
    parts.pop();
    for part in link.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()?),
            part => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

fn extract_tar_stream<R: Read>(
    reader: R,
    mut room: Unpacker<'_>,
    dest_dir: &Path,
    format: ArchiveFormat,
    volume_count: usize,
    selected: &[String],
) -> Result<OperationSummary, FlixRarError> {
    let (tracker, cancel) = (room.tracker, room.cancel);
    let mut archive = Archive::new(reader);
    let mut bytes = 0u64;
    for entry_res in archive.entries()? {
        cancel.check()?;
        let mut entry = entry_res?;
        let raw_path = entry.path()?.to_string_lossy().into_owned();
        if raw_path.is_empty() || raw_path == "." || raw_path == "./" {
            continue;
        }
        let kind = entry.header().entry_type();
        let norm = normalize_archive_entry_path(&raw_path)?;
        if norm.is_empty() || !matches_selection(&norm, selected) {
            continue;
        }
        tracker.set_current_file(&norm);
        if kind.is_dir() {
            room.dir(&raw_path)?;
            continue;
        }
        let time = entry.header().mtime().ok().and_then(time_of_unix);

        // A link is never made: it could lead out of the folder. It becomes a copy of the file it
        // names, when that one is in the archive too.
        if kind == EntryType::Symlink || kind == EntryType::Link {
            let link = entry.link_name()?.map(|l| l.to_string_lossy().into_owned()).unwrap_or_default();
            let source = if kind == EntryType::Link { Some(link) } else { link_source(&norm, &link) };
            room.link(&raw_path, &source.unwrap_or_default(), time)?;
            continue;
        }

        // The same name again is a newer version of the file: the last one counts.
        let place = room.place(&raw_path)?;
        let size = entry.size();
        bytes += write_plain(&room, &place.path, size, Some(size), time, &mut entry)?;
    }
    check_tail(archive)?;

    room.done();
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: dest_dir.to_path_buf(),
        format,
        files_processed: snap.files_done,
        bytes_processed: bytes,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
        volume_count,
        unmarked_files: 0,
        left_out: 0,
    })
}

pub fn test_tar(
    archive_path: &Path,
    format: ArchiveFormat,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, FlixRarError> {
    cancel.check()?;
    let vol_set = resolve_volume_set(archive_path)?;
    let mut decoder = open_decoder(&vol_set, format, Some(tracker), cancel)?;
    if single_file_method(format).is_none() {
        return test_tar_stream(decoder, &vol_set.first_volume, format, tracker, cancel);
    }
    let bytes = io::copy(&mut CancelReader::new(&mut decoder, cancel), &mut io::sink())?;
    cancel.check()?;
    tracker.inc_files(1);
    tracker.finish();
    drop(decoder);
    Ok(TestSummary {
        archive_path: vol_set.first_volume,
        format,
        files_tested: 1,
        bytes_verified: bytes,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

fn test_tar_stream<R: Read>(
    reader: R,
    archive_path: &Path,
    format: ArchiveFormat,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, FlixRarError> {
    let mut archive = Archive::new(reader);
    let mut files = 0u64;
    let mut bytes = 0u64;
    for entry_res in archive.entries()? {
        cancel.check()?;
        let mut entry = entry_res?;
        let raw_path = entry.path()?.to_string_lossy().into_owned();
        if raw_path.is_empty() || raw_path == "." || raw_path == "./" {
            continue;
        }
        let _ = normalize_archive_entry_path(&raw_path)?;
        tracker.set_current_file(&raw_path);
        if !entry.header().entry_type().is_dir() {
            bytes = bytes.saturating_add(io::copy(&mut CancelReader::new(&mut entry, cancel), &mut io::sink())?);
            cancel.check()?;
            files += 1;
            tracker.inc_files(1);
        }
    }
    check_tail(archive)?;
    tracker.finish();
    Ok(TestSummary {
        archive_path: archive_path.to_path_buf(),
        format,
        files_tested: files,
        bytes_verified: bytes,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

pub fn preview_tar_or_gz(
    archive_path: &Path,
    format: ArchiveFormat,
    entry_path: &str,
) -> Result<PreviewContent, FlixRarError> {
    let max_bytes = max_preview_bytes_for_entry(entry_path);
    let vol_set = resolve_volume_set(archive_path)?;
    let cancel = CancelToken::new();
    let decoder = open_decoder(&vol_set, format, None, &cancel)?;
    if single_file_method(format).is_none() {
        return read_tar_entry_preview(decoder, entry_path, max_bytes);
    }
    let mut buf = Vec::new();
    decoder.take((max_bytes + 1) as u64).read_to_end(&mut buf)?;
    let total = buf.len() as u64;
    Ok(build_preview(entry_path, &buf, total))
}

fn read_tar_entry_preview<R: Read>(
    reader: R,
    target_path: &str,
    max_bytes: usize,
) -> Result<PreviewContent, FlixRarError> {
    let target_norm = normalize_archive_entry_path(target_path)?;
    let mut archive = Archive::new(reader);
    for entry_res in archive.entries()? {
        let entry = entry_res?;
        let raw_path = entry.path()?.to_string_lossy().into_owned();
        if let Ok(norm) = normalize_archive_entry_path(&raw_path) {
            if norm == target_norm && !entry.header().entry_type().is_dir() {
                let total = entry.header().size().unwrap_or(0);
                let mut buf = Vec::new();
                entry.take((max_bytes + 1) as u64).read_to_end(&mut buf)?;
                return Ok(build_preview(&norm, &buf, total));
            }
        }
    }
    Err(FlixRarError::EntryNotFound(target_path.to_owned()))
}

/// The archive name without its last extension.
fn single_file_name(path: &Path, format: ArchiveFormat) -> String {
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.eq_ignore_ascii_case(format.extension()) => {
            stem.to_owned()
        }
        _ => format!("{name}.out"),
    }
}
