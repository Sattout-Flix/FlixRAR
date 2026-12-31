//! Work on archives that runs on threads of its own, and what is asked before it.
use crate::browse;
use crate::i18n::Language;
use flixrar_core::{ExtractTarget, ProgressTracker, ArchiveFormat, 
    ArchiveListing, CancelToken, Changes, CompressionLevel, CreateOptions, ExtractOptions, FlixRarError,
    OperationSummary, ProgressEvent,
};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Why an extraction asks before it begins.
#[derive(Clone)]
pub enum Doubt {
    Large(u64),
    Bomb(u64),
    Space { needed: u64, free: u64 },
    Exists { count: usize, names: Vec<String> },
}

const LARGE: u64 = 10 * 1024 * 1024 * 1024;

fn chosen<'a>(listing: &'a ArchiveListing, opts: &'a ExtractOptions) -> impl Iterator<Item = &'a flixrar_core::ArchiveEntry> {
    listing.entries.iter().filter(|e| !e.is_dir && flixrar_core::formats::matches_selection(&e.path, &opts.selected_entries))
}

pub fn doubt(listing: &ArchiveListing, opts: &ExtractOptions) -> Option<Doubt> {
    if let Some(ratio) = flixrar_core::zip_bomb_ratio(listing) {
        return Some(Doubt::Bomb(ratio));
    }
    let needed = chosen(listing, opts).fold(0u64, |sum, e| sum.saturating_add(e.size));
    let dir = flixrar_core::resolve_extract_destination(&opts.archive_path, &opts.target);
    if let Some(free) = browse::free_space(&dir).filter(|free| needed > *free) {
        return Some(Doubt::Space { needed, free });
    }
    (needed > LARGE).then_some(Doubt::Large(needed))
}

/// The files of the archive that are at the destination already.
pub fn already_there(listing: &ArchiveListing, opts: &ExtractOptions) -> Option<Doubt> {
    let dir = flixrar_core::resolve_extract_destination(&opts.archive_path, &opts.target);
    if !dir.exists() {
        return None;
    }
    let (mut count, mut names) = (0, Vec::new());
    for e in chosen(listing, opts) {
        if flixrar_core::sanitize_extract_path(&dir, &e.path).is_ok_and(|p| p.exists()) {
            count += 1;
            if names.len() < 3 {
                names.push(flixrar_core::visible_name(&e.name).into_owned());
            }
        }
    }
    (count > 0).then_some(Doubt::Exists { count, names })
}

/// WinRAR's Rar.exe, where its setup puts it.
pub fn find_rar() -> Option<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(std::env::var_os).map(|d| PathBuf::from(d).join(r"WinRAR\Rar.exe")).find(|p| p.is_file())
}

/// What Rar.exe alone can put in an archive.
#[derive(Clone, Copy, Default)]
pub struct Extra {
    /// Room for repairing it.
    pub recovery: bool,
    /// A program that extracts itself.
    pub sfx: bool,
}

/// Makes a .rar with Rar.exe, in a folder beside its place: only a whole one is moved there,
/// and an archive that was there is replaced, not added to. False with it when a file could
/// not be read, and is not in it.
pub fn create_rar(rar: &Path, opts: &CreateOptions, extra: Extra, cancel: &CancelToken, told: impl Fn(ProgressEvent)) -> Result<(OperationSummary, bool), FlixRarError> {
    let started = std::time::Instant::now();
    let dir = opts.output_path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let name = opts.output_path.file_name().unwrap_or_default();
    let staging = dir.join(format!(".flixrar-new-{}", std::process::id()));
    std::fs::create_dir_all(&staging)?;
    // What is made goes in a folder of its own: beside it is the list of names.
    let made_in = staging.join("made");
    let level = match opts.level {
        CompressionLevel::Store => "-m0",
        CompressionLevel::Fast => "-m1",
        CompressionLevel::Normal => "-m3",
        CompressionLevel::Maximum => "-m5",
    };
    let mut args: Vec<std::ffi::OsString> = ["a", "-ep1", "-y", level].map(Into::into).into();
    if extra.recovery {
        args.push("-rr3p".into());
    }
    if extra.sfx {
        args.push("-sfx".into());
    }
    if opts.threads > 0 {
        args.push(format!("-mt{}", opts.threads).into());
    }
    if let Some(size) = opts.volume_size {
        args.push(format!("-v{size}b").into());
    }
    if let Some(pw) = opts.password.as_deref().filter(|p| !p.is_empty()) {
        args.push(format!("-p{pw}").into());
    }
    args.extend(["--".into(), made_in.join(name).into_os_string()]);
    let mut run = || {
        std::fs::create_dir_all(&made_in)?;
        args.push(names_file(&staging, opts.inputs.iter().map(|p| full(p)))?);
        run_rar(rar, &args, cancel, &told)
    };
    let result = run().and_then(|all_in| {
        let mut made: Vec<PathBuf> = std::fs::read_dir(&made_in)?.flatten().map(|e| e.path()).collect();
        made.sort();
        let mut bytes = 0;
        for part in &mut made {
            let to = dir.join(part.file_name().unwrap_or_default());
            bytes += part.metadata()?.len();
            std::fs::rename(&*part, &to)?;
            *part = to;
        }
        // Parts of an older set that this one does not have.
        if let Some((stem, n)) = made.last().and_then(|p| rar_part(p)) {
            for n in n + 1.. {
                let width = made[0].file_name().map_or(0, |f| f.to_string_lossy().len()) - stem.len() - ".part.rar".len();
                let old = dir.join(format!("{stem}.part{n:0width$}.rar"));
                if !old.is_file() || std::fs::remove_file(&old).is_err() {
                    break;
                }
            }
        }
        let ms = started.elapsed().as_millis() as u64;
        let summary = OperationSummary {
            output_path: made.first().cloned().ok_or_else(|| FlixRarError::Rar("Rar.exe made no file".to_owned()))?,
            format: opts.format,
            files_processed: opts.inputs.iter().map(|p| files_in(p)).sum(),
            bytes_processed: bytes,
            elapsed_ms: ms,
            average_speed_mb_s: bytes as f64 / 1_048_576.0 / (ms.max(1) as f64 / 1000.0),
            volume_count: made.len(),
            unmarked_files: 0,
            left_out: 0,
        };
        Ok((summary, all_in))
    });
    let _ = std::fs::remove_dir_all(&staging);
    result
}

/// "a.part03.rar" is part 3 of "a".
fn rar_part(path: &Path) -> Option<(String, u32)> {
    let name = path.file_name()?.to_str()?;
    let (stem, n) = name.get(..name.len().checked_sub(4)?)?.rsplit_once(".part")?;
    Some((stem.to_owned(), n.parse().ok()?))
}

/// Whether the parts of the new archive would replace those of another one. Windows asks only
/// about the name without the number of the part.
pub fn parts_there(opts: &CreateOptions) -> bool {
    if opts.volume_size.is_none() {
        return false;
    }
    if opts.format != ArchiveFormat::Rar {
        let mut first = opts.output_path.clone().into_os_string();
        first.push(".001");
        return Path::new(&first).exists();
    }
    let stem = opts.output_path.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
    let dir = opts.output_path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::read_dir(dir).is_ok_and(|all| all.flatten().any(|e| rar_part(&e.path()).is_some_and(|(s, _)| s.to_lowercase() == stem)))
}

fn files_in(path: &Path) -> u64 {
    if !path.is_dir() {
        return 1;
    }
    std::fs::read_dir(path).map(|all| all.flatten().map(|e| if e.file_type().is_ok_and(|t| t.is_dir()) { files_in(&e.path()) } else { 1 }).sum()).unwrap_or(0)
}

/// Names for Rar.exe, one to a line in a file: a command line holds only so many.
fn names_file(dir: &Path, names: impl Iterator<Item = String>) -> std::io::Result<std::ffi::OsString> {
    let text: String = names.map(|n| n + "\r\n").collect();
    let bytes: Vec<u8> = [0xFEFF].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    let file = dir.join("names.txt");
    std::fs::write(&file, bytes)?;
    let mut arg = std::ffi::OsString::from("@");
    arg.push(file);
    Ok(arg)
}

fn full(path: &Path) -> String {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().into_owned()
}

/// Runs Rar.exe. False when it could not read all of the files.
fn run_rar(rar: &Path, args: &[std::ffi::OsString], cancel: &CancelToken, told: &dyn Fn(ProgressEvent)) -> Result<bool, FlixRarError> {
    let started = std::time::Instant::now();
    let mut command = Command::new(rar);
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut child = command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()?;
    // It writes how far it is as " 12%", over and over.
    if let Some(mut out) = child.stdout.take() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            let mut number = 0u32;
            while let Ok(n @ 1..) = out.read(&mut buf) {
                let mut last = None;
                for &b in &buf[..n] {
                    match b {
                        b'0'..=b'9' => number = (number * 10 + u32::from(b - b'0')).min(1000),
                        b'%' if number <= 100 => last = Some(std::mem::take(&mut number)),
                        _ => number = 0,
                    }
                }
                if let Some(percent) = last {
                    let _ = tx.send(percent);
                }
            }
        });
        loop {
            if cancel.is_cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(FlixRarError::Cancelled);
            }
            match rx.recv_timeout(std::time::Duration::from_millis(100)) {
                Ok(percent) => told(ProgressEvent {
                    operation: String::new(),
                    current_file: String::new(),
                    files_done: 0,
                    files_total: 0,
                    bytes_done: 0,
                    bytes_total: 0,
                    elapsed_ms: started.elapsed().as_millis() as u64,
                    eta_ms: None,
                    speed_mb_s: 0.0,
                    percent: f64::from(percent),
                    paused: false,
                }),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    }
    let status = child.wait()?;
    // Files that could not be read (1), or opened (6). The archive is whole without them.
    match status.code() {
        Some(code @ (0 | 1 | 6)) => Ok(code == 0),
        Some(11) => Err(FlixRarError::InvalidPassword),
        code => Err(FlixRarError::Rar(format!("Rar.exe ({})", code.unwrap_or(-1)))),
    }
}

/// Whether the archive carries what it can be repaired with: Rar.exe drops it on a change.
fn has_recovery(rar: &Path, archive: &Path, password: Option<&str>) -> bool {
    const NO_WINDOW: u32 = 0x0800_0000;
    let shown = Command::new(rar)
        .args(["lt", &format!("-p{}", password.filter(|p| !p.is_empty()).unwrap_or("-")), "--"])
        .arg(archive)
        .stdin(Stdio::null())
        .creation_flags(NO_WINDOW)
        .output();
    shown.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| l.starts_with("Details:") && l.contains("recovery record")))
}

/// Changes a .rar with Rar.exe, in a copy that takes its place when all went well.
pub fn change_rar(rar: &Path, archive: &Path, changes: &Changes, password: Option<&str>, cancel: &CancelToken, told: impl Fn(ProgressEvent)) -> Result<(), FlixRarError> {
    let dir = archive.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let staging = dir.join(format!(".flixrar-new-{}", std::process::id()));
    std::fs::create_dir_all(&staging)?;
    let run = || {
        let copy = staging.join(archive.file_name().unwrap_or_default());
        std::fs::copy(archive, &copy)?;
        let back = |p: &str| p.replace('/', "\\");
        // Not "-p-" without a password: Rar.exe would lock what is added with "-" as the password.
        let lock = password.filter(|p| !p.is_empty()).map(|p| std::ffi::OsString::from(format!("-p{p}")));
        let go = |command: &str, more: &[String], names: &[String]| {
            let mut args: Vec<std::ffi::OsString> = vec![command.into(), "-y".into()];
            args.extend(lock.clone());
            args.extend(more.iter().map(Into::into));
            args.extend(["--".into(), copy.clone().into_os_string()]);
            args.push(names_file(&staging, names.iter().cloned())?);
            run_rar(rar, &args, cancel, &told)
        };
        if !changes.delete.is_empty() {
            go("d", &[], &changes.delete.iter().map(|p| back(p)).collect::<Vec<_>>())?;
        }
        if let Some((from, to)) = &changes.rename {
            go("rn", &[], &[back(from), back(to)])?;
        }
        if !changes.add.is_empty() {
            let mut more = vec!["-ep1".to_owned()];
            if !changes.into.is_empty() {
                more.push(format!("-ap{}", back(&changes.into)));
            }
            go("a", &more, &changes.add.iter().map(|p| full(p)).collect::<Vec<_>>())?;
        }
        if !copy.is_file() {
            return Err(FlixRarError::InvalidInput("the archive would be empty".to_owned()));
        }
        let whole = |first: Vec<std::ffi::OsString>| {
            let mut args = first;
            args.push("-y".into());
            args.extend(lock.clone());
            args.extend(["--".into(), copy.clone().into_os_string()]);
            run_rar(rar, &args, cancel, &told)
        };
        if let Some(comment) = &changes.comment {
            let file = staging.join("comment.txt");
            let text = comment.replace('\n', "\r\n");
            std::fs::write(&file, [0xFEFF].into_iter().chain(text.encode_utf16()).flat_map(u16::to_le_bytes).collect::<Vec<u8>>())?;
            let mut from = std::ffi::OsString::from("-z");
            from.push(file);
            whole(vec!["c".into(), "-scuc".into(), from])?;
        }
        let protect = changes.protect || has_recovery(rar, archive, password);
        // Locking comes last, as nothing can be changed after it, and drops the record unless told.
        if changes.lock {
            whole(["k", "-rr3p"].iter().take(1 + usize::from(protect)).map(Into::into).collect())?;
        } else if protect {
            whole(vec!["rr3p".into()])?;
        }
        cancel.check()?;
        keep_mark(archive, &copy);
        std::fs::rename(&copy, archive)?;
        Ok(())
    };
    let result = run();
    let _ = std::fs::remove_dir_all(&staging);
    result
}

/// The mark of a file from the internet goes with what is made of it.
fn keep_mark(from: &Path, to: &Path) {
    let stream = |p: &Path| {
        let mut name = p.as_os_str().to_owned();
        name.push(":Zone.Identifier");
        PathBuf::from(name)
    };
    if let Ok(mark) = std::fs::read(stream(from)) {
        let _ = std::fs::write(stream(to), mark);
    }
}

/// Has Rar.exe repair a damaged .rar. The repaired one is put beside it; false with it when
/// some of it is damaged still.
pub fn repair_rar(rar: &Path, archive: &Path, cancel: &CancelToken, told: impl Fn(ProgressEvent)) -> Result<(PathBuf, bool), FlixRarError> {
    let dir = archive.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let staging = dir.join(format!(".flixrar-new-{}", std::process::id()));
    std::fs::create_dir_all(&staging)?;
    let run = || {
        let mut to = staging.clone().into_os_string();
        to.push("\\");
        let args = ["r".into(), "-y".into(), "-p-".into(), "--".into(), archive.as_os_str().to_owned(), to];
        run_rar(rar, &args, cancel, &told)?;
        let made = std::fs::read_dir(&staging)?.flatten().next().ok_or_else(|| FlixRarError::Rar("nothing to repair".to_owned()))?;
        let stem = archive.file_stem().unwrap_or_default().to_string_lossy();
        let mut out = dir.join(format!("{stem} (repaired).rar"));
        let mut n = 2;
        while out.exists() {
            out = dir.join(format!("{stem} (repaired {n}).rar"));
            n += 1;
        }
        keep_mark(archive, &made.path());
        std::fs::rename(made.path(), &out)?;
        let whole = match flixrar_core::test_archive(&out, None, &flixrar_core::ProgressTracker::noop(""), cancel) {
            Ok(_) | Err(FlixRarError::PasswordRequired) => true,
            Err(_) => false,
        };
        Ok((out, whole))
    };
    let result = run();
    let _ = std::fs::remove_dir_all(&staging);
    result
}

/// What Windows' own virus scanner says of an archive.
#[derive(Debug, PartialEq)]
pub enum Scan {
    Clean,
    Found(Vec<String>),
    /// It is not there, or another one is used in its place.
    Unavailable,
}

/// The newest scanner of Microsoft Defender.
fn defender() -> Option<PathBuf> {
    let updated = std::env::var_os("ProgramData").and_then(|d| {
        let all = std::fs::read_dir(PathBuf::from(d).join(r"Microsoft\Windows Defender\Platform")).ok()?;
        // "4.18.26110.10-0": by its numbers, not its letters.
        let number = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().split(['.', '-']).map(|n| n.parse::<u32>().ok()).collect::<Option<Vec<_>>>();
        all.flatten().filter_map(|e| Some((number(&e.path())?, e.path().join("MpCmdRun.exe")))).filter(|(_, p)| p.is_file()).max().map(|(_, p)| p)
    });
    updated.or_else(|| std::env::var_os("ProgramFiles").map(|d| PathBuf::from(d).join(r"Windows Defender\MpCmdRun.exe")).filter(|p| p.is_file()))
}

/// Has the archive, and all its parts, looked through. Nothing is taken away or changed.
pub fn scan(archive: &Path, cancel: &CancelToken) -> Result<Scan, FlixRarError> {
    let Some(scanner) = defender() else { return Ok(Scan::Unavailable) };
    let parts = flixrar_core::resolve_volume_set(archive).map(|set| set.volumes).unwrap_or_else(|_| vec![archive.to_path_buf()]);
    let mut found = Vec::new();
    for part in parts {
        const NO_WINDOW: u32 = 0x0800_0000;
        let mut child = Command::new(&scanner)
            .args(["-Scan", "-ScanType", "3", "-DisableRemediation", "-File"])
            .arg(full(&part))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(NO_WINDOW)
            .spawn()?;
        let out = child.stdout.take();
        let said = std::thread::spawn(move || {
            let mut text = Vec::new();
            let _ = out.map(|mut o| o.read_to_end(&mut text));
            String::from_utf8_lossy(&text).into_owned()
        });
        let status = loop {
            if cancel.is_cancelled() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(FlixRarError::Cancelled);
            }
            match child.try_wait()? {
                Some(status) => break status,
                None => std::thread::sleep(std::time::Duration::from_millis(100)),
            }
        };
        match scan_said(status.code(), &said.join().unwrap_or_default()) {
            Scan::Clean => {}
            Scan::Found(names) => found.extend(names),
            Scan::Unavailable => return Ok(Scan::Unavailable),
        }
    }
    found.sort();
    found.dedup();
    Ok(if found.is_empty() { Scan::Clean } else { Scan::Found(found) })
}

/// It ends with 2 both when it found something and when it could not look.
fn scan_said(code: Option<i32>, text: &str) -> Scan {
    let names: Vec<String> = text.lines().filter_map(|l| l.trim_start().strip_prefix("Threat ")?.trim_start().strip_prefix(':').map(|n| n.trim().to_owned())).collect();
    match code {
        _ if !names.is_empty() => Scan::Found(names),
        Some(0) => Scan::Clean,
        _ => Scan::Unavailable,
    }
}

/// While something is worked on, other programs may go first.
pub fn go_calmly(calm: bool) {
    use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, NORMAL_PRIORITY_CLASS, SetPriorityClass};
    // SAFETY: the handle stands for this process and needs no closing.
    unsafe { SetPriorityClass(GetCurrentProcess(), if calm { BELOW_NORMAL_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS }) };
}

/// Copies files into a folder as Explorer does: Windows shows how far it is, and asks about
/// those that are there. In the folder they are from, the copies get names of their own.
pub fn copy_into(paths: &[PathBuf], dir: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{FO_COPY, FOF_ALLOWUNDO, FOF_NOCONFIRMMKDIR, FOF_RENAMEONCOLLISION, SHFILEOPSTRUCTW, SHFileOperationW};
    let mut from: Vec<u16> = paths.iter().flat_map(|p| PathBuf::from(full(p)).as_os_str().encode_wide().chain([0]).collect::<Vec<_>>()).collect();
    from.push(0);
    let to: Vec<u16> = PathBuf::from(full(dir)).as_os_str().encode_wide().chain([0, 0]).collect();
    let same = paths.iter().any(|p| p.parent() == Some(dir));
    // SAFETY: all zero is an empty request; both lists end in two zeros and outlive the call.
    unsafe {
        let mut op: SHFILEOPSTRUCTW = std::mem::zeroed();
        op.wFunc = FO_COPY;
        op.pFrom = from.as_ptr();
        op.pTo = to.as_ptr();
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | if same { FOF_RENAMEONCOLLISION } else { 0 }) as u16;
        SHFileOperationW(&mut op) == 0 && op.fAnyOperationsAborted == 0
    }
}

/// Puts files in the Recycle Bin. False when some are still there.
pub fn recycle(paths: &[PathBuf]) -> bool {
    erase(paths, false)
}

/// Deletes them: to the Recycle Bin, or for good.
pub fn erase(paths: &[PathBuf], forever: bool) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FOF_WANTNUKEWARNING, SHFILEOPSTRUCTW, SHFileOperationW};
    let mut from: Vec<u16> = paths.iter().flat_map(|p| PathBuf::from(full(p)).as_os_str().encode_wide().chain([0]).collect::<Vec<_>>()).collect();
    from.push(0);
    // SAFETY: all zero is an empty request.
    let mut op: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    op.wFunc = FO_DELETE;
    op.pFrom = from.as_ptr();
    // Windows still asks before it removes for good what the bin does not take.
    let bin = if forever { 0 } else { FOF_ALLOWUNDO | FOF_WANTNUKEWARNING };
    op.fFlags = (FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT | bin) as u16;
    // SAFETY: the list of paths ends in two zeros and outlives the call.
    unsafe { SHFileOperationW(&mut op) == 0 && op.fAnyOperationsAborted == 0 }
}

/// What is about to be removed from an archive goes to the Recycle Bin: it is extracted beside the
/// archive, where Windows puts it when it is restored, and thrown away from there.
pub fn keep_removed(opts: &ExtractOptions, lang: Language, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<(), FlixRarError> {
    let dir = opts.archive_path.parent().unwrap_or(Path::new("."));
    let name = opts.archive_path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let word = if lang == Language::Ar { "محذوفات" } else { "deleted" };
    let place = (1..).map(|n| dir.join(if n == 1 { format!("{name} ({word})") } else { format!("{name} ({word} {n})") })).find(|p| !p.exists()).unwrap_or_default();
    std::fs::create_dir(&place)?;
    let opts = ExtractOptions { target: ExtractTarget::Custom(place.clone()), ..opts.clone() };
    let result = flixrar_core::extract_archive(&opts, 0, tracker, cancel).and_then(|_| {
        let files = opts.selected_entries.iter().map(|e| flixrar_core::sanitize_extract_path(&place, e)).collect::<Result<Vec<_>, _>>()?;
        cancel.check()?;
        if files.iter().all(|f| f.exists()) && recycle(&files) { Ok(()) } else { Err(FlixRarError::Other(NOT_IN_BIN.to_owned())) }
    });
    let _ = std::fs::remove_dir_all(&place);
    result
}

pub const NOT_IN_BIN: &str = "not in the Recycle Bin";

/// Temp folders of this run: `open` for files opened from archives, `drag` for dragged ones.
pub fn temp_dir(what: &str) -> std::io::Result<PathBuf> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = temp_root().join(format!("{}-{n}-{what}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn temp_root() -> PathBuf {
    std::env::temp_dir().join("FlixRAR")
}

/// Removes the temp folders of this run, and those left for a day by runs that ended badly. What
/// was dragged out a while ago stays for an hour: Windows may still be copying it.
pub fn clean_temp(at_end: bool) {
    let own = format!("{}-", std::process::id());
    let Ok(all) = std::fs::read_dir(temp_root()) else { return };
    for e in all.flatten() {
        let mine = e.file_name().to_string_lossy().starts_with(&own);
        let age = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map_or(0, |a| a.as_secs());
        let dragged = e.file_name().to_string_lossy().ends_with("-drag");
        if if mine { at_end && (!dragged || age > 600) } else { age > if dragged { 3600 } else { 86_400 } } {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    let _ = std::fs::remove_dir(temp_root());
}

/// Opens it as a double press in Explorer does.
pub fn shell_open(path: &Path, verb: &str) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let file: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let verb: Vec<u16> = verb.encode_utf16().chain([0]).collect();
    // SAFETY: both strings end in zero and outlive the call.
    let r = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
    r as usize > 32
}

#[cfg(test)]
mod tests {
    use super::*;
    use flixrar_core::ArchiveFormat;

    fn files(path: &Path) -> Vec<String> {
        let mut all: Vec<String> = flixrar_core::list_archive(path, None).unwrap().entries.iter().filter(|e| !e.is_dir).map(|e| e.path.clone()).collect();
        all.sort();
        all
    }

    /// Only where WinRAR is installed.
    #[test]
    fn rar_is_made_changed_and_repaired() {
        let Some(rar) = find_rar() else { return };
        let dir = std::env::temp_dir().join(format!("flixrar-rar-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("صور")).unwrap();
        std::fs::write(dir.join("صور/ا.txt"), "one").unwrap();
        std::fs::write(dir.join("-b @c.txt"), "two").unwrap();
        let none = CancelToken::new();
        let output = dir.join("x.rar");
        let opts = CreateOptions { inputs: vec![dir.join("صور"), dir.join("-b @c.txt")], output_path: output.clone(), format: ArchiveFormat::Rar, level: CompressionLevel::Normal, password: None, threads: 0, volume_size: None };
        let (summary, all_in) = create_rar(&rar, &opts, Extra { recovery: true, sfx: false }, &none, |_| {}).unwrap();
        assert!(all_in);
        assert_eq!(summary.volume_count, 1);
        assert_eq!(files(&output), ["-b @c.txt", "صور/ا.txt"]);

        let go = |changes: Changes| {
            change_rar(&rar, &output, &changes, None, &none, |_| {}).unwrap();
            assert!(!flixrar_core::list_archive(&output, None).unwrap().has_encrypted_entries);
            flixrar_core::test_archive(&output, None, &flixrar_core::ProgressTracker::noop(""), &none).unwrap();
        };
        go(Changes { rename: Some(("صور/ا.txt".into(), "صور/ب.txt".into())), ..Changes::default() });
        std::fs::write(dir.join("new.txt"), "three").unwrap();
        go(Changes { add: vec![dir.join("new.txt")], into: "صور".into(), ..Changes::default() });
        assert_eq!(files(&output), ["-b @c.txt", "صور/new.txt", "صور/ب.txt"]);
        go(Changes { delete: vec!["-b @c.txt".into(), "صور/new.txt".into()], ..Changes::default() });
        assert_eq!(files(&output), ["صور/ب.txt"]);

        let about = || flixrar_core::archive_details(&output).unwrap();
        go(Changes { comment: Some("سطر أول\nline two".into()), ..Changes::default() });
        assert_eq!((about().comment.as_str(), about().recovery, about().locked), ("سطر أول\nline two", true, false));
        go(Changes { comment: Some(String::new()), protect: true, ..Changes::default() });
        assert_eq!((about().comment.as_str(), about().recovery), ("", true));
        std::fs::copy(&output, dir.join("open.rar")).unwrap();
        go(Changes { comment: Some("last".into()), lock: true, ..Changes::default() });
        assert_eq!((about().comment.as_str(), about().recovery, about().locked), ("last", true, true));
        std::fs::rename(dir.join("open.rar"), &output).unwrap();

        let mut bytes = std::fs::read(&output).unwrap();
        let mid = bytes.windows(3).position(|w| w == b"one").unwrap();
        bytes[mid] ^= 0xFF;
        std::fs::write(&output, &bytes).unwrap();
        assert!(flixrar_core::test_archive(&output, None, &flixrar_core::ProgressTracker::noop(""), &none).is_err());
        let (good, whole) = repair_rar(&rar, &output, &none, |_| {}).unwrap();
        assert!(whole);
        assert_eq!(good.file_name().unwrap(), "x (repaired).rar");
        flixrar_core::test_archive(&good, None, &flixrar_core::ProgressTracker::noop(""), &none).unwrap();

        let exe = CreateOptions { output_path: dir.join("self.exe"), ..opts };
        create_rar(&rar, &exe, Extra { recovery: false, sfx: true }, &none, |_| {}).unwrap();
        assert_eq!(&std::fs::read(dir.join("self.exe")).unwrap()[..2], b"MZ");
        assert!(std::fs::read_dir(&dir).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().starts_with(".flixrar")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_the_scanner_says_is_understood() {
        let found = "Scan starting...\r\nScan finished.\r\nScanning C:\\a.zip found 1 threats.\r\n\r\n<====LIST OF DETECTED THREATS====>\r\n---- Threat information ----\r\nThreat                  : Virus:DOS/EICAR_Test_File\r\nResources               : 1 total\r\n";
        assert_eq!(scan_said(Some(2), found), Scan::Found(vec!["Virus:DOS/EICAR_Test_File".into()]));
        assert_eq!(scan_said(Some(0), "Scanning C:\\a.zip found no threats."), Scan::Clean);
        assert_eq!(scan_said(Some(2), "CmdTool: Failed with hr = 0x800106ba."), Scan::Unavailable);
    }

    #[test]
    fn files_are_copied_into_a_folder() {
        let dir = std::env::temp_dir().join(format!("flixrar-نسخ-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("to")).unwrap();
        std::fs::write(dir.join("a.txt"), "x").unwrap();
        assert!(copy_into(&[dir.join("a.txt")], &dir.join("to")));
        assert_eq!(std::fs::read(dir.join("to/a.txt")).unwrap(), b"x");
        assert!(copy_into(&[dir.join("a.txt")], &dir));
        // Beside it, under another name.
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_is_removed_goes_to_the_bin_and_leaves_nothing_beside() {
        let dir = std::env::temp_dir().join(format!("flixrar-removed-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("in")).unwrap();
        std::fs::write(dir.join("in/flixrar-test.txt"), "x").unwrap();
        let zip = dir.join("x.zip");
        let none = CancelToken::new();
        let tracker = ProgressTracker::new("", 0, 0, |_| {});
        flixrar_core::create_archive(&CreateOptions { inputs: vec![dir.join("in")], output_path: zip.clone(), format: ArchiveFormat::Zip, level: CompressionLevel::Store, password: None, threads: 0, volume_size: None }, &tracker, &none).unwrap();
        let mut opts = ExtractOptions { archive_path: zip, target: ExtractTarget::Here, password: None, selected_entries: vec!["in/flixrar-test.txt".into()], overwrite: true, name_encoding: Default::default() };
        keep_removed(&opts, Language::En, &tracker, &none).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        opts.selected_entries = vec!["in/none".into()];
        assert!(keep_removed(&opts, Language::En, &tracker, &none).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_is_recycled_is_gone_from_its_place() {
        let gone = std::env::temp_dir().join(format!("flixrar-erase-test-{}", std::process::id()));
        std::fs::create_dir_all(gone.join("مجلد")).unwrap();
        std::fs::write(gone.join("مجلد/a.txt"), "x").unwrap();
        assert!(erase(&[gone.clone()], true));
        assert!(!gone.exists());

        let file = std::env::temp_dir().join(format!("flixrar-recycle-test-{}.txt", std::process::id()));
        std::fs::write(&file, "x").unwrap();
        assert!(recycle(&[file.clone()]));
        assert!(!file.exists());
    }

    #[test]
    fn a_rar_holds_only_what_was_chosen_and_parts_replace_parts() {
        use std::os::windows::fs::OpenOptionsExt;
        let Some(rar) = find_rar() else { return };
        let dir = std::env::temp_dir().join(format!("flixrar-pick-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for name in ["a.txt", "sub/a.txt", "open.txt"] {
            std::fs::write(dir.join(name), name).unwrap();
        }
        let none = CancelToken::new();
        let mut opts = CreateOptions { inputs: vec![dir.join("a.txt")], output_path: dir.join("x.rar"), format: ArchiveFormat::Rar, level: CompressionLevel::Store, password: None, threads: 0, volume_size: None };
        let make = |opts: &CreateOptions| create_rar(&rar, opts, Extra::default(), &none, |_| {}).unwrap();
        let names = |p: &Path| flixrar_core::list_archive(p, None).unwrap().entries.into_iter().map(|e| e.path).collect::<Vec<_>>();
        make(&opts);
        assert_eq!(names(&opts.output_path), ["a.txt"], "not the one in the folder beside it");

        // A file that another program keeps for itself is left out, and that is told.
        let open = std::fs::OpenOptions::new().read(true).share_mode(0).open(dir.join("open.txt")).unwrap();
        opts.inputs.push(dir.join("open.txt"));
        assert!(!make(&opts).1);
        assert_eq!(names(&opts.output_path), ["a.txt"]);
        drop(open);

        std::fs::write(dir.join("big"), vec![7; 40_000]).unwrap();
        opts.inputs = vec![dir.join("big")];
        opts.output_path = dir.join("s.rar");
        opts.volume_size = Some(8192);
        assert!(!parts_there(&opts));
        let many = make(&opts).0.volume_count;
        assert!(many > 3 && parts_there(&opts));
        std::fs::write(dir.join("big"), vec![7; 14_000]).unwrap();
        let few = make(&opts).0;
        assert_eq!(std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("s.part")).count(), few.volume_count);
        assert_eq!(names(&few.output_path), ["big"]);
        opts.format = ArchiveFormat::Zip;
        opts.output_path = dir.join("s.zip");
        assert!(!parts_there(&opts));
        std::fs::write(dir.join("s.zip.001"), "").unwrap();
        assert!(parts_there(&opts));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
