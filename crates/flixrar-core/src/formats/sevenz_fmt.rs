use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{ArchiveEntry, ArchiveReader, ArchiveWriter, EncoderConfiguration, Error, Password, SourceReader};
use std::fs::File;
use std::cell::RefCell;
use std::io::{self, BufReader, Read};
use std::rc::Rc;
use std::path::Path;

use crate::formats::{
    build_listing_from_volumes, collect_input_items, make_entry, matches_selection, unreadable,
};
use crate::model::{
    ArchiveFormat, ArchiveListing, CompressionLevel, OperationSummary, PreviewContent, TestSummary,
};
use crate::preview::{build_preview, max_preview_bytes_for_entry};
use crate::progress::{CancelToken, ProgressTracker, TrackedReader, TrackedWriter};
use crate::security::normalize_archive_entry_path;
use crate::unpack::{Unpacker, time_of_unix};
use crate::volume::{ArchiveSink, MultiVolumeReader, VolumeSet, resolve_volume_set};
use crate::zone_mark::ZoneMark;
use crate::FlixRarError;

fn open(set: &VolumeSet, password: Option<&str>) -> Result<ArchiveReader<BufReader<MultiVolumeReader>>, FlixRarError> {
    let pw = password.map(Password::from).unwrap_or_else(Password::empty);
    // The decoder reads byte by byte.
    let input = BufReader::with_capacity(256 * 1024, MultiVolumeReader::open(set)?);
    let mut reader = ArchiveReader::new(input, pw).map_err(|e| map_7z_error(e, password.is_some()))?;
    reader.set_thread_count(threads());
    Ok(reader)
}

/// More threads would each need the memory of a whole dictionary.
fn threads() -> u32 {
    std::thread::available_parallelism().map_or(1, |n| n.get().min(4) as u32)
}

fn modified_secs(entry: &ArchiveEntry) -> Option<u64> {
    // 100 ns steps since 1601, as Windows counts them.
    entry.has_last_modified_date.then(|| (u64::from(entry.last_modified_date()) / 10_000_000).saturating_sub(11_644_473_600))
}

/// Ends the walk through an archive; what went wrong is kept beside it.
fn stop(failed: &mut Option<FlixRarError>, error: FlixRarError) -> Error {
    *failed = Some(error);
    Error::Other("stopped".into())
}

/// Tells an error of the archive from one of the disk that is written to.
struct Watched<'a> {
    data: &'a mut dyn Read,
    failed: bool,
}

impl Read for Watched<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.data.read(buf).inspect_err(|_| self.failed = true)
    }
}

/// Walks through the archive. An error of ours comes back as it was, not as one of the library.
fn walk(
    reader: &mut ArchiveReader<BufReader<MultiVolumeReader>>,
    password: Option<&str>,
    cancel: &CancelToken,
    mut each: impl FnMut(&ArchiveEntry, &mut dyn Read) -> Result<bool, FlixRarError>,
) -> Result<(), FlixRarError> {
    let mut failed = None;
    let result = reader.for_each_entries(|entry, data| {
        let mut data = Watched { data, failed: false };
        match cancel.check().and_then(|_| each(entry, &mut data)) {
            Ok(more) => Ok(more),
            // The archive could not be unpacked: a wrong password shows here, too.
            Err(FlixRarError::Io(error)) if data.failed => Err(Error::MaybeBadPassword(error)),
            Err(other) => Err(stop(&mut failed, other)),
        }
    });
    match (failed, result) {
        (Some(error), _) => Err(error),
        (None, Err(_)) if cancel.is_cancelled() => Err(FlixRarError::Cancelled),
        (None, Err(Error::MaybeBadPassword(io))) if password.is_none() => Err(FlixRarError::Io(io)),
        (None, Err(error)) => Err(map_7z_error(error, password.is_some())),
        (None, Ok(())) => Ok(()),
    }
}

pub fn list_7z(path: &Path, password: Option<&str>) -> Result<ArchiveListing, FlixRarError> {
    let vol_set = resolve_volume_set(path)?;
    let reader = open(&vol_set, password)?;
    let mut entries = Vec::with_capacity(reader.archive().files.len());

    for (i, f) in reader.archive().files.iter().enumerate() {
        if f.name().is_empty() {
            continue;
        }
        if let Ok(norm) = normalize_archive_entry_path(f.name()) {
            if norm.is_empty() {
                continue;
            }
            let modified = modified_secs(f).and_then(super::format_unix_timestamp);
            entries.push(make_entry(
                &norm,
                f.is_directory(),
                f.size,
                None,
                modified,
                !f.is_directory() && reader.archive().is_file_encrypted(i),
                Some("7z".to_owned()),
                if f.has_crc { Some(f.crc as u32) } else { None },
            )?);
        }
    }

    build_listing_from_volumes(&vol_set, ArchiveFormat::SevenZ, entries)
}

/// The most that is packed together.
const BLOCK: u64 = 64 << 20;
/// What one thread packs at a time.
const PIECE: u64 = 16 << 20;

/// A file that is opened when its turn comes: a block can have thousands.
struct NextFile<'a> {
    item: &'a super::InputItem,
    tracker: &'a ProgressTracker,
    cancel: &'a CancelToken,
    file: Option<TrackedReader<'a, File>>,
    failed: Rc<RefCell<Option<FlixRarError>>>,
}

impl Read for NextFile<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let path = &self.item.disk_path;
        let fail = |e: io::Error| {
            *self.failed.borrow_mut() = Some(if self.cancel.is_cancelled() { FlixRarError::Cancelled } else { unreadable(path, e) });
            io::Error::other("stopped")
        };
        if self.file.is_none() {
            self.tracker.set_current_file(&self.item.archive_path);
            self.file = Some(TrackedReader::new(File::open(path).map_err(fail)?, self.tracker, self.cancel));
        }
        let n = self.file.as_mut().map_or(Ok(0), |f| f.read(buf)).map_err(fail)?;
        if n == 0 && !buf.is_empty() {
            self.file = None;
            self.tracker.inc_files(1);
        }
        Ok(n)
    }
}

pub fn create_7z(
    inputs: &[std::path::PathBuf],
    output_path: &Path,
    level: CompressionLevel,
    password: Option<&str>,
    volume_size: Option<u64>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, FlixRarError> {
    cancel.check()?;

    let (items, total_bytes) = collect_input_items(inputs, output_path, volume_size)?;
    let file_count = items.iter().filter(|i| !i.is_dir).count() as u64;
    tracker.set_totals(file_count, total_bytes);

    let sink = ArchiveSink::create(output_path, volume_size)?;
    let mut writer = ArchiveWriter::new(sink).map_err(|e| map_7z_error(e, false))?;
    let pack = Lzma2Options::from_level_mt(level.sevenz_level(), threads(), PIECE);
    let lock = password.map(|pw| AesEncoderOptions::new(Password::from(pw)).into());
    writer.set_content_methods(lock.into_iter().chain([pack.into()]).collect::<Vec<EncoderConfiguration>>());

    // Files are packed together, which makes the archive much smaller and is faster. To unpack
    // one of them its block is read from the start, so a block has an end.
    let failed = Rc::new(RefCell::new(None));
    let no_data = |i: &&super::InputItem| i.is_dir || i.size == 0;
    let mut rest = items.iter().filter(|i| !no_data(i)).collect::<Vec<_>>();
    // Files of one kind are alike.
    rest.sort_by_cached_key(|i| Path::new(&i.archive_path).extension().map(|e| e.to_ascii_lowercase()));
    for item in items.iter().filter(no_data) {
        let entry = ArchiveEntry::from_path(&item.disk_path, item.archive_path.clone());
        writer.push_archive_entry::<File>(entry, None).map_err(|e| map_7z_error(e, false))?;
        tracker.inc_files(u64::from(!item.is_dir));
    }
    let mut rest = &rest[..];
    while !rest.is_empty() {
        cancel.check()?;
        let mut bytes = 0;
        let count = rest
            .iter()
            .take_while(|item| {
                bytes += item.size;
                bytes <= BLOCK
            })
            .count()
            .max(1);
        let (block, later) = rest.split_at(count);
        rest = later;
        let entries = block.iter().map(|i| ArchiveEntry::from_path(&i.disk_path, i.archive_path.clone())).collect();
        let files = block
            .iter()
            .map(|item| SourceReader::new(NextFile { item, tracker, cancel, file: None, failed: failed.clone() }))
            .collect();
        writer
            .push_archive_entries(entries, files)
            .map_err(|e| failed.take().unwrap_or_else(|| map_7z_error(e, false)))?;
    }

    let sink = writer.finish()?;
    let (final_path, volume_count) = sink.commit()?;
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: final_path,
        format: ArchiveFormat::SevenZ,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
        volume_count,
        unmarked_files: 0,
        left_out: 0,
    })
}

pub fn extract_7z(
    archive_path: &Path,
    dest_dir: &Path,
    password: Option<&str>,
    selected: &[String],
    overwrite: bool,
    mark: &ZoneMark,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, FlixRarError> {
    cancel.check()?;
    let vol_set = resolve_volume_set(archive_path)?;
    let mut room = Unpacker::new(dest_dir, overwrite, mark, tracker, cancel)?;
    let mut reader = open(&vol_set, password)?;

    let chosen = |name: &str| normalize_archive_entry_path(name).ok().filter(|n| !n.is_empty() && matches_selection(n, selected));
    let (mut files, mut bytes) = (0u64, 0u64);
    for f in reader.archive().files.iter().filter(|f| !f.is_directory() && chosen(f.name()).is_some()) {
        files += 1;
        bytes = bytes.saturating_add(f.size);
    }
    tracker.set_totals(files, bytes);

    walk(&mut reader, password, cancel, |entry, data| {
        let norm = normalize_archive_entry_path(entry.name())?;
        // An anti-item tells an old 7-Zip to delete a file; there is nothing to unpack.
        if norm.is_empty() || entry.is_anti_item() || !matches_selection(&norm, selected) {
            return Ok(true);
        }
        tracker.set_current_file(&norm);
        if entry.is_directory() {
            room.dir(entry.name())?;
            return Ok(true);
        }
        let place = room.place(entry.name())?;
        let time = modified_secs(entry).and_then(time_of_unix);
        room.write(&place.path, entry.size, time, |out| io::copy(data, out).map(drop))?;
        Ok(true)
    })?;
    room.done();

    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: dest_dir.to_path_buf(),
        format: ArchiveFormat::SevenZ,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
        volume_count: vol_set.volume_count(),
        unmarked_files: 0,
        left_out: 0,
    })
}

pub fn test_7z(
    archive_path: &Path,
    password: Option<&str>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, FlixRarError> {
    cancel.check()?;
    let vol_set = resolve_volume_set(archive_path)?;
    let mut reader = open(&vol_set, password)?;
    tracker.set_totals(
        reader.archive().files.iter().filter(|f| !f.is_directory()).count() as u64,
        reader.archive().files.iter().map(|f| f.size).sum(),
    );
    let mut tested = 0u64;
    let mut bytes = 0u64;

    walk(&mut reader, password, cancel, |entry, data| {
        let _ = normalize_archive_entry_path(entry.name())?;
        tracker.set_current_file(entry.name());
        if !entry.is_directory() {
            bytes += io::copy(data, &mut TrackedWriter::new(io::sink(), tracker, cancel))?;
            tested += 1;
            tracker.inc_files(1);
        }
        Ok(true)
    })?;

    tracker.finish();
    Ok(TestSummary {
        archive_path: vol_set.first_volume,
        format: ArchiveFormat::SevenZ,
        files_tested: tested,
        bytes_verified: bytes,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

pub fn preview_7z(
    archive_path: &Path,
    entry_path: &str,
    password: Option<&str>,
) -> Result<PreviewContent, FlixRarError> {
    let target_norm = normalize_archive_entry_path(entry_path)?;
    let max_bytes = max_preview_bytes_for_entry(&target_norm);
    let vol_set = resolve_volume_set(archive_path)?;
    let mut reader = open(&vol_set, password)?;
    let mut found: Option<PreviewContent> = None;

    let result = walk(&mut reader, password, &CancelToken::new(), |entry, data| {
        let norm = normalize_archive_entry_path(entry.name()).ok();
        if entry.is_directory() || norm.as_ref() != Some(&target_norm) {
            return Ok(true);
        }
        let mut buf = Vec::new();
        data.take((max_bytes + 1) as u64).read_to_end(&mut buf)?;
        found = Some(build_preview(&target_norm, &buf, entry.size));
        // Nothing after it is needed.
        Err(FlixRarError::Cancelled)
    });
    match result {
        Err(FlixRarError::Cancelled) | Ok(()) => {}
        Err(error) => return Err(error),
    }

    found.ok_or_else(|| FlixRarError::EntryNotFound(entry_path.to_owned()))
}

fn map_7z_error(err: Error, has_password: bool) -> FlixRarError {
    let wrong = if has_password { FlixRarError::InvalidPassword } else { FlixRarError::PasswordRequired };
    match err {
        Error::PasswordRequired | Error::MaybeBadPassword(_) => wrong,
        Error::ChecksumVerificationFailed | Error::NextHeaderCrcMismatch if has_password => FlixRarError::InvalidPassword,
        Error::ChecksumVerificationFailed | Error::NextHeaderCrcMismatch => FlixRarError::SevenZ("the data is damaged".to_owned()),
        Error::Io(io, _) | Error::FileOpen(io, _) => FlixRarError::Io(io),
        Error::Other(what) | Error::Unsupported(what) => FlixRarError::SevenZ(what.into_owned()),
        other => FlixRarError::SevenZ(other.to_string()),
    }
}
