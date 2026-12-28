use std::ffi::CString;
#[cfg(windows)]
use std::os::windows::ffi::OsStrExt;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::os::raw::c_int;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use unrar::Archive;
use unrar_sys as sys;

use crate::formats::{build_listing_from_volumes, make_entry, matches_selection};
use crate::model::{ArchiveFormat, ArchiveListing, OperationSummary, PreviewContent, TestSummary};
use crate::preview::build_preview;
use crate::progress::{CancelToken, ProgressTracker};
use crate::security::normalize_archive_entry_path;
use crate::unpack::{OutFile, Unpacker, time_of, time_of_unix};
use crate::volume::{MultiVolumeReader, VolumeKind, VolumeSet, resolve_volume_set};
use crate::zone_mark::ZoneMark;
use crate::FlixRarError;

/// Prepare a filesystem path that UnRAR's native C engine can open directly.
///
/// - For single `.rar` or native multi-volume RAR sets (`.part1.rar`, `.part2.rar`, ... or `.rar` + `.r00`),
///   returns the resolved `first_volume` directly so UnRAR steps across all volumes automatically.
/// - For byte-split `.rar.001`, `.rar.002`, ... sets, reassembles the stream into a temporary `.rar`
///   file kept alive for the duration of the operation.
fn prepare_rar_source(
    path: &Path,
) -> Result<(VolumeSet, PathBuf, Option<PathBuf>), FlixRarError> {
    let vol_set = resolve_volume_set(path)?;
    if vol_set.kind == VolumeKind::NumberedSplit && vol_set.volumes.len() > 1 {
        let mut reader = MultiVolumeReader::open(&vol_set)?;
        let tmp_path = std::env::temp_dir().join(format!(
            "flixrar-joined-{}-{}.rar",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let mut out = BufWriter::with_capacity(1024 * 1024, File::create(&tmp_path)?);
        if let Err(e) = io::copy(&mut reader, &mut out).and_then(|_| out.flush()) {
            let _ = fs::remove_file(&tmp_path);
            return Err(FlixRarError::Io(e));
        }
        return Ok((vol_set, tmp_path.clone(), Some(tmp_path)));
    }
    let first = vol_set.first_volume.clone();
    Ok((vol_set, first, None))
}

struct TempCleanup(Option<PathBuf>);

impl Drop for TempCleanup {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = fs::remove_file(p);
        }
    }
}

pub fn list_rar(path: &Path, password: Option<&str>) -> Result<ArchiveListing, FlixRarError> {
    let (vol_set, effective_path, tmp) = prepare_rar_source(path)?;
    let _cleanup = TempCleanup(tmp);
    let open = match password {
        Some(pw) => Archive::with_password(&effective_path, pw).open_for_listing(),
        None => Archive::new(&effective_path).open_for_listing(),
    }
    .map_err(map_rar_error)?;

    let mut entries = Vec::new();
    let mut cursor = open;
    while let Some(header) = cursor.read_header().map_err(map_rar_error)? {
        let entry = header.entry();
        let raw_name = entry.filename.to_string_lossy().into_owned();
        if let Ok(norm) = normalize_archive_entry_path(&raw_name) {
            if !norm.is_empty() {
                let modified = format_dos_time(entry.file_time);
                entries.push(make_entry(
                    &norm,
                    entry.is_directory(),
                    entry.unpacked_size,
                    None,
                    modified,
                    entry.is_encrypted(),
                    Some("RAR".to_owned()),
                    Some(entry.file_crc),
                )?);
            }
        }
        cursor = header.skip().map_err(map_rar_error)?;
    }

    build_listing_from_volumes(&vol_set, ArchiveFormat::Rar, entries)
}

/// Header fields of one RAR entry, copied out of the C header struct.
struct RarEntryMeta {
    raw_name: String,
    is_dir: bool,
    unpacked_size: u64,
    modified: Option<SystemTime>,
    /// The file has no data of its own: it is a link to this one, or a copy of it.
    source: Option<String>,
    /// The source is a file of this archive (a hard link or a copy), not a symbolic link.
    copy: bool,
}

impl RarEntryMeta {
    /// The size is not known for an archive that was made from a stream.
    fn is_whole(&self, written: u64) -> bool {
        written == self.unpacked_size || self.unpacked_size >= 0x7FFF_FFFF_7FFF_FFFF
    }
}

/// State that the UnRAR data callback fills while one entry is unpacked.
struct StreamSink<'a> {
    tracker: &'a ProgressTracker,
    cancel: &'a CancelToken,
    writer: Option<OutFile>,
    written: u64,
    failed: Option<String>,
}

/// Called by UnRAR for every block of unpacked data. Returning -1 stops the operation.
extern "C" fn stream_callback(
    msg: sys::UINT,
    user: sys::LPARAM,
    p1: sys::LPARAM,
    p2: sys::LPARAM,
) -> c_int {
    if user == 0 {
        return 0;
    }
    // SAFETY: `user` is the live `StreamSink` passed to `process_entry`, and UnRAR calls this
    // callback on the same thread while that borrow is active.
    let sink = unsafe { &mut *(user as *mut StreamSink<'_>) };
    if sink.cancel.is_cancelled() {
        return -1;
    }
    if msg == sys::UCM_CHANGEVOLUME || msg == sys::UCM_CHANGEVOLUMEW {
        // Stop promptly if the next volume is missing (`RAR_VOL_ASK`), otherwise allow switch.
        return if p2 == sys::RAR_VOL_ASK { -1 } else { 0 };
    }
    if msg != sys::UCM_PROCESSDATA {
        return 0;
    }
    let data = unsafe { std::slice::from_raw_parts(p1 as *const u8, p2 as usize) };
    if let Some(out) = sink.writer.as_mut() {
        if let Err(err) = out.write_all(data) {
            sink.failed = Some(err.to_string());
            return -1;
        }
    }
    sink.written += data.len() as u64;
    sink.tracker.inc_bytes(data.len() as u64);
    0
}

/// Unpacks the entry that the last header call selected, and streams the data to the sink.
/// Test mode verifies the CRC and hands every block to the callback, so no buffer is built.
fn process_entry(handle: *const sys::Handle, sink: &mut StreamSink<'_>) -> Result<(), FlixRarError> {
    let user = sink as *mut StreamSink<'_> as sys::LPARAM;
    let code = unsafe {
        sys::RARSetCallback(handle, Some(stream_callback), user);
        #[cfg(windows)]
        {
            sys::RARProcessFileW(handle, sys::RAR_TEST, std::ptr::null(), std::ptr::null())
        }
        #[cfg(not(windows))]
        {
            sys::RARProcessFile(handle, sys::RAR_TEST, std::ptr::null(), std::ptr::null())
        }
    };
    if let Some(err) = sink.failed.take() {
        return Err(FlixRarError::Io(std::io::Error::other(err)));
    }
    if sink.cancel.is_cancelled() {
        return Err(FlixRarError::Cancelled);
    }
    if code != sys::ERAR_SUCCESS {
        return Err(map_code(code));
    }
    Ok(())
}

/// Steps over the current entry without unpacking it.
fn skip_entry(handle: *const sys::Handle) -> Result<(), FlixRarError> {
    let code = unsafe {
        #[cfg(windows)]
        {
            sys::RARProcessFileW(handle, sys::RAR_SKIP, std::ptr::null(), std::ptr::null())
        }
        #[cfg(not(windows))]
        {
            sys::RARProcessFile(handle, sys::RAR_SKIP, std::ptr::null(), std::ptr::null())
        }
    };
    if code != sys::ERAR_SUCCESS {
        return Err(map_code(code));
    }
    Ok(())
}

/// Closes the archive handle when it goes out of scope, also on an early return.
struct RarHandle(*const sys::Handle);

impl Drop for RarHandle {
    fn drop(&mut self) {
        unsafe {
            sys::RARCloseArchive(self.0);
        }
    }
}

/// UnRAR's RAROpenArchiveDataEx as its header lays it out: without gaps. The one of unrar_sys has
/// a gap before the room for the comment, which would be read from the wrong place.
#[repr(C, packed)]
struct OpenData {
    name: *const std::ffi::c_char,
    name_w: *const Wide,
    mode: u32,
    result: u32,
    comment: *mut std::ffi::c_char,
    comment_room: u32,
    comment_len: u32,
    comment_state: u32,
    flags: u32,
    callback: usize,
    user_data: isize,
    op_flags: u32,
    comment_w: *mut Wide,
    reserved: [u32; 25],
}

const _: () = assert!(std::mem::offset_of!(OpenData, op_flags) == std::mem::offset_of!(sys::OpenArchiveDataEx, op_flags));

/// The comment and the marks in the main header.
pub fn details(archive_path: &Path) -> Result<crate::ArchiveDetails, FlixRarError> {
    let (_, effective_path, tmp) = prepare_rar_source(archive_path)?;
    let _cleanup = TempCleanup(tmp);
    let mut comment: Vec<Wide> = vec![0; 256 * 1024];
    #[cfg(windows)]
    let wide: Vec<u16> = effective_path.as_os_str().encode_wide().chain([0]).collect();
    #[cfg(not(windows))]
    let c_path = CString::new(effective_path.to_string_lossy().as_bytes())
        .map_err(|_| FlixRarError::InvalidInput("archive path has a null byte".to_owned()))?;
    // SAFETY: all zero is what UnRAR takes for "not set". The path and the room for the comment
    // outlive the call, and the size of that room is told.
    let (raw, open) = unsafe {
        let mut open: OpenData = std::mem::zeroed();
        open.mode = sys::RAR_OM_LIST as _;
        #[cfg(windows)]
        {
            open.name_w = wide.as_ptr();
        }
        #[cfg(not(windows))]
        {
            open.name = c_path.as_ptr();
        }
        open.comment_w = comment.as_mut_ptr();
        open.comment_room = comment.len() as _;
        (sys::RAROpenArchiveEx((&raw mut open).cast()), open)
    };
    let (result, flags) = ({ open.result }, { open.flags });
    // Also what could not be read is closed.
    let _handle = (!raw.is_null()).then(|| RarHandle(raw));
    if raw.is_null() || result != sys::ERAR_SUCCESS as u32 {
        return Err(map_code(result as c_int));
    }
    Ok(crate::ArchiveDetails {
        comment: wide_text(&comment).replace("\r\n", "\n"),
        solid: flags & 0x08 != 0,
        recovery: flags & 0x40 != 0,
        locked: flags & 0x04 != 0,
    })
}

/// Opens the archive and calls `on_entry` for each header, in archive order.
fn walk_rar_archive(
    mode: u32,
    archive_path: &Path,
    password: Option<&str>,
    mut on_entry: impl FnMut(*const sys::Handle, &RarEntryMeta) -> Result<(), FlixRarError>,
) -> Result<(), FlixRarError> {
    #[cfg(windows)]
    let wide: Vec<u16> = archive_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    #[cfg(not(windows))]
    let c_path = CString::new(archive_path.to_string_lossy().as_bytes())
        .map_err(|_| FlixRarError::InvalidInput("archive path has a null byte".to_owned()))?;

    let mut open: sys::OpenArchiveDataEx = unsafe { std::mem::zeroed() };
    open.open_mode = mode as _;
    #[cfg(windows)]
    {
        open.archive_name_w = wide.as_ptr();
        open.archive_name = std::ptr::null();
    }
    #[cfg(not(windows))]
    {
        open.archive_name = c_path.as_ptr();
        open.archive_name_w = std::ptr::null();
    }

    let raw = unsafe { sys::RAROpenArchiveEx(&open) };
    if open.open_result != sys::ERAR_SUCCESS as u32 {
        return Err(map_code(open.open_result as c_int));
    }
    if raw.is_null() {
        return Err(FlixRarError::Rar("could not open the archive".to_owned()));
    }
    let handle = RarHandle(raw);

    let password = password.map(|pw| CString::new(pw).unwrap_or_default());
    if let Some(pw) = password.as_ref() {
        unsafe {
            sys::RARSetPassword(handle.0, pw.as_ptr());
        }
    }

    // UnRAR writes the name of the linked file here.
    let mut redirect: Vec<Wide> = vec![0; 2048];
    loop {
        let mut header: Header = unsafe { std::mem::zeroed() };
        redirect.fill(0);
        header.redir_name = redirect.as_mut_ptr();
        header.redir_name_size = redirect.len() as _;
        let code = unsafe { sys::RARReadHeaderEx(handle.0, (&raw mut header).cast()) };
        if code == sys::ERAR_END_ARCHIVE {
            break;
        }
        if code != sys::ERAR_SUCCESS {
            return Err(map_code(code));
        }
        let meta = RarEntryMeta {
            raw_name: header_name(&header),
            is_dir: { header.flags } & sys::RHDF_DIRECTORY != 0,
            unpacked_size: header.unp_size as u64 | ((header.unp_size_high as u64) << 32),
            modified: header.modified(),
            source: (header.redir_type != 0).then(|| wide_text(&redirect)),
            copy: matches!(header.redir_type, 4 | 5),
        };
        on_entry(handle.0, &meta)?;
    }
    Ok(())
}

/// `RARHeaderDataEx`. UnRAR packs it without gaps, and `unrar_sys` does not: there all fields
/// from the comment on are read four bytes too late on a 64-bit computer.
#[repr(C, packed)]
struct Header {
    archive_name: [std::ffi::c_char; 1024],
    archive_name_w: [Wide; 1024],
    filename: [std::ffi::c_char; 1024],
    filename_w: [Wide; 1024],
    flags: u32,
    pack_size: [u32; 2],
    unp_size: u32,
    unp_size_high: u32,
    host_os: u32,
    file_crc: u32,
    file_time: u32,
    unp_ver: u32,
    method: u32,
    file_attr: u32,
    comment: *mut std::ffi::c_char,
    comment_info: [u32; 3],
    dict_size: u32,
    hash_type: u32,
    hash: [u8; 32],
    redir_type: u32,
    redir_name: *mut Wide,
    redir_name_size: u32,
    dir_target: u32,
    /// 100 ns steps since 1601, the low half first.
    mtime: [u32; 2],
    /// More than any version of UnRAR uses.
    reserved: [u32; 1024],
}

impl Header {
    fn modified(&self) -> Option<SystemTime> {
        let [low, high] = self.mtime;
        let secs = (u64::from(low) | (u64::from(high) << 32)) / 10_000_000;
        match secs.checked_sub(11_644_473_600) {
            Some(secs) => time_of_unix(secs),
            None => time_of(format_dos_time(self.file_time).as_deref()),
        }
    }
}

#[cfg(windows)]
type Wide = u16;
#[cfg(not(windows))]
type Wide = std::ffi::c_int;

fn wide_text(raw: &[Wide]) -> String {
    let chars = raw.iter().take_while(|c| **c != 0);
    if size_of::<Wide>() == 2 {
        String::from_utf16_lossy(&chars.map(|c| *c as u16).collect::<Vec<_>>())
    } else {
        chars.map(|c| char::from_u32(*c as u32).unwrap_or('\u{FFFD}')).collect()
    }
}

/// Entry name from the header. Windows keeps the wide field, other systems the narrow one.
fn header_name(header: &Header) -> String {
    #[cfg(windows)]
    {
        let name = header.filename_w;
        wide_text(&name)
    }
    #[cfg(not(windows))]
    {
        let bytes: Vec<u8> = header
            .filename
            .iter()
            .take_while(|c| **c != 0)
            .map(|c| *c as u8)
            .collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

pub fn extract_rar(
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
    let (vol_set, effective_path, tmp) = prepare_rar_source(archive_path)?;
    let _cleanup = TempCleanup(tmp);
    let mut room = Unpacker::new(dest_dir, overwrite, mark, tracker, cancel)?;

    // Header-only pass for the totals. It reads no file data, so it is cheap.
    let chosen = |raw: &str| normalize_archive_entry_path(raw).ok().filter(|n| !n.is_empty() && matches_selection(n, selected));
    let (mut files, mut bytes) = (0u64, 0u64);
    // A chosen copy of a file that is not chosen: the data is with that file, before it.
    let mut wanted: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    walk_rar_archive(sys::RAR_OM_LIST as u32, &effective_path, password, |handle, meta| {
        cancel.check()?;
        if !meta.is_dir && chosen(&meta.raw_name).is_some() {
            files += 1;
            bytes = bytes.saturating_add(if meta.is_whole(u64::MAX) { 0 } else { meta.unpacked_size });
            if let Some(source) = meta.source.as_ref().filter(|_| meta.copy) {
                if let Ok(norm) = normalize_archive_entry_path(source) {
                    if !matches_selection(&norm, selected) {
                        wanted.entry(norm).or_insert_with(|| meta.raw_name.clone());
                    }
                }
            }
        }
        skip_entry(handle)
    })?;
    tracker.set_totals(files, bytes);
    // Where the data of such a file went.
    let mut moved: std::collections::HashMap<String, String> = std::collections::HashMap::new();

    walk_rar_archive(sys::RAR_OM_EXTRACT as u32, &effective_path, password, |handle, meta| {
        cancel.check()?;
        let norm = normalize_archive_entry_path(&meta.raw_name)?;
        let name = match wanted.remove(&norm) {
            Some(copy) => {
                moved.insert(norm.clone(), copy.clone());
                copy
            }
            None if norm.is_empty() || !matches_selection(&norm, selected) => return skip_entry(handle),
            None => meta.raw_name.clone(),
        };
        tracker.set_current_file(&norm);
        if meta.is_dir {
            room.dir(&name)?;
            return skip_entry(handle);
        }
        let time = meta.modified;
        if let Some(source) = &meta.source {
            let source = normalize_archive_entry_path(source).unwrap_or_default();
            let source = moved.get(&source).cloned().unwrap_or(source);
            if source != meta.raw_name.replace('\\', "/") {
                room.link(&name, if meta.copy { &source } else { "" }, time)?;
                tracker.inc_bytes(meta.unpacked_size);
            }
            return skip_entry(handle);
        }

        let place = room.place(&name)?;
        let file = OutFile::create(mark, &place.path, meta.unpacked_size)?;
        let mut sink = StreamSink { tracker, cancel, writer: Some(file), written: 0, failed: None };
        process_entry(handle, &mut sink)?;
        if !meta.is_whole(sink.written) {
            return Err(FlixRarError::Rar(format!("the data of '{norm}' is not complete")));
        }
        if let Some(file) = sink.writer.take() {
            file.finish(time)?;
        }
        tracker.inc_files(1);
        Ok(())
    })?;
    room.done();

    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: dest_dir.to_path_buf(),
        format: ArchiveFormat::Rar,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
        volume_count: vol_set.volume_count(),
        unmarked_files: 0,
        left_out: 0,
    })
}

pub fn test_rar(
    archive_path: &Path,
    password: Option<&str>,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<TestSummary, FlixRarError> {
    cancel.check()?;
    let (vol_set, effective_path, tmp) = prepare_rar_source(archive_path)?;
    let _cleanup = TempCleanup(tmp);

    // Header-only pass, so the bar has a total to work with.
    if let Ok(listing) = list_rar(&effective_path, password) {
        tracker.set_totals(listing.entry_count as u64, listing.total_uncompressed);
    }

    let mut tested = 0u64;
    let mut bytes = 0u64;

    walk_rar_archive(sys::RAR_OM_EXTRACT as u32, &effective_path, password, |handle, meta| {
        cancel.check()?;
        let norm = normalize_archive_entry_path(&meta.raw_name)?;
        tracker.set_current_file(&norm);
        if meta.is_dir || meta.source.is_some() {
            return skip_entry(handle);
        }
        let mut sink = StreamSink {
            tracker,
            cancel,
            writer: None,
            written: 0,
            failed: None,
        };
        process_entry(handle, &mut sink)?;
        if !meta.is_whole(sink.written) {
            return Err(FlixRarError::Rar(format!("the data of '{norm}' is not complete")));
        }
        bytes = bytes.saturating_add(sink.written);
        tested += 1;
        tracker.inc_files(1);
        Ok(())
    })?;

    tracker.finish();
    Ok(TestSummary {
        archive_path: vol_set.first_volume,
        format: ArchiveFormat::Rar,
        files_tested: tested,
        bytes_verified: bytes,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

pub fn preview_rar(
    archive_path: &Path,
    entry_path: &str,
    password: Option<&str>,
) -> Result<PreviewContent, FlixRarError> {
    let target_norm = normalize_archive_entry_path(entry_path)?;
    let (_vol_set, effective_path, tmp) = prepare_rar_source(archive_path)?;
    let _cleanup = TempCleanup(tmp);
    let mut cursor = match password {
        Some(pw) => Archive::with_password(&effective_path, pw).open_for_processing(),
        None => Archive::new(&effective_path).open_for_processing(),
    }
    .map_err(map_rar_error)?;

    while let Some(header) = cursor.read_header().map_err(map_rar_error)? {
        let entry = header.entry();
        let raw_name = entry.filename.to_string_lossy().into_owned();
        let is_dir = entry.is_directory();
        let total = entry.unpacked_size;
        if let Ok(norm) = normalize_archive_entry_path(&raw_name) {
            if norm == target_norm && !is_dir {
                if entry.is_encrypted() && password.is_none() {
                    return Err(FlixRarError::PasswordRequired);
                }
                let (data, _) = header.read().map_err(map_rar_error)?;
                return Ok(build_preview(&norm, &data, total));
            }
        }
        cursor = header.skip().map_err(map_rar_error)?;
    }

    Err(FlixRarError::EntryNotFound(entry_path.to_owned()))
}

/// UnRAR reports the time in MS-DOS format (local time), not as Unix seconds.
fn format_dos_time(dos: u32) -> Option<String> {
    let date = chrono::NaiveDate::from_ymd_opt(
        1980 + (dos >> 25) as i32,
        (dos >> 21) & 0x0F,
        (dos >> 16) & 0x1F,
    )?;
    let time = date.and_hms_opt((dos >> 11) & 0x1F, (dos >> 5) & 0x3F, (dos & 0x1F) * 2)?;
    Some(time.format("%Y-%m-%d %H:%M:%S").to_string())
}

/// Turns an UnRAR result code into our error type.
fn map_code(code: c_int) -> FlixRarError {
    match code {
        sys::ERAR_MISSING_PASSWORD => FlixRarError::PasswordRequired,
        sys::ERAR_BAD_PASSWORD => FlixRarError::InvalidPassword,
        sys::ERAR_BAD_DATA => {
            FlixRarError::Rar("RAR data is damaged, or the password is wrong".to_owned())
        }
        sys::ERAR_BAD_ARCHIVE => FlixRarError::Rar("not a valid RAR archive".to_owned()),
        sys::ERAR_EOPEN => FlixRarError::Rar("cannot open the archive file".to_owned()),
        sys::ERAR_ECREATE => FlixRarError::Rar("cannot create the output file".to_owned()),
        sys::ERAR_EWRITE => FlixRarError::Rar("cannot write the output file".to_owned()),
        other => FlixRarError::Rar(format!("UnRAR error code {other}")),
    }
}

fn map_rar_error(err: unrar::error::UnrarError) -> FlixRarError {
    use unrar::error::Code;
    match err.code {
        Code::MissingPassword => FlixRarError::PasswordRequired,
        Code::BadPassword => FlixRarError::InvalidPassword,
        _ => FlixRarError::Rar(err.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::format_dos_time;

    #[test]
    fn dos_time_is_decoded() {
        let dos = (46 << 25) | (12 << 21) | (23 << 16) | (14 << 11) | (45 << 5) | 15;
        assert_eq!(format_dos_time(dos).as_deref(), Some("2026-12-23 14:45:30"));
        assert_eq!(format_dos_time(0), None);
    }
}
