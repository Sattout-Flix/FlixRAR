//! What the program was started for: an archive, or one of the Explorer menus' commands:
//! `shell <verb> [--dest <folder>] --list <file with one path per line>`.
use crate::dialogs;
use crate::i18n::Language;
use flixrar_core::ExtractTarget;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

pub enum Launch {
    Window(Option<PathBuf>),
    /// The window, with the sheet of a new archive filled in.
    Add { inputs: Vec<PathBuf>, dest: Option<PathBuf>, email: bool },
    Extract { archive: PathBuf, target: ExtractTarget },
    Create { inputs: Vec<PathBuf>, output: PathBuf, email: bool, delete: bool, volume: Option<u64> },
    Test(PathBuf),
}

impl Launch {
    /// It is done in a small window of its own.
    pub fn quick(&self) -> bool {
        matches!(self, Launch::Extract { .. } | Launch::Create { .. } | Launch::Test(_))
    }
}

/// Reads the list and removes it when it is one of our temporary files.
fn read_list(list: &Path) -> Vec<PathBuf> {
    let text = std::fs::read_to_string(list).unwrap_or_default();
    let ours = list.parent() == Some(std::env::temp_dir().as_path())
        && list.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("flixrar-sel-"));
    if ours {
        let _ = std::fs::remove_file(list);
    }
    text.lines().filter(|l| !l.is_empty()).map(PathBuf::from).collect()
}

/// `dir/stem.zip`, or with a number when that exists, so nothing is replaced.
fn free_name(dir: &Path, stem: &str) -> PathBuf {
    let mut out = dir.join(format!("{stem}.zip"));
    let mut n = 2;
    while out.exists() {
        out = dir.join(format!("{stem} ({n}).zip"));
        n += 1;
    }
    out
}

/// `None` when a folder was asked for and none was chosen.
pub fn parse(args: &[OsString], lang: Language) -> Option<Launch> {
    let Some(first) = args.first() else { return Some(Launch::Window(None)) };
    let rest = &args[1..];
    let path = || rest.iter().find(|a| !a.to_string_lossy().starts_with("--")).map(PathBuf::from);
    let has = |flag: &str| rest.iter().any(|a| a == OsStr::new(flag));
    let launch = match first.to_str().unwrap_or_default() {
        "shell" => return shell(rest, lang),
        "extract" => path().map(|archive| Launch::Extract { archive, target: if has("--to-folder") { ExtractTarget::ToFolder } else { ExtractTarget::Here } }),
        "test" => path().map(Launch::Test),
        "add" => {
            let inputs: Vec<PathBuf> = rest.iter().filter(|a| !a.to_string_lossy().starts_with("--")).map(PathBuf::from).collect();
            (!inputs.is_empty()).then_some(Launch::Add { inputs, dest: None, email: false })
        }
        "create" => create(rest),
        _ => None,
    };
    Some(launch.unwrap_or_else(|| Launch::Window(args.iter().map(PathBuf::from).find(|p| p.exists()))))
}

fn create(rest: &[OsString]) -> Option<Launch> {
    let (mut delete, mut volume, mut paths) = (false, None, Vec::new());
    let mut it = rest.iter();
    while let Some(a) = it.next() {
        let text = a.to_string_lossy();
        if text == "--delete" {
            delete = true;
        } else if text == "--split" || text == "-v" {
            volume = it.next().and_then(|v| flixrar_core::parse_volume_size(&v.to_string_lossy()).ok());
        } else if let Some(v) = text.strip_prefix("--split=") {
            volume = flixrar_core::parse_volume_size(v).ok();
        } else if !text.starts_with('-') {
            paths.push(PathBuf::from(a));
        }
    }
    if paths.len() < 2 {
        return None;
    }
    let output = paths.remove(0);
    Some(Launch::Create { inputs: paths, output, email: false, delete, volume })
}

fn shell(rest: &[OsString], lang: Language) -> Option<Launch> {
    let value = |flag: &str| rest.iter().position(|a| a == OsStr::new(flag)).and_then(|i| rest.get(i + 1)).map(PathBuf::from);
    let verb = rest.first().map(|v| v.to_string_lossy().into_owned()).unwrap_or_default();
    let inputs = value("--list").map(|l| read_list(&l)).unwrap_or_default();
    let Some(first) = inputs.first().cloned() else { return Some(Launch::Window(None)) };
    let dest = value("--dest");
    let email = verb.starts_with("email");
    Some(match verb.as_str() {
        "add" | "email-add" => Launch::Add { inputs, dest, email },
        "quick" | "email-quick" => {
            let dir = dest.or_else(|| first.parent().map(Path::to_path_buf)).unwrap_or_default();
            let output = free_name(&dir, &flixrar_core::new_archive_stem(&inputs));
            Launch::Create { inputs, output, email, delete: false, volume: None }
        }
        "extract-here" | "extract-folder" => {
            let inputs = one_of_each(inputs);
            let first = inputs.first().cloned()?;
            // Each further archive gets a window of its own.
            for other in &inputs[1..] {
                spawn(&verb, other, dest.as_deref());
            }
            let folder = verb == "extract-folder";
            let target = match dest {
                Some(d) if folder => ExtractTarget::Custom(d.join(flixrar_core::archive_folder_stem(&first))),
                Some(d) => ExtractTarget::Custom(d),
                None if folder => ExtractTarget::ToFolder,
                None => ExtractTarget::Here,
            };
            Launch::Extract { archive: first, target }
        }
        "extract-to" => {
            let dir = dialogs::pick_folder_dialog(lang, "Select Extract Folder", Some(Path::new(&crate::settings::Prefs::load().extract_dir)))?;
            let inputs = one_of_each(inputs);
            for other in &inputs[1..] {
                spawn("extract-here", other, Some(&dir));
            }
            Launch::Extract { archive: inputs.into_iter().next()?, target: ExtractTarget::Custom(dir) }
        }
        "test" => {
            let inputs = one_of_each(inputs);
            for other in &inputs[1..] {
                spawn("test", other, None);
            }
            Launch::Test(inputs.into_iter().next()?)
        }
        _ => Launch::Window(Some(first)),
    })
}

/// The archives without the further parts of one that is there already: chosen together, they
/// are unpacked once.
fn one_of_each(all: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    all.into_iter()
        .filter(|p| {
            let whole = flixrar_core::resolve_volume_set(p).map(|set| set.first_volume).unwrap_or_else(|_| {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                p.with_file_name(flixrar_core::strip_volume_suffix(&name))
            });
            seen.insert(whole.to_string_lossy().to_lowercase())
        })
        .collect()
}

fn spawn(verb: &str, archive: &Path, dest: Option<&Path>) {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let list = std::env::temp_dir().join(format!("flixrar-sel-{}-{n}.txt", std::process::id()));
    if std::fs::write(&list, archive.to_string_lossy().as_bytes()).is_err() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let mut command = std::process::Command::new(exe);
    command.args(["shell", verb]);
    if let Some(dest) = dest {
        command.arg("--dest").arg(dest);
    }
    let _ = command.arg("--list").arg(list).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(all: &[&str]) -> Vec<OsString> {
        all.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_menus_commands_are_read() {
        let list = std::env::temp_dir().join(format!("flixrar-sel-test-{}.txt", std::process::id()));
        std::fs::write(&list, "C:\\a\\صور.zip\n").unwrap();
        let list_arg = list.to_string_lossy().into_owned();
        let got = parse(&args(&["shell", "extract-folder", "--dest", "D:\\x", "--list", &list_arg]), Language::En).unwrap();
        let Launch::Extract { archive, target } = got else { panic!() };
        assert_eq!(archive, Path::new("C:\\a\\صور.zip"));
        assert_eq!(target, ExtractTarget::Custom(PathBuf::from("D:\\x\\صور")));
        assert!(!list.exists());
    }

    #[test]
    fn the_parts_of_an_archive_are_unpacked_once() {
        let dir = std::env::temp_dir().join(format!("flixrar-parts-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let all: Vec<PathBuf> = ["a.part2.rar", "a.part1.rar", "a.part3.rar", "b.7z.001", "b.7z.002", "c.zip"].iter().map(|n| dir.join(n)).collect();
        all.iter().for_each(|p| std::fs::write(p, "x").unwrap());
        std::fs::remove_file(&all[3]).unwrap();
        let names: Vec<_> = one_of_each(all).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(names, ["a.part2.rar", "b.7z.001", "c.zip"]);
    }

    #[test]
    fn a_new_archive_from_the_command_line() {
        let got = parse(&args(&["create", "--split", "10M", "out.7z", "a", "b"]), Language::En).unwrap();
        let Launch::Create { inputs, output, volume, delete, .. } = got else { panic!() };
        assert_eq!((inputs.len(), output, volume, delete), (2, PathBuf::from("out.7z"), Some(10 * 1024 * 1024), false));
        assert!(matches!(parse(&args(&["--unknown"]), Language::En), Some(Launch::Window(None))));
    }
}
