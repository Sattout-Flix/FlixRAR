//! Read-only Microsoft cabinets (.cab): stored, MSZIP and LZX data.
//!
//! The container is read here and not with the `cab` crate: that one panics on offsets that point
//! past the data, loses names that are not UTF-8, and unpacks a folder from its start again for
//! every file in it.

use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use flate2::{Decompress, FlushDecompress};
use lzxd::{Lzxd, WindowSize};

use crate::FlixRarError;
use crate::formats::zip_names::{decode_name, detect_encoding};
use crate::formats::{build_listing_from_volumes, make_entry, matches_selection};
use crate::model::{
    ArchiveFormat, ArchiveListing, NameEncoding, OperationSummary, PreviewContent, TestSummary,
};
use crate::preview::{build_preview, max_preview_bytes_for_entry, windows_encoding};
use crate::progress::{CancelReader, CancelToken, ProgressTracker, TrackedWriter};
use crate::security::normalize_archive_entry_path;
use crate::unpack::{Unpacker, time_of};
use crate::volume::{MultiVolumeReader, VolumeSet, resolve_volume_set};
use crate::zone_mark::ZoneMark;

/// A block never holds more unpacked data than this. It is also the reach of MSZIP matches.
const BLOCK_SIZE: usize = 32 * 1024;
const MAX_NAME: usize = 256;

fn bad(what: &str) -> FlixRarError {
    FlixRarError::InvalidInput(format!("damaged or unsupported cabinet: {what}"))
}

#[derive(Clone, Copy)]
enum Method {
    Stored,
    MsZip,
    Quantum,
    Lzx(WindowSize),
}

impl Method {
    fn from_bits(bits: u16) -> Result<Self, FlixRarError> {
        Ok(match bits & 0x0F {
            0 => Self::Stored,
            1 => Self::MsZip,
            2 => Self::Quantum,
            3 => Self::Lzx(match (bits >> 8) & 0x1F {
                15 => WindowSize::KB32,
                16 => WindowSize::KB64,
                17 => WindowSize::KB128,
                18 => WindowSize::KB256,
                19 => WindowSize::KB512,
                20 => WindowSize::MB1,
                // The largest window that a cabinet may use.
                21 => WindowSize::MB2,
                _ => return Err(bad("unknown LZX window")),
            }),
            _ => return Err(bad("unknown compression")),
        })
    }

    fn label(self) -> &'static str {
        match self {
            Self::Stored => "Stored",
            Self::MsZip => "MSZIP",
            Self::Quantum => "Quantum",
            Self::Lzx(_) => "LZX",
        }
    }
}

/// In a cabinet a "folder" is a run of blocks that are packed together, not a directory.
struct Folder {
    start: u64,
    blocks: u16,
    method: Method,
}

struct CabFile {
    path: String,
    size: u64,
    /// Where the file starts in the unpacked data of its folder.
    offset: u64,
    /// `None` when a part of the file is in another cabinet of the set.
    folder: Option<usize>,
    modified: Option<String>,
}

enum Decoder {
    Stored,
    MsZip { inflate: Decompress, history: Vec<u8> },
    Lzx(Box<Lzxd>),
}

impl Decoder {
    fn new(method: Method) -> Result<Self, FlixRarError> {
        Ok(match method {
            Method::Stored => Self::Stored,
            Method::MsZip => Self::MsZip { inflate: Decompress::new(false), history: Vec::new() },
            Method::Lzx(window) => Self::Lzx(Box::new(Lzxd::new(window))),
            Method::Quantum => return Err(bad("Quantum compression is not supported")),
        })
    }

    /// Unpacks one block, which must give exactly `size` bytes.
    fn block(&mut self, data: Vec<u8>, size: usize) -> Result<Vec<u8>, FlixRarError> {
        let out = match self {
            Self::Stored => data,
            Self::MsZip { inflate, history } => {
                let packed = data.strip_prefix(b"CK").ok_or_else(|| bad("bad MSZIP block"))?;
                // Every block is a deflate stream of its own that can refer to the data before it.
                inflate.reset(false);
                if !history.is_empty() {
                    inflate.set_dictionary(history).map_err(|_| bad("bad MSZIP block"))?;
                }
                let mut out = Vec::with_capacity(size);
                inflate
                    .decompress_vec(packed, &mut out, FlushDecompress::Finish)
                    .map_err(|_| bad("bad MSZIP block"))?;
                history.extend_from_slice(&out);
                history.drain(..history.len().saturating_sub(BLOCK_SIZE));
                out
            }
            // `lzxd` calculates with match offsets that come straight from the data, and a hostile
            // one overflows. The decoder is not used again after an error.
            Self::Lzx(lzx) => {
                match catch_unwind(AssertUnwindSafe(|| lzx.decompress_next(&data, size).map(<[u8]>::to_vec))) {
                    Ok(Ok(out)) => out,
                    _ => return Err(bad("bad LZX block")),
                }
            }
        };
        if out.len() != size {
            return Err(bad("a block has the wrong size"));
        }
        Ok(out)
    }
}

/// The unpacking of one folder, up to the current block.
struct Progress {
    folder: usize,
    decoder: Decoder,
    blocks_left: u16,
    /// Position of `block` in the unpacked data of the folder.
    start: u64,
    block: Vec<u8>,
}

struct Cabinet<'a> {
    input: BufReader<CancelReader<'a, MultiVolumeReader>>,
    folders: Vec<Folder>,
    /// Bytes for other programs in front of the data of each block.
    block_reserve: usize,
    current: Option<Progress>,
}

fn take<const N: usize>(input: &mut impl Read) -> Result<[u8; N], FlixRarError> {
    let mut buf = [0; N];
    input.read_exact(&mut buf)?;
    Ok(buf)
}
fn u16_of(input: &mut impl Read) -> Result<u16, FlixRarError> {
    Ok(u16::from_le_bytes(take(input)?))
}
fn u32_of(input: &mut impl Read) -> Result<u32, FlixRarError> {
    Ok(u32::from_le_bytes(take(input)?))
}

fn skip(input: &mut impl Read, len: u64) -> Result<(), FlixRarError> {
    if io::copy(&mut input.take(len), &mut io::sink())? != len {
        return Err(bad("the file is cut short"));
    }
    Ok(())
}

/// A name that ends with a zero byte.
fn name_of(input: &mut impl Read) -> Result<Vec<u8>, FlixRarError> {
    let mut name = Vec::new();
    loop {
        match take(input)? {
            [0] => return Ok(name),
            [_] if name.len() == MAX_NAME => return Err(bad("a name is too long")),
            [byte] => name.push(byte),
        }
    }
}

/// XOR of the data as 32-bit numbers. The last bytes count from the highest one down.
fn checksum(data: &[u8]) -> u32 {
    let words = data.chunks_exact(4);
    let tail = words.remainder().iter().fold(0, |sum, &b| sum << 8 | u32::from(b));
    words.fold(tail, |sum, w| sum ^ u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
}

pub(super) fn dos_time(date: u16, time: u16) -> Option<String> {
    let (date, time) = (u32::from(date), u32::from(time));
    let day = chrono::NaiveDate::from_ymd_opt(1980 + (date >> 9) as i32, (date >> 5) & 0x0F, date & 0x1F)?;
    let at = day.and_hms_opt(time >> 11, (time >> 5) & 0x3F, (time & 0x1F) * 2)?;
    Some(at.format("%Y-%m-%d %H:%M:%S").to_string())
}

/// Decodes the names. Those without the UTF-8 mark are in the code page of the system that made
/// the cabinet, which it does not name, so they are judged together.
pub(crate) fn decode_names(raw: Vec<(Vec<u8>, bool)>) -> Vec<String> {
    let unmarked: Vec<Vec<u8>> =
        raw.iter().filter(|(name, utf8)| !utf8 && !name.is_ascii()).map(|(name, _)| name.clone()).collect();
    let encoding = detect_encoding(&unmarked);
    // CP437 stands for "not recognised" here: cabinets have Windows names, not DOS names.
    let windows = (encoding == NameEncoding::Cp437).then(|| windows_encoding(&unmarked.join(&b'\n')));
    raw.iter()
        .map(|(name, utf8)| match windows {
            _ if *utf8 || name.is_ascii() => String::from_utf8_lossy(name).into_owned(),
            Some(windows) => windows.decode_without_bom_handling(name).0.into_owned(),
            None => decode_name(name, encoding),
        })
        .collect()
}

fn open<'a>(set: &VolumeSet, cancel: &'a CancelToken) -> Result<(Cabinet<'a>, Vec<CabFile>), FlixRarError> {
    let mut input = BufReader::new(CancelReader::new(MultiVolumeReader::open(set)?, cancel));
    if take(&mut input)? != *b"MSCF" {
        return Err(bad("no cabinet header"));
    }
    skip(&mut input, 12)?;
    let files_at = u32_of(&mut input)?;
    skip(&mut input, 4)?;
    let [_minor, major] = take(&mut input)?;
    if major != 1 {
        return Err(bad("unknown version"));
    }
    let folder_count = u16_of(&mut input)?;
    let file_count = u16_of(&mut input)?;
    let flags = u16_of(&mut input)?;
    skip(&mut input, 4)?;
    let (mut folder_reserve, mut block_reserve) = (0, 0);
    if flags & 4 != 0 {
        let header_reserve = u16_of(&mut input)?;
        [folder_reserve, block_reserve] = take(&mut input)?;
        skip(&mut input, header_reserve.into())?;
    }
    // The names of the cabinet and the disk before this one, and after it.
    for flag in [1, 2] {
        if flags & flag != 0 {
            name_of(&mut input)?;
            name_of(&mut input)?;
        }
    }

    let mut folders = Vec::new();
    for _ in 0..folder_count {
        let start = u32_of(&mut input)?.into();
        let blocks = u16_of(&mut input)?;
        let method = Method::from_bits(u16_of(&mut input)?)?;
        skip(&mut input, folder_reserve.into())?;
        folders.push(Folder { start, blocks, method });
    }

    input.seek(SeekFrom::Start(files_at.into()))?;
    let mut files = Vec::new();
    let mut names = Vec::new();
    for _ in 0..file_count {
        let size = u32_of(&mut input)?.into();
        let offset = u32_of(&mut input)?.into();
        let folder = match u16_of(&mut input)? {
            // From the cabinet before, into the next one, or both.
            0xFFFD..=0xFFFF => None,
            index if index < folder_count => Some(usize::from(index)),
            _ => return Err(bad("a file is in no folder")),
        };
        let (date, time) = (u16_of(&mut input)?, u16_of(&mut input)?);
        let attributes = u16_of(&mut input)?;
        names.push((name_of(&mut input)?, attributes & 0x80 != 0));
        files.push(CabFile { path: String::new(), size, offset, folder, modified: dos_time(date, time) });
    }
    for (file, name) in files.iter_mut().zip(decode_names(names)) {
        file.path = name;
    }
    Ok((Cabinet { input, folders, block_reserve: block_reserve.into(), current: None }, files))
}

impl Cabinet<'_> {
    fn start_folder(&mut self, folder: usize) -> Result<Progress, FlixRarError> {
        let Folder { start, blocks, method } = self.folders[folder];
        self.input.seek(SeekFrom::Start(start))?;
        Ok(Progress { folder, decoder: Decoder::new(method)?, blocks_left: blocks, start: 0, block: Vec::new() })
    }

    /// Replaces the current block with the next one. The input is already at it.
    fn next_block(&mut self, at: &mut Progress) -> Result<(), FlixRarError> {
        at.blocks_left = at.blocks_left.checked_sub(1).ok_or_else(|| bad("file data is missing"))?;
        let stored_sum = u32_of(&mut self.input)?;
        let sizes: [u8; 4] = take(&mut self.input)?;
        let packed = u16::from_le_bytes([sizes[0], sizes[1]]);
        let size = usize::from(u16::from_le_bytes([sizes[2], sizes[3]]));
        let mut reserve = vec![0; self.block_reserve];
        self.input.read_exact(&mut reserve)?;
        let mut data = vec![0; packed.into()];
        self.input.read_exact(&mut data)?;

        // Zero means that there is no checksum. Not every program counts the reserved bytes.
        let sum = checksum(&data) ^ checksum(&sizes);
        if stored_sum != 0 && stored_sum != sum && stored_sum != sum ^ checksum(&reserve) {
            return Err(bad("wrong checksum"));
        }
        if size == 0 {
            return Err(bad("the data goes on in another cabinet"));
        }
        if size > BLOCK_SIZE {
            return Err(bad("a block is too large"));
        }
        at.start += at.block.len() as u64;
        at.block = at.decoder.block(data, size)?;
        Ok(())
    }

    /// Writes at most `limit` bytes of a file. Files in the order of their data are read in one go.
    fn copy(&mut self, file: &CabFile, limit: u64, out: &mut dyn Write) -> Result<u64, FlixRarError> {
        let size = file.size.min(limit);
        if size == 0 {
            return Ok(0);
        }
        let folder = file.folder.ok_or_else(|| bad("a part of the file is in another cabinet"))?;
        // Taken out, so that a folder that failed is started again and not continued.
        let mut at = match self.current.take() {
            Some(at) if at.folder == folder && at.start <= file.offset => at,
            _ => self.start_folder(folder)?,
        };
        let mut pos = file.offset;
        let end = file.offset + size;
        while pos < end {
            while pos >= at.start + at.block.len() as u64 {
                self.next_block(&mut at)?;
            }
            let from = (pos - at.start) as usize;
            let part = &at.block[from..];
            let part = &part[..part.len().min((end - pos) as usize)];
            out.write_all(part)?;
            pos += part.len() as u64;
        }
        self.current = Some(at);
        Ok(size)
    }
}

/// Puts files in the order of their data, so that every folder is unpacked only once.
fn sort_by_data<T>(items: &mut [T], file: impl Fn(&T) -> &CabFile) {
    items.sort_by_key(|item| (file(item).folder, file(item).offset));
}

pub fn list_cab(path: &Path) -> Result<ArchiveListing, FlixRarError> {
    let set = resolve_volume_set(path)?;
    let cancel = CancelToken::new();
    let (cab, files) = open(&set, &cancel)?;
    let mut entries = Vec::with_capacity(files.len());
    for f in files {
        let method = f.folder.map(|i| cab.folders[i].method.label().to_owned());
        // The files of a folder are packed together, so there is no packed size for each.
        entries.push(make_entry(&f.path, false, f.size, None, f.modified, false, method, None)?);
    }
    build_listing_from_volumes(&set, ArchiveFormat::Cab, entries)
}

#[allow(clippy::too_many_arguments)]
pub fn extract_cab(
    path: &Path,
    dest: &Path,
    selected: &[String],
    overwrite: bool,
    mark: &ZoneMark,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, FlixRarError> {
    cancel.check()?;
    let set = resolve_volume_set(path)?;
    let (mut cab, files) = open(&set, cancel)?;
    let mut wanted = Vec::new();
    for file in &files {
        let norm = normalize_archive_entry_path(&file.path)?;
        if matches_selection(&norm, selected) {
            wanted.push((file, norm));
        }
    }
    sort_by_data(&mut wanted, |(file, _)| file);
    let bytes = wanted.iter().fold(0u64, |sum, (f, _)| sum.saturating_add(f.size));
    tracker.set_totals(wanted.len() as u64, bytes);
    let mut room = Unpacker::new(dest, overwrite, mark, tracker, cancel)?;
    for (file, norm) in wanted {
        cancel.check()?;
        tracker.set_current_file(&norm);
        let place = room.place(&file.path)?;
        room.write(&place.path, file.size, time_of(file.modified.as_deref()), |out| {
            cab.copy(file, u64::MAX, out).map(drop)
        })?;
    }
    room.done();
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: dest.to_path_buf(),
        format: ArchiveFormat::Cab,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
        volume_count: set.volume_count(),
        unmarked_files: 0,
        left_out: 0,
    })
}

pub fn test_cab(path: &Path, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<TestSummary, FlixRarError> {
    cancel.check()?;
    let set = resolve_volume_set(path)?;
    let (mut cab, mut files) = open(&set, cancel)?;
    sort_by_data(&mut files, |file| file);
    let mut bytes = 0u64;
    for file in &files {
        cancel.check()?;
        normalize_archive_entry_path(&file.path)?;
        tracker.set_current_file(&file.path);
        let mut sink = TrackedWriter::new(io::sink(), tracker, cancel);
        bytes = bytes.saturating_add(cab.copy(file, u64::MAX, &mut sink)?);
        tracker.inc_files(1);
    }
    tracker.finish();
    Ok(TestSummary {
        archive_path: path.to_path_buf(),
        format: ArchiveFormat::Cab,
        files_tested: files.len() as u64,
        bytes_verified: bytes,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

pub fn preview_cab(path: &Path, entry: &str) -> Result<PreviewContent, FlixRarError> {
    let wanted = normalize_archive_entry_path(entry)?;
    let cancel = CancelToken::new();
    let (mut cab, files) = open(&resolve_volume_set(path)?, &cancel)?;
    let file = files
        .iter()
        .find(|f| normalize_archive_entry_path(&f.path).is_ok_and(|p| p == wanted))
        .ok_or_else(|| FlixRarError::EntryNotFound(entry.to_owned()))?;
    let mut buf = Vec::new();
    cab.copy(file, max_preview_bytes_for_entry(entry) as u64 + 1, &mut buf)?;
    Ok(build_preview(&wanted, &buf, file.size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_without_the_utf8_mark_are_read_in_a_windows_code_page() {
        let decode = |names: &[&[u8]]| decode_names(names.iter().map(|n| (n.to_vec(), false)).collect());
        let arabic = encoding_rs::WINDOWS_1256.encode("تقرير السنة.txt").0.into_owned();
        assert_eq!(decode(&[&arabic, b"setup.exe"]), ["تقرير السنة.txt", "setup.exe"]);
        assert_eq!(decode(&[b"M\xFCller.txt"]), ["Müller.txt"]);
        assert_eq!(decode(&["ملف.txt".as_bytes()]), ["ملف.txt"]);
        assert_eq!(decode_names(vec![("ملف.txt".into(), true)]), ["ملف.txt"]);
    }

    #[test]
    fn checksum_counts_the_last_bytes_from_the_highest_down() {
        assert_eq!(checksum(b""), 0);
        assert_eq!(checksum(&[1, 2, 3, 4]), 0x0403_0201);
        assert_eq!(checksum(&[0, 0, 0, 0, 1, 2, 3]), 0x0001_0203);
    }
}
