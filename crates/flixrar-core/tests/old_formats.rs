//! LZH, ARJ, UUE, .Z, .lz and the packing of large .zip files, which are only read.
//!
//! The .Z and .lz archives were made with `bsdtar`, the .zipx with 7-Zip, and the .lzh and .arj
//! with a small packer of our own; WinRAR and 7-Zip read those as well.

use flixrar_core::{
    ArchiveFormat, CancelToken, ExtractOptions, ExtractTarget, FlixRarError, NameEncoding, OperationSummary, ProgressTracker,
    archive_folder_stem, detect_format, extract_archive, list_archive, preview_entry, test_archive,
};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const ARABIC: &str = "تقرير.txt";
const SMALL: &str = "مرحبا من FlixRAR\n";

fn big() -> Vec<u8> {
    (0..5000).flat_map(|i| format!("line {} of the test file\n", i % 97).into_bytes()).collect()
}

fn uue(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = b"Hello,\nbegin with this: two files\n\n".to_vec();
    let letter = |n: u8| if n == 0 { b'`' } else { n + 0x20 };
    for (name, data) in files {
        out.extend(format!("begin 644 {name}\n").bytes());
        for line in data.chunks(45) {
            out.push(letter(line.len() as u8));
            for three in line.chunks(3) {
                let at = |i: usize| three.get(i).copied().unwrap_or(0);
                out.extend([at(0) >> 2, (at(0) & 3) << 4 | at(1) >> 4, (at(1) & 15) << 2 | at(2) >> 6, at(2) & 63].map(letter));
            }
            out.extend(b"\r\n");
        }
        out.extend(b"`\nend\n\n");
    }
    out
}

/// (file name, format, content) of an archive with `ARABIC` and `docs/big.txt`.
fn many_files() -> Vec<(&'static str, ArchiveFormat, Vec<u8>)> {
    vec![
        ("a.lzh", ArchiveFormat::Lzh, include_bytes!("data/a.lzh").to_vec()),
        ("two.lzh", ArchiveFormat::Lzh, include_bytes!("data/two.lzh").to_vec()),
        ("a.arj", ArchiveFormat::Arj, include_bytes!("data/a.arj").to_vec()),
        ("fast.arj", ArchiveFormat::Arj, include_bytes!("data/fast.arj").to_vec()),
        ("a.uue", ArchiveFormat::Uue, uue(&[(ARABIC, SMALL.as_bytes()), ("docs/big.txt", &big())])),
    ]
}

/// The same with `big.txt` alone, and where it is in the archive.
fn one_file() -> Vec<(&'static str, ArchiveFormat, Vec<u8>, &'static str)> {
    vec![
        ("big.txt.Z", ArchiveFormat::Z, include_bytes!("data/big.txt.Z").to_vec(), "big.txt"),
        ("big.tar.lz", ArchiveFormat::TarLz, include_bytes!("data/big.tar.lz").to_vec(), "docs/big.txt"),
        ("big.zipx", ArchiveFormat::Zip, include_bytes!("data/deflate64.zipx").to_vec(), "big.txt"),
    ]
}

fn write(dir: &TempDir, name: &str, data: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    fs::write(&path, data).unwrap();
    path
}

fn test(path: &Path) -> Result<u64, FlixRarError> {
    test_archive(path, None, &ProgressTracker::noop(""), &CancelToken::new()).map(|t| t.files_tested)
}

fn extract(path: &Path, out: &Path, chosen: &[String]) -> Result<OperationSummary, FlixRarError> {
    let opts = ExtractOptions {
        archive_path: path.to_path_buf(),
        target: ExtractTarget::Custom(out.to_path_buf()),
        password: None,
        selected_entries: chosen.to_vec(),
        overwrite: false,
        name_encoding: NameEncoding::Auto,
    };
    extract_archive(&opts, 0, &ProgressTracker::noop(""), &CancelToken::new())
}

#[test]
fn files_come_out_as_they_went_in() {
    let dir = TempDir::new().unwrap();
    for (name, format, data) in many_files() {
        let archive = write(&dir, name, &data);
        let listing = list_archive(&archive, None).unwrap();
        assert_eq!((listing.format, listing.entry_count, listing.folder_count), (format, 2, 1), "{name}");
        assert_eq!(listing.total_uncompressed, (SMALL.len() + big().len()) as u64, "{name}");
        assert_eq!(test(&archive).unwrap(), 2, "{name}");
        assert!(preview_entry(&archive, ARABIC, None).is_ok(), "{name}");
        if format != ArchiveFormat::Uue {
            let small = listing.entries.iter().find(|e| e.path == ARABIC).unwrap();
            assert!(small.modified.as_deref().unwrap().starts_with("2026-12-2"), "{name}: {:?}", small.modified);
        }
        let out = TempDir::new().unwrap();
        extract(&archive, out.path(), &[]).unwrap();
        assert_eq!(fs::read_to_string(out.path().join(ARABIC)).unwrap(), SMALL, "{name}");
        assert_eq!(fs::read(out.path().join("docs/big.txt")).unwrap(), big(), "{name}");
        let one = TempDir::new().unwrap();
        extract(&archive, one.path(), &["docs".to_owned()]).unwrap();
        assert!(!one.path().join(ARABIC).exists() && one.path().join("docs/big.txt").exists(), "{name}");
    }
    for (name, format, data, inside) in one_file() {
        let archive = write(&dir, name, &data);
        assert_eq!(list_archive(&archive, None).unwrap().format, format, "{name}");
        assert_eq!(test(&archive).unwrap(), 1, "{name}");
        assert!(preview_entry(&archive, inside, None).is_ok(), "{name}");
        let out = TempDir::new().unwrap();
        extract(&archive, out.path(), &[]).unwrap();
        assert_eq!(fs::read(out.path().join(inside)).unwrap(), big(), "{name}");
    }
}

#[test]
fn a_file_type_can_be_left_out() {
    let dir = TempDir::new().unwrap();
    let program = b"MZ".as_slice();
    let archive = write(&dir, "a.uue", &uue(&[("a.txt", b"a"), ("x.exe", program), ("Y.EXE.", program), ("exe", program)]));
    let out = TempDir::new().unwrap();
    extract(&archive, out.path(), &[flixrar_core::formats::leave_out("exe")]).unwrap();
    let mut names: Vec<_> = fs::read_dir(out.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["a.txt", "exe"]);
}

#[test]
fn formats_are_recognised_by_content_and_by_name() {
    let dir = TempDir::new().unwrap();
    for (name, format, data) in many_files().into_iter().chain(one_file().into_iter().map(|(n, f, d, _)| (n, f, d))) {
        // UUE is text: only its name tells.
        if format != ArchiveFormat::Uue {
            assert_eq!(detect_format(&write(&dir, "unknown.bin", &data)).unwrap(), format, "{name}");
        }
    }
    for (name, format) in [
        ("n.tar.lz", ArchiveFormat::TarLz),
        ("n.tlz", ArchiveFormat::TarLz),
        ("n.lz", ArchiveFormat::Lz),
        ("n.tar.Z", ArchiveFormat::TarZ),
        ("n.taz", ArchiveFormat::TarZ),
        ("n.Z", ArchiveFormat::Z),
        ("n.lzh", ArchiveFormat::Lzh),
        ("n.LHA", ArchiveFormat::Lzh),
        ("n.arj", ArchiveFormat::Arj),
        ("n.uue", ArchiveFormat::Uue),
        ("n.uu", ArchiveFormat::Uue),
        ("n.jar", ArchiveFormat::Zip),
        ("n.zipx", ArchiveFormat::Zip),
    ] {
        assert_eq!(detect_format(Path::new(name)).unwrap(), format, "{name}");
        assert_eq!(archive_folder_stem(Path::new(name)), "n", "{name}");
    }
}

#[test]
fn damaged_archives_give_an_error_and_do_not_panic() {
    // Each on a thread of its own: there are many ways to be damaged.
    std::thread::scope(|threads| {
        for (name, format, data) in many_files() {
            threads.spawn(move || {
                let dir = TempDir::new().unwrap();
                // A changed byte in the packed data is found by the checksum; UUE has none.
                if format != ArchiveFormat::Uue {
                    let mut data = data.clone();
                    let at = data.len() - 200;
                    data[at] ^= 0x55;
                    assert!(test(&write(&dir, name, &data)).is_err(), "{name}");
                }
                assert!(test(&write(&dir, name, &data[..data.len() / 2])).is_err(), "{name} cut in half");
                for at in (0..data.len()).step_by(if data.len() > 9000 { 3701 } else { 11 }) {
                    let mut data = data.clone();
                    data[at] ^= if at % 2 == 0 { 0xFF } else { 0x01 };
                    let archive = write(&dir, name, &data);
                    let _ = list_archive(&archive, None);
                    let _ = test(&archive);
                    let _ = test(&write(&dir, name, &data[..at]));
                }
            });
        }
        for (name, _, data, _) in one_file() {
            threads.spawn(move || {
                let dir = TempDir::new().unwrap();
                for at in (0..data.len()).step_by(if data.len() > 9000 { 101 } else { 29 }) {
                    let mut data = data.clone();
                    data[at] ^= 0xFF;
                    let _ = test(&write(&dir, name, &data));
                }
            });
        }
    });
}

#[test]
fn paths_cannot_leave_the_destination() {
    let dir = TempDir::new().unwrap();
    let archive = write(&dir, "a.uue", &uue(&[("..\\..\\evil.txt", b"x")]));
    let out = dir.path().join("x").join("y");
    let _ = extract(&archive, &out, &[]);
    assert!(!dir.path().join("evil.txt").exists());
}
