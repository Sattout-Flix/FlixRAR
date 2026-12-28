//! Read-only ISO disc images: UDF (Windows and DVD images), Joliet and plain ISO 9660.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crate::FlixRarError;
use crate::formats::{build_listing_from_volumes, make_entry, matches_selection};
use crate::model::{ArchiveFormat, ArchiveListing, OperationSummary, PreviewContent, TestSummary};
use crate::preview::{build_preview, max_preview_bytes_for_entry};
use crate::progress::{CancelToken, ProgressTracker, TrackedWriter};
use crate::security::normalize_archive_entry_path;
use crate::unpack::{Unpacker, time_of};
use crate::volume::resolve_volume_set;
use crate::zone_mark::ZoneMark;

const SECTOR: u64 = 2048;
/// Limits that keep a damaged or hostile image from using all memory.
const MAX_ENTRIES: usize = 500_000;
const MAX_DIR_BYTES: u64 = 64 * 1024 * 1024;
const MAX_DEPTH: usize = 64;

/// A run of bytes of one file. `start` is `None` for a hole, which reads as zeros.
#[derive(Clone, Copy)]
struct Extent {
    start: Option<u64>,
    len: u64,
}

struct Node {
    path: String,
    is_dir: bool,
    size: u64,
    modified: Option<String>,
    extents: Vec<Extent>,
    /// Small UDF files keep their data inside the file entry itself.
    inline: Option<Vec<u8>>,
}

/// The date as the clock of this computer has it. `east` is the minutes the zone is ahead.
fn local_time(year: i32, rest: &[u8], east: i64) -> Option<String> {
    let time = chrono::NaiveDate::from_ymd_opt(year, rest[0].into(), rest[1].into())?
        .and_hms_opt(rest[2].into(), rest[3].into(), rest[4].into())?
        .checked_sub_signed(chrono::Duration::minutes(east))?;
    super::format_unix_timestamp(u64::try_from(time.and_utc().timestamp()).ok()?)
}

fn iso_time(raw: &[u8]) -> Option<String> {
    local_time(1900 + i32::from(raw[0]), &raw[1..6], i64::from(raw[6] as i8) * 15)
}

fn udf_time(raw: &[u8]) -> Option<String> {
    // The low 12 bits are signed; -2047 says that no zone is known.
    let zone = i64::from(((u16le(raw, 0) << 4) as i16) >> 4);
    let year = i16::from_le_bytes([raw[2], raw[3]]);
    local_time(year.into(), &raw[4..9], if zone == -2047 { 0 } else { zone })
}

fn bad(what: &str) -> FlixRarError {
    FlixRarError::InvalidInput(format!("damaged or unsupported ISO image: {what}"))
}

/// True when the file holds an ISO 9660 or UDF volume.
pub fn is_iso(path: &Path) -> bool {
    let Ok(mut f) = File::open(path) else { return false };
    let mut id = [0u8; 6];
    (16..20u64).any(|sector| {
        f.seek(SeekFrom::Start(sector * SECTOR)).is_ok()
            && f.read_exact(&mut id).is_ok()
            && matches!(&id[1..6], b"CD001" | b"BEA01" | b"NSR02" | b"NSR03")
    })
}

struct Image {
    file: File,
    len: u64,
}

impl Image {
    fn read(&mut self, offset: u64, len: usize) -> Result<Vec<u8>, FlixRarError> {
        if offset.checked_add(len as u64).is_none_or(|end| end > self.len) {
            return Err(bad("data points past the end of the file"));
        }
        let mut buf = vec![0; len];
        self.file.seek(SeekFrom::Start(offset))?;
        self.file.read_exact(&mut buf)?;
        Ok(buf)
    }

    fn sector(&mut self, number: u64) -> Result<Vec<u8>, FlixRarError> {
        self.read(number.saturating_mul(SECTOR), SECTOR as usize)
    }

    fn read_extents(&mut self, extents: &[Extent], size: u64) -> Result<Vec<u8>, FlixRarError> {
        if size > MAX_DIR_BYTES {
            return Err(bad("directory is too large"));
        }
        let mut out = Vec::new();
        self.copy(extents, size, &mut out)?;
        Ok(out)
    }

    /// Writes at most `size` bytes of a file.
    fn copy(&mut self, extents: &[Extent], size: u64, out: &mut dyn Write) -> Result<u64, FlixRarError> {
        let mut left = size;
        for e in extents {
            let take = e.len.min(left);
            let copied = match e.start {
                Some(start) => {
                    self.file.seek(SeekFrom::Start(start))?;
                    io::copy(&mut (&mut self.file).take(take), out)?
                }
                None => io::copy(&mut io::repeat(0).take(take), out)?,
            };
            if copied != take {
                return Err(bad("the image is cut short"));
            }
            left -= take;
            if left == 0 {
                break;
            }
        }
        Ok(size - left)
    }
}

fn u16le(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2).map_or(0, |s| u16::from_le_bytes(s.try_into().unwrap()))
}
fn u32le(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |s| u32::from_le_bytes(s.try_into().unwrap()))
}
fn u64le(b: &[u8], at: usize) -> u64 {
    b.get(at..at + 8).map_or(0, |s| u64::from_le_bytes(s.try_into().unwrap()))
}

fn join(parent: &str, name: &str) -> Option<String> {
    // A name must stay one path part.
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\', '\0']) {
        return None;
    }
    Some(if parent.is_empty() { name.to_owned() } else { format!("{parent}/{name}") })
}

// ---------------------------------------------------------------- ISO 9660 / Joliet

fn utf16be(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

/// Returns the root directory record and whether the names are Joliet (UTF-16).
fn iso_root(img: &mut Image) -> Result<(Vec<u8>, bool), FlixRarError> {
    let mut primary = None;
    for n in 16..48 {
        let d = img.sector(n)?;
        if &d[1..6] != b"CD001" || d[0] == 255 {
            break;
        }
        let joliet = d[0] == 2 && matches!(&d[88..91], b"%/@" | b"%/C" | b"%/E");
        if joliet {
            return Ok((d[156..190].to_vec(), true));
        }
        if d[0] == 1 {
            primary = Some(d[156..190].to_vec());
        }
    }
    primary.map(|r| (r, false)).ok_or_else(|| bad("no volume descriptor"))
}

fn read_iso9660(img: &mut Image) -> Result<Vec<Node>, FlixRarError> {
    let (root, joliet) = iso_root(img)?;
    let mut nodes = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut queue = vec![(String::new(), u32le(&root, 2), u32le(&root, 10), 0usize)];
    while let Some((parent, lba, len, depth)) = queue.pop() {
        if depth > MAX_DEPTH || !seen.insert(lba) {
            continue;
        }
        let dir = img.read_extents(&[Extent { start: Some(u64::from(lba) * SECTOR), len: len.into() }], len.into())?;
        let mut at = 0;
        // A large file is stored as several records in a row.
        let mut pending: Option<Node> = None;
        while at + 33 <= dir.len() {
            let size = dir[at] as usize;
            if size == 0 {
                at = (at / SECTOR as usize + 1) * SECTOR as usize;
                continue;
            }
            let Some(rec) = dir.get(at..at + size).filter(|r| r.len() >= 33) else { break };
            at += size;
            let name_len = rec[32] as usize;
            let Some(raw) = rec.get(33..33 + name_len) else { break };
            if name_len == 1 && raw[0] <= 1 {
                continue;
            }
            let mut name = if joliet { utf16be(raw) } else { String::from_utf8_lossy(raw).into_owned() };
            let flags = rec[25];
            let is_dir = flags & 2 != 0;
            if !is_dir {
                if let Some(i) = name.rfind(';') {
                    name.truncate(i);
                }
                if !joliet && name.ends_with('.') {
                    name.pop();
                }
            }
            let Some(path) = join(&parent, &name) else { continue };
            let extent_len = u64::from(u32le(rec, 10));
            let extent = Extent { start: Some(u64::from(u32le(rec, 2)) * SECTOR), len: extent_len };
            if is_dir {
                queue.push((path.clone(), u32le(rec, 2), u32le(rec, 10), depth + 1));
            }
            let node = pending.get_or_insert(Node { path, is_dir, size: 0, modified: iso_time(&rec[18..25]), extents: Vec::new(), inline: None });
            node.extents.push(extent);
            if !is_dir {
                node.size += extent_len;
            }
            if flags & 0x80 == 0 {
                nodes.extend(pending.take());
            }
            if nodes.len() > MAX_ENTRIES {
                return Err(bad("too many files"));
            }
        }
    }
    Ok(nodes)
}

// ---------------------------------------------------------------- UDF

struct Udf {
    /// Byte offset of the physical partition.
    base: u64,
    /// UDF 2.50 keeps directories in a metadata file: its extents, when present.
    metadata: Option<Vec<Extent>>,
    /// Partition reference number of the metadata partition.
    metadata_ref: u16,
}

impl Udf {
    /// Byte offset of a logical block of one partition.
    fn offset(&self, block: u32, part: u16) -> Result<u64, FlixRarError> {
        let byte = u64::from(block) * SECTOR;
        match &self.metadata {
            Some(meta) if part == self.metadata_ref => {
                let mut at = byte;
                for e in meta {
                    if at < e.len {
                        return e.start.map(|s| s + at).ok_or_else(|| bad("hole in metadata"));
                    }
                    at -= e.len;
                }
                Err(bad("block outside the metadata partition"))
            }
            _ => Ok(self.base + byte),
        }
    }

    /// Parses a File Entry: (is a directory, size, extents, inline data).
    #[allow(clippy::type_complexity)]
    fn entry(
        &self,
        img: &mut Image,
        block: u32,
        part: u16,
    ) -> Result<(bool, u64, Option<String>, Vec<Extent>, Option<Vec<u8>>), FlixRarError> {
        let offset = self.offset(block, part)?;
        let fe = img.read(offset, SECTOR as usize)?;
        let (ea_at, header, time_at) = match u16le(&fe, 0) {
            261 => (168, 176, 84),
            266 => (208, 216, 92),
            _ => return Err(bad("unknown file entry")),
        };
        let is_dir = fe[27] == 4;
        let size = u64le(&fe, 56);
        let modified = udf_time(&fe[time_at..time_at + 12]);
        let ea = u32le(&fe, ea_at) as usize;
        let ad_len = u32le(&fe, ea_at + 4) as usize;
        let start = header + ea;
        let mut ads = fe
            .get(start..start.saturating_add(ad_len))
            .ok_or_else(|| bad("file entry is too long"))?
            .to_vec();
        let kind = u16le(&fe, 34) & 7;
        if kind == 3 {
            ads.truncate(usize::try_from(size).unwrap_or(usize::MAX));
            return Ok((is_dir, size, modified, Vec::new(), Some(ads)));
        }
        let step = match kind {
            0 => 8,
            1 => 16,
            _ => return Err(bad("unsupported allocation type")),
        };
        let mut extents = Vec::new();
        let mut followed = 0;
        let mut i = 0;
        while i + step <= ads.len() {
            let raw = u32le(&ads, i);
            let len = u64::from(raw & 0x3FFF_FFFF);
            let (lb, pr) = if step == 8 { (u32le(&ads, i + 4), part) } else { (u32le(&ads, i + 4), u16le(&ads, i + 8)) };
            i += step;
            if len == 0 {
                break;
            }
            match raw >> 30 {
                0 => extents.push(Extent { start: Some(self.offset(lb, pr)?), len }),
                3 => {
                    // The list goes on in another block (Allocation Extent Descriptor).
                    followed += 1;
                    if followed > 4096 {
                        return Err(bad("endless allocation list"));
                    }
                    let at = self.offset(lb, pr)?;
                    let next = img.read(at, SECTOR as usize)?;
                    let n = u32le(&next, 20) as usize;
                    ads = next.get(24..24usize.saturating_add(n)).ok_or_else(|| bad("bad allocation list"))?.to_vec();
                    i = 0;
                }
                _ => extents.push(Extent { start: None, len }),
            }
        }
        Ok((is_dir, size, modified, extents, None))
    }
}

fn udf_name(raw: &[u8]) -> String {
    match raw.split_first() {
        Some((8, rest)) => rest.iter().map(|&b| b as char).collect(),
        Some((16, rest)) => utf16be(rest),
        _ => String::new(),
    }
}

/// `None` when the image has no UDF volume.
fn read_udf(img: &mut Image) -> Result<Option<Vec<Node>>, FlixRarError> {
    let Ok(anchor) = img.sector(256) else { return Ok(None) };
    if u16le(&anchor, 0) != 2 {
        return Ok(None);
    }
    let count = u64::from(u32le(&anchor, 16)) / SECTOR;
    let first = u64::from(u32le(&anchor, 20));
    let mut partitions = Vec::new();
    let mut lvd = None;
    for n in 0..count.min(64) {
        let d = img.sector(first + n)?;
        match u16le(&d, 0) {
            5 => partitions.push((u16le(&d, 22), u64::from(u32le(&d, 188)) * SECTOR)),
            6 => lvd = Some(d),
            8 => break,
            _ => {}
        }
    }
    let lvd = lvd.ok_or_else(|| bad("no logical volume"))?;
    if u32le(&lvd, 212) != SECTOR as u32 {
        return Err(bad("unsupported block size"));
    }
    let base_of = |number: u16| partitions.iter().find(|p| p.0 == number).map(|p| p.1);
    let mut udf = Udf { base: 0, metadata: None, metadata_ref: 0 };
    let mut metadata_file = None;
    let mut at = 440;
    for index in 0..u32le(&lvd, 268).min(8) as u16 {
        let (kind, len) = (lvd.get(at).copied(), lvd.get(at + 1).copied().unwrap_or(0) as usize);
        match kind {
            Some(1) => udf.base = base_of(u16le(&lvd, at + 4)).ok_or_else(|| bad("missing partition"))?,
            Some(2) if lvd.get(at + 5..at + 28) == Some(&b"*UDF Metadata Partition"[..]) => {
                udf.metadata_ref = index;
                metadata_file = Some(u32le(&lvd, at + 40));
            }
            _ => return Err(bad("unsupported partition type")),
        }
        if len == 0 {
            break;
        }
        at += len;
    }
    if let Some(block) = metadata_file {
        let (_, _, _, extents, _) = udf.entry(img, block, u16::MAX)?;
        udf.metadata = Some(extents);
    }

    // The File Set Descriptor gives the root directory.
    let fsd_at = udf.offset(u32le(&lvd, 252), u16le(&lvd, 256))?;
    let fsd = img.read(fsd_at, SECTOR as usize)?;
    if u16le(&fsd, 0) != 256 {
        return Err(bad("no file set"));
    }

    let mut nodes = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut queue = vec![(String::new(), u32le(&fsd, 404), u16le(&fsd, 408), 0usize)];
    while let Some((parent, block, part, depth)) = queue.pop() {
        if depth > MAX_DEPTH || !seen.insert((block, part)) {
            continue;
        }
        let (_, size, _, extents, inline) = udf.entry(img, block, part)?;
        let dir = match inline {
            Some(data) => data,
            None => img.read_extents(&extents, size)?,
        };
        let mut at = 0;
        while at + 38 <= dir.len() && u16le(&dir, at) == 257 {
            let flags = dir[at + 18];
            let name_len = dir[at + 19] as usize;
            let (lb, pr) = (u32le(&dir, at + 24), u16le(&dir, at + 28));
            let use_len = u16le(&dir, at + 36) as usize;
            let name_at = at + 38 + use_len;
            let Some(raw) = dir.get(name_at..name_at + name_len) else { break };
            at += (38 + use_len + name_len).div_ceil(4) * 4;
            // Deleted entries and the link to the parent folder.
            if flags & 0x0C != 0 {
                continue;
            }
            let Some(path) = join(&parent, &udf_name(raw)) else { continue };
            let (is_dir, size, modified, extents, inline) = udf.entry(img, lb, pr)?;
            if is_dir {
                queue.push((path.clone(), lb, pr, depth + 1));
            }
            nodes.push(Node { path, is_dir, size: if is_dir { 0 } else { size }, modified, extents, inline });
            if nodes.len() > MAX_ENTRIES {
                return Err(bad("too many files"));
            }
        }
    }
    Ok(Some(nodes))
}

// ---------------------------------------------------------------- operations

fn open(path: &Path) -> Result<(Image, Vec<Node>), FlixRarError> {
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut img = Image { file, len };
    // UDF comes first: its images often carry an ISO 9660 part that only holds a notice.
    let mut nodes = match read_udf(&mut img) {
        Ok(Some(nodes)) => nodes,
        Ok(None) => read_iso9660(&mut img)?,
        Err(udf) => read_iso9660(&mut img).map_err(|_| udf)?,
    };
    nodes.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((img, nodes))
}

fn write_node(img: &mut Image, node: &Node, out: &mut dyn Write) -> Result<u64, FlixRarError> {
    if let Some(data) = &node.inline {
        out.write_all(data)?;
        return Ok(data.len() as u64);
    }
    let written = img.copy(&node.extents, node.size, out)?;
    if written != node.size {
        return Err(bad("file data is missing"));
    }
    Ok(written)
}

pub fn list_iso(path: &Path) -> Result<ArchiveListing, FlixRarError> {
    let (_, nodes) = open(path)?;
    let mut entries = Vec::with_capacity(nodes.len());
    for n in &nodes {
        let norm = normalize_archive_entry_path(&n.path)?;
        entries.push(make_entry(&norm, n.is_dir, n.size, Some(n.size), n.modified.clone(), false, None, None)?);
    }
    build_listing_from_volumes(&resolve_volume_set(path)?, ArchiveFormat::Iso, entries)
}

#[allow(clippy::too_many_arguments)]
pub fn extract_iso(
    path: &Path,
    dest: &Path,
    selected: &[String],
    overwrite: bool,
    mark: &ZoneMark,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, FlixRarError> {
    cancel.check()?;
    let (mut img, nodes) = open(path)?;
    let wanted: Vec<(&Node, String)> = nodes
        .iter()
        .map(|n| Ok((n, normalize_archive_entry_path(&n.path)?)))
        .collect::<Result<Vec<_>, FlixRarError>>()?
        .into_iter()
        .filter(|(_, norm)| matches_selection(norm, selected))
        .collect();
    let files = wanted.iter().filter(|(n, _)| !n.is_dir).count() as u64;
    let bytes = wanted.iter().fold(0u64, |sum, (n, _)| sum.saturating_add(n.size));
    tracker.set_totals(files, bytes);
    let mut room = Unpacker::new(dest, overwrite, mark, tracker, cancel)?;
    for (node, norm) in wanted {
        cancel.check()?;
        tracker.set_current_file(&norm);
        if node.is_dir {
            room.dir(&node.path)?;
            continue;
        }
        let place = room.place(&node.path)?;
        room.write(&place.path, node.size, time_of(node.modified.as_deref()), |out| {
            write_node(&mut img, node, out).map(drop)
        })?;
    }
    room.done();
    tracker.finish();
    let snap = tracker.snapshot();
    Ok(OperationSummary {
        output_path: dest.to_path_buf(),
        format: ArchiveFormat::Iso,
        files_processed: snap.files_done,
        bytes_processed: snap.bytes_done,
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
        volume_count: 1,
        unmarked_files: 0,
        left_out: 0,
    })
}

pub fn test_iso(path: &Path, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<TestSummary, FlixRarError> {
    let (mut img, nodes) = open(path)?;
    let mut files = 0;
    let mut bytes = 0u64;
    for node in nodes.iter().filter(|n| !n.is_dir) {
        cancel.check()?;
        tracker.set_current_file(&node.path);
        let mut sink = TrackedWriter::new(io::sink(), tracker, cancel);
        bytes = bytes.saturating_add(write_node(&mut img, node, &mut sink)?);
        files += 1;
        tracker.inc_files(1);
    }
    tracker.finish();
    Ok(TestSummary {
        archive_path: path.to_path_buf(),
        format: ArchiveFormat::Iso,
        files_tested: files,
        bytes_verified: bytes,
        elapsed_ms: tracker.elapsed().as_millis() as u64,
        ok: true,
    })
}

pub fn preview_iso(path: &Path, entry: &str) -> Result<PreviewContent, FlixRarError> {
    let wanted = normalize_archive_entry_path(entry)?;
    let (mut img, nodes) = open(path)?;
    let node = nodes
        .iter()
        .find(|n| !n.is_dir && normalize_archive_entry_path(&n.path).is_ok_and(|p| p == wanted))
        .ok_or_else(|| FlixRarError::EntryNotFound(entry.to_owned()))?;
    let max = max_preview_bytes_for_entry(entry) as u64;
    let buf = match &node.inline {
        Some(data) => data.clone(),
        None => {
            let mut buf = Vec::new();
            img.copy(&node.extents, node.size.min(max + 1), &mut buf)?;
            buf
        }
    };
    Ok(build_preview(&wanted, &buf, node.size))
}
