use std::io::Read;
use std::path::Path;

use crate::formats::tar_fmt::open_decoder;
use crate::progress::CancelToken;
use crate::volume::{MultiVolumeReader, VolumeSet, resolve_volume_set, strip_volume_suffix};
use crate::{ArchiveFormat, FlixRarError};

/// Detect archive format from magic bytes first (including across split volumes `.001` / `.part1.rar`),
/// falling back to extension when needed.
/// Distinguishes `.tar.gz`/`.tgz` vs single `.gz`, and the same for `.zst`, `.xz` and `.bz2`.
pub fn detect_format(path: &Path) -> Result<ArchiveFormat, FlixRarError> {
    if let Ok(vol_set) = resolve_volume_set(path) {
        if let Ok(Some(fmt)) = detect_by_magic_set(&vol_set) {
            return Ok(fmt);
        }
        return detect_by_extension(&vol_set.logical_archive_path);
    }
    detect_by_extension(path)
}

pub fn detect_by_extension(path: &Path) -> Result<ArchiveFormat, FlixRarError> {
    let raw_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let stripped = strip_volume_suffix(raw_name);
    let name = stripped.to_ascii_lowercase();

    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        return Ok(ArchiveFormat::TarGz);
    }
    if name.ends_with(".tar.zst") || name.ends_with(".tzst") {
        return Ok(ArchiveFormat::TarZst);
    }
    if is_tar_xz_name(&name) {
        return Ok(ArchiveFormat::TarXz);
    }
    if is_tar_bz2_name(&name) {
        return Ok(ArchiveFormat::TarBz2);
    }

    if is_tar_lz_name(&name) {
        return Ok(ArchiveFormat::TarLz);
    }
    if is_tar_z_name(&name) {
        return Ok(ArchiveFormat::TarZ);
    }

    match Path::new(&name)
        .extension()
        .and_then(|s| s.to_str())
    {
        // A program for Java and a newer .zip are .zip files inside.
        Some("zip" | "zipx" | "jar") => Ok(ArchiveFormat::Zip),
        Some("7z") => Ok(ArchiveFormat::SevenZ),
        Some("rar") => Ok(ArchiveFormat::Rar),
        Some("tar") => Ok(ArchiveFormat::Tar),
        Some("gz") => Ok(ArchiveFormat::Gz),
        Some("zst") | Some("zstd") => Ok(ArchiveFormat::Zst),
        Some("iso") => Ok(ArchiveFormat::Iso),
        Some("xz") => Ok(ArchiveFormat::Xz),
        Some("bz2") => Ok(ArchiveFormat::Bz2),
        Some("cab") => Ok(ArchiveFormat::Cab),
        Some("lz") => Ok(ArchiveFormat::Lz),
        Some("z") => Ok(ArchiveFormat::Z),
        Some("lzh" | "lha") => Ok(ArchiveFormat::Lzh),
        Some("arj") => Ok(ArchiveFormat::Arj),
        Some("uue" | "uu") => Ok(ArchiveFormat::Uue),
        _ => Err(FlixRarError::UnsupportedFormat(
            path.display().to_string(),
        )),
    }
}

fn is_tar_xz_name(lower: &str) -> bool {
    lower.ends_with(".tar.xz") || lower.ends_with(".txz")
}

fn is_tar_lz_name(lower: &str) -> bool {
    lower.ends_with(".tar.lz") || lower.ends_with(".tlz")
}

fn is_tar_z_name(lower: &str) -> bool {
    lower.ends_with(".tar.z") || lower.ends_with(".taz")
}

fn is_tar_bz2_name(lower: &str) -> bool {
    [".tar.bz2", ".tbz2", ".tbz"].iter().any(|suffix| lower.ends_with(suffix))
}

fn detect_by_magic_set(vol_set: &VolumeSet) -> Result<Option<ArchiveFormat>, FlixRarError> {
    let mut reader = MultiVolumeReader::open(vol_set)?;
    let mut head = [0u8; 512];
    let n = read_up_to(&mut reader, &mut head)?;
    let buf = &head[..n];

    // ZIP: PK\x03\x04, PK\x05\x06 (empty), PK\x07\x08 (spanned)
    if buf.len() >= 4
        && (buf.starts_with(b"PK\x03\x04")
            || buf.starts_with(b"PK\x05\x06")
            || buf.starts_with(b"PK\x07\x08"))
    {
        return Ok(Some(ArchiveFormat::Zip));
    }

    // 7z: 37 7A BC AF 27 1C
    if buf.starts_with(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
        return Ok(Some(ArchiveFormat::SevenZ));
    }

    // RAR4 (Rar!\x1A\x07\x00) or RAR5 (Rar!\x1A\x07\x01\x00)
    if buf.starts_with(b"Rar!\x1A\x07\x00") || buf.starts_with(b"Rar!\x1A\x07\x01\x00") {
        return Ok(Some(ArchiveFormat::Rar));
    }

    // CAB: MSCF and four reserved bytes that are always zero
    if buf.starts_with(b"MSCF\0\0\0\0") {
        return Ok(Some(ArchiveFormat::Cab));
    }

    // An ISO image starts with empty sectors (or a boot loader), so it is checked by name first.
    if vol_set.logical_archive_path.extension().is_some_and(|e| e.eq_ignore_ascii_case("iso"))
        && crate::formats::iso_fmt::is_iso(&vol_set.first_volume)
    {
        return Ok(Some(ArchiveFormat::Iso));
    }

    let lower = vol_set
        .logical_archive_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    // GZIP: 1F 8B -> check extension or inner tar header
    if buf.starts_with(&[0x1F, 0x8B]) {
        if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") || holds_tar(vol_set, ArchiveFormat::TarGz) {
            return Ok(Some(ArchiveFormat::TarGz));
        }
        return Ok(Some(ArchiveFormat::Gz));
    }

    // ZSTD: 28 B5 2F FD -> check extension or inner tar header
    if buf.starts_with(&[0x28, 0xB5, 0x2F, 0xFD]) {
        if lower.ends_with(".tar.zst") || lower.ends_with(".tzst") || holds_tar(vol_set, ArchiveFormat::TarZst) {
            return Ok(Some(ArchiveFormat::TarZst));
        }
        return Ok(Some(ArchiveFormat::Zst));
    }

    // XZ: FD 37 7A 58 5A 00 -> check extension or inner tar header
    if buf.starts_with(b"\xFD7zXZ\0") {
        if is_tar_xz_name(&lower) || holds_tar(vol_set, ArchiveFormat::TarXz) {
            return Ok(Some(ArchiveFormat::TarXz));
        }
        return Ok(Some(ArchiveFormat::Xz));
    }

    // BZIP2: "BZh", the level, and the mark of the first block (or of the end, when it is empty).
    // "BZh" alone is too short: a text can start with it.
    if buf.len() >= 10
        && buf.starts_with(b"BZh")
        && matches!(&buf[4..10], [0x31, 0x41, 0x59, 0x26, 0x53, 0x59] | [0x17, 0x72, 0x45, 0x38, 0x50, 0x90])
    {
        if is_tar_bz2_name(&lower) || holds_tar(vol_set, ArchiveFormat::TarBz2) {
            return Ok(Some(ArchiveFormat::TarBz2));
        }
        return Ok(Some(ArchiveFormat::Bz2));
    }

    // LZIP: "LZIP" and the version, which is 1
    if buf.starts_with(b"LZIP\x01") {
        if is_tar_lz_name(&lower) || holds_tar(vol_set, ArchiveFormat::TarLz) {
            return Ok(Some(ArchiveFormat::TarLz));
        }
        return Ok(Some(ArchiveFormat::Lz));
    }

    // The Unix program "compress": 1F 9D, and the most bits of a code
    if buf.len() >= 3 && buf.starts_with(&[0x1F, 0x9D]) && (9..=16).contains(&(buf[2] & 0x1F)) {
        if is_tar_z_name(&lower) || holds_tar(vol_set, ArchiveFormat::TarZ) {
            return Ok(Some(ArchiveFormat::TarZ));
        }
        return Ok(Some(ArchiveFormat::Z));
    }

    // LZH: the size of the header and its checksum come before the method, "-lh5-"
    if buf.len() > 21 && (buf[2..].starts_with(b"-lh") || buf[2..].starts_with(b"-lz")) && buf[6] == b'-' && buf[20] <= 3 {
        return Ok(Some(ArchiveFormat::Lzh));
    }

    // ARJ: 60 EA, the size of the header, and 2 for the header of the archive itself
    if buf.len() > 10 && buf.starts_with(&[0x60, 0xEA]) && u16::from_le_bytes([buf[2], buf[3]]) <= 2600 && buf[10] == 2 {
        return Ok(Some(ArchiveFormat::Arj));
    }

    // TAR: "ustar" at offset 257
    if buf.len() >= 263 && &buf[257..262] == b"ustar" {
        return Ok(Some(ArchiveFormat::Tar));
    }

    Ok(None)
}

fn read_up_to<R: Read>(reader: &mut R, buf: &mut [u8]) -> Result<usize, FlixRarError> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..])? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}

/// Whether the unpacked data starts with a tar header. `format` chooses the decoder.
fn holds_tar(vol_set: &VolumeSet, format: ArchiveFormat) -> bool {
    let cancel = CancelToken::new();
    let Ok(mut decoder) = open_decoder(vol_set, format, None, &cancel) else {
        return false;
    };
    let mut inner = [0u8; 265];
    read_exact_prefix(&mut decoder, &mut inner) && &inner[257..262] == b"ustar"
}

fn read_exact_prefix<R: Read>(reader: &mut R, buf: &mut [u8]) -> bool {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => return false,
            Ok(n) => filled += n,
            Err(_) => return false,
        }
    }
    true
}

/// Strip multi-volume and archive compound extensions for "Extract to [Folder Name]" mode.
pub fn archive_folder_stem(path: &Path) -> String {
    let raw_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("archive");
    let stripped = strip_volume_suffix(raw_name);
    let name = stripped.as_str();
    let lower = name.to_ascii_lowercase();
    for suffix in [
        ".tar.gz", ".tar.zst", ".tar.xz", ".tar.bz2", ".tgz", ".tzst", ".txz", ".tbz2", ".tbz", ".tar.lz",
        ".tlz", ".tar.z", ".taz", ".zipx", ".zip", ".jar", ".7z",
        ".rar", ".tar", ".gz", ".zst", ".iso", ".xz", ".bz2", ".cab", ".lz", ".z", ".lzh", ".lha", ".arj",
        ".uue", ".uu",
    ] {
        if lower.ends_with(suffix) && name.len() > suffix.len() {
            return name[..name.len() - suffix.len()].to_owned();
        }
    }
    Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("archive")
        .to_owned()
}
