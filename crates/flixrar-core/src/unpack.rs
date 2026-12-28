//! Where unpacked files go: one way for all formats, so that no file is lost.
//!
//! - A file that is there is replaced only by a whole new one.
//! - Files whose names are one name for Windows ("a.txt", "A.txt") both stay.
//! - After a cancel nothing new stays behind, and after an error no half file.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::TimeZone;
use tempfile::TempPath;

use crate::FlixRarError;
use crate::progress::{CancelToken, ProgressTracker, TrackedWriter};
use crate::security::{normalize_archive_entry_path, sanitize_extract_path};
use crate::zone_mark::ZoneMark;

/// The time in a listing ("2026-12-28 19:30:00", the clock of this computer).
pub(crate) fn time_of(text: Option<&str>) -> Option<SystemTime> {
    let naive = chrono::NaiveDateTime::parse_from_str(text?, "%Y-%m-%d %H:%M:%S").ok()?;
    chrono::Local.from_local_datetime(&naive).earliest().map(SystemTime::from)
}

pub(crate) fn time_of_unix(secs: u64) -> Option<SystemTime> {
    SystemTime::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(secs))
}

enum Way {
    /// There was no file: a half one is removed.
    New(PathBuf),
    /// Written beside the old file, which it replaces at the end.
    Over { temp: TempPath, target: PathBuf },
}

/// One file being unpacked. It counts only after [`OutFile::finish`].
pub(crate) struct OutFile {
    out: Option<BufWriter<File>>,
    way: Option<Way>,
}

impl OutFile {
    /// `size` is only a hint for the buffer.
    pub fn create(mark: &ZoneMark, target: &Path, size: u64) -> io::Result<Self> {
        let (file, way) = if target.symlink_metadata().is_ok() {
            if target.is_dir() {
                return Err(io::Error::new(io::ErrorKind::AlreadyExists, format!("a folder has the name {}", target.display())));
            }
            let dir = target.parent().unwrap_or_else(|| Path::new("."));
            let (file, temp) = tempfile::Builder::new().prefix(".flixrar-").suffix(".tmp").tempfile_in(dir)?.into_parts();
            // The mark comes before the content, so no unmarked file can stay behind.
            mark.apply_as(&temp, target);
            (file, Way::Over { temp, target: target.to_path_buf() })
        } else {
            let file = File::create(target)?;
            mark.apply_as(target, target);
            (file, Way::New(target.to_path_buf()))
        };
        let room = size.clamp(16 * 1024, 512 * 1024) as usize;
        Ok(Self { out: Some(BufWriter::with_capacity(room, file)), way: Some(way) })
    }

    pub fn finish(mut self, modified: Option<SystemTime>) -> io::Result<()> {
        if let Some(out) = self.out.as_mut() {
            out.flush()?;
            if let Some(time) = modified {
                // A date the disk cannot hold is no reason to lose the file.
                let _ = out.get_ref().set_modified(time);
            }
        }
        self.out = None;
        if let Some(Way::Over { temp, target }) = self.way.take() {
            persist(temp, &target)?;
        }
        Ok(())
    }
}

/// Puts the new file in the place of the old one, which may be read-only.
fn persist(temp: TempPath, target: &Path) -> io::Result<()> {
    let Err(failed) = temp.persist(target) else { return Ok(()) };
    let Ok(meta) = fs::metadata(target) else { return Err(failed.error) };
    let mut rights = meta.permissions();
    if !rights.readonly() {
        // A temporary file could be made beside it, so it is the file itself that is in use.
        return Err(io::Error::new(io::ErrorKind::ResourceBusy, target.display().to_string()));
    }
    #[allow(clippy::permissions_set_readonly_false)]
    rights.set_readonly(false);
    fs::set_permissions(target, rights)?;
    failed.path.persist(target).map_err(|e| e.error)
}

impl Write for OutFile {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.out.as_mut().ok_or_else(|| io::Error::other("the file is closed"))?.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.as_mut().map_or(Ok(()), |out| out.flush())
    }
}

impl Drop for OutFile {
    fn drop(&mut self) {
        // Closed first: Windows does not remove an open file.
        if let Some(out) = self.out.take() {
            let _ = out.into_parts();
        }
        if let Some(Way::New(path)) = self.way.take() {
            let _ = fs::remove_file(path);
        }
    }
}

/// Where a file of the archive goes.
pub(crate) struct Place {
    pub path: PathBuf,
    /// The archive holds a file of the very same name before this one.
    pub again: bool,
}

pub(crate) struct Unpacker<'a> {
    dest: PathBuf,
    overwrite: bool,
    pub mark: &'a ZoneMark,
    pub tracker: &'a ProgressTracker,
    pub cancel: &'a CancelToken,
    /// The names in the archive, and where their files are.
    files: HashMap<String, PathBuf>,
    /// Paths as Windows compares them.
    taken: HashSet<String>,
    dirs: HashSet<PathBuf>,
    new_files: Vec<PathBuf>,
    new_dirs: Vec<PathBuf>,
    /// It stopped at a file that is there. The user is asked, and then it begins anew.
    conflict: bool,
    done: bool,
}

impl<'a> Unpacker<'a> {
    pub fn new(dest: &Path, overwrite: bool, mark: &'a ZoneMark, tracker: &'a ProgressTracker, cancel: &'a CancelToken) -> Result<Self, FlixRarError> {
        let mut it = Self {
            dest: dest.to_path_buf(),
            overwrite,
            mark,
            tracker,
            cancel,
            files: HashMap::new(),
            taken: HashSet::new(),
            dirs: HashSet::new(),
            new_files: Vec::new(),
            new_dirs: Vec::new(),
            conflict: false,
            done: false,
        };
        it.make_dir(dest)?;
        Ok(it)
    }

    fn make_dir(&mut self, dir: &Path) -> Result<(), FlixRarError> {
        if dir.as_os_str().is_empty() || self.dirs.contains(dir) {
            return Ok(());
        }
        if !dir.is_dir() {
            if let Some(parent) = dir.parent() {
                self.make_dir(parent)?;
            }
            match fs::create_dir(dir) {
                Ok(()) => self.new_dirs.push(dir.to_path_buf()),
                Err(_) if dir.is_dir() => {}
                Err(e) => return Err(e.into()),
            }
        }
        self.dirs.insert(dir.to_path_buf());
        Ok(())
    }

    pub fn dir(&mut self, raw: &str) -> Result<(), FlixRarError> {
        let path = sanitize_extract_path(&self.dest, raw)?;
        self.make_dir(&path)
    }

    /// Finds the place of a file and makes the folders on the way.
    pub fn place(&mut self, raw: &str) -> Result<Place, FlixRarError> {
        let norm = normalize_archive_entry_path(raw)?;
        if let Some(path) = self.files.get(&norm) {
            return Ok(Place { path: path.clone(), again: true });
        }
        let wanted = sanitize_extract_path(&self.dest, raw)?;
        let mut path = wanted.clone();
        let mut n = 0u32;
        // A folder can have the name of a file, too.
        while path.is_dir() || !self.taken.insert(path.to_string_lossy().to_lowercase()) {
            n += 1;
            path = numbered(&wanted, n);
        }
        if path.symlink_metadata().is_ok() {
            if !self.overwrite {
                self.conflict = true;
                return Err(FlixRarError::AlreadyExists(path.display().to_string()));
            }
        } else {
            self.new_files.push(path.clone());
        }
        if let Some(parent) = path.parent() {
            self.make_dir(parent)?;
        }
        self.files.insert(norm, path.clone());
        Ok(Place { path, again: false })
    }

    /// Writes one file with `fill`; it gets its place only when `fill` succeeds.
    pub fn write<E: From<io::Error>>(
        &self,
        path: &Path,
        size: u64,
        modified: Option<SystemTime>,
        fill: impl FnOnce(&mut TrackedWriter<'_, &mut OutFile>) -> Result<(), E>,
    ) -> Result<(), E> {
        write_file(self.mark, self.tracker, self.cancel, path, size, modified, fill)
    }

    /// A link to another file of the archive becomes a copy of that file, which was unpacked
    /// before. A link to anything else is left out and counted.
    pub fn link(&mut self, raw: &str, source: &str, modified: Option<SystemTime>) -> Result<(), FlixRarError> {
        self.tracker.inc_links();
        let from = normalize_archive_entry_path(source).ok().and_then(|norm| self.files.get(&norm).cloned());
        let Some(from) = from.filter(|p| p.is_file()) else {
            self.tracker.inc_left_out();
            return Ok(());
        };
        let to = self.place(raw)?.path;
        if to == from {
            return Ok(());
        }
        let mut from = File::open(&from)?;
        let size = from.metadata()?.len();
        let cancel = self.cancel;
        let mut out = OutFile::create(self.mark, &to, size)?;
        io::copy(&mut crate::progress::CancelReader::new(&mut from, cancel), &mut out)?;
        out.finish(modified)?;
        self.tracker.inc_files(1);
        Ok(())
    }

    pub fn done(&mut self) {
        self.done = true;
    }
}

pub(crate) fn write_file<E: From<io::Error>>(
    mark: &ZoneMark,
    tracker: &ProgressTracker,
    cancel: &CancelToken,
    path: &Path,
    size: u64,
    modified: Option<SystemTime>,
    fill: impl FnOnce(&mut TrackedWriter<'_, &mut OutFile>) -> Result<(), E>,
) -> Result<(), E> {
    let mut out = OutFile::create(mark, path, size)?;
    fill(&mut TrackedWriter::new(&mut out, tracker, cancel))?;
    out.finish(modified)?;
    tracker.inc_files(1);
    Ok(())
}

/// "photo.png" becomes "photo (1).png".
pub(crate) fn numbered(path: &Path, n: u32) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    path.with_file_name(format!("{stem} ({n}){ext}"))
}

impl Drop for Unpacker<'_> {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        // Good files stay after an error: they may be all that a damaged archive still gives.
        if self.cancel.is_cancelled() || self.conflict {
            for path in &self.new_files {
                let _ = fs::remove_file(path);
            }
        }
        // Only empty ones go.
        for dir in self.new_dirs.iter().rev() {
            let _ = fs::remove_dir(dir);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(dir: &Path, overwrite: bool, cancel: &CancelToken, work: impl FnOnce(&mut Unpacker)) {
        let (mark, tracker) = (ZoneMark::default(), ProgressTracker::noop("t"));
        let mut it = Unpacker::new(dir, overwrite, &mark, &tracker, cancel).unwrap();
        work(&mut it);
    }

    fn put(it: &mut Unpacker, name: &str, text: &str, fails: bool) {
        let path = it.place(name).unwrap().path;
        let result = it.write(&path, 0, time_of(Some("2020-02-03 04:05:06")), |out| {
            out.write_all(text.as_bytes())?;
            if fails { Err(io::Error::other("cut")) } else { Ok(()) }
        });
        assert_eq!(result.is_err(), fails);
    }

    #[test]
    fn an_old_file_goes_only_for_a_whole_new_one() {
        let tmp = tempfile::tempdir().unwrap();
        let old = tmp.path().join("a.txt");
        fs::write(&old, "old").unwrap();
        run(tmp.path(), true, &CancelToken::new(), |it| {
            put(it, "a.txt", "half", true);
            put(it, "b/new.txt", "half", true);
        });
        assert_eq!(fs::read_to_string(&old).unwrap(), "old");
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1, "no half file and no empty folder");

        let mut rights = fs::metadata(&old).unwrap().permissions();
        rights.set_readonly(true);
        fs::set_permissions(&old, rights).unwrap();
        run(tmp.path(), true, &CancelToken::new(), |it| {
            put(it, "a.txt", "new", false);
            it.done();
        });
        assert_eq!(fs::read_to_string(&old).unwrap(), "new");
        assert_eq!(fs::metadata(&old).unwrap().modified().unwrap(), time_of(Some("2020-02-03 04:05:06")).unwrap());
        assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_cancel_leaves_nothing_new() {
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("out");
        let cancel = CancelToken::new();
        run(&dest, false, &cancel, |it| {
            put(it, "x/a.txt", "whole", false);
            cancel.cancel();
        });
        assert!(!dest.exists());
    }

    #[test]
    fn names_that_are_one_for_windows_both_stay() {
        let tmp = tempfile::tempdir().unwrap();
        run(tmp.path(), false, &CancelToken::new(), |it| {
            for (name, text) in [("README", "1"), ("readme", "2"), ("a?.txt", "3"), ("a*.txt", "4")] {
                put(it, name, text, false);
            }
            it.link("copy.txt", "readme", None).unwrap();
            it.link("lost.txt", "nowhere", None).unwrap();
            it.done();
        });
        let read = |n: &str| fs::read_to_string(tmp.path().join(n)).unwrap();
        assert_eq!((read("README"), read("copy.txt")), ("1".into(), "2".into()));
        if cfg!(windows) {
            assert_eq!([read("readme (1)"), read("a_.txt"), read("a_ (1).txt")], ["2", "3", "4"]);
            assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 5);
        }
    }
}
