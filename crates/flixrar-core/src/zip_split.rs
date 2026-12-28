//! ZIP archives in parts named `.z01`, `.z02`, ... and `.zip`, as WinRAR and WinZip make them.
//!
//! Put one after another, the parts are one ZIP, but its directory tells places as
//! "part 3, byte 120". [`joined_tail`] writes that directory again with places in the whole.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use crate::FlixRarError;

const EOCD: &[u8] = b"PK\x05\x06";
const EOCD64: &[u8] = b"PK\x06\x06";
const LOCATOR64: &[u8] = b"PK\x06\x07";
const ENTRY: &[u8] = b"PK\x01\x02";
const BIG: u64 = 0xFFFF_FFFF;

fn u16_at(b: &[u8], at: usize) -> u64 {
    u16::from_le_bytes([b[at], b[at + 1]]).into()
}

fn u32_at(b: &[u8], at: usize) -> u64 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]).into()
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u32_at(b, at) | u32_at(b, at + 4) << 32
}

fn bad(what: &str) -> FlixRarError {
    FlixRarError::InvalidInput(format!("damaged split ZIP archive: {what}"))
}

/// The end of the file with the end record of the ZIP in it, and where in it that begins.
fn end_record(path: &Path) -> io::Result<Option<(Vec<u8>, usize)>> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    // The record with its longest comment, and before it the locator of ZIP64.
    let take = len.min(22 + 65_535 + 20);
    file.seek(SeekFrom::Start(len - take))?;
    let mut tail = Vec::with_capacity(take as usize);
    file.take(take).read_to_end(&mut tail)?;
    let found = (0..(tail.len() + 1).saturating_sub(22))
        .rev()
        .find(|&i| tail[i..].starts_with(EOCD) && i + 22 + u16_at(&tail, i + 20) as usize <= tail.len());
    Ok(found.map(|i| (tail, i)))
}

/// How many parts a `.zip` says it has: 1 for a usual one.
pub(crate) fn parts_told(path: &Path) -> u64 {
    match end_record(path) {
        Ok(Some((tail, at))) => {
            let last = u16_at(&tail, at + 4);
            if last == 0xFFFF && at >= 20 && tail[at - 20..].starts_with(LOCATOR64) {
                u32_at(&tail, at - 4).max(1)
            } else if last == 0xFFFF {
                1
            } else {
                last + 1
            }
        }
        _ => 1,
    }
}

/// The directory and the end record with places in the parts put together, and where they go.
/// `starts` holds where each part begins; `read` reads from the parts put together.
pub(crate) fn joined_tail(
    last: &Path,
    starts: &[u64],
    total: u64,
    mut read: impl FnMut(u64, usize) -> io::Result<Vec<u8>>,
) -> Result<(u64, Vec<u8>), FlixRarError> {
    let (tail, at) = end_record(last)?.ok_or_else(|| bad("no end record"))?;
    let place = |part: u64, offset: u64| -> Result<u64, FlixRarError> {
        let start = usize::try_from(part).ok().and_then(|p| starts.get(p)).ok_or_else(|| bad("a part is missing"))?;
        start.checked_add(offset).filter(|p| *p <= total).ok_or_else(|| bad("a place outside the archive"))
    };

    let end = &tail[at..];
    let (mut part, mut count, mut size, mut offset) = (u16_at(end, 6), u16_at(end, 10), u32_at(end, 12), u32_at(end, 16));
    if at >= 20 && tail[at - 20..].starts_with(LOCATOR64) {
        let locator = &tail[at - 20..];
        let record = read(place(u32_at(locator, 4), u64_at(locator, 8))?, 56)?;
        if record.len() < 56 || !record.starts_with(EOCD64) {
            return Err(bad("no ZIP64 end record"));
        }
        (part, count, size, offset) = (u32_at(&record, 20), u64_at(&record, 32), u64_at(&record, 40), u64_at(&record, 48));
    }

    let begin = place(part, offset)?;
    if begin.checked_add(size).is_none_or(|e| e > total) {
        return Err(bad("the directory goes past the end"));
    }
    let old = read(begin, usize::try_from(size).map_err(|_| bad("the directory is too big"))?)?;
    let mut new = Vec::with_capacity(old.len() + 128);
    let mut rest = &old[..];
    for _ in 0..count {
        rest = entry(rest, &mut new, &place)?;
    }

    // Always with the ZIP64 records: no number is too big for them.
    let size = new.len() as u64;
    let record = begin + size;
    new.extend_from_slice(EOCD64);
    new.extend_from_slice(&44u64.to_le_bytes());
    new.extend_from_slice(&[45, 0, 45, 0]);
    new.extend_from_slice(&[0; 8]);
    for n in [count, count, size, begin] {
        new.extend_from_slice(&n.to_le_bytes());
    }
    new.extend_from_slice(LOCATOR64);
    new.extend_from_slice(&[0; 4]);
    new.extend_from_slice(&record.to_le_bytes());
    new.extend_from_slice(&1u32.to_le_bytes());
    new.extend_from_slice(EOCD);
    new.extend_from_slice(&[0; 4]);
    let short = (count.min(0xFFFF) as u16).to_le_bytes();
    new.extend_from_slice(&short);
    new.extend_from_slice(&short);
    new.extend_from_slice(&(size.min(BIG) as u32).to_le_bytes());
    new.extend_from_slice(&(begin.min(BIG) as u32).to_le_bytes());
    new.extend_from_slice(&end[20..22 + u16_at(end, 20) as usize]);
    Ok((begin, new))
}

/// Writes one entry of the directory again; gives what follows it.
fn entry<'a>(
    old: &'a [u8],
    new: &mut Vec<u8>,
    place: &impl Fn(u64, u64) -> Result<u64, FlixRarError>,
) -> Result<&'a [u8], FlixRarError> {
    if old.len() < 46 || !old.starts_with(ENTRY) {
        return Err(bad("the directory is cut off"));
    }
    let (name, extra, comment) = (u16_at(old, 28) as usize, u16_at(old, 30) as usize, u16_at(old, 32) as usize);
    let whole = 46 + name + extra + comment;
    if old.len() < whole {
        return Err(bad("the directory is cut off"));
    }
    let (mut packed, mut full) = (u32_at(old, 20), u32_at(old, 24));
    let (mut part, mut offset) = (u16_at(old, 34), u32_at(old, 42));

    let mut kept = Vec::with_capacity(extra);
    let mut fields = &old[46 + name..46 + name + extra];
    while fields.len() >= 4 {
        let len = 4 + u16_at(fields, 2) as usize;
        if len > fields.len() {
            break;
        }
        if u16_at(fields, 0) == 1 {
            let mut data = &fields[4..len];
            for (n, wide) in [(&mut full, BIG), (&mut packed, BIG), (&mut offset, BIG)] {
                if *n == wide && data.len() >= 8 {
                    *n = u64_at(data, 0);
                    data = &data[8..];
                }
            }
            if part == 0xFFFF && data.len() >= 4 {
                part = u32_at(data, 0);
            }
        } else {
            kept.extend_from_slice(&fields[..len]);
        }
        fields = &fields[len..];
    }

    let offset = place(part, offset)?;
    let mut wide = Vec::new();
    for n in [full, packed, offset] {
        if n >= BIG {
            wide.extend_from_slice(&n.to_le_bytes());
        }
    }
    if !wide.is_empty() {
        let mut field = vec![1, 0, wide.len() as u8, 0];
        field.extend_from_slice(&wide);
        field.extend_from_slice(&kept);
        kept = field;
    }
    let extra_len = u16::try_from(kept.len()).map_err(|_| bad("an entry with too much in it"))?;

    let from = new.len();
    new.extend_from_slice(&old[..46]);
    let head = &mut new[from..];
    head[20..24].copy_from_slice(&(packed.min(BIG) as u32).to_le_bytes());
    head[24..28].copy_from_slice(&(full.min(BIG) as u32).to_le_bytes());
    head[30..32].copy_from_slice(&extra_len.to_le_bytes());
    head[34..36].copy_from_slice(&[0, 0]);
    head[42..46].copy_from_slice(&(offset.min(BIG) as u32).to_le_bytes());
    new.extend_from_slice(&old[46..46 + name]);
    new.extend_from_slice(&kept);
    new.extend_from_slice(&old[46 + name + extra..whole]);
    Ok(&old[whole..])
}
