//! Old formats that are only read: LZH, ARJ and UUE. The files are found first, and then each is
//! read on its own.

use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::Path;

use delharc::decode::{Decoder, DecoderAny, Lh7Decoder, PassthroughDecoder};
use delharc::header::{CompressionMethod, LhaHeader};

use crate::formats::cab_fmt::{decode_names, dos_time};
use crate::formats::{build_listing_from_volumes, format_unix_timestamp, make_entry, matches_selection};
use crate::model::{ArchiveFormat, ArchiveListing, OperationSummary, PreviewContent, TestSummary};
use crate::preview::{build_preview, max_preview_bytes_for_entry};
use crate::progress::{CancelReader, CancelToken, ProgressTracker, TrackedWriter};
use crate::security::normalize_archive_entry_path;
use crate::unpack::{Unpacker, time_of};
use crate::volume::{MultiVolumeReader, VolumeSet, resolve_volume_set};
use crate::zone_mark::ZoneMark;
use crate::FlixRarError;

type Input<'a> = BufReader<CancelReader<'a, MultiVolumeReader>>;

#[derive(Clone, Copy, PartialEq)]
enum Method {
    Lzh(CompressionMethod),
    /// 0 is stored, 1 to 3 are one method, 4 is a fast one.
    Arj(u8),
    Uue,
    /// Not known, or it goes on in another file, or it is locked.
    Unreadable(&'static str),
}

#[derive(Clone, Copy)]
enum Sum {
    Crc16(u16),
    Crc32(u32),
    None,
}

struct Member {
    raw_name: Vec<u8>,
    path: String,
    dir: bool,
    size: u64,
    packed: u64,
    modified: Option<String>,
    offset: u64,
    method: Method,
    label: String,
    sum: Sum,
}

fn bad(what: &str) -> FlixRarError {
    io::Error::new(io::ErrorKind::InvalidData, what.to_owned()).into()
}

fn open<'a>(set: &VolumeSet, format: ArchiveFormat, cancel: &'a CancelToken) -> Result<(Input<'a>, Vec<Member>), FlixRarError> {
    let mut input = BufReader::new(CancelReader::new(MultiVolumeReader::open(set)?, cancel));
    let mut members = match format {
        ArchiveFormat::Lzh => lzh_members(&mut input, set.total_size)?,
        ArchiveFormat::Arj => arj_members(&mut input, set.total_size)?,
        _ => uue_members(&mut input)?,
    };
    // The names are in the letters of the computer that made the archive, which it does not name.
    let names = decode_names(members.iter_mut().map(|m| (std::mem::take(&mut m.raw_name), false)).collect());
    for (member, name) in members.iter_mut().zip(names) {
        member.path = name;
    }
    members.retain(|m| normalize_archive_entry_path(&m.path).is_ok_and(|p| !p.is_empty()));
    Ok((input, members))
}

// ------------------------------------------------------------------ LZH

fn lzh_members(input: &mut Input<'_>, end: u64) -> Result<Vec<Member>, FlixRarError> {
    let mut all = Vec::new();
    loop {
        let header = match LhaHeader::read(input) {
            Ok(Some(header)) => header,
            Ok(None) => break,
            // What follows the last file can be anything.
            Err(_) if !all.is_empty() && input.stream_position()? >= end => break,
            Err(e) => return Err(bad(&e.to_string())),
        };
        let offset = input.stream_position()?;
        let next = offset.checked_add(header.compressed_size).filter(|n| *n <= end).ok_or_else(|| bad("the archive is cut off"))?;
        input.seek(SeekFrom::Start(next))?;
        let (mut dir, mut name) = (Vec::new(), header.filename.to_vec());
        for extra in header.iter_extra() {
            match extra {
                [1, data @ ..] => name = data.to_vec(),
                // 0xFF stands between the folders.
                [2, data @ ..] => dir = data.iter().map(|&b| if b == 0xFF { b'/' } else { b }).collect(),
                _ => {}
            }
        }
        // A comment can follow the name.
        if let Some(zero) = name.iter().position(|&b| b == 0) {
            name.truncate(zero);
        }
        if !dir.is_empty() && !dir.ends_with(b"/") && !dir.ends_with(b"\\") {
            dir.push(b'/');
        }
        dir.extend(name);
        let label = String::from_utf8_lossy(&header.compression).trim_matches('-').to_uppercase();
        all.push(Member {
            raw_name: dir,
            path: String::new(),
            dir: header.is_directory(),
            size: header.original_size,
            packed: header.compressed_size,
            modified: header.parse_last_modified().to_naive_local().map(|t| t.format("%Y-%m-%d %H:%M:%S").to_string()),
            offset,
            method: header.compression_method().map_or(Method::Unreadable("unknown LZH method"), Method::Lzh),
            label,
            sum: Sum::Crc16(header.file_crc),
        });
    }
    Ok(all)
}

// ------------------------------------------------------------------ ARJ

fn u16_at(data: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([data[at], data[at + 1]])
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]])
}

/// The next header; none at the end mark.
fn arj_header(input: &mut Input<'_>) -> Result<Option<Vec<u8>>, FlixRarError> {
    let mut start = [0; 4];
    input.read_exact(&mut start)?;
    if start[..2] != [0x60, 0xEA] {
        return Err(bad("no ARJ header"));
    }
    let size = usize::from(u16_at(&start, 2));
    if size == 0 {
        return Ok(None);
    }
    let mut data = vec![0; size];
    input.read_exact(&mut data)?;
    let mut sum = [0; 4];
    input.read_exact(&mut sum)?;
    // The part with fixed places says its own size.
    let fixed = usize::from(data[0]);
    if crc32fast::hash(&data) != u32::from_le_bytes(sum) || fixed < 28 || fixed > size {
        return Err(bad("wrong ARJ header"));
    }
    loop {
        let mut more = [0; 2];
        input.read_exact(&mut more)?;
        match u16::from_le_bytes(more) {
            0 => return Ok(Some(data)),
            n => input.seek_relative(i64::from(n) + 4)?,
        }
    }
}

fn arj_members(input: &mut Input<'_>, end: u64) -> Result<Vec<Member>, FlixRarError> {
    const LOCKED: u8 = 1;
    const GOES_ON: u8 = 4;
    const CONTINUED: u8 = 8;
    // The first one is of the archive itself.
    arj_header(input)?.ok_or_else(|| bad("no ARJ header"))?;
    let mut all = Vec::new();
    while let Some(h) = arj_header(input)? {
        let (os, flags, method, kind) = (h[3], h[4], h[5], h[6]);
        let (time, packed, size) = (u32_at(&h, 8), u64::from(u32_at(&h, 12)), u64::from(u32_at(&h, 16)));
        let offset = input.stream_position()?;
        let next = offset + packed;
        if next > end {
            return Err(bad("the archive is cut off"));
        }
        input.seek(SeekFrom::Start(next))?;
        // Files and folders; a label of a disk and the marks of chapters are neither.
        if !matches!(kind, 0 | 1 | 3) {
            continue;
        }
        let name = h[usize::from(h[0])..].split(|&b| b == 0).next().unwrap_or_default().to_vec();
        // Unix programs write the time as Unix does.
        let modified = if matches!(os, 2 | 8) { format_unix_timestamp(time.into()) } else { dos_time((time >> 16) as u16, time as u16) };
        all.push(Member {
            raw_name: name,
            path: String::new(),
            dir: kind == 3,
            size,
            packed,
            modified,
            offset,
            method: match method {
                _ if flags & LOCKED != 0 => Method::Unreadable("ARJ archives with a password"),
                _ if flags & (GOES_ON | CONTINUED) != 0 => Method::Unreadable("ARJ archives in several parts"),
                0..=4 => Method::Arj(method),
                _ => Method::Unreadable("unknown ARJ method"),
            },
            label: if method == 0 { "Store".to_owned() } else { format!("ARJ {method}") },
            sum: Sum::Crc32(u32_at(&h, 20)),
        });
    }
    Ok(all)
}

/// The fast method of ARJ (4).
struct ArjFast<R> {
    input: io::Bytes<R>,
    bits: u32,
    have: u32,
    window: Vec<u8>,
    at: usize,
    /// What is still to be repeated, and from how far back.
    left: usize,
    back: usize,
}

const ARJ_WINDOW: usize = 32 * 1024;

impl<R: Read> ArjFast<R> {
    fn new(input: R) -> Self {
        Self { input: input.bytes(), bits: 0, have: 0, window: vec![0; ARJ_WINDOW], at: 0, left: 0, back: 0 }
    }

    fn bits(&mut self, count: u32) -> io::Result<usize> {
        while self.have < count {
            let byte = self.input.next().ok_or(io::ErrorKind::UnexpectedEof)??;
            self.bits = self.bits << 8 | u32::from(byte);
            self.have += 8;
        }
        self.have -= count;
        Ok((self.bits >> self.have & ((1 << count) - 1)) as usize)
    }

    /// A number whose length in bits is told by ones before it.
    fn number(&mut self, mut width: u32, most: u32) -> io::Result<usize> {
        let mut base = 0;
        while width < most && self.bits(1)? == 1 {
            base += 1 << width;
            width += 1;
        }
        Ok(base + self.bits(width)?)
    }

    fn fill(&mut self, out: &mut [u8]) -> io::Result<()> {
        for to in out {
            if self.left == 0 {
                match self.number(0, 7)? {
                    0 => {
                        let byte = self.bits(8)? as u8;
                        self.window[self.at] = byte;
                        self.at = (self.at + 1) % ARJ_WINDOW;
                        *to = byte;
                        continue;
                    }
                    length => {
                        self.left = length + 2;
                        self.back = self.number(9, 13)? + 1;
                    }
                }
            }
            let byte = self.window[(self.at + ARJ_WINDOW - self.back) % ARJ_WINDOW];
            self.window[self.at] = byte;
            self.at = (self.at + 1) % ARJ_WINDOW;
            self.left -= 1;
            *to = byte;
        }
        Ok(())
    }
}

// ------------------------------------------------------------------ UUE

/// A line, or the first part of one that is far too long. Empty at the end.
fn line(input: &mut impl BufRead) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    input.take(4096).read_until(b'\n', &mut line)?;
    Ok(line)
}

/// How many bytes the line holds, as its first letter says.
fn uue_count(line: &[u8]) -> usize {
    match line.first() {
        Some(c @ 0x20..=0x60) => usize::from((c - 0x20) & 0x3F),
        _ => 0,
    }
}

fn uue_members(input: &mut Input<'_>) -> Result<Vec<Member>, FlixRarError> {
    let mut all = Vec::new();
    loop {
        let begin = line(input)?;
        if begin.is_empty() {
            break;
        }
        // "begin 644 name"; the words of a letter can stand around it.
        let Some(rest) = begin.trim_ascii_end().strip_prefix(b"begin ") else { continue };
        let Some(space) = rest.iter().position(|&b| b == b' ') else { continue };
        let (mode, name) = (&rest[..space], rest[space..].trim_ascii());
        if name.is_empty() || !(3..=6).contains(&mode.len()) || !mode.iter().all(|b| (b'0'..=b'7').contains(b)) {
            continue;
        }
        let offset = input.stream_position()?;
        let mut size = 0;
        loop {
            let at = input.stream_position()?;
            let line = line(input)?;
            if line.is_empty() {
                return Err(bad("the file is cut off"));
            }
            let count = uue_count(&line);
            if count == 0 {
                all.push(Member {
                    raw_name: name.to_vec(),
                    path: String::new(),
                    dir: false,
                    size,
                    packed: at - offset,
                    modified: None,
                    offset,
                    method: Method::Uue,
                    label: "UUE".to_owned(),
                    sum: Sum::None,
                });
                break;
            }
            size += count as u64;
        }
    }
    if all.is_empty() {
        return Err(bad("no file in it"));
    }
    Ok(all)
}

fn uue_line(line: &[u8]) -> Vec<u8> {
    let count = uue_count(line);
    // Spaces at the end get lost on the way, and stand for zeros.
    let mut letters = line.trim_ascii_end().iter().skip(1).map(|c| u32::from(c.wrapping_sub(0x20) & 0x3F));
    let mut out = Vec::with_capacity(count + 2);
    while out.len() < count {
        let four = (0..4).fold(0, |all, _| all << 6 | letters.next().unwrap_or(0));
        out.extend_from_slice(&four.to_be_bytes()[1..]);
    }
    out.truncate(count);
    out
}

// ------------------------------------------------------------------ reading a file

const CRC16: [u16; 256] = {
    let mut table = [0; 256];
    let mut n = 0;
    while n < 256 {
        let (mut sum, mut bit) = (n as u16, 0);
        while bit < 8 {
            sum = if sum & 1 == 1 { sum >> 1 ^ 0xA001 } else { sum >> 1 };
            bit += 1;
        }
        table[n] = sum;
        n += 1;
    }
    table
};

fn crc16(sum: u16, data: &[u8]) -> u16 {
    data.iter().fold(sum, |sum, byte| sum >> 8 ^ CRC16[usize::from(sum as u8 ^ byte)])
}

/// The unpacked file. At its end the checksum is compared.
struct Data<F> {
    fill: F,
    left: u64,
    crc16: u16,
    crc32: crc32fast::Hasher,
    want: Sum,
}

impl<F: FnMut(&mut [u8]) -> io::Result<()>> Read for Data<F> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.left.min(buf.len() as u64) as usize;
        let part = &mut buf[..count];
        if count > 0 {
            (self.fill)(part)?;
            self.left -= count as u64;
            match self.want {
                Sum::Crc16(_) => self.crc16 = crc16(self.crc16, part),
                Sum::Crc32(_) => self.crc32.update(part),
                Sum::None => {}
            }
        }
        let right = match self.want {
            Sum::Crc16(want) => want == self.crc16,
            Sum::Crc32(want) => want == self.crc32.clone().finalize(),
            Sum::None => true,
        };
        if self.left == 0 && !right {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "wrong checksum"));
        }
        Ok(count)
    }
}

fn data<'r>(input: &'r mut Input<'_>, member: &Member) -> Result<Box<dyn Read + 'r>, FlixRarError> {
    input.seek(SeekFrom::Start(member.offset))?;
    let packed = input.take(member.packed);
    let decode = |mut decoder: DecoderAny<io::Take<&'r mut _>>| move |out: &mut [u8]| decoder.fill_buffer(out).map_err(io::Error::from);
    fn whole<'r>(member: &Member, fill: impl FnMut(&mut [u8]) -> io::Result<()> + 'r) -> Box<dyn Read + 'r> {
        Box::new(Data { fill, left: member.size, crc16: 0, crc32: crc32fast::Hasher::new(), want: member.sum })
    }
    Ok(match member.method {
        Method::Lzh(method) => whole(member, decode(DecoderAny::new_from_compression(method, packed))),
        Method::Arj(0) => whole(member, decode(DecoderAny::PassthroughDecoder(PassthroughDecoder::new(packed)))),
        Method::Arj(4) => {
            let mut fast = ArjFast::new(packed);
            whole(member, move |out| fast.fill(out))
        }
        // The method of LZH with its largest window.
        Method::Arj(_) => whole(member, decode(DecoderAny::Lh7Decoder(Lh7Decoder::new(packed)))),
        Method::Uue => {
            let (mut lines, mut ready, mut at) = (packed, Vec::new(), 0);
            whole(member, move |out| {
                for to in out {
                    if at == ready.len() {
                        (ready, at) = (uue_line(&line(&mut lines)?), 0);
                    }
                    *to = *ready.get(at).ok_or(io::ErrorKind::UnexpectedEof)?;
                    at += 1;
                }
                Ok(())
            })
        }
        Method::Unreadable(what) => return Err(FlixRarError::UnsupportedFormat(what.to_owned())),
    })
}

// ------------------------------------------------------------------ what the program asks for

pub fn list_old(path: &Path, format: ArchiveFormat) -> Result<ArchiveListing, FlixRarError> {
    let set = resolve_volume_set(path)?;
    let cancel = CancelToken::new();
    let (_, members) = open(&set, format, &cancel)?;
    let entries = members
        .into_iter()
        .map(|m| make_entry(&m.path, m.dir, m.size, Some(m.packed), m.modified, false, Some(m.label), None))
        .collect::<Result<Vec<_>, _>>()?;
    build_listing_from_volumes(&set, format, entries)
}

#[allow(clippy::too_many_arguments)]
pub fn extract_old(
    path: &Path,
    dest: &Path,
    format: ArchiveFormat,
    selected: &[String],
    overwrite: bool,
    mark: &ZoneMark,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, FlixRarError> {
    cancel.check()?;
    let set = resolve_volume_set(path)?;
    let (mut input, members) = open(&set, format, cancel)?;
    let mut wanted = Vec::new();
    for member in &members {
        let norm = normalize_archive_entry_path(&member.path)?;
        if matches_selection(&norm, selected) {
            wanted.push((member, norm));
        }
    }
    let files = wanted.iter().filter(|(m, _)| !m.dir);
    tracker.set_totals(files.clone().count() as u64, files.fold(0u64, |sum, (m, _)| sum.saturating_add(m.size)));
    let mut room = Unpacker::new(dest, overwrite, mark, tracker, cancel)?;
    for (member, norm) in wanted {
        cancel.check()?;
        tracker.set_current_file(&norm);
        if member.dir {
            room.dir(&member.path)?;
            continue;
        }
        let place = room.place(&member.path)?;
        let mut from = data(&mut input, member)?;
        room.write(&place.path, member.size, time_of(member.modified.as_deref()), |out| {
            io::copy(&mut from, out).map(drop).map_err(FlixRarError::from)
        })?;
    }
    room.done();
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: dest.to_path_buf(),
        format,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
        volume_count: set.volume_count(),
        unmarked_files: 0,
        left_out: 0,
    })
}

pub fn test_old(path: &Path, format: ArchiveFormat, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<TestSummary, FlixRarError> {
    cancel.check()?;
    let set = resolve_volume_set(path)?;
    let (mut input, members) = open(&set, format, cancel)?;
    let files = members.iter().filter(|m| !m.dir);
    tracker.set_totals(files.clone().count() as u64, files.clone().fold(0u64, |sum, m| sum.saturating_add(m.size)));
    let (mut count, mut bytes) = (0, 0u64);
    for member in files {
        cancel.check()?;
        tracker.set_current_file(&member.path);
        let mut sink = TrackedWriter::new(io::sink(), tracker, cancel);
        bytes = bytes.saturating_add(io::copy(&mut data(&mut input, member)?, &mut sink)?);
        sink.flush()?;
        count += 1;
        tracker.inc_files(1);
    }
    tracker.finish();
    Ok(TestSummary {
        archive_path: path.to_path_buf(),
        format,
        files_tested: count,
        bytes_verified: bytes,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

pub fn preview_old(path: &Path, format: ArchiveFormat, entry: &str) -> Result<PreviewContent, FlixRarError> {
    let wanted = normalize_archive_entry_path(entry)?;
    let cancel = CancelToken::new();
    let (mut input, members) = open(&resolve_volume_set(path)?, format, &cancel)?;
    let member = members
        .iter()
        .find(|m| !m.dir && normalize_archive_entry_path(&m.path).is_ok_and(|p| p == wanted))
        .ok_or_else(|| FlixRarError::EntryNotFound(entry.to_owned()))?;
    let mut buf = Vec::new();
    data(&mut input, member)?.take(max_preview_bytes_for_entry(entry) as u64 + 1).read_to_end(&mut buf)?;
    Ok(build_preview(&wanted, &buf, member.size))
}
