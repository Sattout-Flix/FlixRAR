//! The setup program, in the look of the other Flix programs. It is this program built with
//! the `setup` feature: it carries the NSIS installer and runs it silently.
//! `/update` installs over the current copy without questions and opens FlixRAR again.
use std::cell::{Cell, RefCell};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use flixui::dom::El;
use flixui::host::{self, Page};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

use crate::i18n::Language;
use crate::{file_types, settings};
use crate::view::{BOX, CHECK, CROSS, FILE, MENU, MIN, OPEN, PLUS, VERSION, div, icon, img, words};

const PAYLOAD: &[u8] = include_bytes!(env!("FLIXRAR_PAYLOAD"));
const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\FlixRAR";
const SIZE: (u32, u32) = (860, 610);

#[derive(Clone)]
struct Choices {
    dir: PathBuf,
    desktop: bool,
    menu: bool,
    files: bool,
    win11: bool,
}

#[derive(Clone, PartialEq)]
enum Step {
    Choose,
    Installing,
    Done,
    Failed(String),
}

struct Setup {
    ar: Cell<bool>,
    choices: RefCell<Choices>,
    update: bool,
    step: RefCell<Step>,
    /// How the installer ended, from the thread that waits for it.
    ended: Arc<Mutex<Option<Result<(), String>>>>,
    dirty: Rc<Cell<bool>>,
}

fn installed_dir() -> Option<PathBuf> {
    let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(UNINSTALL_KEY).ok()?;
    key.get_value::<String, _>("InstallLocation").ok().map(PathBuf::from)
}

fn default_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Programs").join("FlixRAR")
}

fn windows_11() -> bool {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|k| k.get_value::<String, _>("CurrentBuildNumber"))
        .ok()
        .and_then(|b| b.parse::<u32>().ok())
        .is_some_and(|b| b >= 22000)
}

fn menu_on() -> bool {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Classes\*\shellex\ContextMenuHandlers\FlixRAR").is_ok()
}

fn win11_on() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\FlixRAR")
        .and_then(|k| k.get_value::<String, _>("ModernMenu"))
        .is_ok_and(|v| v == "1")
}

/// Runs the carried installer and waits for it.
fn install(c: &Choices) -> Result<(), String> {
    if cfg!(feature = "demo") {
        std::thread::sleep(std::time::Duration::from_secs(3));
        return Ok(());
    }
    // Not Temp: antivirus programs distrust a program that writes and runs a file there.
    let base = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?;
    let folder = PathBuf::from(base).join("FlixRAR").join("updates");
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let payload = folder.join("flixrar-payload.exe");
    std::fs::write(&payload, PAYLOAD).map_err(|e| e.to_string())?;
    let mut command = Command::new(&payload);
    command.arg("/S");
    for (on, flag) in [(c.desktop, "/NODESKTOP"), (c.menu, "/NOMENU"), (c.files, "/NOFILES"), (c.win11, "/NOWIN11")] {
        if !on {
            command.arg(flag);
        }
    }
    // NSIS wants /D= last and without quotes, also when the path has spaces.
    command.raw_arg(format!("/D={}", c.dir.display()));
    let status = crate::updater::start(&mut command).and_then(|mut p| p.wait());
    let _ = std::fs::remove_file(&payload);
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("installer: {s}")),
        Err(e) => Err(e.to_string()),
    }
}

/// A folder of its own, so that removing FlixRAR never touches other files.
fn own_folder(folder: &Path) -> PathBuf {
    if folder.ends_with("FlixRAR") { folder.to_path_buf() } else { folder.join("FlixRAR") }
}

impl Setup {
    fn l(&self, en: &str, ar: &str) -> String {
        if self.ar.get() { ar } else { en }.to_owned()
    }

    fn start(&self) {
        // The program and its menus start in the language chosen here.
        if !self.update {
            settings::save("language", if self.ar.get() { Language::Ar } else { Language::En }.code().into());
        }
        *self.step.borrow_mut() = Step::Installing;
        self.dirty.set(true);
        let (choices, ended) = (self.choices.borrow().clone(), self.ended.clone());
        std::thread::spawn(move || {
            let result = install(&choices);
            *ended.lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
            host::wake();
        });
    }

    fn receive(&self) {
        let Some(result) = self.ended.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
        let done = result.is_ok();
        *self.step.borrow_mut() = result.map_or_else(Step::Failed, |()| Step::Done);
        if done && self.update {
            self.open_program();
            host::close();
        }
    }

    fn open_program(&self) {
        if !cfg!(feature = "demo") {
            let _ = Command::new(self.choices.borrow().dir.join("flixrar-desktop.exe")).spawn();
        }
    }
}

fn button(s: &Rc<Setup>, label: String, class: &str, f: impl Fn(&Rc<Setup>) + 'static) -> El {
    let s = s.clone();
    div("btn").class(class).attr("tabindex", "0").text(label).on_click(move || f(&s))
}

fn card(paths: &str, title: String, note: Option<String>) -> El {
    div("card").child(div("badge").child(icon(paths))).child(div("label").child(words("b", "", title)).child_if(note.map(|n| words("span", "", n))))
}

fn switch(s: &Rc<Setup>, on: bool, f: impl Fn(&mut Choices) + 'static) -> El {
    let s = s.clone();
    div("toggle").class_if("on", on).attr("tabindex", "0").child(flixui::dom::h("i")).on_click(move || {
        f(&mut s.choices.borrow_mut());
        s.dirty.set(true);
    })
}

fn choose(s: &Rc<Setup>) -> El {
    let c = s.choices.borrow().clone();
    let folder = button(s, s.l("Change", "تغيير"), "", |s| {
        let s = s.clone();
        host::outside(move || {
            if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                s.choices.borrow_mut().dir = own_folder(&folder);
                s.dirty.set(true);
                host::wake();
            }
        });
    });
    div("page")
        .key("choose")
        .child(div("head").child(words("h1", "", s.l("Install FlixRAR", "تثبيت FlixRAR"))).child(words("p", "", s.l("Archives and ISO images, from the right-click menu.", "الأرشيفات وأقراص ISO، ومن الزر الأيمن مباشرة."))))
        .child(card(OPEN, s.l("Install folder", "مكان التثبيت"), Some(format!("\u{2066}{}\u{2069}", c.dir.display()))).child(folder))
        .child(card(BOX, s.l("Desktop shortcut", "اختصار على سطح المكتب"), None).child(switch(s, c.desktop, |c| c.desktop = !c.desktop)))
        .child(card(FILE, s.l("Open archives with FlixRAR", "فتح الأرشيفات بـ FlixRAR"), None).child(switch(s, c.files, |c| c.files = !c.files)))
        .child(card(MENU, s.l("Right-click menu", "قائمة الزر الأيمن"), None).child(switch(s, c.menu, |c| c.menu = !c.menu)))
        .child_if(windows_11().then(|| {
            card(PLUS, s.l("Windows 11 main menu", "قائمة ويندوز 11 الرئيسية"), Some(s.l("Asks for administrator rights", "تطلب صلاحية المسؤول"))).child(switch(s, c.win11, |c| c.win11 = !c.win11))
        }))
        .child(div("grow"))
        .child(div("actions").child(button(s, s.l("Install", "تثبيت"), "primary wide", |s| s.start())))
}

fn view(s: &Rc<Setup>) -> El {
    s.receive();
    let step = s.step.borrow().clone();
    let at = match step {
        Step::Choose => 0,
        Step::Installing | Step::Failed(_) => 1,
        Step::Done => 2,
    };
    let steps = [s.l("Setup", "الإعداد"), s.l("Install", "التثبيت"), s.l("Ready", "جاهز")];
    let side = div("side")
        .child(div("brand").child(img("logo")).child(words("span", "word", "FLIXRAR")).attr("data-tauri-drag-region", ""))
        .children(steps.into_iter().enumerate().map(|(i, name)| {
            let dot = if i < at { div("dot").child(icon(CHECK)) } else { words("div", "dot", (i + 1).to_string()) };
            div("nav step").class_if("on", i == at).child(dot).child(words("span", "", name))
        }))
        .child(div("grow"))
        .child(div("foot").child(words("span", "word", "FLIX")).child(words("span", "", VERSION)));
    let tongue = |label: &str, ar: bool| {
        let it = s.clone();
        words("div", "", label).class_if("on", s.ar.get() == ar).on_click(move || {
            it.ar.set(ar);
            it.dirty.set(true);
        })
    };
    let bar = div("bar")
        .child(words("div", "bar-title", "").attr("data-tauri-drag-region", ""))
        .child_if((step == Step::Choose).then(|| div("seg tongues").child(tongue("العربية", true)).child(tongue("English", false))))
        .child(div("cap").child(icon(MIN)).on_click(host::minimize))
        // Not while it installs: the window would go and the installer would not.
        .child_if((step != Step::Installing).then(|| div("cap x").child(icon(CROSS)).on_click(host::close)));
    let page = match &step {
        Step::Choose => choose(s),
        Step::Installing => div("empty")
            .key("installing")
            .child(words("h2", "", if s.update { s.l("Installing the update…", "جارٍ تركيب التحديث…") } else { s.l("Installing…", "جارٍ التثبيت…") }))
            // NSIS gives no progress when it runs silently, so the bar only moves.
            .child(div("moving").child(flixui::dom::h("i"))),
        Step::Done => {
            let c = s.choices.borrow();
            let hidden = c.menu && c.win11 && windows_11() && !win11_on();
            // Windows keeps what the user has picked before; only the user can change that.
            let others = if c.files && !cfg!(feature = "demo") { file_types::others() } else { Vec::new() };
            let pick = (!others.is_empty()).then(|| {
                let names = others.iter().take(6).cloned().collect::<Vec<_>>().join(" · ");
                words("p", "", format!("{} \u{2066}{names}\u{2069}", s.l("Choose FlixRAR in Windows for these:", "اختر FlixRAR من ويندوز لهذه:")))
            });
            let choose = pick.is_some().then(|| button(s, s.l("Choose in Windows", "اختر من ويندوز"), "", |_| file_types::choose_in_windows()));
            div("empty")
                .key("done")
                .child(div("mark huge").child(icon(CHECK)))
                .child(words("h2", "", s.l("Installed", "تم التثبيت")))
                .child(words("p", "", if hidden { s.l("Ready. The menu is under 'Show more options'.", "كل شيء جاهز. القائمة ضمن «إظهار خيارات أخرى».") } else { s.l("Everything is ready.", "كل شيء جاهز.") }))
                .child_if(pick)
                .child(
                    div("actions")
                        .child(button(s, s.l("Open FlixRAR", "افتح FlixRAR"), "primary", |s| {
                            s.open_program();
                            host::close();
                        }))
                        .child_if(choose)
                        .child(button(s, s.l("Close", "إغلاق"), "", |_| host::close())),
                )
        }
        Step::Failed(why) => div("empty")
            .key("failed")
            .child(div("mark bad huge").child(icon(CROSS)))
            .child(words("h2", "", s.l("Setup failed", "تعذّر التثبيت")))
            .child(words("p", "", why.clone()))
            .child(div("actions").child(button(s, s.l("Try again", "إعادة المحاولة"), "primary", |s| s.start())).child(button(s, s.l("Close", "إغلاق"), "", |_| host::close()))),
    };
    flixui::dom::h("body").class("dark setup").class_if("rtl", s.ar.get()).child(div("app").child(side).child(div("main").child(bar).child(page)))
}

pub fn run(lang: Language, scene: flixui::scene::Scene) {
    let update = std::env::args().any(|a| a.eq_ignore_ascii_case("/update"));
    host::open_small(SIZE.0, SIZE.1);
    let s = Rc::new(Setup {
        ar: Cell::new(lang == Language::Ar),
        choices: RefCell::new(Choices {
            dir: installed_dir().unwrap_or_else(default_dir),
            // An update keeps what the user has: it adds no shortcut, keeps a menu that was
            // turned off, and leaves the Windows 11 package in place, so nothing asks for admin.
            desktop: !update,
            menu: !update || menu_on(),
            files: !update || file_types::on(),
            win11: !update,
        }),
        update,
        step: RefCell::new(Step::Choose),
        ended: Arc::default(),
        dirty: Rc::new(Cell::new(false)),
    });
    if update {
        s.start();
    }
    let (render, dirty) = (s.clone(), s.dirty.clone());
    host::run(
        "FlixRAR Setup",
        Page {
            scene,
            render: Rc::new(move || view(&render)),
            size: Rc::new(|| 100),
            dark: Rc::new(|| true),
            opened: SIZE,
            sized: Rc::new(|_, _| {}),
            dirty,
            animate: Rc::new(|_, _, _| false),
            focused: Rc::new(|| {}),
            key: Rc::new(|_, _| false),
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_installs_in_a_folder_of_its_own() {
        assert_eq!(own_folder(Path::new(r"D:\Apps")), Path::new(r"D:\Apps\FlixRAR"));
        assert_eq!(own_folder(Path::new(r"D:\FlixRAR")), Path::new(r"D:\FlixRAR"));
    }
}
