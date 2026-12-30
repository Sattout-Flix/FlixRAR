//! Changes an archive that is there: removes, renames and adds files, or makes another kind of
//! archive out of it. The new archive is made beside the old one and takes its place only when it
//! is whole.

use std::collections::HashSet;
use std::fs;
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

use zip::{ZipArchive, ZipWriter};

use crate::formats::matches_selection;
use crate::formats::zip_fmt::create_zip;
use crate::formats::zip_names::{decode_entry_names, needs_utf8_name};
use crate::model::{
    ArchiveFormat, ArchiveListing, CompressionLevel, CreateOptions, ExtractOptions, ExtractTarget,
    NameEncoding, OperationSummary,
};
use crate::progress::{CancelReader, CancelToken, ProgressTracker};
use crate::security::{normalize_archive_entry_path, sanitize_extract_path};
use crate::volume::resolve_volume_set;
use crate::zone_mark::ZoneMark;
use crate::{FlixRarError, create_archive, detect_format, extract_archive, list_archive_with};

#[derive(Debug, Clone, Default)]
pub struct Changes {
    /// Files, and folders with all they hold.
    pub delete: Vec<String>,
    /// One file or folder: its path now, and its new one.
    pub rename: Option<(String, String)>,
    pub add: Vec<PathBuf>,
    /// The folder of the archive that `add` goes into; empty for the top.
    pub into: String,
    /// A new comment; empty takes the old one away.
    pub comment: Option<String>,
    /// Only for a .rar: room to repair it, and no more changes after this one.
    pub protect: bool,
    pub lock: bool,
    /// For the window, which else puts what is removed in the Recycle Bin first.
    pub forever: bool,
}

impl Changes {
    /// The path an entry has afterwards; `None` when it is removed.
    fn path_after(&self, path: &str) -> Option<String> {
        if !self.delete.is_empty() && matches_selection(path, &self.delete) {
            return None;
        }
        if let Some((from, to)) = &self.rename
            && matches_selection(path, std::slice::from_ref(from))
        {
            return Some(format!("{to}{}", &path[from.len()..]));
        }
        Some(path.to_owned())
    }

    fn added(&self, path: &str) -> String {
        if self.into.is_empty() { path.to_owned() } else { format!("{}/{path}", self.into) }
    }
}

/// Whether `change_archive` can change archives of this kind.
pub fn can_change(format: ArchiveFormat) -> bool {
    matches!(
        format,
        ArchiveFormat::Zip | ArchiveFormat::SevenZ | ArchiveFormat::Tar | ArchiveFormat::TarGz | ArchiveFormat::TarZst
    )
}

pub fn change_archive(
    archive: &Path,
    changes: &Changes,
    password: Option<&str>,
    encoding: NameEncoding,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, FlixRarError> {
    cancel.check()?;
    if changes.comment.as_ref().is_some_and(|c| c.len() > 32_000) {
        return Err(FlixRarError::InvalidInput("the comment is too long".to_owned()));
    }
    let listing = list_archive_with(archive, password, encoding)?;
    if !can_change(listing.format) {
        return Err(FlixRarError::UnsupportedFormat(format!("{} archives cannot be changed", listing.format.label())));
    }
    if listing.volume_count > 1 {
        return Err(FlixRarError::UnsupportedFormat("a split archive cannot be changed".to_owned()));
    }
    let mut changes = changes.clone();
    changes.into = normalize_archive_entry_path(&changes.into)?;
    if let Some((from, to)) = &mut changes.rename {
        *from = from.trim_end_matches('/').to_owned();
        *to = normalize_archive_entry_path(to)?;
        if to.is_empty() {
            return Err(FlixRarError::InvalidInput("a name is needed".to_owned()));
        }
        // Also a folder may not be moved into itself.
        if *to != *from && listing.entries.iter().any(|e| matches_selection(e.path.trim_end_matches('/'), std::slice::from_ref(to)))
            || to.starts_with(&format!("{from}/"))
        {
            return Err(FlixRarError::AlreadyExists(to.clone()));
        }
    }
    let locked = listing.has_encrypted_entries;
    if locked && password.is_none_or(str::is_empty) && (listing.format != ArchiveFormat::Zip || !changes.add.is_empty()) {
        return Err(FlixRarError::PasswordRequired);
    }
    let password = password.filter(|p| locked && !p.is_empty());
    let result = if listing.format == ArchiveFormat::Zip {
        change_zip(archive, &changes, password, encoding, tracker, cancel)
    } else {
        change_by_making_anew(&listing, &changes, password, encoding, tracker, cancel)
    };
    // A wrapped error of a reader that was stopped is a cancel too.
    result.map_err(|e| if cancel.is_cancelled() { FlixRarError::Cancelled } else { e })
}

fn beside(path: &Path) -> &Path {
    path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

/// What stays is copied as it is packed, so nothing is lost and it is fast.
fn change_zip(
    archive: &Path,
    changes: &Changes,
    password: Option<&str>,
    encoding: NameEncoding,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, FlixRarError> {
    let dir = beside(archive);
    let mut source = ZipArchive::new(BufReader::new(CancelReader::new(fs::File::open(archive)?, cancel)))?;
    let names = decode_entry_names(&source, encoding)?.names;

    // The new files are packed first, in an archive of their own.
    let mut taken = HashSet::new();
    let mut extra = if changes.add.is_empty() {
        None
    } else {
        if let Some(pw) = password {
            check_password(&mut source, pw)?;
        }
        let room = tempfile::Builder::new().prefix(".flixrar-new-").tempdir_in(dir)?;
        let path = room.path().join("new.zip");
        create_zip(&changes.add, &path, CompressionLevel::Normal, password, 0, None, tracker, cancel)?;
        let mut new = ZipArchive::new(BufReader::new(fs::File::open(&path)?))?;
        for i in 0..new.len() {
            taken.insert(changes.added(new.by_index_raw(i)?.name()?.trim_end_matches('/')));
        }
        Some((new, room))
    };

    let mut temp = tempfile::Builder::new().prefix(".flixrar-").tempfile_in(dir)?;
    let mut kept = 0;
    {
        let mut writer = ZipWriter::new(BufWriter::new(temp.as_file_mut()));
        writer.set_raw_comment(changes.comment.as_ref().map_or_else(|| source.comment().into(), |c| c.replace('\n', "\r\n").into_bytes().into()))?;
        for (i, name) in names.iter().enumerate() {
            cancel.check()?;
            let slash = if name.ends_with(['/', '\\']) { "/" } else { "" };
            // A name that is not safe to extract cannot have been chosen: it stays.
            let path = normalize_archive_entry_path(name).ok();
            let after = path.as_deref().map_or_else(|| Some(name.clone()), |p| changes.path_after(p));
            let Some(after) = after.filter(|a| !taken.contains(a.as_str())) else { continue };
            let same = path.as_deref().is_none_or(|p| p == after);
            let unmarked = needs_utf8_name(&source.by_index_data(i)?);
            let entry = source.by_index_raw(i)?;
            if same && !unmarked {
                writer.raw_copy_file(entry)?;
            } else if same {
                writer.raw_copy_file_rename(entry, name.as_str())?;
            } else {
                writer.raw_copy_file_rename(entry, format!("{after}{slash}"))?;
            }
            kept += 1;
        }
        if let Some((new, _)) = &mut extra {
            for i in 0..new.len() {
                cancel.check()?;
                let entry = new.by_index_raw(i)?;
                let name = changes.added(&entry.name()?);
                writer.raw_copy_file_rename(entry, name)?;
                kept += 1;
            }
        }
        writer.finish()?.flush()?;
    }
    drop(source);
    drop(extra);
    put(temp, archive)?;
    tracker.finish();
    Ok(summary(archive, ArchiveFormat::Zip, kept, tracker))
}

/// The files that are added must be locked with the password the others have.
fn check_password<R: std::io::Read + std::io::Seek>(source: &mut ZipArchive<R>, password: &str) -> Result<(), FlixRarError> {
    for i in 0..source.len() {
        let locked = source.by_index_raw(i)?.encrypted();
        if locked {
            return match source.by_index_decrypt(i, password.as_bytes()) {
                Ok(_) => Ok(()),
                Err(zip::result::ZipError::InvalidPassword) => Err(FlixRarError::InvalidPassword),
                Err(e) => Err(e.into()),
            };
        }
    }
    Ok(())
}

/// The whole new archive takes the place of the old one, with its mark from the internet.
fn put(temp: tempfile::NamedTempFile, archive: &Path) -> Result<(), FlixRarError> {
    temp.as_file().sync_all()?;
    ZoneMark::of_archive(&[archive.to_path_buf()]).apply(temp.path());
    temp.persist(archive).map_err(|e| e.error)?;
    Ok(())
}

fn summary(output: &Path, format: ArchiveFormat, files: u64, tracker: &ProgressTracker) -> OperationSummary {
    let snap = tracker.snapshot();
    OperationSummary {
        output_path: output.to_path_buf(),
        format,
        files_processed: files,
        bytes_processed: fs::metadata(output).map(|m| m.len()).unwrap_or(0),
        elapsed_ms: snap.elapsed_ms,
        average_speed_mb_s: snap.speed_mb_s,
        volume_count: 1,
        unmarked_files: 0,
        left_out: 0,
    }
}

/// Extracts all of the archive into `room`. An archive that holds what cannot be a file here
/// (a link, a name Windows does not allow) is refused: making it anew would lose that.
fn unpack(listing: &ArchiveListing, room: &Path, password: Option<&str>, encoding: NameEncoding, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<(), FlixRarError> {
    let opts = ExtractOptions {
        archive_path: listing.archive_path.clone(),
        target: ExtractTarget::Custom(room.to_path_buf()),
        password: password.map(str::to_owned),
        selected_entries: Vec::new(),
        overwrite: true,
        name_encoding: encoding,
    };
    let links = tracker.links();
    extract_archive(&opts, 0, tracker, cancel)?;
    if tracker.links() > links {
        return Err(FlixRarError::UnsupportedFormat("links cannot be kept in a new archive".to_owned()));
    }
    let mut seen = HashSet::new();
    for e in &listing.entries {
        let path = sanitize_extract_path(room, &e.path)?;
        // Windows takes "A.txt" and "a.txt" for one file: only the last of them is there.
        let other = !crate::security::is_disk_path(&e.path);
        let twice = !e.is_dir && !seen.insert(path.to_string_lossy().to_lowercase());
        if other || twice || fs::symlink_metadata(&path).is_err() {
            return Err(FlixRarError::UnsupportedFormat(format!("'{}' cannot be kept in a new archive", e.path)));
        }
    }
    Ok(())
}

fn inside(room: &Path) -> Result<Vec<PathBuf>, FlixRarError> {
    let mut all = fs::read_dir(room)?.map(|e| e.map(|e| e.path())).collect::<Result<Vec<_>, _>>()?;
    all.sort();
    if all.is_empty() {
        return Err(FlixRarError::InvalidInput("the archive would be empty".to_owned()));
    }
    Ok(all)
}

fn change_by_making_anew(
    listing: &ArchiveListing,
    changes: &Changes,
    password: Option<&str>,
    encoding: NameEncoding,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, FlixRarError> {
    let archive = &listing.archive_path;
    let room = tempfile::Builder::new().prefix(".flixrar-").tempdir_in(beside(archive))?;
    let files = room.path().join("files");
    fs::create_dir(&files)?;
    unpack(listing, &files, password, encoding, tracker, cancel)?;

    for path in &changes.delete {
        let path = sanitize_extract_path(&files, path)?;
        if path.is_dir() { fs::remove_dir_all(&path)? } else { fs::remove_file(&path)? }
    }
    if let Some((from, to)) = &changes.rename {
        let to = sanitize_extract_path(&files, to)?;
        fs::create_dir_all(beside(&to))?;
        fs::rename(sanitize_extract_path(&files, from)?, to)?;
    }
    if !changes.add.is_empty() {
        let into = if changes.into.is_empty() { files.clone() } else { sanitize_extract_path(&files, &changes.into)? };
        fs::create_dir_all(&into)?;
        let (items, _) = crate::formats::collect_input_items(&changes.add, archive, None)?;
        for item in items {
            cancel.check()?;
            let to = sanitize_extract_path(&into, &item.archive_path)?;
            if item.is_dir {
                fs::create_dir_all(&to)?;
            } else {
                fs::create_dir_all(beside(&to))?;
                fs::copy(&item.disk_path, &to)?;
            }
        }
    }

    tracker.restart();
    let made = room.path().join("made");
    let opts = CreateOptions {
        inputs: inside(&files)?,
        output_path: made.clone(),
        format: listing.format,
        level: CompressionLevel::Normal,
        password: password.map(str::to_owned),
        threads: 0,
        volume_size: None,
    };
    let done = create_archive(&opts, tracker, cancel)?;
    // From here it is done at once: a cancel comes too late.
    cancel.check()?;
    ZoneMark::of_archive(&[archive.clone()]).apply(&made);
    fs::rename(&made, archive)?;
    Ok(summary(archive, listing.format, done.files_processed, tracker))
}

/// Makes an archive as `opts` says out of what another one holds; `opts.inputs` is not used.
pub fn convert_archive(
    archive: &Path,
    password: Option<&str>,
    encoding: NameEncoding,
    opts: &CreateOptions,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
) -> Result<OperationSummary, FlixRarError> {
    let set = resolve_volume_set(archive)?;
    if fs::canonicalize(&opts.output_path).is_ok_and(|out| set.volumes.iter().any(|v| fs::canonicalize(v).is_ok_and(|v| v == out))) {
        return Err(FlixRarError::InvalidInput("the new archive needs another name than the old one".to_owned()));
    }
    detect_format(archive)?;
    let listing = list_archive_with(archive, password, encoding)?;
    let room = tempfile::Builder::new().prefix(".flixrar-").tempdir_in(beside(&opts.output_path))?;
    let result = unpack(&listing, room.path(), password, encoding, tracker, cancel).and_then(|()| {
        tracker.restart();
        let opts = CreateOptions { inputs: inside(room.path())?, ..opts.clone() };
        create_archive(&opts, tracker, cancel)
    });
    let done = result.map_err(|e| if cancel.is_cancelled() { FlixRarError::Cancelled } else { e })?;
    if done.volume_count == 1 {
        ZoneMark::of_archive(&set.volumes).apply(&done.output_path);
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{list_archive, test_archive};

    fn archive(dir: &Path, format: ArchiveFormat, password: Option<&str>) -> PathBuf {
        let src = dir.join("src");
        fs::create_dir_all(src.join("صور/داخل")).unwrap();
        fs::write(src.join("a.txt"), "one").unwrap();
        fs::write(src.join("صور/ب.txt"), "two").unwrap();
        fs::write(src.join("صور/داخل/ج.txt"), "three").unwrap();
        let out = dir.join(format!("x.{}", format.extension()));
        let opts = CreateOptions {
            inputs: vec![src.join("a.txt"), src.join("صور")],
            output_path: out.clone(),
            format,
            level: CompressionLevel::Fast,
            password: password.map(str::to_owned),
            threads: 0,
            volume_size: None,
        };
        create_archive(&opts, &ProgressTracker::noop(""), &CancelToken::new()).unwrap();
        out
    }

    fn files(path: &Path, password: Option<&str>) -> Vec<String> {
        let listing = list_archive(path, password).unwrap();
        let mut all: Vec<String> = listing.entries.iter().filter(|e| !e.is_dir).map(|e| e.path.clone()).collect();
        all.sort();
        all
    }

    fn change(path: &Path, changes: Changes, password: Option<&str>) -> Result<OperationSummary, FlixRarError> {
        change_archive(path, &changes, password, NameEncoding::Auto, &ProgressTracker::noop(""), &CancelToken::new())
    }

    #[test]
    fn files_are_removed_renamed_and_added() {
        for format in [ArchiveFormat::Zip, ArchiveFormat::SevenZ, ArchiveFormat::Tar, ArchiveFormat::TarGz, ArchiveFormat::TarZst] {
            let dir = tempfile::tempdir().unwrap();
            let path = archive(dir.path(), format, None);
            change(&path, Changes { delete: vec!["صور/داخل".into()], ..Changes::default() }, None).unwrap();
            assert_eq!(files(&path, None), ["a.txt", "صور/ب.txt"], "{format:?}");

            change(&path, Changes { rename: Some(("صور".into(), "pics".into())), ..Changes::default() }, None).unwrap();
            assert_eq!(files(&path, None), ["a.txt", "pics/ب.txt"], "{format:?}");

            // One that is there already is replaced, not put in twice.
            fs::write(dir.path().join("ب.txt"), "new two").unwrap();
            change(&path, Changes { add: vec![dir.path().join("ب.txt")], into: "pics".into(), ..Changes::default() }, None).unwrap();
            assert_eq!(files(&path, None), ["a.txt", "pics/ب.txt"], "{format:?}");
            let out = dir.path().join("out");
            let opts = ExtractOptions { archive_path: path.clone(), target: ExtractTarget::Custom(out.clone()), password: None, selected_entries: vec![], overwrite: false, name_encoding: NameEncoding::Auto };
            extract_archive(&opts, 0, &ProgressTracker::noop(""), &CancelToken::new()).unwrap();
            assert_eq!(fs::read_to_string(out.join("pics/ب.txt")).unwrap(), "new two");

            let taken = change(&path, Changes { rename: Some(("a.txt".into(), "pics/ب.txt".into())), ..Changes::default() }, None);
            assert!(matches!(taken, Err(FlixRarError::AlreadyExists(_))), "{format:?}");
            // Nothing of the work is left beside it.
            assert!(fs::read_dir(dir.path()).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".flixrar")));
        }
    }

    #[test]
    fn a_comment_is_written_kept_and_taken_away() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive(dir.path(), ArchiveFormat::Zip, None);
        let comment = || crate::archive_details(&path).unwrap().comment;
        assert_eq!(comment(), "");
        change(&path, Changes { comment: Some("سطر أول\nline two".into()), ..Changes::default() }, None).unwrap();
        assert_eq!(comment(), "سطر أول\nline two");
        assert_eq!(files(&path, None).len(), 3);
        change(&path, Changes { delete: vec!["a.txt".into()], ..Changes::default() }, None).unwrap();
        assert_eq!(comment(), "سطر أول\nline two");
        let long = Changes { comment: Some("x".repeat(32_001)), ..Changes::default() };
        assert!(matches!(change(&path, long, None), Err(FlixRarError::InvalidInput(_))));
        change(&path, Changes { comment: Some(String::new()), ..Changes::default() }, None).unwrap();
        assert_eq!(comment(), "");
    }

    #[test]
    fn a_locked_archive_stays_locked() {
        for format in [ArchiveFormat::Zip, ArchiveFormat::SevenZ] {
            let dir = tempfile::tempdir().unwrap();
            let path = archive(dir.path(), format, Some("sesame"));
            fs::write(dir.path().join("n.txt"), "new").unwrap();
            let add = || Changes { add: vec![dir.path().join("n.txt")], ..Changes::default() };
            assert!(matches!(change(&path, add(), Some("wrong")), Err(FlixRarError::InvalidPassword)), "{format:?}");
            assert!(matches!(change(&path, add(), None), Err(FlixRarError::PasswordRequired)), "{format:?}");
            change(&path, add(), Some("sesame")).unwrap();
            assert_eq!(files(&path, Some("sesame")).len(), 4);
            let listing = list_archive(&path, Some("sesame")).unwrap();
            assert!(listing.entries.iter().filter(|e| !e.is_dir).all(|e| e.encrypted), "{format:?}");
            test_archive(&path, Some("sesame"), &ProgressTracker::noop(""), &CancelToken::new()).unwrap();
        }
    }

    #[test]
    fn a_cancelled_change_leaves_the_archive_as_it_was() {
        let dir = tempfile::tempdir().unwrap();
        for format in [ArchiveFormat::Zip, ArchiveFormat::SevenZ] {
            let path = archive(dir.path(), format, None);
            let before = fs::read(&path).unwrap();
            let cancel = CancelToken::new();
            cancel.cancel();
            let changes = Changes { delete: vec!["a.txt".into()], ..Changes::default() };
            let result = change_archive(&path, &changes, None, NameEncoding::Auto, &ProgressTracker::noop(""), &cancel);
            assert!(matches!(result, Err(FlixRarError::Cancelled)));
            assert_eq!(fs::read(&path).unwrap(), before);
        }
    }

    #[test]
    fn an_archive_becomes_another_kind() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive(dir.path(), ArchiveFormat::SevenZ, Some("a"));
        let out = dir.path().join("new.zip");
        let opts = CreateOptions { inputs: vec![], output_path: out.clone(), format: ArchiveFormat::Zip, level: CompressionLevel::Normal, password: None, threads: 0, volume_size: None };
        convert_archive(&path, Some("a"), NameEncoding::Auto, &opts, &ProgressTracker::noop(""), &CancelToken::new()).unwrap();
        assert_eq!(files(&out, None), files(&path, Some("a")));
    }
}
