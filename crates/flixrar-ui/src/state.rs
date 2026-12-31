//! What the window knows, and what is done when something in it is pressed. Slow work and the
//! dialogs of Windows run on their own threads and come back as messages.
use crate::browse::{self, Item, Kind};
use crate::i18n::{tr_os, trf_os, Language};
use crate::launch::Launch;
use crate::rows::{self, Row};
use crate::work::{self, Doubt};
use crate::settings::Prefs;
use crate::shortcuts::{self, Where};
use crate::taskbar;
use crate::watch::{self, Stamp, Watch};
use crate::{context_menu, dialogs, drag_out, email, file_types, notes, settings, updater};
use flixrar_core::{
    ArchiveDetails, ArchiveFormat, ArchiveListing, CancelToken, Changes, CompressionLevel, CreateOptions, ExtractOptions,
    ExtractTarget, FlixRarError, NameEncoding, OperationSummary, PreviewContent, ProgressEvent,
    ProgressTracker,
};
use flixui::{files, host, pictures};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO: &str = "https://github.com/Sattout-Flix/FlixRAR";
pub const SITE: &str = "https://sattout-flix.github.io/FlixRAR/";

/// Lines of the list built at first, and each time more are asked for.
pub const PAGE: usize = 300;

/// Pictures the viewer shows.
const PICTURES: [&str; 7] = ["png", "jpg", "jpeg", "gif", "bmp", "webp", "ico"];

#[derive(Clone, Copy, PartialEq)]
pub enum View {
    Files,
    Settings,
    About,
}

/// The parts of the settings.
#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    General,
    Windows,
    Extract,
    Compress,
}

/// The folder a setting names.
#[derive(Clone, Copy)]
pub enum Folder {
    Extract,
    Save,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sort {
    Name,
    Size,
    Date,
}

/// Somewhere the list was, to go back to.
#[derive(Clone, PartialEq)]
pub enum Place {
    Computer,
    Folder(PathBuf),
    Archive(PathBuf, String),
}

/// An archive to be read, and where in it to go then.
#[derive(Clone)]
pub struct Ask {
    path: PathBuf,
    password: Option<String>,
    encoding: NameEncoding,
    dir: String,
    /// Where it was before is kept, to go back to.
    keep: bool,
    /// What to tell when it is open; else that it is.
    say: Option<String>,
    /// It is open and was changed by another program: what is chosen and told stays.
    quiet: bool,
}

/// What waits for a password.
#[derive(Clone)]
pub enum Then {
    List(Ask),
    Extract(Box<ExtractOptions>, How),
    Test(PathBuf),
    Open(String),
    View(String),
    Change(Changes),
    Convert,
    /// Nothing but to know it: for what is tried again by hand.
    Know,
}

#[derive(Clone, Copy, Default)]
pub struct How {
    keep_both: bool,
    /// What makes one think twice was agreed to.
    sure: bool,
    /// Into a folder of its own only when the archive holds more than one thing.
    smart: bool,
    /// Files of a type that the user does not want extracted.
    blocked: usize,
}

pub struct New {
    pub inputs: Vec<PathBuf>,
    pub format: ArchiveFormat,
    pub level: CompressionLevel,
    /// One of `SPLITS`, by its size, or "custom".
    pub split: String,
    pub custom: String,
    pub password: String,
    dest: Option<PathBuf>,
    pub email: bool,
    /// The files go to the Recycle Bin when they are in the archive.
    pub delete: bool,
    pub extra: work::Extra,
    /// Made of what this archive holds, not of files.
    pub convert: Option<PathBuf>,
}

impl New {
    pub fn volume(&self) -> Result<Option<u64>, String> {
        match self.split.as_str() {
            "" => Ok(None),
            "custom" => flixrar_core::parse_volume_size(&self.custom).map(Some).map_err(|e| e.to_string()),
            size => Ok(flixrar_core::parse_volume_size(size).ok()),
        }
    }

    pub fn locks(&self) -> bool {
        self.format.supports_encryption() || self.format == ArchiveFormat::Rar
    }
}

pub enum Sheet {
    Password { path: PathBuf, typed: String, wrong: bool, then: Then },
    Doubt(Box<ExtractOptions>, How, Doubt),
    Notes(String),
    New(New),
    /// The parts of another archive are where the new one's go.
    Replace(New, PathBuf),
    Delete(Vec<String>),
    Rename { path: String, typed: String },
    /// Files were let go on an archive that can take them.
    Dropped(Vec<PathBuf>),
    Repair(PathBuf),
    /// All about the open archive; `sure` once it was asked to be locked.
    Info { comment: String, sure: bool, leaving: bool },
}

pub enum Outcome {
    Scanned(PathBuf, Result<work::Scan, FlixRarError>),
    Extracted(Box<ExtractOptions>, How, Result<OperationSummary, FlixRarError>),
    Doubted(Box<ExtractOptions>, How, Doubt),
    Created { result: Result<OperationSummary, FlixRarError>, note: Option<&'static str>, email: bool },
    Copied(Result<PathBuf, FlixRarError>),
    Changed(PathBuf, Changes, Option<String>, Result<(), FlixRarError>),
    Repaired(Result<(PathBuf, bool), FlixRarError>),
    Tested(PathBuf, Option<String>, Result<(u64, u64), FlixRarError>),
    /// A file of the archive is on the disk, to be opened.
    Opened(String, Option<String>, Result<PathBuf, FlixRarError>),
    /// Files of the archive are on the disk, to be dragged.
    Ready(Result<Vec<PathBuf>, FlixRarError>),
}

pub enum Msg {
    Open(Option<PathBuf>),
    ExtractTo(Option<PathBuf>),
    Inputs(Vec<PathBuf>),
    Save(Option<PathBuf>),
    CopyTo(Option<PathBuf>),
    Rar(Option<PathBuf>),
    Folder(Folder, Option<PathBuf>),
    Comment(Option<Result<String, String>>),
    Details(PathBuf, ArchiveDetails),
    Pasted,
    Listed(Ask, Stamp, Box<Result<ArchiveListing, FlixRarError>>),
    /// What is shown is like this on the disk now.
    Seen(PathBuf, Stamp),
    Items { stamp: Stamp, turn: u32, folder: Option<PathBuf>, keep: bool, items: std::io::Result<Vec<Item>> },
    Progress(ProgressEvent),
    Finished(Outcome),
    Peeked(u32, Peek),
    Picture(u32, Option<String>, Result<(String, (i32, i32)), FlixRarError>),
    Mailed(PathBuf, Result<(), String>),
    Look,
    /// Files of a folder were deleted, or some were not; for good or to the Recycle Bin.
    Erased(bool, bool),
    Update(Result<updater::UpdateInfo, String>),
    Downloaded(u64),
    Installed(Result<(), String>),
}

pub type Inbox = Arc<Mutex<Vec<Msg>>>;

fn send(inbox: &Inbox, msg: Msg) {
    inbox.lock().unwrap_or_else(|e| e.into_inner()).push(msg);
    host::wake();
}

#[derive(Clone, Copy, PartialEq)]
pub enum Doing {
    Extracting,
    Compressing,
    Testing,
    Opening,
    Changing,
    Repairing,
    Scanning,
}

pub struct Job {
    pub doing: Doing,
    /// The archive.
    pub name: String,
    pub at: Option<ProgressEvent>,
    started: Instant,
    cancel: CancelToken,
    pub can_pause: bool,
}

impl Job {
    /// What is over in a moment shows nothing.
    pub fn shows(&self) -> bool {
        self.started.elapsed() > Duration::from_millis(300)
    }

    pub fn paused(&self) -> bool {
        self.cancel.is_paused()
    }
}

type Done = Arc<Mutex<Option<Result<(), FlixRarError>>>>;

/// Files of the archive that are being dragged, while they are made.
struct Making {
    name: String,
    cancel: CancelToken,
    done: Done,
}

/// The small window an Explorer menu opens.
pub struct Quick {
    pub name: String,
    pub place: String,
    pub outcome: Option<Result<String, String>>,
    mailing: bool,
}

/// The first of what the chosen file holds.
#[derive(Clone)]
pub enum Peek {
    Loading,
    Text(String),
    Picture(String),
    None,
}

pub struct Viewer {
    pub entries: Vec<String>,
    pub now: usize,
    turn: u32,
    pub shown: Option<Result<(String, (i32, i32)), String>>,
}

pub struct State {
    pub lang: Language,
    pub theme: Theme,
    system_dark: bool,
    pub view: View,
    pub listing: Option<Arc<ArchiveListing>>,
    encoding: NameEncoding,
    pub password: Option<String>,
    pub dir: String,
    /// Without an archive open: the folder shown, or the computer.
    pub folder: Option<PathBuf>,
    pub items: Vec<Item>,
    back: Vec<Place>,
    /// What is shown, as it was on the disk when it was read.
    seen: Stamp,
    /// Counts what was opened or read anew.
    pub turn: u32,
    asked: u32,
    /// Counts the pictures and previews asked for.
    looked: u32,
    pub made: RefCell<Option<(rows::Made, Rc<Vec<Row>>)>>,
    pub search: String,
    pub picked: HashSet<String>,
    /// The line pressed last: where a range chosen with Shift begins.
    anchor: Option<String>,
    pressed: Option<(String, Instant)>,
    /// The rectangle being dragged over the list, and what was chosen before it began.
    pub band: Option<([f32; 4], HashSet<String>)>,
    pub sort: (Sort, bool),
    pub shown: usize,
    pub status: String,
    pub status_bad: bool,
    pub sheet: Option<Sheet>,
    /// The password is shown as typed until the eye hides it.
    pub hide_password: bool,
    pub job: Option<Job>,
    pub quick: Option<Quick>,
    pub peek: Option<(String, u32, Peek)>,
    pub viewer: Option<Viewer>,
    /// Files from outside are held over the window.
    pub over: bool,
    dialog_open: bool,
    /// The small window stays when the work is done, to say so.
    pub done_window: bool,
    pub prefs: Prefs,
    pub tab: Tab,
    /// On the desktop and in the Start menu.
    pub shortcuts: [bool; 2],
    /// What the open archive says of itself.
    pub details: Option<ArchiveDetails>,
    /// Counts how often the search was asked for from the keyboard.
    pub find: u32,
    pub rar_path: String,
    pub menu_on: bool,
    pub menu_error: String,
    /// Archives open with FlixRAR, and those that Windows still opens with another program.
    pub files_on: bool,
    pub files_others: Vec<String>,
    pub files_error: String,
    pub update: Option<updater::UpdateInfo>,
    pub update_error: Option<String>,
    pub checking: bool,
    /// Bytes of the new version that have come, while it is downloaded and then installed.
    pub downloading: Option<u64>,
    pub installing: bool,
}

/// Arabic and English; the other languages read the English of the new strings.
pub fn l(lang: Language, en: &'static str, ar: &'static str) -> &'static str {
    if lang == Language::Ar { ar } else { en }
}

impl State {
    pub fn has_rar(&self) -> bool {
        Path::new(self.rar_path.trim()).is_file()
    }

    pub fn dark(&self) -> bool {
        match self.theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => self.system_dark,
        }
    }

    pub fn rtl(&self) -> bool {
        self.lang == Language::Ar
    }

    /// The text in the program's language, for the strings the table has.
    pub fn t(&self, key: &'static str) -> String {
        tr_os(self.lang, key).to_owned()
    }

    pub fn encoding(&self) -> NameEncoding {
        self.encoding
    }

    fn say(&mut self, text: String, bad: bool) {
        self.status = text;
        self.status_bad = bad;
    }

    /// An error in words that say what to do, where there are such.
    fn wrong(&self, e: &FlixRarError) -> String {
        let said = match e {
            FlixRarError::Unreadable { path, .. } => format!("{} {}", l(self.lang, "This file could not be read. It may be open in another program:", "تعذّرت قراءة هذا الملف، وقد يكون مفتوحًا في برنامج آخر:"), isolate(&short_name(path))),
            FlixRarError::Io(io) if io.kind() == std::io::ErrorKind::ResourceBusy => format!("{} {}", l(self.lang, "This file is open in another program, so it was not replaced:", "هذا الملف مفتوح في برنامج آخر، فلم يُستبدل:"), isolate(&short_name(&io.to_string()))),
            FlixRarError::Io(io) if io.kind() == std::io::ErrorKind::StorageFull => l(self.lang, "The disk is full.", "القرص ممتلئ.").to_owned(),
            FlixRarError::Io(io) if io.kind() == std::io::ErrorKind::PermissionDenied => self.t("No permission to write there. Choose another folder."),
            FlixRarError::Io(io) if io.kind() == std::io::ErrorKind::NotFound => l(self.lang, "The file or folder is not there any more.", "الملف أو المجلد لم يعد موجودًا.").to_owned(),
            FlixRarError::UnsupportedFormat(what) => format!("{} {}", l(self.lang, "FlixRAR does not open this kind of file:", "لا يفتح FlixRAR هذا النوع من الملفات:"), isolate(&short_name(what))),
            FlixRarError::PasswordRequired => l(self.lang, "This needs the archive's password.", "هذا يحتاج كلمة مرور الأرشيف.").to_owned(),
            FlixRarError::InvalidPassword => l(self.lang, "That password is not right.", "كلمة المرور غير صحيحة.").to_owned(),
            FlixRarError::AlreadyExists(what) => format!("{} {}", l(self.lang, "That name is taken:", "هذا الاسم مستخدم:"), isolate(&short_name(what))),
            FlixRarError::Cancelled => l(self.lang, "Cancelled", "أُلغي").to_owned(),
            other if ["UnexpectedEof", "failed to fill whole buffer", "unexpected end of file", "unexpected EOF", "Could not find EOCD", "incomplete", "not complete", "out of range"].iter().any(|w| other.to_string().contains(w)) => l(self.lang, "The file is cut short, or its last part is missing.", "الملف ناقص، أو جزؤه الأخير غير موجود.").to_owned(),
            other if ["damaged", "checksum", "crc", "corrupt"].iter().any(|w| other.to_string().to_lowercase().contains(w)) => l(self.lang, "The archive is damaged, or the password is wrong.", "الأرشيف تالف، أو كلمة المرور خاطئة.").to_owned(),
            FlixRarError::Other(what) if what == work::NOT_IN_BIN => l(self.lang, "It could not be put in the Recycle Bin, so nothing was deleted. You can delete it permanently instead.", "تعذّر نقله إلى سلة المحذوفات، فلم يُحذف شيء. يمكنك حذفه نهائيًا بدلًا من ذلك.").to_owned(),
            other => format!("{} ({})", l(self.lang, "That did not work", "لم تنجح العملية"), isolate(&other.to_string().chars().take(160).collect::<String>())),
        };
        said
    }

    /// The types that are not extracted, as an extraction is told of them.
    fn left_out(&self) -> Vec<String> {
        self.prefs.blocked().iter().map(|e| flixrar_core::formats::leave_out(e)).collect()
    }

    fn place(&self) -> Place {
        match (&self.listing, &self.folder) {
            (Some(open), _) => Place::Archive(open.archive_path.clone(), self.dir.clone()),
            (None, Some(dir)) => Place::Folder(dir.clone()),
            (None, None) => Place::Computer,
        }
    }

    /// The archive or the folder that is shown; nothing for the computer.
    fn shown_path(&self) -> Option<PathBuf> {
        self.listing.as_ref().map(|open| open.archive_path.clone()).or_else(|| self.folder.clone()).filter(|_| self.quick.is_none())
    }

    /// The list begins anew: another place is shown.
    fn fresh(&mut self) {
        self.turn += 1;
        self.search.clear();
        self.picked.clear();
        self.anchor = None;
        self.shown = PAGE;
        self.view = View::Files;
    }

    /// The archive's password is known now: what is shown beside the list is read with it.
    fn know(&mut self, password: Option<String>) {
        if self.password != password {
            self.password = password;
            self.peek = None;
        }
    }

    /// Lines that the search hides are not chosen any more.
    pub fn search_for(&mut self, what: &str) {
        self.search = what.to_owned();
        self.shown = PAGE;
        let there: HashSet<String> = rows::rows(self).iter().map(|r| r.path.clone()).collect();
        self.picked.retain(|p| there.contains(p));
        self.anchor = self.anchor.take().filter(|p| there.contains(p));
    }

    fn into_dir(&mut self, dir: String) {
        let from = self.place();
        self.back.push(from);
        self.dir = dir;
        self.fresh();
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_up(&self) -> bool {
        self.listing.is_some() || self.folder.is_some()
    }

    /// The archive that is open, or the only one chosen in a folder.
    pub fn archive(&self) -> Option<PathBuf> {
        if let Some(open) = &self.listing {
            return Some(open.archive_path.clone());
        }
        let mut picked = self.picked.iter();
        match (picked.next(), picked.next()) {
            (Some(one), None) if self.items.iter().any(|i| i.kind == Kind::Archive && i.path == Path::new(one)) => Some(one.into()),
            _ => None,
        }
    }

    /// An archive opened from inside another is in the temp folder, and gone when the window
    /// closes: what it holds goes beside the archive it is from.
    fn beside(&self, archive: &Path, target: ExtractTarget) -> ExtractTarget {
        if !is_temp(archive) || matches!(target, ExtractTarget::Custom(_)) {
            return target;
        }
        let real = self.back.iter().rev().find_map(|p| match p {
            Place::Archive(path, _) if !is_temp(path) => path.parent().map(Path::to_path_buf),
            Place::Folder(dir) => Some(dir.clone()),
            _ => None,
        });
        let Some(dir) = real.or_else(|| std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join("Downloads"))) else { return target };
        ExtractTarget::Custom(if target == ExtractTarget::ToFolder { dir.join(flixrar_core::archive_folder_stem(archive)) } else { dir })
    }

    /// Whether files can be put in the open archive and taken out of it.
    pub fn can_change(&self) -> bool {
        self.listing.as_ref().is_some_and(|open| {
            let format = open.format;
            open.volume_count == 1 && !is_temp(&open.archive_path) && !self.details.as_ref().is_some_and(|d| d.locked) && (flixrar_core::can_change(format) || format == ArchiveFormat::Rar && !self.rar_path.trim().is_empty())
        })
    }

    /// What is written in the sheet is not in the archive yet.
    pub fn unsaved(&self) -> bool {
        let now = self.details.as_ref().map_or("", |d| d.comment.trim_end());
        matches!(&self.sheet, Some(Sheet::Info { comment, .. }) if self.can_comment() && comment.trim_end() != now)
    }

    /// Only these two kinds hold a comment that can be written.
    pub fn can_comment(&self) -> bool {
        self.can_change() && self.listing.as_ref().is_some_and(|o| matches!(o.format, ArchiveFormat::Zip | ArchiveFormat::Rar))
    }

    /// The only line chosen.
    pub fn single(&self) -> Option<Row> {
        let one = self.picked.iter().next().filter(|_| self.picked.len() == 1)?;
        rows::rows(self).iter().find(|r| r.path == *one).cloned()
    }

    /// Where the list is, from the computer on: each part and what a press on it goes to.
    pub fn trail(&self) -> Vec<(String, Place)> {
        let mut parts = vec![(l(self.lang, "This PC", "هذا الجهاز").to_owned(), Place::Computer)];
        let folder = match &self.listing {
            Some(open) if is_temp(&open.archive_path) => None,
            Some(open) => open.archive_path.parent().map(Path::to_path_buf),
            None => self.folder.clone(),
        };
        if let Some(folder) = folder {
            let mut up: Vec<&Path> = folder.ancestors().filter(|p| !p.as_os_str().is_empty()).collect();
            up.reverse();
            parts.extend(up.into_iter().map(|p| {
                let name = p.file_name().map_or_else(|| p.to_string_lossy().trim_end_matches('\\').to_owned(), |n| n.to_string_lossy().into_owned());
                (name, Place::Folder(p.to_path_buf()))
            }));
        }
        if let Some(open) = &self.listing {
            let path = &open.archive_path;
            parts.push((file_name(path), Place::Archive(path.clone(), String::new())));
            let mut dir = String::new();
            for name in self.dir.split('/').filter(|n| !n.is_empty()) {
                if !dir.is_empty() {
                    dir.push('/');
                }
                dir.push_str(name);
                parts.push((flixrar_core::visible_name(name).into_owned(), Place::Archive(path.clone(), dir.clone())));
            }
        }
        parts
    }

    fn done(&mut self, text: String, bad: bool) -> bool {
        self.job = None;
        match &mut self.quick {
            Some(q) => {
                q.outcome = Some(if bad { Err(text) } else { Ok(text) });
                !bad && !self.done_window
            }
            None => {
                self.say(text, bad);
                false
            }
        }
    }
}

/// A path or a number stays in its own direction inside Arabic.
pub fn isolate(text: &str) -> String {
    format!("\u{2068}{text}\u{2069}")
}

fn short_name(path: &str) -> String {
    path.rsplit(['\\', '/']).next().unwrap_or(path).to_owned()
}

/// Files of the archive, for another program to take.
fn unpack_for_others(opts: &ExtractOptions, listing: &ArchiveListing, tracker: &ProgressTracker, cancel: &CancelToken) -> Result<(), FlixRarError> {
    match work::doubt(listing, opts) {
        Some(Doubt::Bomb(_) | Doubt::Space { .. }) => Err(FlixRarError::Other("too large to drag; extract it instead".to_owned())),
        _ => flixrar_core::extract_archive(opts, 0, tracker, cancel).map(drop),
    }
}

fn is_temp(path: &Path) -> bool {
    path.starts_with(work::temp_root())
}

pub fn is_picture(name: &str) -> bool {
    Path::new(name).extension().and_then(|e| e.to_str()).is_some_and(|e| PICTURES.iter().any(|p| e.eq_ignore_ascii_case(p)))
}

pub fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

pub fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    let mut unit = "B";
    for next in ["KB", "MB", "GB", "TB"] {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = next;
    }
    if unit == "B" { format!("{bytes} B") } else { format!("{value:.1} {unit}") }
}

pub struct App {
    pub st: RefCell<State>,
    inbox: Inbox,
    pub dirty: Rc<Cell<bool>>,
    worker: RefCell<Option<std::thread::JoinHandle<()>>>,
    /// Where a line was pressed, and whether it has been dragged off since.
    held: Cell<Option<(f32, f32, bool)>>,
    watch: Watch,
    title: RefCell<String>,
}

impl App {
    pub fn start(launch: Launch, lang: Language) -> Rc<App> {
        let theme = match settings::text("theme").as_deref() {
            Some("light") => Theme::Light,
            Some("system") => Theme::System,
            _ => Theme::Dark,
        };
        let rar = settings::text("rar_exe_path").filter(|p| !p.trim().is_empty());
        let prefs = Prefs::load();
        flixrar_core::limit_threads(prefs.threads);
        let app = Rc::new(App {
            st: RefCell::new(State {
                lang,
                theme,
                system_dark: settings::system_dark(),
                view: View::Files,
                listing: None,
                encoding: NameEncoding::Auto,
                password: None,
                dir: String::new(),
                folder: None,
                items: Vec::new(),
                back: Vec::new(),
                seen: None,
                turn: 0,
                asked: 0,
                looked: 0,
                made: RefCell::default(),
                search: String::new(),
                picked: HashSet::new(),
                anchor: None,
                pressed: None,
                band: None,
                sort: (Sort::Name, true),
                shown: PAGE,
                status: String::new(),
                status_bad: false,
                sheet: None,
                hide_password: false,
                job: None,
                quick: None,
                peek: None,
                viewer: None,
                over: false,
                dialog_open: false,
                done_window: settings::get("done_window").and_then(|v| v.as_bool()).unwrap_or(false),
                rar_path: rar.or_else(|| work::find_rar().map(|p| p.display().to_string())).unwrap_or_default(),
                prefs,
                tab: Tab::General,
                shortcuts: [false; 2],
                details: None,
                find: 0,
                menu_on: context_menu::status().enabled,
                menu_error: String::new(),
                files_on: file_types::on(),
                files_others: Vec::new(),
                files_error: String::new(),
                update: None,
                update_error: None,
                checking: false,
                downloading: None,
                installing: false,
            }),
            inbox: Arc::default(),
            dirty: Rc::default(),
            worker: RefCell::default(),
            held: Cell::default(),
            watch: Watch::default(),
            title: RefCell::default(),
        });
        let small = |name: &Path, place: &Path| {
            app.st.borrow_mut().quick = Some(Quick { name: file_name(name), place: place.display().to_string(), outcome: None, mailing: false });
        };
        match launch {
            Launch::Extract { archive, target } => {
                small(&archive, &flixrar_core::resolve_extract_destination(&archive, &target));
                let left_out = app.st.borrow().prefs.blocked().iter().map(|e| flixrar_core::formats::leave_out(e)).collect();
                let opts = ExtractOptions { archive_path: archive, target, password: None, selected_entries: left_out, overwrite: false, name_encoding: NameEncoding::Auto };
                app.run_extract(opts, How::default());
                return app;
            }
            Launch::Test(archive) => {
                small(&archive, archive.parent().unwrap_or(Path::new("")));
                app.run_test(archive, None);
                return app;
            }
            Launch::Create { inputs, output, email, delete, volume } => {
                small(&output, output.parent().unwrap_or(Path::new("")));
                let format = flixrar_core::detect_by_extension(&output).unwrap_or(ArchiveFormat::Zip);
                let (level, threads) = (app.st.borrow().prefs.level, app.st.borrow().prefs.threads);
                app.create(CreateOptions { inputs, output_path: output, format, level, password: None, threads, volume_size: volume }, work::Extra::default(), email, delete);
                return app;
            }
            Launch::Add { inputs, dest, email } => {
                app.go(dest.clone().or_else(|| inputs.first()?.parent().map(Path::to_path_buf)).map_or(Place::Computer, Place::Folder), false);
                app.new_archive(inputs, dest, email);
            }
            Launch::Window(Some(path)) if path.is_dir() => app.go(Place::Folder(path), false),
            Launch::Window(open) => {
                // Behind the archive, and what is shown when it cannot be opened.
                let last = Some(settings::text("folder").unwrap_or_default()).filter(|_| app.st.borrow().prefs.last_folder).map(PathBuf::from).filter(|p| p.is_dir());
                app.go(open.as_deref().and_then(Path::parent).map(Path::to_path_buf).or(last).map_or(Place::Computer, Place::Folder), false);
                if let Some(path) = open {
                    app.list(path, false);
                }
                // Once after an update: what it brought.
                let seen = settings::text("seen_version");
                if seen.as_deref() != Some(VERSION) {
                    settings::save("seen_version", VERSION.into());
                    if seen.is_some() {
                        app.st.borrow_mut().sheet = notes::of_version(VERSION, lang).map(Sheet::Notes);
                    }
                }
            }
        }
        let inbox = app.inbox.clone();
        app.watch.start(move |path, stamp| send(&inbox, Msg::Seen(path, stamp)));
        app.check_update();
        app
    }

    /// Does something to the state and has the page built again.
    pub fn act(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.st.borrow_mut());
        self.dirty.set(true);
    }

    // Going about

    /// Goes to a place; `keep` keeps the one left, to go back to.
    pub fn go(&self, to: Place, keep: bool) {
        self.act(|s| {
            s.view = View::Files;
            s.viewer = None;
            s.say(String::new(), false);
        });
        let folder = match to {
            Place::Archive(path, dir) => {
                let mut s = self.st.borrow_mut();
                if s.listing.as_ref().is_some_and(|open| open.archive_path == path) {
                    if s.dir == dir {
                        return;
                    }
                    if keep {
                        s.into_dir(dir);
                    } else {
                        s.dir = dir;
                        s.fresh();
                    }
                    return;
                }
                drop(s);
                return self.ask(Ask { path, password: None, encoding: NameEncoding::Auto, dir, keep, say: None, quiet: false });
            }
            Place::Folder(path) => Some(path),
            Place::Computer => None,
        };
        self.read_folder(folder, keep);
    }

    fn read_folder(&self, folder: Option<PathBuf>, keep: bool) {
        let (turn, lang) = {
            let mut s = self.st.borrow_mut();
            s.asked += 1;
            (s.asked, s.lang)
        };
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            let stamp = folder.as_deref().and_then(watch::stamp);
            let items = folder.as_deref().map_or_else(|| Ok(browse::home(lang)), browse::folder);
            send(&inbox, Msg::Items { stamp, turn, folder, keep, items });
        });
    }

    /// The folder shown is read again: something in it may have changed.
    pub fn reload(&self) {
        let at = {
            let s = self.st.borrow();
            if s.listing.is_some() || s.quick.is_some() {
                return;
            }
            s.folder.clone()
        };
        self.read_folder(at, false);
    }

    /// What is shown is told to be like this on the disk: when it was read, it may have been
    /// something else. Changed, it is read again; gone, the place before it is shown.
    fn looked_at(&self, path: PathBuf, stamp: Stamp) {
        let ask = {
            let mut s = self.st.borrow_mut();
            if s.shown_path().as_deref() != Some(path.as_path()) || s.seen == stamp {
                return;
            }
            if s.job.is_some() {
                return self.watch.again();
            }
            s.seen = stamp;
            if stamp.is_none() {
                drop(s);
                return self.gone(&path);
            }
            s.listing.is_some().then(|| Ask { path, password: s.password.clone(), encoding: s.encoding, dir: s.dir.clone(), keep: false, say: None, quiet: true })
        };
        match ask {
            Some(ask) => self.ask(ask),
            None => self.reload(),
        }
    }

    /// What was shown is not there any more: back to the last place that is, or to the desktop.
    fn gone(&self, path: &Path) {
        let (to, said) = {
            let mut s = self.st.borrow_mut();
            let last = std::iter::from_fn(|| s.back.pop()).find(|p| match p {
                Place::Computer => true,
                Place::Folder(dir) => dir != path && dir.is_dir(),
                Place::Archive(file, _) => file != path && file.is_file(),
            });
            s.sheet = None;
            let said = format!("{} {}", l(s.lang, "It was deleted or moved:", "حُذف أو نُقل:"), isolate(&file_name(path)));
            (last.or_else(|| browse::own_folder("Desktop", "Desktop").map(Place::Folder)).unwrap_or(Place::Computer), said)
        };
        self.go(to, false);
        self.act(|s| s.say(said, false));
    }

    pub fn back(&self) {
        let last = self.st.borrow_mut().back.pop();
        if let Some(last) = last {
            self.go(last, false);
        }
    }

    pub fn up(&self) {
        let to = {
            let s = self.st.borrow();
            match (&s.listing, &s.folder) {
                (Some(open), _) if !s.dir.is_empty() => Place::Archive(open.archive_path.clone(), s.dir.rsplit_once('/').map(|(a, _)| a.to_owned()).unwrap_or_default()),
                (Some(open), _) if is_temp(&open.archive_path) => {
                    drop(s);
                    return self.back();
                }
                (Some(open), _) => open.archive_path.parent().map_or(Place::Computer, |p| Place::Folder(p.into())),
                (None, Some(dir)) => dir.parent().map_or(Place::Computer, |p| Place::Folder(p.into())),
                (None, None) => return,
            }
        };
        self.go(to, true);
    }

    pub fn close_archive(&self) {
        self.act(|s| {
            s.dir.clear();
            s.status.clear();
        });
        self.up();
    }

    pub fn list(&self, path: PathBuf, keep: bool) {
        self.ask(Ask { path, password: None, encoding: NameEncoding::Auto, dir: String::new(), keep, say: None, quiet: false });
    }

    fn ask(&self, ask: Ask) {
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            let stamp = watch::stamp(&ask.path);
            let result = flixrar_core::list_archive_with(&ask.path, ask.password.as_deref(), ask.encoding);
            send(&inbox, Msg::Listed(ask, stamp, Box::new(result)));
        });
    }

    /// The names of the open archive are read in another encoding.
    pub fn read_names(&self, encoding: NameEncoding) {
        let ask = {
            let s = self.st.borrow();
            let Some(open) = &s.listing else { return };
            Ask { path: open.archive_path.clone(), password: s.password.clone(), encoding, dir: String::new(), keep: false, say: None, quiet: false }
        };
        self.ask(ask);
    }

    // The list

    /// A line pressed: chosen, or with Ctrl or Shift added to what is; pressed twice, opened.
    pub fn press(&self, path: &str) {
        let (ctrl, shift) = (host::held(0x11), host::held(0x10));
        let twice = {
            let mut s = self.st.borrow_mut();
            let twice = !ctrl && !shift && s.pressed.take().is_some_and(|(p, t)| p == path && t.elapsed() < Duration::from_millis(500));
            if !twice {
                s.pressed = Some((path.to_owned(), Instant::now()));
            }
            twice
        };
        self.act(|s| {
            if shift {
                let all = rows::rows(s);
                let at = |p: &str| all.iter().position(|r| r.path == p);
                if let (Some(a), Some(b)) = (s.anchor.as_deref().and_then(at), at(path)) {
                    s.picked = all[a.min(b)..=a.max(b)].iter().map(|r| r.path.clone()).collect();
                    return;
                }
            }
            if ctrl {
                if !s.picked.remove(path) {
                    s.picked.insert(path.to_owned());
                }
            } else {
                s.picked = HashSet::from([path.to_owned()]);
            }
            s.anchor = Some(path.to_owned());
        });
        if twice {
            self.open_line(path);
        }
    }

    /// A rectangle dragged over the list: what it touches is chosen. With Ctrl those are turned
    /// over in what was chosen, with Shift added to it. A press on no line chooses nothing.
    pub fn band(&self, rect: [f32; 4], keys: &[String], done: bool) {
        let (ctrl, shift) = (host::held(0x11), host::held(0x10));
        self.act(|s| {
            s.pressed = None;
            let before = s.band.take().map(|b| b.1);
            if done {
                // A press on nothing; a rectangle that was dragged leaves what it chose.
                if before.is_none() && !ctrl && !shift {
                    s.picked.clear();
                }
                return;
            }
            let before = before.unwrap_or_else(|| s.picked.clone());
            let touched: HashSet<String> = keys.iter().cloned().collect();
            s.picked = if ctrl {
                before.symmetric_difference(&touched).cloned().collect()
            } else if shift {
                before.union(&touched).cloned().collect()
            } else {
                touched
            };
            if let Some(first) = keys.first() {
                s.anchor = Some(first.clone());
            }
            s.band = Some((rect, before));
        });
    }

    /// The box before a line, which adds it or takes it away.
    pub fn check(&self, path: &str) {
        self.act(|s| {
            if !s.picked.remove(path) {
                s.picked.insert(path.to_owned());
            }
            s.anchor = Some(path.to_owned());
        });
    }

    /// Opens what a line names: a folder, an archive, a picture, or a file in its own program.
    pub fn open_line(&self, path: &str) {
        let Some(row) = rows::rows(&self.st.borrow()).iter().find(|r| r.path == path).cloned() else { return };
        if self.st.borrow().listing.is_some() {
            if row.dir() {
                self.act(|s| {
                    s.say(String::new(), false);
                    s.into_dir(row.path)
                });
            } else if is_picture(&row.path) {
                self.view(&row.path);
            } else {
                self.open_entry(row.path, None);
            }
            return;
        }
        match row.kind {
            Kind::Folder | Kind::Drive => self.go(Place::Folder(row.path.into()), true),
            Kind::Archive => self.list(row.path.into(), true),
            Kind::File => self.show_file(Path::new(&row.path)),
        }
    }

    pub fn open_picked(&self) {
        let one = self.st.borrow().single();
        if let Some(row) = one {
            self.open_line(&row.path);
        }
    }

    fn show_file(&self, path: &Path) {
        if !work::shell_open(path, "open") {
            // Windows asks which program opens it.
            if !work::shell_open(path, "openas") {
                self.act(|s| {
                    let said = l(s.lang, "Windows has no program for this file.", "لا يوجد في ويندوز برنامج يفتح هذا الملف.").to_owned();
                    s.say(said, true)
                });
            }
        }
    }

    /// The line above or below, chosen from the keyboard.
    fn step(&self, by: isize) {
        self.act(|s| {
            let all = rows::rows(s);
            if all.is_empty() {
                return;
            }
            let now = s.anchor.as_deref().and_then(|p| all.iter().position(|r| r.path == p));
            let to = now.map_or(0, |n| (n as isize + by).clamp(0, all.len() as isize - 1) as usize);
            s.shown = s.shown.max(to + 1);
            s.picked = HashSet::from([all[to].path.clone()]);
            s.anchor = Some(all[to].path.clone());
            flixui::dom::show_soon(&format!("row-{to}"));
        });
    }

    // Files of the open archive

    fn entry_options(s: &State, entries: Vec<String>, dir: PathBuf, password: Option<String>) -> Option<ExtractOptions> {
        Some(ExtractOptions {
            archive_path: s.listing.as_ref()?.archive_path.clone(),
            target: ExtractTarget::Custom(dir),
            password: password.or_else(|| s.password.clone()),
            selected_entries: entries,
            overwrite: true,
            name_encoding: s.encoding,
        })
    }

    /// Opens a file of the archive in its own program, from a copy in the temp folder. The copy
    /// is read-only: what is changed in it would not come back into the archive.
    pub fn open_entry(&self, entry: String, password: Option<String>) {
        let Ok(dir) = work::temp_dir("open") else { return };
        let opts = Self::entry_options(&self.st.borrow(), vec![entry.clone()], dir.clone(), password);
        let Some(opts) = opts else { return };
        let Some((cancel, tracker, inbox)) = self.start_job(Doing::Opening, short_name(&entry), true) else { return };
        self.work(move || {
            let result = flixrar_core::extract_archive(&opts, 0, &tracker, &cancel)
                .and_then(|_| flixrar_core::sanitize_extract_path(&dir, &entry))
                .and_then(|path| if path.is_file() { Ok(path) } else { Err(FlixRarError::EntryNotFound(entry.clone())) });
            if let Ok(path) = &result {
                if let Ok(meta) = path.metadata() {
                    let mut how = meta.permissions();
                    how.set_readonly(true);
                    let _ = std::fs::set_permissions(path, how);
                }
            }
            send(&inbox, Msg::Finished(Outcome::Opened(entry, opts.password, result)));
        });
    }

    /// The pointer on a line with the button down: moved a little, the files go with it.
    pub fn hold(self: &Rc<Self>, path: &str, x: f32, y: f32) {
        match self.held.get() {
            None => self.held.set(Some((x, y, false))),
            Some((x0, y0, false)) if (x - x0).hypot(y - y0) > 7.0 => {
                self.held.set(Some((x0, y0, true)));
                self.drag(path);
            }
            Some(_) => {}
        }
    }

    pub fn let_go(&self) {
        self.held.set(None);
    }

    /// Ctrl+C: the chosen files, for another folder or program.
    pub fn copy(self: &Rc<Self>) {
        let first = {
            let s = self.st.borrow();
            if s.listing.is_none() {
                let files: Vec<PathBuf> = s.items.iter().filter(|i| i.kind != Kind::Drive && s.picked.contains(i.path.to_string_lossy().as_ref())).map(|i| i.path.clone()).collect();
                drop(s);
                if !files.is_empty() {
                    self.to_clipboard(&files);
                }
                return;
            }
            s.picked.iter().next().cloned()
        };
        if first.is_none() {
            return;
        }
        if let Some((files, opts, listing)) = self.to_unpack() {
            self.unpack(files, opts, listing);
        }
    }

    /// Ctrl+V: into the open archive, or into the folder shown.
    pub fn paste(&self) {
        let files = drag_out::pasted_files();
        if files.is_empty() || self.st.borrow().job.is_some() {
            return;
        }
        let (open, can, folder, lang) = {
            let s = self.st.borrow();
            (s.listing.is_some(), s.can_change(), s.folder.clone(), s.lang)
        };
        if open && can {
            return self.add_to_open(files);
        }
        let Some(dir) = folder.filter(|_| !open) else {
            return self.act(|s| s.say(if open { l(lang, "Files cannot be put in this archive.", "لا يمكن إضافة ملفات إلى هذا الأرشيف.") } else { l(lang, "Open a folder first, then paste.", "افتح مجلدًا أولًا، ثم الصق.") }.to_owned(), true));
        };
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            work::copy_into(&files, &dir);
            send(&inbox, Msg::Pasted);
        });
    }

    fn to_clipboard(&self, files: &[PathBuf]) {
        let copied = drag_out::copy_files(files);
        self.act(|s| match copied {
            Ok(()) => {
                let said = s.t("Files copied to the clipboard. Press Ctrl+V in the folder.");
                s.say(said, false)
            }
            Err(e) => s.say(e, true),
        });
    }

    fn drag(self: &Rc<Self>, path: &str) {
        let entries: Vec<String> = {
            let mut s = self.st.borrow_mut();
            if s.job.is_some() || s.sheet.is_some() {
                return;
            }
            s.pressed = None;
            if !s.picked.contains(path) {
                s.picked = HashSet::from([path.to_owned()]);
            }
            let drive = |p: &str| s.items.iter().any(|i| i.kind == Kind::Drive && i.path == Path::new(p));
            let open = s.listing.is_some();
            s.picked.iter().filter(|p| open || !drive(p)).cloned().collect()
        };
        self.dirty.set(true);
        if entries.is_empty() {
            return;
        }
        if self.st.borrow().listing.is_none() {
            return self.drag_files(entries.into_iter().map(PathBuf::from).collect(), None);
        }
        // Locked: the password is asked for now, not when the files are let go.
        {
            let mut s = self.st.borrow_mut();
            let s = &mut *s;
            let Some(open) = &s.listing else { return };
            if s.password.is_none() && open.entries.iter().any(|e| e.encrypted && flixrar_core::formats::matches_selection(&e.path, &entries)) {
                s.sheet = Some(Sheet::Password { path: open.archive_path.clone(), typed: String::new(), wrong: false, then: Then::Know });
                return;
            }
        }
        let Some((files, opts, listing)) = self.to_unpack() else { return };
        // Where they are let go, Windows looks for them before they are made.
        for (file, dir) in &files {
            let made = if *dir { std::fs::create_dir_all(file) } else { file.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(file, "")) };
            if made.is_err() {
                return;
            }
        }
        let making = self.make_files(opts, listing);
        let paths = files.iter().map(|f| f.0.clone()).collect();
        self.drag_files(paths, Some(making));
    }

    /// The chosen files of the archive: where each is to be on the disk and whether it is a
    /// folder, and how they get there.
    fn to_unpack(&self) -> Option<(Vec<(PathBuf, bool)>, ExtractOptions, Arc<ArchiveListing>)> {
        let s = self.st.borrow();
        let listing = s.listing.clone()?;
        let dir = work::temp_dir("drag").ok()?;
        let mut opts = Self::entry_options(&s, s.picked.iter().cloned().collect(), dir.clone(), None)?;
        opts.selected_entries.extend(s.left_out());
        let folder = |p: &str| listing.entries.iter().any(|e| e.path.strip_prefix(p).is_some_and(|r| r.starts_with('/') || r.is_empty() && e.is_dir));
        let files: Vec<_> = s
            .picked
            .iter()
            .map(|p| (p, folder(p)))
            // A file of a type that is not extracted.
            .filter(|(p, dir)| *dir || flixrar_core::formats::matches_selection(p, &opts.selected_entries))
            .filter_map(|(p, is_dir)| Some((flixrar_core::sanitize_extract_path(&dir, p).ok()?, is_dir)))
            .collect();
        (!files.is_empty()).then_some((files, opts, listing))
    }

    /// For the clipboard.
    fn unpack(&self, files: Vec<(PathBuf, bool)>, opts: ExtractOptions, listing: Arc<ArchiveListing>) {
        let Some((cancel, tracker, inbox)) = self.start_job(Doing::Opening, file_name(&listing.archive_path), true) else { return };
        self.work(move || {
            let result = unpack_for_others(&opts, &listing, &tracker, &cancel);
            send(&inbox, Msg::Finished(Outcome::Ready(result.map(|()| files.into_iter().map(|f| f.0).filter(|p| p.exists()).collect()))));
        });
    }

    /// The files that are dragged are made from the moment they are, so that little is left to
    /// wait for when they are let go. Nothing of it is seen until then.
    fn make_files(&self, opts: ExtractOptions, listing: Arc<ArchiveListing>) -> Making {
        let cancel = CancelToken::new();
        let done: Done = Arc::default();
        let (inbox, stop) = (self.inbox.clone(), cancel.clone());
        let tracker = ProgressTracker::new("", 0, 0, move |ev| if !stop.is_cancelled() { send(&inbox, Msg::Progress(ev)) });
        let making = Making { name: file_name(&listing.archive_path), cancel: cancel.clone(), done: done.clone() };
        self.work(move || {
            let result = unpack_for_others(&opts, &listing, &tracker, &cancel);
            if let (true, ExtractTarget::Custom(dir)) = (result.is_err(), &opts.target) {
                let _ = std::fs::remove_dir_all(dir);
            }
            *done.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
            host::wake();
        });
        making
    }

    /// The files were let go somewhere: what is left of them is waited for, while the window
    /// goes on and shows how far it is.
    fn wait_for_files(&self, making: &Making) -> bool {
        let ended = || making.done.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        if !ended() {
            self.act(|s| s.job = Some(Job { doing: Doing::Opening, name: making.name.clone(), at: None, started: Instant::now(), cancel: making.cancel.clone(), can_pause: true }));
            let lives = host::wait_for(|| {
                if host::pressed(0x1B) {
                    making.cancel.cancel();
                }
                ended()
            });
            self.act(|s| s.job = None);
            if !lives {
                making.cancel.cancel();
                return false;
            }
        }
        match making.done.lock().unwrap_or_else(|e| e.into_inner()).take() {
            Some(Ok(())) => true,
            Some(Err(e)) => {
                self.act(|s| {
                    let said = s.wrong(&e);
                    s.say(said, !matches!(e, FlixRarError::Cancelled));
                });
                false
            }
            None => false,
        }
    }

    /// Files go with the pointer, under a small picture; those of an archive are being made.
    fn drag_files(self: &Rc<Self>, files: Vec<PathBuf>, making: Option<Making>) {
        if files.is_empty() || !host::held(0x01) {
            if let Some(making) = making {
                making.cancel.cancel();
            }
            return;
        }
        let app = self.clone();
        host::outside(move || {
            files::own(true);
            host::let_go();
            let picture = {
                let s = app.st.borrow();
                let first = file_name(&files[0]);
                let name = if files.len() == 1 { first } else { format!("{} {}", files.len(), l(s.lang, "items", "عناصر")) };
                flixui::drag::picture(&name, files[0].is_dir(), s.dark())
            };
            let making = making.map(Rc::new);
            let ready = making.clone().map(|m| -> drag_out::Ready {
                let app = app.clone();
                Box::new(move || app.wait_for_files(&m))
            });
            let result = drag_out::do_drag(&files, picture, ready);
            // Let go where nothing takes them, they are not needed; whole, this changes nothing.
            if let Some(making) = making {
                making.cancel.cancel();
            }
            files::own(false);
            app.held.set(None);
            if let Err(e) = result {
                app.act(|s| s.say(e, true));
            }
            app.reload();
        });
    }

    /// The first of what the chosen file holds, read as soon as it is the only one chosen.
    fn look(&self) {
        let mut s = self.st.borrow_mut();
        let wanted = s.single().filter(|r| s.listing.is_some() && !r.dir() && r.kind != Kind::Archive).map(|r| r.path);
        if s.peek.as_ref().map(|p| &p.0) == wanted.as_ref() {
            return;
        }
        if let Some((_, turn, _)) = s.peek.take() {
            pictures::forget(&format!("peek{turn}"));
        }
        let Some(entry) = wanted else { return };
        s.looked += 1;
        let turn = s.looked;
        let Some(open) = s.listing.clone() else { return };
        // One file of these is found by unpacking all before it.
        let slow = !matches!(open.format, ArchiveFormat::Zip | ArchiveFormat::Iso) && open.archive_size > 100 << 20;
        let locked = s.password.is_none() && open.entries.iter().any(|e| e.path == entry && e.encrypted);
        s.peek = Some((entry.clone(), turn, if slow || locked { Peek::None } else { Peek::Loading }));
        if slow || locked {
            return;
        }
        let (password, encoding, inbox) = (s.password.clone(), s.encoding, self.inbox.clone());
        std::thread::spawn(move || {
            let peek = match flixrar_core::preview_entry_with(&open.archive_path, &entry, password.as_deref(), encoding) {
                Ok(PreviewContent::Text { text, .. }) if !text.trim().is_empty() => Peek::Text(first_lines(&text)),
                Ok(PreviewContent::Image { base64_data, .. }) => decode(&base64_data)
                    .and_then(|bytes| pictures::make(&format!("peek{turn}"), &bytes, 420))
                    .map_or(Peek::None, |(name, _)| Peek::Picture(name)),
                _ => Peek::None,
            };
            send(&inbox, Msg::Peeked(turn, peek));
        });
    }

    /// The viewer, at a picture of the archive, with the others of its folder.
    pub fn view(&self, entry: &str) {
        self.act(|s| {
            let entries: Vec<String> = rows::rows(s).iter().filter(|r| !r.dir() && is_picture(&r.path)).map(|r| r.path.clone()).collect();
            let now = entries.iter().position(|e| e == entry).unwrap_or(0);
            s.viewer = Some(Viewer { entries, now, turn: 0, shown: None });
        });
        self.load_picture(None);
    }

    pub fn turn_picture(&self, by: isize) {
        self.act(|s| {
            if let Some(v) = &mut s.viewer {
                v.now = (v.now as isize + by).rem_euclid(v.entries.len().max(1) as isize) as usize;
            }
        });
        self.load_picture(None);
    }

    pub fn close_viewer(&self) {
        self.act(|s| {
            if let Some(v) = s.viewer.take() {
                pictures::forget(&format!("view{}", v.turn));
            }
        });
    }

    fn load_picture(&self, typed: Option<String>) {
        let mut s = self.st.borrow_mut();
        let s = &mut *s;
        s.looked += 1;
        let turn = s.looked;
        let (Some(open), Some(v)) = (&s.listing, &mut s.viewer) else { return };
        pictures::forget(&format!("view{}", v.turn));
        (v.turn, v.shown) = (turn, None);
        let Some(entry) = v.entries.get(v.now).cloned() else { return };
        let (archive, password, encoding, inbox) = (open.archive_path.clone(), typed.or_else(|| s.password.clone()), s.encoding, self.inbox.clone());
        std::thread::spawn(move || {
            let result = flixrar_core::preview_entry_with(&archive, &entry, password.as_deref(), encoding).and_then(|content| {
                let made = match &content {
                    PreviewContent::Image { base64_data, .. } => decode(base64_data).and_then(|bytes| pictures::make(&format!("view{turn}"), &bytes, 2600)),
                    _ => None,
                };
                made.ok_or_else(|| FlixRarError::Other("no picture".to_owned()))
            });
            send(&inbox, Msg::Picture(turn, password, result));
        });
    }

    /// Opens the disc image as a drive, as Explorer's own menu does.
    pub fn mount(&self) {
        let Some(path) = self.st.borrow().archive() else { return };
        let ok = work::shell_open(&path, "mount");
        self.act(|s| {
            let said = if ok { l(s.lang, "The disc image is a drive now, in This PC.", "صار ملف القرص محرك أقراص في «هذا الجهاز».") } else { l(s.lang, "Windows could not mount it.", "لم يستطع ويندوز تركيبه.") };
            s.say(said.to_owned(), !ok)
        });
    }

    // Dialogs of Windows

    /// On its own thread: the window goes on drawing behind it.
    fn dialog(&self, ask: impl FnOnce(Language) -> Msg + Send + 'static) {
        let lang = {
            let mut s = self.st.borrow_mut();
            if s.dialog_open || s.job.is_some() {
                return;
            }
            s.dialog_open = true;
            s.lang
        };
        let inbox = self.inbox.clone();
        std::thread::spawn(move || send(&inbox, ask(lang)));
    }

    pub fn open(&self) {
        self.dialog(|lang| Msg::Open(dialogs::open_archive_dialog(lang)));
    }

    pub fn extract_to(&self) {
        let dir = PathBuf::from(&self.st.borrow().prefs.extract_dir);
        self.dialog(move |lang| Msg::ExtractTo(dialogs::pick_folder_dialog(lang, "Select Extract Folder", Some(&dir))));
    }

    pub fn pick_rar(&self) {
        self.dialog(|lang| Msg::Rar(dialogs::pick_rar_exe_dialog(lang)));
    }

    pub fn add_files(&self) {
        self.dialog(|lang| Msg::Inputs(dialogs::pick_files_dialog(lang)));
    }

    pub fn add_folder(&self) {
        self.dialog(|lang| Msg::Inputs(dialogs::pick_folder_dialog(lang, "Select Folder to Compress", None).into_iter().collect()));
    }

    /// Where a copy with UTF-8 names goes.
    pub fn copy_names(&self) {
        let Some(path) = self.st.borrow().listing.as_ref().map(|o| o.archive_path.clone()) else { return };
        let name = format!("{} (UTF-8).zip", flixrar_core::archive_folder_stem(&path));
        self.dialog(move |lang| Msg::CopyTo(dialogs::save_archive_dialog(lang, path.parent(), &name, "zip")));
    }

    // Jobs

    fn start_job(&self, doing: Doing, name: String, can_pause: bool) -> Option<(CancelToken, ProgressTracker, Inbox)> {
        let mut s = self.st.borrow_mut();
        if s.job.is_some() {
            return None;
        }
        work::go_calmly(s.prefs.calm);
        let cancel = CancelToken::new();
        s.job = Some(Job { doing, name, at: None, started: Instant::now(), cancel: cancel.clone(), can_pause });
        s.sheet = None;
        self.dirty.set(true);
        let inbox = self.inbox.clone();
        let tracker = ProgressTracker::new("", 0, 0, move |ev| send(&inbox, Msg::Progress(ev)));
        // Its sheet comes when it lasts, also when it tells nothing by then.
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(330));
            send(&inbox, Msg::Look);
        });
        Some((cancel, tracker, self.inbox.clone()))
    }

    fn work(&self, f: impl FnOnce() + Send + 'static) {
        *self.worker.borrow_mut() = Some(std::thread::spawn(f));
    }

    fn options(&self, target: ExtractTarget) -> Option<ExtractOptions> {
        let s = self.st.borrow();
        let open = s.listing.is_some();
        let archive_path = s.archive()?;
        Some(ExtractOptions {
            target: s.beside(&archive_path, target),
            archive_path,
            password: s.password.clone().filter(|_| open),
            selected_entries: s.picked.iter().filter(|_| open).cloned().chain(s.left_out()).collect(),
            overwrite: false,
            name_encoding: if open { s.encoding } else { NameEncoding::Auto },
        })
    }

    pub fn extract(&self, target: ExtractTarget) {
        if let Some(opts) = self.options(target) {
            self.run_extract(opts, How::default());
        }
    }

    pub fn smart_extract(&self) {
        if let Some(opts) = self.options(ExtractTarget::ToFolder) {
            self.run_extract(opts, How { smart: true, ..How::default() });
        }
    }

    pub fn run_extract(&self, mut opts: ExtractOptions, mut how: How) {
        let open = self.st.borrow().listing.clone().filter(|l| l.archive_path == opts.archive_path);
        let Some((cancel, tracker, inbox)) = self.start_job(Doing::Extracting, file_name(&opts.archive_path), true) else { return };
        self.work(move || {
            let done = |outcome| send(&inbox, Msg::Finished(outcome));
            let listing = match open.map_or_else(|| flixrar_core::list_archive_with(&opts.archive_path, opts.password.as_deref(), opts.name_encoding).map(Arc::new), Ok) {
                Ok(listing) => listing,
                Err(e) => return done(Outcome::Extracted(Box::new(opts), how, Err(e))),
            };
            if std::mem::take(&mut how.smart) && holds_one(&listing) {
                opts.target = match opts.target {
                    ExtractTarget::Custom(own) => ExtractTarget::Custom(own.parent().map(Path::to_path_buf).unwrap_or(own)),
                    _ => ExtractTarget::Here,
                };
            }
            let ask = (!how.sure).then(|| work::doubt(&listing, &opts)).flatten();
            let ask = ask.or_else(|| (!how.keep_both && !opts.overwrite).then(|| work::already_there(&listing, &opts)).flatten());
            if let Some(doubt) = ask {
                return done(Outcome::Doubted(Box::new(opts), how, doubt));
            }
            how.blocked = listing.entries.iter().filter(|e| !e.is_dir).filter(|e| {
                let (types, chosen): (Vec<_>, Vec<_>) = opts.selected_entries.iter().cloned().partition(|p| p.starts_with('\0'));
                !types.is_empty() && flixrar_core::formats::matches_selection(&e.path, &chosen) && !flixrar_core::formats::matches_selection(&e.path, &types)
            }).count();
            let run = if how.keep_both { flixrar_core::extract_keep_both } else { flixrar_core::extract_archive };
            let result = run(&opts, 0, &tracker, &cancel);
            done(Outcome::Extracted(Box::new(opts), how, result));
        });
    }

    /// An answer to what was asked before an extraction.
    pub fn agree(&self, replace: bool, keep_both: bool) {
        let Some(Sheet::Doubt(mut opts, mut how, _)) = self.take_sheet() else { return };
        how.sure = true;
        how.keep_both = keep_both;
        opts.overwrite = replace;
        self.run_extract(*opts, how);
    }

    fn take_sheet(&self) -> Option<Sheet> {
        self.dirty.set(true);
        self.st.borrow_mut().sheet.take()
    }

    /// The sheet is put away; the small window has nothing else, and closes.
    pub fn dismiss(&self) {
        self.act(|s| s.sheet = None);
        let s = self.st.borrow();
        if s.quick.as_ref().is_some_and(|q| q.outcome.is_none()) && s.job.is_none() {
            host::close();
        }
    }

    pub fn password_given(&self) {
        let empty = matches!(&self.st.borrow().sheet, Some(Sheet::Password { typed, .. }) if typed.is_empty());
        if empty {
            return;
        }
        let Some(Sheet::Password { typed, then, .. }) = self.take_sheet() else { return };
        let password = Some(typed);
        match then {
            Then::List(ask) => self.ask(Ask { password, ..ask }),
            Then::Extract(mut opts, how) => {
                opts.password = password;
                self.run_extract(*opts, how)
            }
            Then::Test(path) => self.run_test(path, password),
            Then::Open(entry) => self.open_entry(entry, password),
            Then::View(entry) => {
                if self.st.borrow().viewer.is_none() {
                    self.view(&entry);
                }
                self.load_picture(password)
            }
            Then::Change(changes) => self.change(changes, password),
            Then::Convert => {
                self.act(|s| s.know(password));
                self.convert()
            }
            Then::Know => self.act(|s| s.know(password)),
        }
    }

    pub fn test(&self) {
        let (path, password) = {
            let s = self.st.borrow();
            let Some(path) = s.archive() else { return };
            (path, s.password.clone().filter(|_| s.listing.is_some()))
        };
        self.run_test(path, password);
    }

    fn run_test(&self, path: PathBuf, password: Option<String>) {
        let Some((cancel, tracker, inbox)) = self.start_job(Doing::Testing, file_name(&path), true) else { return };
        self.work(move || {
            let result = flixrar_core::test_archive(&path, password.as_deref(), &tracker, &cancel).map(|r| (r.files_tested, r.bytes_verified));
            send(&inbox, Msg::Finished(Outcome::Tested(path, password, result)));
        });
    }

    /// The sheet of a new archive, with what is chosen in the folder shown.
    pub fn add(&self) {
        let (inputs, dest) = {
            let s = self.st.borrow();
            let chosen = if s.listing.is_none() {
                rows::rows(&s).iter().filter(|r| r.kind != Kind::Drive && s.picked.contains(&r.path)).map(|r| r.path.clone().into()).collect()
            } else {
                Vec::new()
            };
            (chosen, s.folder.clone().filter(|_| s.listing.is_none() && s.prefs.save_dir.is_empty()))
        };
        self.new_archive(inputs, dest, false);
    }

    fn new_archive(&self, inputs: Vec<PathBuf>, dest: Option<PathBuf>, email: bool) {
        self.act(|s| {
            s.view = View::Files;
            s.say(String::new(), false);
            // A .rar needs WinRAR, which may be gone.
            let format = if s.prefs.format == ArchiveFormat::Rar && !s.has_rar() { ArchiveFormat::Zip } else { s.prefs.format };
            let dest = dest.or_else(|| Some(PathBuf::from(&s.prefs.save_dir)).filter(|d| d.is_dir()));
            s.sheet = Some(Sheet::New(New {
                inputs,
                format,
                level: s.prefs.level,
                split: String::new(),
                custom: String::new(),
                password: String::new(),
                dest,
                email,
                delete: false,
                extra: work::Extra::default(),
                convert: None,
            }))
        });
    }

    /// The sheet of a new archive, to be made of what the open one holds.
    pub fn convert(&self) {
        let (path, format, locked) = {
            let s = self.st.borrow();
            let Some(open) = &s.listing else { return };
            (open.archive_path.clone(), open.format, open.has_encrypted_entries && s.password.is_none())
        };
        if locked {
            return self.act(|s| s.sheet = Some(Sheet::Password { path, typed: String::new(), wrong: false, then: Then::Convert }));
        }
        self.new_archive(vec![path.clone()], path.parent().map(Path::to_path_buf), false);
        self.act(|s| {
            if let Some(Sheet::New(new)) = &mut s.sheet {
                new.convert = Some(path);
                new.format = if format == ArchiveFormat::Zip { ArchiveFormat::SevenZ } else { ArchiveFormat::Zip };
            }
        });
    }

    // The open archive is changed

    pub fn ask_delete(&self) {
        self.act(|s| {
            // In an archive, or files of a folder of the computer; never a drive.
            let mut all: Vec<String> = match &s.listing {
                Some(_) if s.can_change() => s.picked.iter().cloned().collect(),
                None if s.folder.is_some() => s.items.iter().filter(|i| i.kind != Kind::Drive && s.picked.contains(i.path.to_string_lossy().as_ref())).map(|i| i.path.display().to_string()).collect(),
                _ => Vec::new(),
            };
            if !all.is_empty() {
                all.sort();
                s.sheet = Some(Sheet::Delete(all));
            }
        });
    }

    pub fn ask_rename(&self) {
        self.act(|s| {
            if let Some(row) = s.single().filter(|_| s.can_change()) {
                s.sheet = Some(Sheet::Rename { typed: short_name(&row.path), path: row.path });
            }
        });
    }

    /// Into the Recycle Bin, or `forever`.
    pub fn delete(&self, forever: bool) {
        if let Some(Sheet::Delete(delete)) = self.take_sheet() {
            if self.st.borrow().listing.is_some() {
                return self.change(Changes { delete, forever, ..Changes::default() }, None);
            }
            // A big folder takes a while: the window goes on meanwhile.
            let inbox = self.inbox.clone();
            std::thread::spawn(move || {
                let paths: Vec<PathBuf> = delete.into_iter().map(PathBuf::from).collect();
                send(&inbox, Msg::Erased(work::erase(&paths, forever), forever));
            });
        }
    }

    pub fn rename(&self) {
        let Some(Sheet::Rename { path, typed }) = self.take_sheet() else { return };
        let name = typed.trim();
        if name.is_empty() || name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
            return self.act(|s| {
                let said = l(s.lang, "A name cannot be empty or hold \\ / : * ? \" < > |", "لا يمكن أن يكون الاسم فارغًا أو يحتوي \\ / : * ? \" < > |").to_owned();
                s.say(said, true)
            });
        }
        if name == short_name(&path) {
            return;
        }
        let to = path.rsplit_once('/').map_or_else(|| name.to_owned(), |(dir, _)| format!("{dir}/{name}"));
        self.change(Changes { rename: Some((path, to)), ..Changes::default() }, None);
    }

    /// What was let go on the open archive goes in it, or in a new one.
    pub fn put_dropped(&self, here: bool) {
        let Some(Sheet::Dropped(paths)) = self.take_sheet() else { return };
        if here { self.add_to_open(paths) } else { self.new_archive(paths, None, false) }
    }

    fn add_to_open(&self, add: Vec<PathBuf>) {
        let into = self.st.borrow().dir.clone();
        self.change(Changes { add, into, ..Changes::default() }, None);
    }

    fn change(&self, changes: Changes, typed: Option<String>) {
        let (path, format, password, encoding, rar) = {
            let s = self.st.borrow();
            let Some(open) = s.listing.as_ref().filter(|_| s.can_change()) else { return };
            (open.archive_path.clone(), open.format, typed.or_else(|| s.password.clone()), s.encoding, PathBuf::from(s.rar_path.trim()))
        };
        let is_rar = format == ArchiveFormat::Rar;
        if is_rar {
            // Rar.exe does not say so: it would put them in without a password, or change nothing.
            let locked = self.st.borrow().listing.as_ref().is_some_and(|o| o.has_encrypted_entries) && password.is_none();
            if locked {
                return self.act(|s| s.sheet = Some(Sheet::Password { path, typed: String::new(), wrong: false, then: Then::Change(changes) }));
            }
        }
        // What is removed is unpacked first, to go to the Recycle Bin.
        let bin = {
            let s = self.st.borrow();
            let listing = s.listing.clone().filter(|_| !changes.delete.is_empty() && !changes.forever);
            listing.map(|l| (l, ExtractOptions { archive_path: path.clone(), target: ExtractTarget::Here, password: password.clone(), selected_entries: changes.delete.clone(), overwrite: true, name_encoding: encoding }, s.lang))
        };
        let Some((cancel, tracker, inbox)) = self.start_job(Doing::Changing, file_name(&path), !is_rar) else { return };
        self.work(move || {
            let kept = bin.map_or(Ok(()), |(listing, opts, lang)| match work::doubt(&listing, &opts) {
                Some(Doubt::Bomb(_) | Doubt::Space { .. }) => Err(FlixRarError::Other(work::NOT_IN_BIN.to_owned())),
                _ => work::keep_removed(&opts, lang, &tracker, &cancel),
            });
            let result = if let Err(e) = kept {
                Err(e)
            } else if is_rar {
                let told = inbox.clone();
                work::change_rar(&rar, &path, &changes, password.as_deref(), &cancel, move |ev| send(&told, Msg::Progress(ev)))
            } else {
                flixrar_core::change_archive(&path, &changes, password.as_deref(), encoding, &tracker, &cancel).map(drop)
            };
            send(&inbox, Msg::Finished(Outcome::Changed(path, changes, password, result)));
        });
    }

    // About the open archive

    pub fn show_info(&self) {
        self.act(|s| {
            if s.listing.is_some() {
                s.sheet = Some(Sheet::Info { comment: s.details.as_ref().map(|d| d.comment.clone()).unwrap_or_default(), sure: false, leaving: false });
            }
        });
    }

    /// The comment as it stands in the sheet goes in the archive.
    pub fn save_comment(&self) {
        let Some(Sheet::Info { comment, .. }) = self.take_sheet() else { return };
        self.change(Changes { comment: Some(comment.trim_end().to_owned()), ..Changes::default() }, None);
    }

    pub fn protect(&self) {
        self.take_sheet();
        self.change(Changes { protect: true, ..Changes::default() }, None);
    }

    /// Asked twice: it cannot be taken back.
    pub fn lock(&self) {
        if let Some(Sheet::Info { sure: sure @ false, .. }) = &mut self.st.borrow_mut().sheet {
            *sure = true;
            return self.dirty.set(true);
        }
        self.take_sheet();
        self.change(Changes { lock: true, ..Changes::default() }, None);
    }

    pub fn load_comment(&self) {
        self.dialog(|lang| {
            let file = dialogs::pick_text_dialog(lang);
            Msg::Comment(file.map(|f| match f.metadata() {
                Ok(m) if m.len() > 60_000 => Err(l(lang, "That file is too long for a comment.", "هذا الملف أطول من أن يكون تعليقًا.").to_owned()),
                _ => std::fs::read(&f).map(|raw| plain_text(&raw)).map_err(|e| e.to_string()),
            }))
        });
    }

    /// Has Microsoft Defender look through the archive.
    pub fn scan(&self) {
        let Some(path) = self.st.borrow().archive() else { return };
        let Some((cancel, _, inbox)) = self.start_job(Doing::Scanning, file_name(&path), false) else { return };
        self.work(move || {
            let result = work::scan(&path, &cancel);
            send(&inbox, Msg::Finished(Outcome::Scanned(path, result)));
        });
    }

    pub fn repair(&self) {
        let Some(Sheet::Repair(path)) = self.take_sheet() else { return };
        let rar = PathBuf::from(self.st.borrow().rar_path.trim());
        let Some((cancel, _, inbox)) = self.start_job(Doing::Repairing, file_name(&path), false) else { return };
        self.work(move || {
            let told = inbox.clone();
            let result = work::repair_rar(&rar, &path, &cancel, move |ev| send(&told, Msg::Progress(ev)));
            send(&inbox, Msg::Finished(Outcome::Repaired(result)));
        });
    }

    fn add_inputs(&self, paths: Vec<PathBuf>) {
        if !paths.is_empty() && self.st.borrow().sheet.is_none() {
            return self.add_to_open(paths);
        }
        self.act(|s| {
            if let Some(Sheet::New(new)) = &mut s.sheet {
                for path in paths {
                    if !new.inputs.contains(&path) {
                        new.inputs.push(path);
                    }
                }
            }
        });
    }

    /// Asks where the new archive goes; it is made when that is known.
    pub fn save_new(&self) {
        let (dir, name, ext) = {
            let s = self.st.borrow();
            let Some(Sheet::New(new)) = &s.sheet else { return };
            if new.inputs.is_empty() || new.volume().is_err() {
                return;
            }
            let dir = new.dest.clone().or_else(|| new.inputs[0].parent().map(Path::to_path_buf));
            let ext = if new.extra.sfx && new.format == ArchiveFormat::Rar { "exe" } else { new.format.extension() };
            let stem = new.convert.as_deref().map_or_else(|| flixrar_core::new_archive_stem(&new.inputs), flixrar_core::archive_folder_stem);
            (dir, format!("{stem}.{ext}"), ext)
        };
        self.dialog(move |lang| Msg::Save(dialogs::save_archive_dialog(lang, dir.as_deref(), &name, ext)));
    }

    fn saved(&self, output: PathBuf) {
        let refused = {
            let s = self.st.borrow();
            matches!(&s.sheet, Some(Sheet::New(new)) if new.inputs.contains(&output))
        };
        if refused {
            // It would be written over what it is to hold.
            return self.act(|s| {
                let said = l(s.lang, "Choose another name: that file is one of those to compress.", "اختر اسمًا آخر: هذا الملف من الملفات المراد ضغطها.").to_owned();
                s.say(said, true)
            });
        }
        let Some(Sheet::New(new)) = self.take_sheet() else { return };
        self.make(new, output, false);
    }

    /// The parts that are there may go.
    pub fn replace_parts(&self) {
        let Some(Sheet::Replace(new, output)) = self.take_sheet() else { return };
        self.make(new, output, true);
    }

    fn make(&self, new: New, output: PathBuf, sure: bool) {
        let volume_size = new.volume().unwrap_or(None);
        let password = Some(new.password.clone()).filter(|p| !p.is_empty() && new.locks());
        let opts = CreateOptions { inputs: new.inputs.clone(), output_path: output, format: new.format, level: new.level, password, threads: self.st.borrow().prefs.threads, volume_size };
        if !sure && work::parts_there(&opts) {
            return self.act(|s| s.sheet = Some(Sheet::Replace(new, opts.output_path)));
        }
        match new.convert {
            Some(from) => self.convert_to(from, opts),
            None => self.create(opts, new.extra, new.email, new.delete),
        }
    }

    fn convert_to(&self, from: PathBuf, opts: CreateOptions) {
        let (password, encoding) = {
            let s = self.st.borrow();
            (s.password.clone(), s.encoding)
        };
        let Some((cancel, tracker, inbox)) = self.start_job(Doing::Compressing, file_name(&opts.output_path), true) else { return };
        self.work(move || {
            let result = flixrar_core::convert_archive(&from, password.as_deref(), encoding, &opts, &tracker, &cancel);
            send(&inbox, Msg::Finished(Outcome::Created { result, note: None, email: false }));
        });
    }

    fn create(&self, opts: CreateOptions, extra: work::Extra, email: bool, delete: bool) {
        let is_rar = opts.format == ArchiveFormat::Rar;
        let Some((cancel, tracker, inbox)) = self.start_job(Doing::Compressing, file_name(&opts.output_path), !is_rar && !delete) else { return };
        let rar = PathBuf::from(self.st.borrow().rar_path.trim());
        self.work(move || {
            let mut note = None;
            let result = if is_rar {
                let told = inbox.clone();
                match work::create_rar(&rar, &opts, extra, &cancel, move |ev| send(&told, Msg::Progress(ev))) {
                    Ok((summary, all_in)) => {
                        if !all_in {
                            note = Some("missed");
                        }
                        Ok(summary)
                    }
                    Err(e) => Err(e),
                }
            } else {
                flixrar_core::create_archive(&opts, &tracker, &cancel)
            };
            // The files go only after all of them are in a whole archive.
            if delete && result.is_ok() {
                if cancel.is_cancelled() || note.is_some() || !work::recycle(&opts.inputs) {
                    note = Some("kept");
                }
            }
            send(&inbox, Msg::Finished(Outcome::Created { result, note, email }));
        });
    }

    fn copy_to(&self, output: PathBuf) {
        let (path, encoding) = {
            let s = self.st.borrow();
            let Some(open) = &s.listing else { return };
            (open.archive_path.clone(), s.encoding)
        };
        if path == output {
            return;
        }
        let Some((cancel, tracker, inbox)) = self.start_job(Doing::Compressing, file_name(&output), true) else { return };
        self.work(move || {
            let result = flixrar_core::save_with_utf8_names(&path, &output, encoding, true, &tracker, &cancel).map(|r| r.output_path);
            send(&inbox, Msg::Finished(Outcome::Copied(result)));
        });
    }

    pub fn cancel(&self) {
        if let Some(job) = &self.st.borrow().job {
            job.cancel.cancel();
        }
    }

    pub fn pause(&self) {
        self.act(|s| {
            if let Some(job) = &s.job {
                job.cancel.set_paused(!job.paused());
            }
        });
    }

    /// The window is gone: what still runs is cancelled, and waited for, so that it takes away
    /// the file it was in the middle of.
    pub fn end(&self) {
        self.cancel();
        if self.st.borrow().job.is_some() {
            if let Some(worker) = self.worker.borrow_mut().take() {
                let _ = worker.join();
            }
        }
        work::clean_temp(true);
    }

    // Files from outside

    pub fn over(&self, on: bool) {
        if self.st.borrow().over != on {
            self.act(|s| s.over = on);
        }
    }

    /// Files let go on the window: one archive is opened, anything else is to be compressed.
    pub fn dropped(&self, paths: Vec<String>) {
        self.act(|s| s.over = false);
        if paths.is_empty() {
            return;
        }
        let paths: Vec<PathBuf> = paths.into_iter().map(PathBuf::from).collect();
        let (busy, adding) = {
            let s = self.st.borrow();
            let adding = matches!(&s.sheet, Some(Sheet::New(new)) if new.convert.is_none());
            (s.job.is_some() || s.quick.is_some() || s.sheet.is_some() && !adding, adding)
        };
        if busy {
            return;
        }
        match paths.as_slice() {
            _ if adding => self.add_inputs(paths),
            [one] if one.is_file() && browse::is_archive(one) => {
                self.list(one.clone(), true);
            }
            _ if self.st.borrow().can_change() => self.act(|s| s.sheet = Some(Sheet::Dropped(paths))),
            _ => self.new_archive(paths, None, false),
        }
    }

    // Settings

    /// Changes a setting and keeps it.
    pub fn set(&self, key: &str, value: impl Into<serde_json::Value>, f: impl FnOnce(&mut Prefs)) {
        settings::save(key, value.into());
        self.act(|s| f(&mut s.prefs));
    }

    pub fn set_threads(&self, n: usize) {
        flixrar_core::limit_threads(n);
        self.set("threads", n, |p| p.threads = n);
    }

    pub fn forget_recent(&self) {
        self.set("recent", Vec::<String>::new(), |p| p.recent.clear());
    }

    /// The kinds of files that open with FlixRAR.
    pub fn set_types(&self, types: Vec<String>) {
        self.set("types", types.clone(), |p| p.types = types);
        self.types_changed();
    }

    /// Windows is told of the types when they open with FlixRAR at all.
    pub fn types_changed(&self) {
        if self.st.borrow().files_on {
            self.set_files(true);
        }
    }

    pub fn set_menu_line(&self, verb: &str, on: bool) {
        let mut off = self.st.borrow().prefs.menu_off.clone();
        off.retain(|v| v != verb);
        if !on {
            off.push(verb.to_owned());
        }
        self.set("menu_off", off.clone(), |p| p.menu_off = off);
        self.menu_changed();
    }

    pub fn menu_changed(&self) {
        if self.st.borrow().menu_on && !cfg!(feature = "demo") {
            if let Err(e) = context_menu::set_look() {
                self.act(|s| s.menu_error = e);
            }
        }
    }

    pub fn set_shortcut(&self, at: Where, on: bool) {
        // The trial build is thrown away: no shortcut is to lead to it.
        let ok = cfg!(feature = "demo") || shortcuts::set(at, on);
        if ok {
            self.act(|s| s.shortcuts[at as usize] = on);
        }
    }

    pub fn pick_folder(&self, which: Folder) {
        let dir = {
            let s = self.st.borrow();
            PathBuf::from(match which {
                Folder::Extract => &s.prefs.extract_dir,
                Folder::Save => &s.prefs.save_dir,
            })
        };
        self.dialog(move |lang| Msg::Folder(which, dialogs::pick_folder_dialog(lang, "Select Folder", Some(&dir))));
    }

    pub fn set_folder(&self, which: Folder, dir: String) {
        match which {
            Folder::Extract => self.set("extract_dir", dir.clone(), |p| p.extract_dir = dir),
            Folder::Save => self.set("save_dir", dir.clone(), |p| p.save_dir = dir),
        }
    }

    pub fn set_language(&self, lang: Language) {
        settings::save("language", lang.code().into());
        self.act(|s| {
            s.lang = lang;
            s.status.clear();
        });
        if self.st.borrow().menu_on {
            self.set_menu(true);
        }
        self.reload();
    }

    pub fn set_theme(&self, theme: Theme) {
        let code = match theme {
            Theme::System => "system",
            Theme::Light => "light",
            Theme::Dark => "dark",
        };
        settings::save("theme", code.into());
        self.act(|s| s.theme = theme);
    }

    pub fn set_menu(&self, on: bool) {
        // The trial build must not tie Explorer's menus to a file that will be thrown away.
        if cfg!(feature = "demo") {
            self.act(|s| s.menu_on = on);
            return;
        }
        let lang = self.st.borrow().lang;
        let result = context_menu::set_enabled(on, lang, None);
        self.act(|s| match result {
            Ok(status) => {
                s.menu_on = status.enabled;
                s.menu_error.clear();
            }
            Err(e) => s.menu_error = e,
        });
    }

    pub fn show_settings(&self) {
        self.act(|s| {
            s.view = View::Settings;
            if !cfg!(feature = "demo") {
                s.shortcuts = [Where::Desktop, Where::StartMenu].map(shortcuts::there);
            }
        });
        self.look_at_files();
    }

    pub fn set_files(&self, on: bool) {
        if cfg!(feature = "demo") {
            self.act(|s| s.files_on = on);
            return self.look_at_files();
        }
        let result = file_types::set(on);
        self.act(|s| {
            s.files_on = file_types::on();
            s.files_error = result.err().unwrap_or_default();
        });
        self.look_at_files();
    }

    /// Finds WinRAR when it has been installed since.
    pub fn look_for_rar(&self) {
        if self.st.borrow().has_rar() {
            return;
        }
        if let Some(rar) = work::find_rar() {
            self.act(|s| s.rar_path = rar.display().to_string());
        }
    }

    /// Asks Windows what opens the archives now.
    pub fn look_at_files(&self) {
        if self.st.borrow().view != View::Settings {
            return;
        }
        let others = if self.st.borrow().files_on { file_types::others() } else { Vec::new() };
        if self.st.borrow().files_others != others {
            self.act(|s| s.files_others = others);
        }
    }

    pub fn check_update(&self) {
        {
            let mut s = self.st.borrow_mut();
            if s.checking {
                return;
            }
            s.checking = true;
            s.update_error = None;
        }
        self.dirty.set(true);
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            #[cfg(not(feature = "demo"))]
            let found = updater::check_for_update();
            #[cfg(feature = "demo")]
            let found = Ok(updater::UpdateInfo {
                current_version: VERSION.into(),
                latest_version: "9.0.0".into(),
                update_available: std::env::var_os("FLIXRAR_DEMO_CURRENT").is_none(),
                release_url: REPO.into(),
                notes: "### العربية\n- عارض صور أسرع داخل الأرشيف\n- إصلاح سحب الملفات إلى سطح المكتب\n- خيار جديد لإغلاق نافذة التقدم\n\n### English\n- A faster image viewer\n- Dragging files out is fixed\n- A new setting for the progress window".into(),
                installer_url: Some("demo".into()),
                installer_name: Some("demo".into()),
                installer_size: Some(1000),
                checksums_url: None,
            });
            send(&inbox, Msg::Update(found));
        });
    }

    pub fn update_now(&self) {
        let info = {
            let mut s = self.st.borrow_mut();
            let Some(info) = s.update.clone() else { return };
            if s.downloading.is_some() || s.job.is_some() {
                return;
            }
            if info.installer_url.is_none() || info.installer_name.is_none() {
                updater::open_url(&info.release_url);
                return;
            }
            s.downloading = Some(0);
            s.update_error = None;
            info
        };
        self.dirty.set(true);
        let inbox = self.inbox.clone();
        std::thread::spawn(move || {
            #[cfg(not(feature = "demo"))]
            {
                let last = std::sync::atomic::AtomicU64::new(0);
                let result = updater::download_and_launch_installer(
                    info.installer_url.as_deref().unwrap_or_default(),
                    info.installer_name.as_deref().unwrap_or_default(),
                    info.checksums_url.as_deref(),
                    &|done| {
                        // A word every quarter of a megabyte is enough for the bar.
                        if done >= last.load(std::sync::atomic::Ordering::Relaxed) + 256 * 1024 {
                            last.store(done, std::sync::atomic::Ordering::Relaxed);
                            send(&inbox, Msg::Downloaded(done));
                        }
                    },
                );
                send(&inbox, Msg::Installed(result.map(|_| ())));
            }
            #[cfg(feature = "demo")]
            {
                let _ = info;
                for step in 1..=50u64 {
                    std::thread::sleep(Duration::from_millis(90));
                    send(&inbox, Msg::Downloaded(step * 20));
                }
                send(&inbox, Msg::Installed(Ok(())));
                std::thread::sleep(Duration::from_secs(4));
                send(&inbox, Msg::Installed(Err(String::new())));
            }
        });
    }

    pub fn show_notes(&self) {
        self.act(|s| {
            let text = match &s.update {
                Some(u) if u.update_available => Some(notes::pick(&u.notes, s.lang)),
                _ => notes::of_version(VERSION, s.lang),
            };
            s.sheet = text.map(Sheet::Notes);
        });
    }

    // Keys

    pub fn key(self: &Rc<Self>, code: u32, ctrl: bool) -> bool {
        let (sheet, viewer, files, quick) = {
            let s = self.st.borrow();
            (s.sheet.is_some() || s.job.is_some(), s.viewer.is_some(), s.view == View::Files, s.quick.is_some())
        };
        if code == 0x1B && !ctrl {
            if sheet {
                let ask = self.st.borrow().unsaved();
                match &mut self.st.borrow_mut().sheet {
                    // Written words do not go at one touch.
                    Some(Sheet::Info { leaving: leaving @ false, .. }) if ask => {
                        *leaving = true;
                        self.dirty.set(true);
                        return true;
                    }
                    _ => {}
                }
                if self.st.borrow().job.is_none() {
                    self.dismiss();
                }
            } else if quick {
                host::close();
            } else if viewer {
                self.close_viewer();
            } else if !files {
                self.act(|s| s.view = View::Files);
            } else {
                self.act(|s| s.picked.clear());
            }
            return true;
        }
        if sheet || quick {
            return false;
        }
        if viewer {
            let on = if self.st.borrow().rtl() { -1 } else { 1 };
            match code {
                0x25 => self.turn_picture(-on),
                0x27 => self.turn_picture(on),
                0xA6 => self.close_viewer(),
                _ => return false,
            }
            return true;
        }
        match (code, ctrl) {
            // Ctrl+O, Ctrl+N
            (0x4F, true) => self.open(),
            (0x4E, true) => self.add(),
            (0x41, true) if files && !flixui::scene::typing() && host::held(0x10) => self.turn_choice(),
            (0x6A, false) if files && !flixui::scene::typing() => self.turn_choice(),
            // Ctrl+A, where no field has it.
            (0x41, true) if files && !flixui::scene::typing() => self.act(|s| s.picked = rows::rows(s).iter().map(|r| r.path.clone()).collect()),
            // The rest of them: Ctrl+Shift+A, or * of the numbers as in WinRAR. It stands before Ctrl+A.
            // Ctrl+C, Ctrl+V, Ctrl+I
            (0x43, true) if files && !flixui::scene::typing() => self.copy(),
            (0x56, true) if files && !flixui::scene::typing() => self.paste(),
            (0x49, true) if files && self.st.borrow().listing.is_some() => self.show_info(),
            // Ctrl+F, F3
            (0x46, true) | (0x72, false) if files => self.act(|s| s.find += 1),
            (0x74, false) => self.reload(),
            // Delete, F2
            (0x2E, false) if files && !flixui::scene::typing() => self.ask_delete(),
            (0x71, false) if files => self.ask_rename(),
            (0xA6, false) => self.back(),
            _ if files => return self.list_key(code, ctrl),
            _ => return false,
        }
        true
    }

    /// What is chosen is left, and the rest is chosen.
    fn turn_choice(&self) {
        self.act(|s| s.picked = rows::rows(s).iter().map(|r| r.path.clone()).filter(|p| !s.picked.contains(p)).collect());
    }

    /// The keys of the list, while nothing that is typed in has them.
    pub fn list_key(&self, code: u32, ctrl: bool) -> bool {
        match (code, ctrl) {
            // Backspace goes to the folder above.
            (0x08, false) => self.up(),
            (0x0D, false) => self.open_picked(),
            (0x26, false) => self.step(-1),
            (0x28, false) => self.step(1),
            _ => return false,
        }
        true
    }

    // What the other threads have sent

    /// Called before the page is built.
    pub fn receive(self: &Rc<Self>) {
        let all = std::mem::take(&mut *self.inbox.lock().unwrap_or_else(|e| e.into_inner()));
        for msg in all {
            self.take(msg);
        }
        self.look();
        self.watch.set(self.st.borrow().shown_path().as_deref());
        taskbar::show(match &self.st.borrow().job {
            Some(job) if job.shows() => taskbar::Shown::At(job.at.as_ref().map_or(0.0, |e| e.percent) as u8, job.paused()),
            _ => taskbar::Shown::Nothing,
        });
        let title = {
            let s = self.st.borrow();
            match (&s.quick, &s.job, &s.listing) {
                (Some(q), Some(job), _) => format!("{:.0}% — {}", job.at.as_ref().map_or(0.0, |e| e.percent), q.name),
                (Some(q), None, _) => format!("{} — FlixRAR", q.name),
                (None, _, Some(open)) => format!("{} — FlixRAR", file_name(&open.archive_path)),
                _ => "FlixRAR".to_owned(),
            }
        };
        if *self.title.borrow() != title {
            host::set_title(&title);
            *self.title.borrow_mut() = title;
        }
    }

    fn take(self: &Rc<Self>, msg: Msg) {
        if matches!(msg, Msg::Open(_) | Msg::ExtractTo(_) | Msg::Inputs(_) | Msg::Save(_) | Msg::CopyTo(_) | Msg::Rar(_)) {
            self.st.borrow_mut().dialog_open = false;
        }
        match msg {
            Msg::Look | Msg::Open(None) | Msg::ExtractTo(None) | Msg::Save(None) | Msg::CopyTo(None) | Msg::Rar(None) | Msg::Folder(_, None) | Msg::Comment(None) => {}
            Msg::Folder(which, Some(dir)) => self.set_folder(which, dir.display().to_string()),
            Msg::Erased(all, forever) => {
                self.act(|s| {
                    let said = match (all, forever) {
                        (true, false) => l(s.lang, "Moved to the Recycle Bin.", "نُقل إلى سلة المحذوفات."),
                        (true, true) => l(s.lang, "Deleted permanently.", "حُذف نهائيًا."),
                        (false, _) => l(s.lang, "Not all of it could be deleted: it may be open in another program.", "تعذّر حذف الكل: ربما يكون مفتوحًا في برنامج آخر."),
                    };
                    s.say(said.to_owned(), !all);
                });
                self.reload();
            }
            Msg::Comment(Some(text)) => {
                let mut s = self.st.borrow_mut();
                match text {
                    Ok(text) => {
                        if let Some(Sheet::Info { comment, .. }) = &mut s.sheet {
                            *comment = text;
                        }
                    }
                    Err(e) => s.say(e, true),
                }
            }
            Msg::Details(path, details) => {
                let mut s = self.st.borrow_mut();
                if s.listing.as_ref().is_some_and(|o| o.archive_path == path) {
                    s.details = Some(details);
                }
            }
            Msg::Pasted => self.reload(),
            Msg::Open(Some(path)) => self.list(path, true),
            Msg::ExtractTo(Some(dir)) => self.extract(ExtractTarget::Custom(dir)),
            Msg::Inputs(paths) => self.add_inputs(paths),
            Msg::Save(Some(path)) => self.saved(path),
            Msg::CopyTo(Some(path)) => self.copy_to(path),
            Msg::Rar(Some(path)) => {
                let mut s = self.st.borrow_mut();
                s.rar_path = path.display().to_string();
                settings::save("rar_exe_path", s.rar_path.clone().into());
            }
            Msg::Listed(ask, stamp, result) => self.listed(ask, stamp, *result),
            Msg::Seen(path, stamp) => self.looked_at(path, stamp),
            Msg::Items { stamp, turn, folder, keep, items } => {
                let mut s = self.st.borrow_mut();
                // Another place was gone to since.
                if turn < s.asked {
                    return;
                }
                match items {
                    Ok(items) => {
                        let same = s.listing.is_none() && s.folder == folder;
                        if keep && !same {
                            let from = s.place();
                            s.back.push(from);
                        }
                        s.listing = None;
                        s.password = None;
                        if s.prefs.last_folder && !same {
                            settings::save("folder", folder.as_ref().map(|f| f.display().to_string()).unwrap_or_default().into());
                        }
                        s.folder = folder;
                        s.seen = stamp;
                        s.items = items;
                        if same {
                            s.turn += 1;
                            let there: HashSet<String> = s.items.iter().map(|i| i.path.to_string_lossy().into_owned()).collect();
                            s.picked.retain(|p| there.contains(p));
                        } else {
                            s.fresh();
                        }
                    }
                    Err(e) => {
                        let said = match e.kind() {
                            std::io::ErrorKind::PermissionDenied => l(s.lang, "Windows does not let this folder be opened.", "لا يسمح ويندوز بفتح هذا المجلد.").to_owned(),
                            _ => s.wrong(&FlixRarError::Io(e)),
                        };
                        s.say(said, true);
                        // Started at a folder that does not open: the computer is shown instead.
                        if folder.is_some() && s.listing.is_none() && s.folder.is_none() && s.items.is_empty() {
                            drop(s);
                            self.read_folder(None, false);
                        }
                    }
                }
            }
            Msg::Progress(at) => {
                if let Some(job) = &mut self.st.borrow_mut().job {
                    job.at = Some(at);
                }
            }
            Msg::Finished(outcome) => {
                work::go_calmly(false);
                if self.finished(outcome) {
                    host::close();
                }
                self.reload();
            }
            Msg::Peeked(turn, peek) => {
                let mut s = self.st.borrow_mut();
                match &mut s.peek {
                    Some((_, t, now)) if *t == turn => *now = peek,
                    _ => pictures::forget(&format!("peek{turn}")),
                }
            }
            Msg::Picture(turn, password, result) => {
                let mut s = self.st.borrow_mut();
                let s = &mut *s;
                let Some(v) = s.viewer.as_mut().filter(|v| v.turn == turn) else {
                    pictures::forget(&format!("view{turn}"));
                    return;
                };
                match result {
                    Ok(made) => {
                        v.shown = Some(Ok(made));
                        s.know(password);
                    }
                    Err(e @ (FlixRarError::PasswordRequired | FlixRarError::InvalidPassword)) => {
                        let entry = v.entries.get(v.now).cloned().unwrap_or_default();
                        let path = s.listing.as_ref().map(|o| o.archive_path.clone()).unwrap_or_default();
                        s.viewer = None;
                        s.sheet = Some(Sheet::Password { path, typed: String::new(), wrong: matches!(e, FlixRarError::InvalidPassword), then: Then::View(entry) });
                    }
                    Err(_) => v.shown = Some(Err(l(s.lang, "This picture cannot be shown.", "تعذّر عرض هذه الصورة.").to_owned())),
                }
            }
            Msg::Mailed(file, result) => {
                let mut s = self.st.borrow_mut();
                if let Some(q) = &mut s.quick {
                    q.mailing = false;
                }
                if result.is_err() {
                    email::reveal(&file);
                    let said = s.t("The archive is ready. Attach it to your email.");
                    s.done(said, false);
                } else if s.quick.is_some() && !s.done_window {
                    host::close();
                }
            }
            Msg::Update(result) => {
                let mut s = self.st.borrow_mut();
                s.checking = false;
                match result {
                    Ok(info) => s.update = Some(info),
                    Err(e) => s.update_error = Some(e),
                }
            }
            Msg::Downloaded(done) => self.st.borrow_mut().downloading = Some(done),
            Msg::Installed(result) => match result {
                Ok(()) => {
                    self.st.borrow_mut().installing = true;
                    // Setup replaces the program and opens it again.
                    if !cfg!(feature = "demo") {
                        host::close();
                    }
                }
                Err(e) => {
                    let mut s = self.st.borrow_mut();
                    s.downloading = None;
                    s.installing = false;
                    s.update_error = (!e.is_empty()).then_some(e);
                }
            },
        }
    }

    fn listed(&self, ask: Ask, stamp: Stamp, result: Result<ArchiveListing, FlixRarError>) {
        let mut s = self.st.borrow_mut();
        // The folder it was in may have gone with what it held.
        let dir = |all: &ArchiveListing| {
            let mut dir = ask.dir.as_str();
            while !dir.is_empty() && !all.entries.iter().any(|e| e.path.strip_prefix(dir).is_some_and(|r| r.is_empty() || r.starts_with('/'))) {
                dir = dir.rsplit_once('/').map_or("", |(above, _)| above);
            }
            dir.to_owned()
        };
        if ask.quiet {
            // Half written, it is told of again when it is whole.
            let Ok(listing) = result else { return };
            if s.listing.as_ref().is_none_or(|open| open.archive_path != listing.archive_path) {
                return;
            }
            s.seen = stamp;
            // Another folder may have been gone to while it was read.
            let now = dir(&listing);
            let now = if s.dir == ask.dir { now } else { s.dir.clone() };
            if now != s.dir {
                s.dir = now;
                s.fresh();
            }
            let there: HashSet<&str> = listing.entries.iter().map(|e| e.path.trim_end_matches('/')).collect();
            s.picked.retain(|p| there.iter().any(|e| e.strip_prefix(p.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('/'))));
            s.listing = Some(Arc::new(listing));
            s.peek = None;
            s.turn += 1;
            s.say(String::new(), false);
            return;
        }
        match result {
            Ok(listing) => {
                let name = isolate(&file_name(&listing.archive_path));
                let said = ask.say.clone().unwrap_or_else(|| trf_os(s.lang, "Opened {} ({} files)", &[&name, &listing.entry_count.to_string()]));
                if ask.keep {
                    let from = s.place();
                    s.back.push(from);
                }
                // A folder that is still being read is not to take its place.
                s.asked += 1;
                let now = dir(&listing);
                let path = listing.archive_path.clone();
                if s.prefs.recent_on && !is_temp(&path) {
                    let new = path.display().to_string();
                    s.prefs.recent.retain(|p| *p != new);
                    s.prefs.recent.insert(0, new);
                    s.prefs.recent.truncate(10);
                    settings::save("recent", s.prefs.recent.clone().into());
                }
                // Its comment comes a little later, and does not hold the list up.
                s.details = None;
                let inbox = self.inbox.clone();
                std::thread::spawn(move || {
                    let details = flixrar_core::archive_details(&path).unwrap_or_default();
                    send(&inbox, Msg::Details(path, details));
                });
                s.listing = Some(Arc::new(listing));
                s.password = ask.password;
                s.encoding = ask.encoding;
                s.dir = now;
                s.seen = stamp;
                s.fresh();
                s.say(said, false);
                s.sheet = None;
            }
            Err(e @ (FlixRarError::PasswordRequired | FlixRarError::InvalidPassword)) => {
                let path = ask.path.clone();
                s.sheet = Some(Sheet::Password { path, typed: String::new(), wrong: matches!(e, FlixRarError::InvalidPassword), then: Then::List(ask) });
            }
            Err(e) => {
                let said = s.wrong(&e);
                s.say(said, true)
            }
        }
    }

    /// True when the small window has nothing more to say, and may close.
    fn finished(self: &Rc<Self>, outcome: Outcome) -> bool {
        let mut s = self.st.borrow_mut();
        let secs = |ms: u64| format!("{:.1}", ms as f64 / 1000.0);
        let lock = |s: &mut State, path: PathBuf, e: &FlixRarError, then: Then| {
            s.job = None;
            s.sheet = Some(Sheet::Password { path, typed: String::new(), wrong: matches!(e, FlixRarError::InvalidPassword), then });
            false
        };
        let result = match outcome {
            Outcome::Doubted(opts, how, doubt) => {
                s.job = None;
                s.sheet = Some(Sheet::Doubt(opts, how, doubt));
                return false;
            }
            Outcome::Scanned(path, Ok(scan)) => {
                let locked = s.listing.as_ref().is_some_and(|l| l.archive_path == path && l.has_encrypted_entries);
                let (said, bad) = match scan {
                    work::Scan::Clean if locked => (l(s.lang, "Nothing harmful was found, but Defender cannot look inside files locked with a password.", "لم يُعثر على شيء ضار، لكن Defender لا يرى داخل الملفات المقفلة بكلمة مرور.").to_owned(), false),
                    work::Scan::Clean => (l(s.lang, "Microsoft Defender found nothing harmful.", "لم يجد Microsoft Defender أي شيء ضار.").to_owned(), false),
                    work::Scan::Found(names) => (format!("{} {}", l(s.lang, "Careful, Microsoft Defender found:", "انتبه، وجد Microsoft Defender:"), isolate(&names.join(", "))), true),
                    work::Scan::Unavailable => (l(s.lang, "Microsoft Defender could not scan it. It may be turned off, or another antivirus is used.", "لم يستطع Microsoft Defender فحصه. قد يكون متوقفًا، أو يعمل برنامج حماية آخر مكانه.").to_owned(), true),
                };
                s.done(said, bad);
                return false;
            }
            Outcome::Extracted(opts, how, Ok(sum)) => {
                if s.prefs.open_after {
                    work::shell_open(&sum.output_path, "open");
                }
                if how.blocked > 0 {
                    let said = format!("{} {}", l(s.lang, "Extracted. Files left out because of their type, as in Settings:", "تم الاستخراج. ملفات لم تُستخرج بسبب نوعها، كما في الإعدادات:"), how.blocked);
                    if s.listing.as_ref().is_some_and(|l| l.archive_path == opts.archive_path) {
                        s.know(opts.password);
                    }
                    s.done(said, false);
                    return false;
                }
                if s.listing.as_ref().is_some_and(|l| l.archive_path == opts.archive_path) {
                    s.know(opts.password);
                }
                if sum.unmarked_files > 0 {
                    let said = trf_os(s.lang, "Files without the internet mark: {}. Windows will not warn before it opens them.", &[&sum.unmarked_files.to_string()]);
                    s.done(said, false);
                    return false;
                }
                if sum.left_out > 0 {
                    let said = format!("{} {}", l(s.lang, "Extracted. Links to something outside the archive, left out:", "تم الاستخراج. روابط تشير إلى خارج الأرشيف ولم تُستخرج:"), sum.left_out);
                    s.done(said, false);
                    return false;
                }
                let to = isolate(&sum.output_path.display().to_string());
                let said = trf_os(s.lang, "Extracted {} files ({}) in {}s", &[&sum.files_processed.to_string(), &size(sum.bytes_processed), &secs(sum.elapsed_ms)]);
                if s.quick.is_some() { Ok(said) } else { Ok(format!("{said} · {to}")) }
            }
            Outcome::Extracted(opts, how, Err(e @ (FlixRarError::PasswordRequired | FlixRarError::InvalidPassword))) => return lock(&mut s, opts.archive_path.clone(), &e, Then::Extract(opts, how)),
            Outcome::Tested(path, _, Err(e @ (FlixRarError::PasswordRequired | FlixRarError::InvalidPassword))) => return lock(&mut s, path.clone(), &e, Then::Test(path)),
            Outcome::Opened(entry, _, Err(e @ (FlixRarError::PasswordRequired | FlixRarError::InvalidPassword))) => {
                let path = s.listing.as_ref().map(|o| o.archive_path.clone()).unwrap_or_default();
                return lock(&mut s, path, &e, Then::Open(entry));
            }
            Outcome::Ready(Err(e @ (FlixRarError::PasswordRequired | FlixRarError::InvalidPassword))) => {
                let path = s.listing.as_ref().map(|o| o.archive_path.clone()).unwrap_or_default();
                return lock(&mut s, path, &e, Then::Know);
            }
            Outcome::Changed(path, changes, _, Err(e @ (FlixRarError::PasswordRequired | FlixRarError::InvalidPassword))) => return lock(&mut s, path, &e, Then::Change(changes)),
            Outcome::Changed(path, changes, password, Ok(())) => {
                let said = match () {
                    _ if !changes.delete.is_empty() && changes.forever => l(s.lang, "Removed from the archive.", "حُذف من الأرشيف."),
                    _ if !changes.delete.is_empty() => l(s.lang, "Moved from the archive to the Recycle Bin.", "نُقل من الأرشيف إلى سلة المحذوفات."),
                    _ if changes.lock => l(s.lang, "The archive is locked: it cannot be changed any more.", "قُفل الأرشيف، ولا يمكن تعديله بعد الآن."),
                    _ if changes.protect => l(s.lang, "A recovery record was added.", "أُضيف سجل الاستعادة."),
                    _ if changes.comment.is_some() => l(s.lang, "The comment was saved.", "حُفظ التعليق."),
                    _ if changes.rename.is_some() => l(s.lang, "Renamed.", "أُعيدت التسمية."),
                    _ => l(s.lang, "Added to the archive.", "أُضيف إلى الأرشيف."),
                };
                s.job = None;
                let ask = Ask { path, password, encoding: s.encoding, dir: s.dir.clone(), keep: false, say: Some(said.to_owned()), quiet: false };
                drop(s);
                self.ask(ask);
                return false;
            }
            Outcome::Repaired(Ok((path, whole))) => {
                s.job = None;
                let ask = Ask { path, password: None, encoding: NameEncoding::Auto, dir: String::new(), keep: true, say: Some(if whole { l(s.lang, "Repaired. This is the repaired copy.", "أُصلح الأرشيف، وهذه النسخة المُصلحة.") } else { l(s.lang, "This copy holds what could be saved; some files are still damaged.", "هذه النسخة فيها ما أمكن إنقاذه، وبعض الملفات ما زال تالفًا.") }.to_owned()), quiet: false };
                drop(s);
                self.ask(ask);
                return false;
            }
            Outcome::Created { result: Ok(sum), note, email } => {
                let name = isolate(&file_name(&sum.output_path));
                let said = trf_os(s.lang, "Created {} ({} files, {}) in {}s", &[&name, &sum.files_processed.to_string(), &size(sum.bytes_processed), &secs(sum.elapsed_ms)]);
                if email {
                    s.done(said, false);
                    if let Some(q) = &mut s.quick {
                        q.mailing = true;
                    }
                    let (inbox, file) = (self.inbox.clone(), sum.output_path);
                    std::thread::spawn(move || {
                        let result = email::send(&file);
                        send(&inbox, Msg::Mailed(file, result));
                    });
                    return false;
                }
                match note {
                    None => Ok(said),
                    Some("kept") => {
                        let said = s.t("Archive created. The original files were not deleted.");
                        s.done(said, false);
                        return false;
                    }
                    Some(_) => Err(l(s.lang, "The archive was made, but some files could not be read and are not in it.", "أُنشئ الأرشيف، لكن تعذّرت قراءة بعض الملفات فلم تدخل فيه.").to_owned()),
                }
            }
            Outcome::Copied(Ok(path)) => {
                s.done(String::new(), false);
                drop(s);
                self.list(path, true);
                return false;
            }
            Outcome::Tested(path, password, Ok((files, bytes))) => {
                if s.listing.as_ref().is_some_and(|l| l.archive_path == path) {
                    s.know(password);
                }
                // The answer is what was asked for, so it stays.
                let said = trf_os(s.lang, "Integrity OK: {} files verified ({})", &[&files.to_string(), &size(bytes)]);
                s.done(said, false);
                return false;
            }
            Outcome::Opened(_, password, Ok(path)) => {
                s.job = None;
                s.know(password);
                drop(s);
                if browse::is_archive(&path) { self.list(path, true) } else { self.show_file(&path) }
                return false;
            }
            Outcome::Ready(Ok(files)) => {
                s.job = None;
                drop(s);
                if !files.is_empty() {
                    self.to_clipboard(&files);
                }
                return false;
            }
            Outcome::Tested(path, _, Err(e)) if s.quick.is_none() && !matches!(e, FlixRarError::Cancelled) && !s.rar_path.trim().is_empty() && path.extension().is_some_and(|x| x.eq_ignore_ascii_case("rar")) => {
                let said = s.wrong(&e);
                s.done(said, true);
                s.sheet = Some(Sheet::Repair(path));
                return false;
            }
            Outcome::Scanned(_, Err(e)) | Outcome::Changed(_, _, _, Err(e)) | Outcome::Repaired(Err(e)) | Outcome::Extracted(_, _, Err(e)) | Outcome::Created { result: Err(e), .. } | Outcome::Copied(Err(e)) | Outcome::Tested(_, _, Err(e)) | Outcome::Opened(_, _, Err(e)) | Outcome::Ready(Err(e)) => {
                if matches!(e, FlixRarError::Cancelled) && s.quick.is_some() {
                    s.job = None;
                    host::close();
                    return false;
                }
                let bad = !matches!(e, FlixRarError::Cancelled);
                let said = s.wrong(&e);
                s.done(said, bad);
                return false;
            }
        };
        match result {
            Ok(said) => s.done(said, false),
            Err(said) => s.done(said, true),
        }
    }
}

/// The text of a file, whichever way its letters are written.
fn plain_text(raw: &[u8]) -> String {
    let wide = |raw: &[u8], of: fn([u8; 2]) -> u16| String::from_utf16_lossy(&raw.chunks_exact(2).map(|p| of([p[0], p[1]])).collect::<Vec<_>>());
    let text = match raw {
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => flixrar_core::text_of(raw),
    };
    text.replace("\r\n", "\n").chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).collect()
}

/// How many lines of a text the side can be scrolled through.
pub const PEEK_LINES: usize = 500;

/// What the side shows of a text: its beginning, with nothing in it that is no letter.
fn first_lines(text: &str) -> String {
    let line = |l: &str| l.replace('\t', "    ").chars().filter(|c| !c.is_control()).take(500).collect::<String>();
    let mut lines: Vec<String> = text.lines().take(PEEK_LINES).map(line).collect();
    if text.lines().nth(PEEK_LINES).is_some() {
        lines.push("\u{2026}".to_owned());
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_preview_has_no_tabs_or_control_letters() {
        assert_eq!(super::first_lines("\tif x\u{1}\r\nب\u{7f}"), "    if x\nب");
    }

    #[test]
    fn a_text_file_is_read_as_it_was_written() {
        assert_eq!(super::plain_text("\u{feff}سطر\r\nb".as_bytes()), "سطر\nb");
        assert_eq!(super::plain_text(&[0xFF, 0xFE, 0x33, 0x06, 0x0A, 0]), "س\n");
        assert_eq!(super::plain_text("نص".as_bytes()), "نص");
    }
}

fn decode(base64_data: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(base64_data).ok()
}

/// Whether all of the archive is in one folder, or is one file.
fn holds_one(listing: &ArchiveListing) -> bool {
    let mut tops = listing.entries.iter().filter_map(|e| e.path.split('/').find(|p| !p.is_empty()));
    let first = tops.next();
    first.is_none() || tops.all(|t| Some(t) == first)
}
