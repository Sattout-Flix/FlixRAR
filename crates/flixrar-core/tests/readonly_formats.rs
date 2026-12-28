//! The formats that are only read: .tar.xz, .xz, .tar.bz2, .bz2 and .cab.
//!
//! The archives below were made with GNU tar, `bsdtar` and `makecab`, so they do not depend on the
//! libraries that are tested here.

use base64::Engine;
use flixrar_core::{
    ArchiveFormat, CancelToken, CompressionLevel, CreateOptions, ExtractOptions, ExtractTarget, FlixRarError,
    NameEncoding, OperationSummary, PreviewContent, ProgressTracker, archive_folder_stem, create_archive,
    detect_format, extract_archive, list_archive, preview_entry, test_archive,
};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const ARABIC: &str = "تقرير.txt";
const SMALL: &str = "مرحبا من FlixRAR\n";

/// Longer than three blocks of a cabinet, which are 32 KiB each.
fn big() -> String {
    (0..5000).map(|i| format!("line {} of the test file\n", i % 97)).collect()
}

fn decode(text: &str) -> Vec<u8> {
    let text: String = text.split_whitespace().collect();
    base64::engine::general_purpose::STANDARD.decode(text).unwrap()
}

/// `makecab` cannot write names outside the code page of the system, so the name is put in here.
/// Names are not part of any checksum.
fn cab(text: &str, name: &str) -> Vec<u8> {
    let mut data = decode(text);
    let at = data.windows(14).position(|w| w == b"0123456789.txt").unwrap();
    data[at..at + 14].copy_from_slice(name.as_bytes());
    // The attribute that marks a name as UTF-8.
    data[at - 2] |= 0x80;
    data
}

/// (file name, format, content) of an archive with `ARABIC` and `docs/big.txt`.
fn many_files() -> [(&'static str, ArchiveFormat, Vec<u8>); 4] {
    [
        ("a.tar.xz", ArchiveFormat::TarXz, decode(TAR_XZ)),
        ("a.tar.bz2", ArchiveFormat::TarBz2, decode(TAR_BZ2)),
        ("mszip.cab", ArchiveFormat::Cab, cab(MSZIP_CAB, ARABIC)),
        ("lzx.cab", ArchiveFormat::Cab, cab(LZX_CAB, ARABIC)),
    ]
}

/// The same for an archive of one file, which has the content of `big`.
fn one_file() -> [(&'static str, ArchiveFormat, Vec<u8>); 2] {
    [
        ("تقرير.txt.xz", ArchiveFormat::Xz, decode(XZ)),
        ("تقرير.txt.bz2", ArchiveFormat::Bz2, decode(BZ2)),
    ]
}

fn all() -> Vec<(&'static str, ArchiveFormat, Vec<u8>)> {
    many_files().into_iter().chain(one_file()).collect()
}

fn write(dir: &TempDir, name: &str, data: &[u8]) -> PathBuf {
    let path = dir.path().join(name);
    fs::write(&path, data).unwrap();
    path
}

fn extract(archive: &Path, to: &Path, selected: &[&str]) -> Result<OperationSummary, FlixRarError> {
    extract_with(archive, to, selected, &ProgressTracker::noop("extract"), &CancelToken::new())
}

fn extract_with(
    archive: &Path,
    to: &Path,
    selected: &[&str],
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, FlixRarError> {
    let opts = ExtractOptions {
        archive_path: archive.to_path_buf(),
        target: ExtractTarget::Custom(to.to_path_buf()),
        password: None,
        selected_entries: selected.iter().map(|s| (*s).to_owned()).collect(),
        overwrite: false,
        name_encoding: NameEncoding::Auto,
    };
    extract_archive(&opts, 1, tracker, cancel)
}

fn test(archive: &Path) -> Result<flixrar_core::TestSummary, FlixRarError> {
    test_archive(archive, None, &ProgressTracker::noop("test"), &CancelToken::new())
}

#[test]
fn archives_are_listed_tested_previewed_and_extracted() {
    let dir = TempDir::new().unwrap();
    for (name, format, data) in many_files() {
        let archive = write(&dir, name, &data);
        let listing = list_archive(&archive, None).unwrap();
        assert_eq!(listing.format, format, "{name}");
        let mut files: Vec<_> = listing.entries.iter().filter(|e| !e.is_dir).map(|e| (&*e.path, e.size)).collect();
        files.sort();
        assert_eq!(files, [("docs/big.txt", big().len() as u64), (ARABIC, SMALL.len() as u64)], "{name}");
        assert!(listing.entries.iter().all(|e| e.modified.is_some()), "{name}");

        let tested = test(&archive).unwrap();
        assert!(tested.ok, "{name}");
        assert_eq!(tested.files_tested, 2, "{name}");
        assert_eq!(tested.bytes_verified, (big().len() + SMALL.len()) as u64, "{name}");

        match preview_entry(&archive, ARABIC, None).unwrap() {
            PreviewContent::Text { text, .. } => assert_eq!(text, SMALL, "{name}"),
            other => panic!("{name}: {other:?}"),
        }

        let out = dir.path().join(format!("{name}-all"));
        assert_eq!(extract(&archive, &out, &[]).unwrap().files_processed, 2, "{name}");
        assert_eq!(fs::read_to_string(out.join(ARABIC)).unwrap(), SMALL, "{name}");
        assert_eq!(fs::read_to_string(out.join("docs/big.txt")).unwrap(), big(), "{name}");
        assert!(matches!(extract(&archive, &out, &[]), Err(FlixRarError::AlreadyExists(_))), "{name}");

        let out = dir.path().join(format!("{name}-one"));
        assert_eq!(extract(&archive, &out, &["docs"]).unwrap().files_processed, 1, "{name}");
        assert_eq!(fs::read_to_string(out.join("docs/big.txt")).unwrap(), big(), "{name}");
        assert!(!out.join(ARABIC).exists(), "{name}");
    }
}

#[test]
fn single_files_are_listed_tested_previewed_and_extracted() {
    let dir = TempDir::new().unwrap();
    for (name, format, data) in one_file() {
        let archive = write(&dir, name, &data);
        let listing = list_archive(&archive, None).unwrap();
        assert_eq!(listing.format, format);
        assert_eq!(listing.entries.len(), 1);
        assert_eq!(listing.entries[0].path, ARABIC);
        assert_eq!(test(&archive).unwrap().bytes_verified, big().len() as u64);
        assert!(matches!(
            preview_entry(&archive, ARABIC, None).unwrap(),
            PreviewContent::Text { text, .. } if text == big()
        ));
        let out = dir.path().join(format!("{name}-out"));
        extract(&archive, &out, &[]).unwrap();
        assert_eq!(fs::read_to_string(out.join(ARABIC)).unwrap(), big());

        // Parallel compressors write several streams into one file.
        let twice = write(&dir, &format!("twice-{name}"), &[&data[..], &data[..]].concat());
        assert_eq!(test(&twice).unwrap().bytes_verified, 2 * big().len() as u64);
    }
}

#[test]
fn formats_are_recognised_by_content_and_by_name() {
    let dir = TempDir::new().unwrap();
    for (name, format, data) in all() {
        assert_eq!(detect_format(&write(&dir, "unknown.bin", &data)).unwrap(), format, "{name}");
    }
    for (name, format) in [
        ("n.tar.xz", ArchiveFormat::TarXz),
        ("n.TXZ", ArchiveFormat::TarXz),
        ("n.xz", ArchiveFormat::Xz),
        ("n.tar.bz2", ArchiveFormat::TarBz2),
        ("n.tbz2", ArchiveFormat::TarBz2),
        ("n.tbz", ArchiveFormat::TarBz2),
        ("n.bz2", ArchiveFormat::Bz2),
        ("n.cab", ArchiveFormat::Cab),
    ] {
        assert_eq!(detect_format(Path::new(name)).unwrap(), format, "{name}");
        assert_eq!(archive_folder_stem(Path::new(name)), "n", "{name}");
    }
    // A text that starts like a bzip2 file.
    assert!(detect_format(&write(&dir, "note.txt", b"BZh9 is how bzip2 files start")).is_err());
}

#[test]
fn cut_archives_give_an_error() {
    let dir = TempDir::new().unwrap();
    for (name, _, data) in all() {
        for len in (1..data.len()).step_by(29).chain([data.len() - 1]) {
            let archive = write(&dir, name, &data[..len]);
            let _ = list_archive(&archive, None);
            assert!(test(&archive).is_err(), "{name} cut to {len} bytes");
            let out = TempDir::new().unwrap();
            assert!(extract(&archive, out.path(), &[]).is_err(), "{name} cut to {len} bytes");
        }
    }
}

/// Clears the checksums of the blocks, so that damaged data reaches the decoder.
fn without_checksums(mut cab: Vec<u8>) -> Vec<u8> {
    let u16_at = |cab: &[u8], at: usize| usize::from(u16::from_le_bytes([cab[at], cab[at + 1]]));
    let (mut at, blocks) = (u16_at(&cab, 36), u16_at(&cab, 40));
    for _ in 0..blocks {
        cab[at..at + 4].fill(0);
        at += 8 + u16_at(&cab, at + 4);
    }
    assert_eq!(at, cab.len());
    cab
}

#[test]
fn damaged_archives_do_not_panic() {
    let dir = TempDir::new().unwrap();
    let mut archives = all();
    for (name, format, data) in many_files() {
        if format == ArchiveFormat::Cab {
            archives.push((name, format, without_checksums(data)));
        }
    }
    for (name, _, data) in archives {
        for at in (0..data.len()).step_by(7) {
            for flip in [0xFF, 0x01] {
                let mut data = data.clone();
                data[at] ^= flip;
                let archive = write(&dir, name, &data);
                let _ = list_archive(&archive, None);
                let _ = test(&archive);
                let _ = preview_entry(&archive, "docs/big.txt", None);
            }
        }
    }
}

#[test]
fn a_cab_file_outside_its_data_is_an_error() {
    let dir = TempDir::new().unwrap();
    for (name, format, data) in many_files() {
        if format != ArchiveFormat::Cab {
            continue;
        }
        let files_at = usize::from(data[16]);
        // The size, and then the offset of the first file.
        for field in [files_at, files_at + 4] {
            let mut data = data.clone();
            data[field..field + 4].fill(0xFF);
            let archive = write(&dir, name, &data);
            assert!(list_archive(&archive, None).is_ok());
            assert!(test(&archive).is_err());
            assert!(preview_entry(&archive, ARABIC, None).is_err() || field == files_at);
        }
        // A folder that does not exist, and one that is in another cabinet.
        for (folder, listed) in [(7u16, false), (0xFFFE, true)] {
            let mut data = data.clone();
            data[files_at + 8..files_at + 10].copy_from_slice(&folder.to_le_bytes());
            let archive = write(&dir, name, &data);
            assert_eq!(list_archive(&archive, None).is_ok(), listed);
            assert!(test(&archive).is_err());
        }
    }
}

#[test]
fn cab_paths_cannot_leave_the_destination() {
    let dir = TempDir::new().unwrap();
    let archive = write(&dir, "a.cab", &cab(MSZIP_CAB, "..\\..\\evil.txt"));
    let out = dir.path().join("x").join("y");
    assert!(matches!(extract(&archive, &out, &[]), Err(FlixRarError::UnsafePath { .. })));
    assert!(!dir.path().join("evil.txt").exists());
}

#[test]
fn an_xz_file_cannot_ask_for_all_memory() {
    let mut data = decode(XZ);
    // The block header follows the 12 bytes of the stream header. Its properties byte is the
    // size of the dictionary, and 40 stands for 4 GiB.
    let header = 12..12 + (usize::from(data[12]) + 1) * 4;
    assert_eq!(data[14..16], [0x21, 1], "LZMA2 with one byte of properties");
    data[16] = 40;
    let crc = crc32fast::hash(&data[header.start..header.end - 4]);
    data[header.end - 4..header.end].copy_from_slice(&crc.to_le_bytes());

    let dir = TempDir::new().unwrap();
    let err = test(&write(&dir, "a.xz", &data)).unwrap_err();
    assert!(err.to_string().contains("memory"), "{err}");
}

#[test]
fn cancelling_stops_and_leaves_no_partial_file() {
    let dir = TempDir::new().unwrap();
    for (name, _, data) in all() {
        let archive = write(&dir, name, &data);
        let out = dir.path().join(format!("{name}-out"));
        // In the middle of the big file. Some formats count the packed bytes, which are few.
        let middle = 1000.min(data.len() as u64 / 2);
        let start = || {
            let cancel = CancelToken::new();
            let trigger = cancel.clone();
            let tracker = ProgressTracker::new("t", 0, 0, move |ev| {
                if ev.bytes_done > middle {
                    trigger.cancel();
                }
            });
            (tracker.unthrottled(), cancel)
        };
        let (tracker, cancel) = start();
        let res = extract_with(&archive, &out, &[], &tracker, &cancel);
        assert!(matches!(res, Err(FlixRarError::Cancelled)), "{name}: {res:?}");
        assert!(!out.join("docs/big.txt").exists(), "{name}");
        if archive.file_name().is_some_and(|n| n.to_string_lossy().starts_with(ARABIC)) {
            assert!(!out.join(ARABIC).exists(), "{name}");
        }
        let (tracker, cancel) = start();
        let res = test_archive(&archive, None, &tracker, &cancel);
        assert!(matches!(res, Err(FlixRarError::Cancelled)), "{name}: {res:?}");
    }
}

#[cfg(windows)]
#[test]
fn extracted_files_get_the_mark_of_the_web() {
    let dir = TempDir::new().unwrap();
    for (name, _, data) in all() {
        let archive = write(&dir, name, &data);
        fs::write(format!("{}:Zone.Identifier", archive.display()), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let out = dir.path().join(format!("{name}-out"));
        extract(&archive, &out, &[]).unwrap();
        let mark = fs::read_to_string(format!("{}:Zone.Identifier", out.join(ARABIC).display())).unwrap();
        assert!(mark.contains("ZoneId=3"), "{name}");
    }
}

#[test]
fn creating_these_formats_is_refused() {
    let dir = TempDir::new().unwrap();
    let input = write(&dir, "a.txt", b"a");
    for (_, format, _) in all() {
        assert!(!format.supports_create());
        let opts = CreateOptions {
            inputs: vec![input.clone()],
            output_path: dir.path().join(format!("new.{}", format.extension())),
            format,
            level: CompressionLevel::Normal,
            password: None,
            threads: 1,
            volume_size: None,
        };
        let res = create_archive(&opts, &ProgressTracker::noop("create"), &CancelToken::new());
        assert!(matches!(res, Err(FlixRarError::UnsupportedFormat(_))), "{format:?}");
        assert!(!opts.output_path.exists());
    }
}

const TAR_XZ: &str = "
    /Td6WFoAAATm1rRGAgAhARYAAAB0L+Wj4gf/AZpdADIbyI500Y+BQ+69ycpJxo/f0/CG8bjehMXJyLSWdiT5s7WM1F7bJhhp3jMKlVGgep+MqK
    +WZxU4RovBXqIyMm9jXw8itWRTZF5ghBLXX5RhyixiSTamU1NyNsbnL9Ko1Wx5Q8Z6rP3WzS4+ucOGE81RAO9UFlpgUI+wButGsZQfRs6WamYY
    XJVY93dw81ygf473Po1Uddf33mPDirvH/Nbp4XGj8YeBd3N9P0x3HoM7u//VpNYnJuNRBcGkApW29WZVTmnK1oYjCGaRmgi6J9wNT/4qPD9+E+
    tUocmsBQV677U25e6mKx5kDaIQr874sM/dMqrtuB2YgOfLSwV+IHCxcTAB72/+NCnF6Uc9p75F4D/7ydvgct7TiIjyAq2NSmyxydpKUIja78oZ
    zK9gWA6up4IsBhIPpeep4dfjyiS52mMIzbLIN6cbDSDOWZ9YTFGSOrcAU5xG+ec5kZTr6uyDWZNmjRmrroL1Gc2ANtK6y0phcXftK9Z+Lfv9F5
    F4VYqEzz57UMObUQ4kVJAtKvDujGoh1OIhed9gAAAAeUkRrbJ8b7YAAbYDgJAIAKba9ZCxxGf7AgAAAAAEWVo=
";
const TAR_BZ2: &str = "
    QlpoOTFBWSZTWdsediMATcHf2uqQQAH/4CEAFAh/5Z5AExAA0iACAGAECFAE3h4AQASRBjNAAAABoAAAD0hjQ0NABkNAAAAADGhoaADIaAAAAA
    CaqpCZ79VUmBMRiYAEZDJhMClSmmmp4qeU9SD01MjT1AeobakAep5NfXu9N7dwi0pMYquvr+b1MmvA1umJooxH2+GKgqPVeVmyIiMYIonbqIVH
    PvotSXgSwS7yXEl7SXUl1JaEvYS8CWhLUlqTmpNSak1JqTUmpNSdNJqTUmpOek1JqTUmpNSak61JqTUmpNSdFJqTUmpNSak6KTUmpNSYpinWKY
    pimKYpz0mKYpimKYpinSUxTFMU5qTFMUxTFMUxTFOopimKcqTFMUxTFMUxTFMU4KYUxTFMUxTFMUxTsVKVH3iFR+/9/l8X0Otz3wWRLmS5kuJL
    mS5ktKLrRdaLrRd2wvHv+7vLPPu4EuhLoS6EuhLoS6UWlF0oulF3EtNuBLhglwwS1wS3sFRtYEt98EsyWRLQlmSzot6Lei3ot6LQS3wJbYFRgl
    sS2JZEtiW1FtRbUW1FtRfDQSz14ED4YKjfZglxJbksiXElvRaUW9FvRb0WYlxsCWGCWdglrYJaWJUZZEtSWpLMlxosyXIpimKYp0SqrpdHMA5y
    mpNSak6aTFMU6qTgpgsXAouWKLlc3CKOeFFjYlsS5EuRLai2otaLuJbUWKHPyAdfkUzkorlSak1JqTFOopimKcRRXFJxScUnFJwU4KcFOCnCUX
    b5ej9P85L6rx82Xp5iFR2EKjzEKjQQqOQhUbCFR2yEKj4+IhUd0QqOIhUeVFtgklH65CFR2aiFR53Z+YhUfK+d+NIVHIIVHZ8rb2PSele30CbA
    AEjaOQUKEIX4u5IpwoSG2POxGA==
";
const XZ: &str = "
    /Td6WFoAAATm1rRGAgAhARYAAAB0L+Wj4eY/AQ5dADYaSh8IoCYDTQad+LKKIkUYqWdvfh/EAg35S2RXOJhef41qbLgEDT8o0sl0IyJNhG7YN3
    J7t3pMV0luJaMSvf7Dx9RwLwec2Bo1teNl8K+HmUTndWb7wFFjK9ja4dTBsIOjIhC0QxxKInHAUIeZabvh+1593o5opzchW+Qo8XgAHlZpxWLE
    1d6fk9+YobtntVdRq3rnWD/1aERL2O3+5+jZsFkUXLNjSIwmf153fNf1jICTvXKlqVB2iU6w8uTSV2kTehROvFGVRZp0Y/SUB8OYk41M9+FiiV
    J18J5ETpJLffwBWGTlvUwb35ftPYLRISi0QCEzkdoqyfr+KbMp4Ake8jr6X7diXGU78riWzQAAADbbetZcj2uuAAGqAsDMBwDQoqugscRn+wIA
    AAAABFla
";
const BZ2: &str = "
    QlpoOTFBWSZTWb2UBBUArt3ZgAAQQAB/4ANljABQA94HgSgIQKBpoZGTEKBpoZGTEKBpoZGTEE1VU0D/aqiMgApVQaaf6qjRDaT0EKj9EKj4ou
    fBL6JdCXkl2JYl8EvklyS9EvolySxLEupLEsSxLEsSxLEvBLEsSxLsSxLEsSxLEsS4JYliWJYl3JYliWJYliXdJqTUmpMUxT1KYpimKYp50mKY
    pimKYpinsUxTFMU8UmKYpimKYpimKe5TFMU8qTFMUxTFMUxTFMU4phTFMUxTFMUxTUXyIVH2IVH2S5JckuSXJLkl6ovVF6ovVF5JYTUmpNSakx
    TFMUxV5EDjEsS7EsSxLii1FqLUWouRAxLEsS7EsS1FqLUWotReBAxLEsSxLuS1FqLUWotRcCBiWJYliWouCWotRai1F3gDpRYliWJYlqLUXJLU
    WpPEA6k6k6k6k4pxTinvScU8oB1J1J1J1JxTinFOKdFFdSdSdSdScU4pxTinJRfupUD8EKj/CFR/RCo9iFRwIVHUQqP4IVHgQqPYhUexCo6CFR
    wIVH4IVH6IVHUIVH/F3JFOFCQvZQEFQA==
";
const MSZIP_CAB: &str = "
    TVNDRgAAAAC/BAAAAAAAACwAAAAAAAAAAwEBAAIAAABgCAAAaAAAAAQAAQAYAAAAAAAAAAAAnF2nmiAAMDEyMzQ1Njc4OS50eHQAQOYBABgAAA
    AAAJxdp5ogAGRvY3NcYmlnLnR4dADeqj6U5QEAgENL7da7UcQwAAbhnCpUAnpLIQkFXA++wTMeCHBAA0crkBDQjd3NBcSbE2z6ZzuWpe+8Hb/H
    z/F9fIXzdn6G5239uDxdHrb1dQmP4e0a9pcl7Mv7Hq7rtvztEfYEe4a9wF5hb7B32Afsk7owmIojJUdqjhQdqTpSdqTuSOGRyhOVJ/zWVJ6oPF
    F5ovJE5YnKE5UnKs9Unqk84zGn8kzlmcozlWcqz1SeqbxQeaHyQuUF/3AqL1ReqLxQeaHyQuWVyiuVVyqvVF7xcqPySuWVyiuVVypvVN6ovFF5
    o/JG5Q3vdSpvVN6ovFF5p/JO5Z3KO5V3Ku9U3vFJo/JO5Z3KB5UPKh9UPqh8UPmg8kHlA19zKh9UPql8Uvmk8knlk8onlU8ql1tyS27JLbklt+
    SW3JJbcktuyS25JbfkltySW3JLbsktuSW35JbckltyS27JLbklt+SW3JJbcktuyS25JbfkltySW3JLbsktuSW35JbckltyS27JLbklt+SW3JJb
    cktuyS25JbfkltySW3JLbsktuSW35JbckltyS27JLbklt+SW3JJbcktuyS25JbfkltySW3JLbsktuSW35JbckltyS27JLbklt+SW3JJbcktuyS
    25JbfkltySW3JLbsktufV/uHUH9+8IhNMAAIBDS+3YAQ0AAADCoLQ2eP9ZhBYM3MIt3MIt3MIt3MIt3LJbuIVbuIVbuIVbuIVbuIVbuIVbuIVb
    uIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuI
    VbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuIVbuNUO1wHzHdMAAIBD
    S+3YgRAAAAADIZXJvb/CRLLowi3cwi3cwi3cwi3cwi27hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hV
    u4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4
    hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVu4hVvtI2GDdKwAWGZDS+3YMQ0AAACAoP6treFBCwZu4RZu4RZu4RZu4R
    Zu2S3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3c
    wi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cwi3cenEr
";
const LZX_CAB: &str = "
    TVNDRgAAAAD4AQAAAAAAACwAAAAAAAAAAwEBAAIAAABgCAAAaAAAAAQAAxIYAAAAAAAAAAAAnF2nmiAAMDEyMzQ1Njc4OS50eHQAQOYBABgAAA
    AAAJxdp5ogAGRvY3NcYmlnLnR4dAA1rnsQEgEAgFuAgI0eIIBlAJEAAQAAMwYAVEQAV20G3D9t7OckzawJr7vUV0Spa6LlpAikRSfR6wAIAACA
    IQAAmCGDOt3y1EnykmkTwzf3twDCAAAAAAQCI1XGCLwD7+/+DuP8/kF73m/8v+/+tvmwenu/Qy+fHS4/3OdfaMMdRsM476/rbx5v47Cey1zfbZ
    qrRq5ZbNiatp1ffcmqyasqrCutLOI0pqSqqK6ssrDUtJKKopqyqsK608oqVmpKqorryisLaE0pqSqqK6ssrDWtpOKopqyqsK60sorYmpKqorqy
    ysJm00oqimrKqgvrTSupqKopqyq5Ky7/AIAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA8AQOfPgAGAIgAAgAAAAAAAAAAAAAAAAAAAAAAAAA
    AAAAAAAAAAAAAAAAEAgO3KAAGAIgAAgAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAEAAOgaH1hmGgBYZgAAAAAAAAAAAAAAAAAAAAAA
    AAAAAAAAAB8A
";
