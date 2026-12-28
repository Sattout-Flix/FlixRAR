use rayon::prelude::*;
use std::fs::{self, File};
use std::io::{self, BufReader, Read, Write};
use std::path::Path;
use zip::write::SimpleFileOptions;
use zip::{AesMode, CompressionMethod, ZipArchive, ZipWriter};

use crate::formats::zip_names::{EntryNames, decode_entry_names, is_dir_name};
use crate::formats::{
    build_listing_from_volumes, collect_input_items, make_entry, matches_selection, unreadable,
};
use crate::model::{
    ArchiveFormat, ArchiveListing, CompressionLevel, NameEncoding, OperationSummary, PreviewContent,
    TestSummary,
};
use crate::preview::{build_preview, max_preview_bytes_for_entry};
use crate::progress::{CancelToken, ProgressTracker, TrackedWriter};
use crate::security::normalize_archive_entry_path;
use crate::unpack::{Unpacker, time_of, time_of_unix, write_file};
use crate::volume::{ArchiveSink, MultiVolumeReader, resolve_volume_set};
use crate::zone_mark::ZoneMark;
use crate::FlixRarError;

pub fn list_zip(
    path: &Path,
    password: Option<&str>,
    encoding: NameEncoding,
) -> Result<ArchiveListing, FlixRarError> {
    let vol_set = resolve_volume_set(path)?;
    let reader = BufReader::new(MultiVolumeReader::open(&vol_set)?);
    let mut archive = ZipArchive::new(reader)?;
    let EntryNames { names, encoding } = decode_entry_names(&archive, encoding)?;
    let mut entries = Vec::with_capacity(archive.len());

    for (i, name) in names.iter().enumerate() {
        let mut need_decrypt = false;
        let mut meta = match archive.by_index(i) {
            Ok(entry) => Some((
                name.clone(),
                is_dir_name(name),
                entry.size(),
                Some(entry.compressed_size()),
                format_zip_time(entry.last_modified()),
                entry.encrypted(),
                Some(format!("{:?}", entry.compression())),
                Some(entry.crc32()),
            )),
            Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                need_decrypt = true;
                None
            }
            Err(e) => return Err(e.into()),
        };

        if need_decrypt {
            if let Some(pw) = password {
                let entry = archive
                    .by_index_decrypt(i, pw.as_bytes())
                    .map_err(map_zip_decrypt_error)?;
                meta = Some((
                    name.clone(),
                    is_dir_name(name),
                    entry.size(),
                    Some(entry.compressed_size()),
                    format_zip_time(entry.last_modified()),
                    true,
                    Some(format!("{:?}", entry.compression())),
                    Some(entry.crc32()),
                ));
            } else {
                // The central directory still holds the real size and method for an
                // encrypted entry, even without the password. Read them from there so
                // the list and the free-space check show the true size.
                let (raw_name, is_dir, size, compressed_size, modified, method, crc32) =
                    match archive.by_index_data(i) {
                        Ok(e) => (
                            name.clone(),
                            is_dir_name(name),
                            e.size(),
                            Some(e.compressed_size()),
                            format_zip_time(e.last_modified()),
                            Some(format!("{:?}", e.compression())),
                            Some(e.crc32()),
                        ),
                        Err(_) => (
                            name.clone(),
                            is_dir_name(name),
                            0,
                            None,
                            None,
                            Some("Encrypted".to_owned()),
                            None,
                        ),
                    };
                if let Ok(norm) = normalize_archive_entry_path(&raw_name) {
                    if !norm.is_empty() {
                        entries.push(make_entry(
                            &norm,
                            is_dir,
                            size,
                            compressed_size,
                            modified,
                            true,
                            method,
                            crc32,
                        )?);
                    }
                }
                continue;
            }
        }

        let Some((raw_name, is_dir, size, compressed_size, modified, encrypted, method, crc32)) =
            meta
        else {
            continue;
        };

        if let Ok(norm) = normalize_archive_entry_path(&raw_name) {
            if norm.is_empty() {
                continue;
            }
            entries.push(make_entry(
                &norm,
                is_dir,
                size,
                compressed_size,
                modified,
                encrypted,
                method,
                crc32,
            )?);
        }
    }

    let mut listing = build_listing_from_volumes(&vol_set, ArchiveFormat::Zip, entries)?;
    listing.name_encoding = encoding;
    Ok(listing)
}

/// The date of a file as ZIP keeps it: the clock of this computer, from 1980 on.
fn zip_time(path: &Path) -> Option<zip::DateTime> {
    use chrono::{Datelike, Timelike};
    let time: chrono::DateTime<chrono::Local> = fs::metadata(path).ok()?.modified().ok()?.into();
    let year = u16::try_from(time.year()).ok()?;
    let [month, day, hour, minute, second] =
        [time.month(), time.day(), time.hour(), time.minute(), time.second()].map(|n| n as u8);
    zip::DateTime::from_date_and_time(year, month, day, hour, minute, second.min(59)).ok()
}

/// Small files are read ahead, together at most this much, so a big folder does not fill the memory.
const READ_AHEAD: u64 = 48 * 1024 * 1024;
const SMALL_FILE: u64 = 8 * 1024 * 1024;

/// Create a `.zip` (or split `.zip.001`..) archive with Rayon parallel file loading + optional AES-256 encryption.
pub fn create_zip(
    inputs: &[std::path::PathBuf],
    output_path: &Path,
    level: CompressionLevel,
    password: Option<&str>,
    threads: usize,
    volume_size: Option<u64>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, FlixRarError> {
    cancel.check()?;

    let (items, total_bytes) = collect_input_items(inputs, output_path, volume_size)?;
    let file_count = items.iter().filter(|i| !i.is_dir).count() as u64;
    tracker.set_totals(file_count, total_bytes);

    let pool = build_rayon_pool(threads)?;
    let sink = ArchiveSink::create(output_path, volume_size)?;
    let mut writer = ZipWriter::new(sink);

    let base_options = if level == CompressionLevel::Store {
        SimpleFileOptions::default().compression_method(CompressionMethod::Stored)
    } else {
        SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(level.zip_level()))
    };

    let file_options = if let Some(pw) = password {
        base_options.with_aes_encryption(AesMode::Aes256, pw)
    } else {
        base_options
    };

    let mut rest = &items[..];
    while !rest.is_empty() {
        let mut ahead = 0;
        let count = rest
            .iter()
            .take_while(|item| {
                ahead += if item.size <= SMALL_FILE { item.size } else { 0 };
                ahead <= READ_AHEAD
            })
            .take(4096)
            .count()
            .max(1);
        let (now, later) = rest.split_at(count);
        rest = later;
        let read: Vec<Option<Vec<u8>>> = pool.install(|| {
            now.par_iter()
                .map(|item| {
                    cancel.check()?;
                    if item.is_dir || item.size > SMALL_FILE {
                        return Ok(None);
                    }
                    fs::read(&item.disk_path).map(Some).map_err(|e| unreadable(&item.disk_path, e))
                })
                .collect::<Result<_, FlixRarError>>()
        })?;

        for (item, data) in now.iter().zip(read) {
            cancel.check()?;
            tracker.set_current_file(&item.archive_path);
            let time = zip_time(&item.disk_path).unwrap_or_default();
            if item.is_dir {
                writer.add_directory(&item.archive_path, SimpleFileOptions::default().last_modified_time(time))?;
                continue;
            }
            let options = file_options.last_modified_time(time);
            if let Some(data) = data {
                writer.start_file(&item.archive_path, options)?;
                TrackedWriter::new(&mut writer, tracker, cancel).write_all(&data)?;
            } else {
                let mut file = File::open(&item.disk_path).map_err(|e| unreadable(&item.disk_path, e))?;
                let size = file.metadata()?.len();
                writer.start_file(&item.archive_path, options.large_file(size >= u64::from(u32::MAX) - (1 << 20)))?;
                let mut out = TrackedWriter::new(&mut writer, tracker, cancel);
                let mut buf = vec![0u8; 256 * 1024];
                loop {
                    let n = file.read(&mut buf).map_err(|e| unreadable(&item.disk_path, e))?;
                    if n == 0 {
                        break;
                    }
                    out.write_all(&buf[..n])?;
                }
            }
            tracker.inc_files(1);
        }
    }

    let sink = writer.finish()?;
    let (final_path, volume_count) = sink.commit()?;
    tracker.finish();
    let snap = tracker.snapshot();

    Ok(OperationSummary {
        output_path: final_path,
        format: ArchiveFormat::Zip,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
        volume_count,
        unmarked_files: 0,
        left_out: 0,
    })
}

/// Extract a `.zip` (or split `.zip.001`..) archive in parallel using Rayon worker-local `ZipArchive` handles,
/// enforcing Zip-Slip protection on every entry.
pub fn extract_zip(
    archive_path: &Path,
    dest_dir: &Path,
    password: Option<&str>,
    selected: &[String],
    overwrite: bool,
    encoding: NameEncoding,
    mark: &ZoneMark,
    threads: usize,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, FlixRarError> {
    cancel.check()?;
    let vol_set = resolve_volume_set(archive_path)?;
    let mut room = Unpacker::new(dest_dir, overwrite, mark, tracker, cancel)?;

    let mut index_archive = ZipArchive::new(BufReader::new(MultiVolumeReader::open(&vol_set)?))?;
    let names = decode_entry_names(&index_archive, encoding)?.names;
    let mut files: Vec<(usize, std::path::PathBuf)> = Vec::new();
    let mut total_bytes = 0u64;

    for (i, raw_name) in names.iter().enumerate() {
        cancel.check()?;
        let mut need_decrypt = false;
        let basic = match index_archive.by_index(i) {
            Ok(e) => Some(e.size()),
            Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                need_decrypt = true;
                None
            }
            Err(e) => return Err(e.into()),
        };

        let size = if need_decrypt {
            let pw = password.ok_or(FlixRarError::PasswordRequired)?;
            let e = index_archive
                .by_index_decrypt(i, pw.as_bytes())
                .map_err(map_zip_decrypt_error)?;
            e.size()
        } else {
            basic.ok_or_else(|| FlixRarError::InvalidInput("missing zip entry metadata".to_owned()))?
        };

        let is_dir = is_dir_name(raw_name);
        let norm = normalize_archive_entry_path(raw_name)?;
        if norm.is_empty() || !matches_selection(&norm, selected) {
            continue;
        }
        if is_dir {
            room.dir(raw_name)?;
            continue;
        }
        let place = room.place(raw_name)?;
        // Some encodings have two codes for one character, so different entries can get the
        // same name. One of them would be lost.
        if place.again {
            return Err(FlixRarError::InvalidInput(format!(
                "two files in the archive have the name '{norm}' with this name encoding"
            )));
        }
        total_bytes = total_bytes.saturating_add(size);
        files.push((i, place.path));
    }

    tracker.set_totals(files.len() as u64, total_bytes);

    let pool = build_rayon_pool(threads)?;
    let pw_owned = password.map(str::to_owned);
    let volume_paths = vol_set.volumes.clone();

    pool.install(|| {
        // One archive handle and one copy buffer per worker thread, made on first use. Opening an
        // archive re-reads its index, so we must not open one for every few files.
        files
            .par_iter()
            .map_init(
                || None::<(ZipArchive<BufReader<MultiVolumeReader>>, Vec<u8>)>,
                |worker, (idx, target)| -> Result<(), FlixRarError> {
                    let idx = *idx;
                    if worker.is_none() {
                        let archive = ZipArchive::new(BufReader::with_capacity(
                            256 * 1024,
                            MultiVolumeReader::from_paths(&volume_paths)?,
                        ))?;
                        *worker = Some((archive, vec![0u8; 256 * 1024]));
                    }
                    let (local_archive, copy_buf) = worker.as_mut().expect("worker state");
                    cancel.check()?;
                    let mut entry = if let Some(pw) = pw_owned.as_deref() {
                        local_archive
                            .by_index_decrypt(idx, pw.as_bytes())
                            .map_err(map_zip_decrypt_error)?
                    } else {
                        match local_archive.by_index(idx) {
                            Ok(e) => e,
                            Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                                return Err(FlixRarError::PasswordRequired);
                            }
                            Err(e) => return Err(e.into()),
                        }
                    };

                    tracker.set_current_file(&names[idx]);
                    let exact = entry.extra_data_fields().find_map(|field| match field {
                        zip::ExtraField::ExtendedTimestamp(time) => time.mod_time(),
                        _ => None,
                    });
                    let time = match exact {
                        Some(secs) => time_of_unix(secs.into()),
                        None => time_of(format_zip_time(entry.last_modified()).as_deref()),
                    };
                    let size = entry.size();
                    write_file(mark, tracker, cancel, target, size, time, |out| {
                        loop {
                            let n = entry.read(&mut copy_buf[..])?;
                            if n == 0 {
                                return Ok(());
                            }
                            out.write_all(&copy_buf[..n])?;
                        }
                    })
                },
            )
            .try_for_each(|result| result)
    })?;

    room.done();
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: dest_dir.to_path_buf(),
        format: ArchiveFormat::Zip,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
        volume_count: vol_set.volume_count(),
        unmarked_files: 0,
        left_out: 0,
    })
}

pub fn test_zip(
    archive_path: &Path,
    password: Option<&str>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, FlixRarError> {
    cancel.check()?;
    let vol_set = resolve_volume_set(archive_path)?;
    let mut archive = ZipArchive::new(BufReader::new(MultiVolumeReader::open(&vol_set)?))?;
    let names = decode_entry_names(&archive, NameEncoding::Auto)?.names;
    let total_files = archive.len() as u64;
    tracker.set_totals(total_files, 0);
    let mut tested = 0u64;
    let mut bytes = 0u64;

    for (i, raw_name) in names.iter().enumerate() {
        cancel.check()?;
        let mut entry = if let Some(pw) = password {
            archive
                .by_index_decrypt(i, pw.as_bytes())
                .map_err(map_zip_decrypt_error)?
        } else {
            match archive.by_index(i) {
                Ok(e) => e,
                Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                    return Err(FlixRarError::PasswordRequired);
                }
                Err(e) => return Err(e.into()),
            }
        };
        let _ = normalize_archive_entry_path(raw_name)?;
        tracker.set_current_file(raw_name);
        if !is_dir_name(raw_name) {
            let mut sink = TrackedWriter::new(io::sink(), tracker, cancel);
            bytes = bytes.saturating_add(io::copy(&mut entry, &mut sink)?);
            tested += 1;
            tracker.inc_files(1);
        }
    }

    tracker.finish();
    Ok(TestSummary {
        archive_path: vol_set.first_volume,
        format: ArchiveFormat::Zip,
        files_tested: tested,
        bytes_verified: bytes,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

pub fn preview_zip(
    archive_path: &Path,
    entry_path: &str,
    password: Option<&str>,
    encoding: NameEncoding,
) -> Result<PreviewContent, FlixRarError> {
    let target_norm = normalize_archive_entry_path(entry_path)?;
    let max_bytes = max_preview_bytes_for_entry(&target_norm);
    let vol_set = resolve_volume_set(archive_path)?;
    let mut archive = ZipArchive::new(BufReader::new(MultiVolumeReader::open(&vol_set)?))?;

    let names = decode_entry_names(&archive, encoding)?.names;

    for (i, name) in names.iter().enumerate() {
        if !normalize_archive_entry_path(name).is_ok_and(|norm| norm == target_norm) {
            continue;
        }
        let entry = if let Some(pw) = password {
            archive
                .by_index_decrypt(i, pw.as_bytes())
                .map_err(map_zip_decrypt_error)?
        } else {
            match archive.by_index(i) {
                Ok(e) => e,
                Err(zip::result::ZipError::UnsupportedArchive(_)) => {
                    return Err(FlixRarError::PasswordRequired);
                }
                Err(e) => return Err(e.into()),
            }
        };

        if is_dir_name(name) {
            return Err(FlixRarError::InvalidInput(
                "cannot preview a directory entry".to_owned(),
            ));
        }

        let total = entry.size();
        let mut buf = Vec::new();
        entry.take((max_bytes + 1) as u64).read_to_end(&mut buf)?;
        return Ok(build_preview(&target_norm, &buf, total));
    }

    Err(FlixRarError::EntryNotFound(entry_path.to_owned()))
}

fn map_zip_decrypt_error(err: zip::result::ZipError) -> FlixRarError {
    match err {
        zip::result::ZipError::InvalidPassword => FlixRarError::InvalidPassword,
        zip::result::ZipError::UnsupportedArchive(msg)
            if msg.to_ascii_lowercase().contains("password") =>
        {
            FlixRarError::PasswordRequired
        }
        other => other.into(),
    }
}

fn format_zip_time(dt: Option<zip::DateTime>) -> Option<String> {
    let dt = dt?;
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second()
    ))
}

pub fn build_rayon_pool(threads: usize) -> Result<rayon::ThreadPool, FlixRarError> {
    let mut builder = rayon::ThreadPoolBuilder::new();
    if threads > 0 {
        builder = builder.num_threads(threads);
    }
    builder
        .build()
        .map_err(|e| FlixRarError::Other(format!("failed to initialize worker pool: {e}")))
}
